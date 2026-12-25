//! How strongly the LCD shines. The title exposes its picture for the whole scene and scales everything
//! that glows with the daylight, so one fixed glow is blinding at one hour and dark at another. So a small
//! patch of the LCD is read back from the title's finished picture a few times a second, and the glow
//! follows until that patch looks the way the emulator drew it: at noon, at night, indoors and at any zoom.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use pengvin_mod::screens::ScreenWatcher;
use pengvin_mod::{Host, LogLevel};

use crate::glass::LCD;
use crate::zoom;

const GET_CLOCK_HOURS: u64 = 0x3D4E_6E66_37D3_0DF7;

/// The patch, in screen heights: half its width, and its upper and lower edge from the top. The LCD covers
/// it at every zoom.
const PATCH: [f32; 3] = [0.065, 0.335, 0.385];
/// How often it is read (milliseconds).
const EVERY: u32 = 180;
/// Sizes the finished picture can have, besides the overlay's own.
const SIZES: [[u32; 2]; 14] = [
    [1280, 720], [1280, 800], [1366, 768], [1600, 900], [1920, 1080], [1920, 1200], [2560, 1080],
    [2560, 1440], [2560, 1600], [3200, 1800], [3440, 1440], [3840, 1600], [3840, 2160], [5120, 1440],
];
/// The picture is this much brighter than the title would show plain white light of the same strength.
const LIFT: f32 = 1.25;
/// The glow where nothing can be read back: by day and by night.
const DAY: f32 = 1.0;
const NIGHT: f32 = 28.0;
const LEAST: f32 = 0.02;
const MOST: f32 = 800.0;

/// What the LCD shows, as light per cell once the title has toned it.
const CELLS: usize = 16;
static SHOWN: Mutex<[f32; CELLS * CELLS]> = Mutex::new([0.0; CELLS * CELLS]);
/// How many readings there were (upper half) and the last one's light (f32 bits).
static SEEN: AtomicU64 = AtomicU64::new(0);
/// The overlay's size, width in the upper half.
static OVERLAY: AtomicU64 = AtomicU64::new(0);
/// The wanted brightness (f32 bits), 1 = as the emulator drew it.
static BRIGHT: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// sRGB value to light.
static LIGHT: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    })
});

/// How the title tones light: measured with grey steps on the LCD (light in, light on screen).
const TONE: [[f32; 2]; 8] =
    [[0.0, 0.0], [0.0166, 0.007], [0.079, 0.0452], [0.24, 0.188], [0.656, 0.456], [1.668, 0.716], [4.0, 0.871], [16.0, 0.965]];

fn toned(light: f32) -> f32 {
    let i = TONE.iter().rposition(|p| p[0] <= light).unwrap_or(0).min(TONE.len() - 2);
    let ([x0, y0], [x1, y1]) = (TONE[i], TONE[i + 1]);
    y0 + (y1 - y0) * ((light - x0) / (x1 - x0)).clamp(0.0, 1.0)
}

fn grey(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Remembers the LCD's new picture: `at` (x, y, width, height) of `rgba`, `stride` pixels a row.
pub fn drawn(rgba: &[u8], stride: usize, (x0, y0, w, h): (usize, usize, usize, usize)) {
    const N: usize = 6;
    let k = LIFT * f32::from_bits(BRIGHT.load(Relaxed));
    let table: [f32; 256] = std::array::from_fn(|i| toned(LIGHT[i] * k));
    let at = |i: usize, full: usize| (i * 2 + 1) * full / (CELLS * N * 2);
    let mut cells = [0f32; CELLS * CELLS];
    for y in 0..CELLS * N {
        let row = &rgba[(y0 + at(y, h)) * stride * 4..][..stride * 4];
        for x in 0..CELLS * N {
            let p = &row[(x0 + at(x, w)) * 4..][..3];
            cells[y / N * CELLS + x / N] += grey(table[p[0] as usize], table[p[1] as usize], table[p[2] as usize]);
        }
    }
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = cells.map(|c| c / (N * N) as f32);
}

/// The mean of `cells` between the shares `u` across and `v` down.
fn mean(cells: &[f32; CELLS * CELLS], u: [f32; 2], v: [f32; 2]) -> f32 {
    let share = |i: usize, [a, b]: [f32; 2]| {
        let (from, to) = (i as f32 / CELLS as f32, (i + 1) as f32 / CELLS as f32);
        (b.min(to) - a.max(from)).max(0.0)
    };
    let (mut sum, mut all) = (0.0, 0.0);
    for (i, c) in cells.iter().enumerate() {
        let k = share(i % CELLS, u) * share(i / CELLS, v);
        sum += c * k;
        all += k;
    }
    if all > 0.0 { sum / all } else { 0.0 }
}

/// Which part of the LCD the patch shows at `zoom`: shares across and down.
fn part(zoom: f32) -> ([f32; 2], [f32; 2]) {
    let (half, up) = zoom::view(zoom);
    let across = PATCH[0] * 2.0 * half / LCD[2];
    let down = |f: f32| (zoom::LCD_TOP - up - half * (1.0 - 2.0 * f)) / LCD[3];
    ([0.5 - across, 0.5 + across], [down(PATCH[1]), down(PATCH[2])])
}

unsafe extern "C" fn on_read(_: usize, _: u64, rgba: *const u8, len: usize) {
    if rgba.is_null() || len < 4 {
        return;
    }
    // SAFETY: the host lends `len` bytes for this call.
    let px = unsafe { std::slice::from_raw_parts(rgba, len) };
    let sum: f32 = px.chunks_exact(4).map(|p| grey(LIGHT[p[0] as usize], LIGHT[p[1] as usize], LIGHT[p[2] as usize])).sum();
    let light = sum / (len / 4) as f32;
    let _ = SEEN.try_update(Relaxed, Relaxed, |s| Some(((s >> 32).wrapping_add(1) << 32) | u64::from(light.to_bits())));
}

/// The size of the overlay, which is usually the finished picture's.
pub fn overlay(width: f32, height: f32) {
    OVERLAY.store((width as u64) << 32 | height as u64, Relaxed);
}

#[derive(Default)]
pub struct Glow {
    now: f32,
    night: bool,
    /// While the handheld is out: since when, and the watchers.
    out: Option<(Instant, Vec<u64>)>,
    readings: u64,
    /// What the patch should have looked like at the last reading.
    last: f32,
    told: bool,
}

impl Glow {
    /// Once per tick: the glow for the LCD. `zoom` = the view that is shown now, `bright` = the setting.
    pub fn tick(&mut self, h: &Host, out: bool, zoom: f32, bright: f32) -> f32 {
        if !out {
            self.stop(h);
            return self.now;
        }
        BRIGHT.store(bright.to_bits(), Relaxed);
        if self.out.is_none() {
            // SAFETY: on the title's script thread, no arguments.
            let hour = unsafe { h.natives().call::<1>(GET_CLOCK_HOURS, &[]) }.map_or(12, |r| r[0] as u32);
            let night = !(7..19).contains(&hour);
            if self.now == 0.0 || night != self.night {
                self.now = if night { NIGHT } else { DAY } * bright;
            }
            self.night = night;
            self.readings = SEEN.load(Relaxed) >> 32;
            self.last = 0.0;
            self.out = Some((Instant::now(), watch(h)));
        }
        let seen = SEEN.load(Relaxed);
        if seen >> 32 != self.readings && self.out.as_ref().is_some_and(|o| o.0.elapsed() > Duration::from_millis(500)) {
            self.readings = seen >> 32;
            let (u, v) = part(zoom);
            let want = mean(&SHOWN.lock().unwrap_or_else(|e| e.into_inner()), u, v);
            // Only from a picture that isn't changing just now, nor (nearly) black.
            let calm = (want / self.last.max(1e-4)).ln().abs() < 0.15;
            self.last = want;
            if calm && want > 0.012 {
                let light = f32::from_bits(seen as u32).max(0.001);
                if !std::mem::replace(&mut self.told, true) {
                    h.log(LogLevel::Info, &format!("glow: the LCD's light should be {want:.3}, the title's picture has {light:.3}"));
                }
                self.now = follow(self.now, want, light);
            }
        }
        self.now
    }

    pub fn stop(&mut self, h: &Host) {
        for id in self.out.take().map(|o| o.1).unwrap_or_default() {
            h.screens().unwatch(id);
        }
    }
}

/// The next glow after `now` gave `light` where `want` was to be seen.
fn follow(now: f32, want: f32, light: f32) -> f32 {
    let off = (want / light).ln();
    // Near enough: rest, or the picture would breathe.
    if off.abs() < 0.08 { now } else { (now * (off * 0.6).clamp(-1.2, 1.2).exp()).clamp(LEAST, MOST) }
}

/// Watches the patch in pictures of every size the finished one can have.
fn watch(h: &Host) -> Vec<u64> {
    let o = OVERLAY.load(Relaxed);
    let own = [(o >> 32) as u32, o as u32];
    let sizes = std::iter::once(own).filter(|s| s[0] > 0 && !SIZES.contains(s)).chain(SIZES);
    sizes
        .filter_map(|[width, height]| {
            let at = |f: f32| (f * height as f32) as u32;
            let half = at(PATCH[0]).min(width / 2);
            let watcher = ScreenWatcher {
                size: size_of::<ScreenWatcher>() as u32,
                width,
                height,
                read_x: width / 2 - half,
                read_y: at(PATCH[1]),
                read_width: 2 * half,
                read_height: at(PATCH[2]) - at(PATCH[1]),
                read_every_ms: EVERY,
                on_read: Some(on_read),
            };
            h.screens().watch(&watcher, 0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_patch_is_on_the_lcd_at_every_zoom() {
        let mut z = zoom::MIN;
        while z <= zoom::MAX {
            let (u, v) = part(z);
            assert!(u[0] >= 0.0 && u[1] <= 1.0 && v[0] >= 0.0 && v[1] <= 1.0 && v[0] < v[1], "{z}: {u:?} {v:?}");
            z += 0.05;
        }
    }

    #[test]
    fn the_glow_settles_where_the_lcd_looks_right() {
        // A title that shows a glow of 1 at a thirtieth of its strength.
        for picture in [0.05, 0.3, 1.0] {
            let want = toned(picture * LIFT);
            let mut now = 1.0;
            for _ in 0..12 {
                now = follow(now, want, toned(picture * now / 30.0));
            }
            assert!((now / 30.0 / LIFT - 1.0).abs() < 0.2, "{picture}: {now}");
        }
    }

    #[test]
    fn toning_only_rises_and_means_are_means() {
        assert!((0..400).all(|i| toned(i as f32 * 0.05) <= toned((i + 1) as f32 * 0.05)));
        let mut cells = [0.0; CELLS * CELLS];
        cells[..CELLS * CELLS / 2].fill(1.0);
        assert!((mean(&cells, [0.0, 1.0], [0.0, 1.0]) - 0.5).abs() < 1e-5);
        assert!((mean(&cells, [0.2, 0.7], [0.4, 0.6]) - 0.5).abs() < 1e-4);
        assert!(mean(&cells, [0.2, 0.7], [0.6, 0.9]) < 1e-6);
    }
}
