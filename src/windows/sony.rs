//! Native PlayStation input when the launcher reserves these devices for HID.
//! See windows/sony.c for the read-only handle and nonblocking reads.
use pengvin_mod::input::*;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn gd_sony_open(product: *mut u32, bluetooth: *mut u32) -> *mut c_void;
    fn gd_sony_read(reader: *mut c_void, report: *mut u8) -> i32;
    fn gd_sony_close(reader: *mut c_void);
}

struct Reader {
    handle: NonNull<c_void>,
    sense: bool,
    wireless: bool,
    last: Option<Pad>,
    since: Instant,
}
impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: the worker is the sole owner. Any pending read is drained.
        unsafe { gd_sony_close(self.handle.as_ptr()) };
    }
}

#[derive(Default)]
pub(super) struct Sony {
    reader: Option<Reader>,
    scan: Option<Instant>,
}
impl Sony {
    pub fn poll(&mut self, now: Instant) -> Option<Pad> {
        if self.reader.is_none() {
            if self.scan.is_some_and(|at| now < at) {
                return None;
            }
            self.scan = Some(now + Duration::from_millis(900));
            let (mut product, mut bluetooth) = (0, 0);
            let handle = NonNull::new(unsafe { gd_sony_open(&mut product, &mut bluetooth) })?;
            self.reader = Some(Reader {
                handle,
                sense: matches!(product, 0x0ce6 | 0x0df2),
                wireless: bluetooth != 0,
                last: None,
                since: now,
            });
        }
        let r = self.reader.as_mut()?;
        let mut report = [0u8; 128];
        // Drain queued reports after a slow frame. Bound the work per poll.
        for _ in 0..64 {
            let n = unsafe { gd_sony_read(r.handle.as_ptr(), report.as_mut_ptr()) };
            if n < 0 {
                self.reader = None;
                return None;
            }
            if n == 0 {
                break;
            }
            if let Some(p) = decode(r.sense, r.wireless, &report[..n as usize]) {
                r.since = now;
                r.last = Some(p);
            }
        }
        let age = now.saturating_duration_since(r.since);
        if age > Duration::from_secs(1) {
            self.reader = None;
            return None;
        }
        if age > Duration::from_millis(150) {
            return None;
        }
        r.last
    }
}

// The short wireless DualSense report has the same layout as a USB DS4,
// even though its report ID is the same as a wired DualSense.
pub(super) fn decode(sense: bool, wireless: bool, bytes: &[u8]) -> Option<Pad> {
    let (axes, buttons, triggers) = match (*bytes.first()?, sense, wireless) {
        (0x31, true, _) => (2, 9, 6),
        (0x01, true, false) => (1, 8, 5),
        (0x01, _, _) => (1, 5, 8),
        (0x11, false, _) => (3, 7, 10),
        _ => return None,
    };
    let &[x, y, rx, ry] = bytes.get(axes..)?.first_chunk()?;
    let &[face, action, extra] = bytes.get(buttons..)?.first_chunk()?;
    let &[lt, rt] = bytes.get(triggers..)?.first_chunk()?;
    let mut buttons = match face & 15 {
        0 => PAD_DPAD_UP,
        1 => PAD_DPAD_UP | PAD_DPAD_RIGHT,
        2 => PAD_DPAD_RIGHT,
        3 => PAD_DPAD_RIGHT | PAD_DPAD_DOWN,
        4 => PAD_DPAD_DOWN,
        5 => PAD_DPAD_DOWN | PAD_DPAD_LEFT,
        6 => PAD_DPAD_LEFT,
        7 => PAD_DPAD_LEFT | PAD_DPAD_UP,
        8 => 0,
        _ => return None,
    };
    for (byte, mask, flag) in [
        (face, 0x20, PAD_A),
        (face, 0x40, PAD_B),
        (face, 0x10, PAD_X),
        (face, 0x80, PAD_Y),
        (action, 1, PAD_LEFT_SHOULDER),
        (action, 2, PAD_RIGHT_SHOULDER),
        (action, 16, PAD_VIEW),
        (action, 32, PAD_MENU),
        (action, 64, PAD_LEFT_THUMB),
        (action, 128, PAD_RIGHT_THUMB),
        (extra, 2, PAD_VIEW),
    ] {
        if byte & mask != 0 {
            buttons |= flag;
        }
    }
    let axis = |x: u8| ((f32::from(x) - 128.) / 127.).max(-1.);
    Some(Pad {
        buttons,
        left_x: axis(x),
        left_y: -axis(y),
        right_x: axis(rx),
        right_y: -axis(ry),
        left_trigger: f32::from(lt) / 255.,
        right_trigger: f32::from(rt) / 255.,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wired_and_wireless_reports() {
        let expected = Pad {
            buttons: PAD_DPAD_DOWN
                | PAD_DPAD_LEFT
                | PAD_A
                | PAD_LEFT_THUMB
                | PAD_RIGHT_SHOULDER
                | PAD_VIEW,
            left_x: -1.,
            left_y: 1.,
            right_x: 0.,
            right_y: -1.,
            left_trigger: 0.,
            right_trigger: 1.,
        };
        for (sense, bt, report) in [
            (
                true,
                true,
                &[0x31, 0, 0, 0, 128, 255, 0, 255, 42, 0x25, 0x42, 2][..],
            ),
            (true, false, &[1, 0, 0, 128, 255, 0, 255, 42, 0x25, 0x42, 2]),
            (true, true, &[1, 0, 0, 128, 255, 0x25, 0x42, 2, 0, 255]),
            (false, false, &[1, 0, 0, 128, 255, 0x25, 0x42, 2, 0, 255]),
            (
                false,
                true,
                &[0x11, 0, 0, 0, 0, 128, 255, 0x25, 0x42, 2, 0, 255],
            ),
        ] {
            assert_eq!(decode(sense, bt, report), Some(expected));
            assert!(decode(sense, bt, &report[..report.len() - 1]).is_none());
        }
        assert!(decode(true, true, &[0xff; 78]).is_none());
    }

    #[test]
    fn physical_sony_reader_when_requested() {
        if std::env::var_os("GD_TEST_SONY").is_none() {
            return;
        }
        for _ in 0..2 {
            let mut device = Sony::default();
            let start = Instant::now();
            while device.poll(Instant::now()).is_none() {
                assert!(start.elapsed().as_secs() < 3, "no PlayStation reports");
                std::thread::sleep(Duration::from_millis(4));
            }
            let r = device.reader.as_ref().unwrap();
            eprintln!(
                "Read {} over {}",
                if r.sense { "DualSense" } else { "DualShock" },
                if r.wireless { "Bluetooth" } else { "USB" }
            );
        }
    }
}
