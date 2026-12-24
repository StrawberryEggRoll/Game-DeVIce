//! A per-player waveOut queue for the cores' own PCM. No global volume changes.
use std::collections::VecDeque;

#[repr(C)]
struct Format {
    pcm: u16,
    channels: u16,
    rate: u32,
    bytes_sec: u32,
    align: u16,
    bits: u16,
    extra: u16,
}
#[repr(C)]
#[derive(Default)]
struct Header {
    data: usize,
    len: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: usize,
    reserved: usize,
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn waveOutOpen(
        out: *mut usize,
        device: u32,
        format: *const Format,
        callback: usize,
        user: usize,
        flags: u32,
    ) -> u32;
    fn waveOutPrepareHeader(out: usize, header: *mut Header, size: u32) -> u32;
    fn waveOutWrite(out: usize, header: *mut Header, size: u32) -> u32;
    fn waveOutUnprepareHeader(out: usize, header: *mut Header, size: u32) -> u32;
    fn waveOutReset(out: usize) -> u32;
    fn waveOutClose(out: usize) -> u32;
}

const SIZE: u32 = size_of::<Header>() as u32;
struct Packet {
    header: Box<Header>,
    samples: Vec<i16>,
}
#[derive(Default)]
pub struct Audio {
    device: usize,
    volume: f32,
    pending: VecDeque<Packet>,
}
impl Audio {
    pub fn stream_open(&mut self, rate: u32, channels: u16, gain: f32) -> Option<u32> {
        if !matches!(channels, 1 | 2) || !(8000..=192000).contains(&rate) {
            return None;
        }
        let fmt = Format {
            pcm: 1,
            channels,
            rate,
            bytes_sec: rate * channels as u32 * 2,
            align: channels * 2,
            bits: 16,
            extra: 0,
        };
        self.volume = gain;
        let mut handle = 0;
        if unsafe { waveOutOpen(&mut handle, u32::MAX, &fmt, 0, 0, 0) } != 0 {
            return None;
        }
        self.device = handle;
        Some(1)
    }
    pub fn stream_set_volume(&mut self, _: u32, gain: f32) {
        self.volume = gain;
    }

    fn reap(&mut self) {
        // The driver retains the address of both allocations until unprepare succeeds.
        while let Some(p) = self.pending.front_mut() {
            if unsafe { waveOutUnprepareHeader(self.device, &mut *p.header, SIZE) } != 0 {
                break;
            }
            self.pending.pop_front();
        }
    }
    pub fn stream_queued(&mut self, _: u32) -> usize {
        self.reap();
        self.pending.iter().map(|p| p.samples.len()).sum()
    }
    pub fn stream_write(&mut self, _: u32, pcm: &[f32]) {
        if self.volume == 0.0 || pcm.is_empty() || self.pending.len() >= 128 {
            return;
        }
        let mut samples: Vec<i16> = pcm
            .iter()
            .map(|v| (v * self.volume * 32768.0) as i16)
            .collect();
        let mut header = Box::new(Header {
            data: samples.as_mut_ptr() as usize,
            len: (samples.len() * 2) as u32,
            ..Default::default()
        });
        unsafe {
            if waveOutPrepareHeader(self.device, &mut *header, SIZE) != 0 {
                return;
            }
            waveOutWrite(self.device, &mut *header, SIZE);
        }
        self.pending.push_back(Packet { header, samples });
    }
    pub fn stream_flush(&mut self, _: u32) {
        unsafe {
            waveOutReset(self.device);
        }
        self.reap();
    }
    pub fn stream_close(&mut self, id: u32) {
        self.stream_flush(id);
        unsafe {
            waveOutClose(self.device);
        }
        self.device = 0;
        // A malfunctioning driver may still own a buffer. Never free it under the driver.
        if !self.pending.is_empty() {
            std::mem::forget(std::mem::take(&mut self.pending));
        }
    }
}
