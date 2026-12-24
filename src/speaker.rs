//! The test bench's loudspeaker, in PengVIn's place: it plays what the mod gives it in real time, 10 ms at a time from a queue of
//! 200 ms, and writes down what is heard (`FILE`: 16 bit, left and right in turn) and what is missing (`FILE.gaps`: where, how much).

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use pengvin_mod::audio::{Audio, AudioApi, PcmTapFn};
use pengvin_mod::Utf8;

struct Speaker {
    heard: File,
    gaps: File,
    /// Since when it plays, and how many pieces it has played.
    began: Instant,
    pieces: u64,
    queue: VecDeque<f32>,
    /// Samples a second, and how many at a time (left and right).
    rate: u32,
    channels: u16,
}

static SPEAKER: Mutex<Option<Speaker>> = Mutex::new(None);

fn speaker() -> MutexGuard<'static, Option<Speaker>> {
    let mut speaker = SPEAKER.lock().unwrap();
    if let Some(s) = speaker.as_mut().filter(|s| s.rate > 0) {
        s.go_on();
    }
    speaker
}

impl Speaker {
    fn go_on(&mut self) {
        let piece = (self.rate / 100) as usize * usize::from(self.channels);
        while self.began.elapsed().as_secs_f64() * f64::from(self.rate) >= ((self.pieces + 1) * u64::from(self.rate / 100)) as f64 {
            let have = piece.min(self.queue.len());
            let mut out: Vec<f32> = self.queue.drain(..have).collect();
            if have < piece {
                writeln!(self.gaps, "{} {}", self.pieces * u64::from(self.rate / 100) + (have / usize::from(self.channels)) as u64, (piece - have) / usize::from(self.channels)).unwrap();
                out.resize(piece, 0.0);
            }
            self.heard.write_all(&out.iter().flat_map(|s| ((s * 32767.0) as i16).to_le_bytes()).collect::<Vec<_>>()).unwrap();
            self.pieces += 1;
        }
    }
}

unsafe extern "C" fn open(_: usize, rate: u32, channels: u16, _: f32) -> u32 {
    let mut s = speaker();
    let s = s.as_mut().unwrap();
    (s.rate, s.channels, s.began, s.pieces) = (rate, channels, Instant::now(), 0);
    1
}

unsafe extern "C" fn write(_: usize, _: u32, samples: *const f32, count: usize) -> usize {
    let mut s = speaker();
    let s = s.as_mut().unwrap();
    let count = count.min((s.rate / 5) as usize * usize::from(s.channels) - s.queue.len());
    // SAFETY: the mod's own slice.
    s.queue.extend(unsafe { std::slice::from_raw_parts(samples, count) });
    count
}

unsafe extern "C" fn queued(_: usize, _: u32) -> usize {
    speaker().as_ref().unwrap().queue.len()
}

unsafe extern "C" fn flush(_: usize, _: u32) -> bool {
    speaker().as_mut().unwrap().queue.clear();
    true
}

unsafe extern "C" fn file(_: usize, _: u32, _: Utf8, _: f32) -> bool {
    false
}

unsafe extern "C" fn pcm(_: usize, _: u32, _: u32, _: u16, _: *const f32, _: usize, _: f32) -> bool {
    false
}

unsafe extern "C" fn level(_: usize, _: u32, _: f32) {}

unsafe extern "C" fn stop(_: usize, _: u32) {}

unsafe extern "C" fn no(_: usize, _: u32) -> bool {
    false
}

unsafe extern "C" fn pause(_: usize, _: u32, _: bool) -> bool {
    false
}

unsafe extern "C" fn listener(_: usize, _: f32, _: f32, _: f32, _: f32) {}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn at(_: usize, _: *const f32, _: usize, _: u32, _: u16, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) -> u32 {
    0
}

unsafe extern "C" fn there(_: usize, _: u32, _: f32, _: f32, _: f32) -> bool {
    false
}

unsafe extern "C" fn set(_: usize, _: u32, _: f32) -> bool {
    false
}

unsafe extern "C" fn tap(_: usize, _: PcmTapFn, _: usize) -> u64 {
    0
}

unsafe extern "C" fn untap(_: usize, _: u64) -> bool {
    false
}

/// One that writes to this file. There is only one of them.
pub fn new(to: &Path) -> Audio {
    let gaps = File::create(to.with_extension("gaps")).unwrap();
    *SPEAKER.lock().unwrap() =
        Some(Speaker { heard: File::create(to).unwrap(), gaps, began: Instant::now(), pieces: 0, queue: VecDeque::new(), rate: 0, channels: 2 });
    Audio::new(AudioApi {
        ctx: 0,
        clip_play_file: file,
        clip_play_pcm: pcm,
        clip_set_volume: level,
        clip_stop: stop,
        clip_is_playing: no,
        stream_open: open,
        stream_write: write,
        stream_queued: queued,
        stream_set_volume: level,
        stream_set_paused: pause,
        stream_flush: flush,
        stream_close: stop,
        spatial_set_listener: listener,
        spatial_play_at: at,
        spatial_move_voice: there,
        spatial_set_volume: set,
        spatial_set_filter: set,
        spatial_stop_voice: no,
        spatial_is_playing: no,
        register_apu_tap: tap,
        unregister_apu_tap: untap,
    })
}
