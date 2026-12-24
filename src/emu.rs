//! The emulator thread: owns the C cores (they are not thread safe), paces frames, keeps saves.

use std::ffi::{CStr, CString, c_char, c_int};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[cfg(not(windows))]
use pengvin_mod::audio::Audio;
#[cfg(windows)]
use crate::windows::audio::Audio;

use crate::pk::game::{Memory, WEEK};
use crate::{app, brought, keeper};

#[repr(C)]
#[derive(Clone, Copy)]
struct Video {
    rgba: *const u8,
    width: u32,
    height: u32,
    pitch: usize,
}

type Sink = unsafe extern "C" fn(*const i16, usize, u32, u32);

unsafe extern "C" {
    fn digamma_rom_system(name: *const c_char) -> c_int;
    fn digamma_load(system: c_int, rom: *const c_char, save: *const c_char) -> c_int;
    fn digamma_load_message(system: c_int, status: c_int) -> *const c_char;
    fn digamma_frame_with_video(keys: u16, draw_video: c_int);
    fn digamma_set_audio_sink(sink: Option<Sink>);
    fn digamma_frame_seconds() -> f64;
    fn digamma_pixels() -> Video;
    fn digamma_state_size() -> usize;
    fn digamma_state_write(data: *mut u64, size: usize) -> c_int;
    fn digamma_state_read(data: *const u64, size: usize) -> c_int;
    fn digamma_save() -> c_int;
    fn digamma_close();
    fn digamma_gb_memory(work: *mut *mut u8, work_size: *mut usize, cartridge: *mut *mut u8, cartridge_size: *mut usize) -> c_int;
    fn digamma_gb_touched();
    fn digamma_gb_clock() -> c_int;
    fn digamma_gb_clock_read(since: *mut i64, halted: *mut i64);
    fn digamma_gb_clock_set(since: i64, halted: i64);
    fn digamma_gba_clock() -> c_int;
    fn digamma_gba_clock_ahead() -> i64;
    fn digamma_gba_clock_set(ahead: i64);
}

// Core key bits (emulation.h / digamma_controls.h). X/L2/R2/L3 are the "phone pad" inputs the
// frontend remaps per system.
pub const RIGHT: u16 = 1 << 0;
pub const LEFT: u16 = 1 << 1;
pub const UP: u16 = 1 << 2;
pub const DOWN: u16 = 1 << 3;
pub const A: u16 = 1 << 4;
pub const B: u16 = 1 << 5;
pub const SELECT: u16 = 1 << 6;
pub const START: u16 = 1 << 7;
pub const TRI: u16 = 1 << 8;
pub const L2: u16 = 1 << 9;
pub const R2: u16 = 1 << 10;
pub const L3: u16 = 1 << 11;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum System {
    Gb = 1,
    Gba,
    Nes,
    Snes,
    Genesis,
}

pub fn system_of(name: &str) -> Option<System> {
    let c = CString::new(name).ok()?;
    // SAFETY: a NUL-terminated string; the function only reads it.
    match unsafe { digamma_rom_system(c.as_ptr()) } {
        1 => Some(System::Gb),
        2 => Some(System::Gba),
        3 => Some(System::Nes),
        4 => Some(System::Snes),
        5 => Some(System::Genesis),
        _ => None,
    }
}

// ---- audio ------------------------------------------------------------------------------------

struct Out {
    audio: Audio,
    volume: f32,
    stream: u32,
    format: (u32, u32),
    muted: bool,
}

static OUT: OnceLock<Mutex<Out>> = OnceLock::new();

fn out() -> Option<std::sync::MutexGuard<'static, Out>> {
    OUT.get().map(|m| m.lock().unwrap_or_else(|e| e.into_inner()))
}

unsafe extern "C" fn sink(samples: *const i16, frames: usize, rate: u32, channels: u32) {
    let _ = std::panic::catch_unwind(|| {
        if samples.is_null() || frames == 0 || !(1..=2).contains(&channels) {
            return;
        }
        let Some(mut o) = out() else { return };
        if o.muted {
            return;
        }
        if o.format != (rate, channels) || o.stream == 0 {
            if o.stream != 0 {
                let id = o.stream;
                o.audio.stream_close(id);
            }
            let volume = o.volume;
            o.stream = o.audio.stream_open(rate, channels as u16, volume).unwrap_or(0);
            o.format = (rate, channels);
        }
        if o.stream == 0 {
            return;
        }
        // Keep latency bounded: drop this chunk if more than ~120 ms is already queued.
        let id = o.stream;
        if o.audio.stream_queued(id) > (rate * channels / 8) as usize {
            return;
        }
        // SAFETY: the core hands `frames * channels` interleaved samples.
        let pcm = unsafe { std::slice::from_raw_parts(samples, frames * channels as usize) };
        let f: Vec<f32> = pcm.iter().map(|&s| f32::from(s) / 32768.0).collect();
        o.audio.stream_write(id, &f);
    });
}

pub fn set_volume(volume: f32) {
    if let Some(mut o) = out() {
        o.volume = volume;
        if o.stream != 0 {
            let id = o.stream;
            o.audio.stream_set_volume(id, volume);
        }
    }
}

fn silence(muted: bool) {
    if let Some(mut o) = out() {
        if muted && o.stream != 0 {
            let id = o.stream;
            o.audio.stream_flush(id);
        }
        o.muted = muted;
    }
}

// ---- machine ----------------------------------------------------------------------------------

pub struct Frame {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub seq: u64,
}

pub static FRAME: Mutex<Frame> = Mutex::new(Frame { rgba: Vec::new(), width: 0, height: 0, seq: 0 });

struct Loaded {
    system: System,
    state: PathBuf,
    tag: [u8; 20],
    /// The cartridge has a clock: where it is kept between sessions, and what stands there.
    clock: Option<(PathBuf, Clock)>,
    /// The game has run, here or before its state was saved. Until then its work RAM is only noise.
    ran: bool,
}

/// A cartridge's clock, which goes on in real time: when its count was 0 (Unix seconds), and the count at
/// which the game has stopped it, or -1. The one of a Game Boy Advance cartridge counts from 1970, like the computer's.
pub type Clock = (i64, i64);

/// Does the loaded cartridge have a clock?
fn has_clock(system: System) -> bool {
    // SAFETY: emulator thread only.
    unsafe {
        match system {
            System::Gb => digamma_gb_clock() != 0,
            System::Gba => digamma_gba_clock() != 0,
            _ => false,
        }
    }
}

fn clock(system: System) -> Clock {
    let mut now = (0, -1);
    // SAFETY: emulator thread only.
    unsafe {
        match system {
            System::Gba => now.0 = -digamma_gba_clock_ahead(),
            _ => digamma_gb_clock_read(&mut now.0, &mut now.1),
        }
    }
    now
}

fn set_clock(system: System, (since, halted): Clock) {
    // SAFETY: emulator thread only.
    unsafe {
        match system {
            System::Gba => digamma_gba_clock_set(-since),
            _ => digamma_gb_clock_set(since, halted),
        }
    }
}

fn read_clock(file: &Path) -> Option<Clock> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut n = text.split_whitespace().map(str::parse::<i64>);
    Some((n.next()?.ok()?, n.next()?.ok()?))
}

fn write_clock(file: &Path, (since, halted): Clock) -> std::io::Result<()> {
    std::fs::write(file, format!("{since} {halted}\n"))
}

/// The one loaded cartridge. Only the emulator thread may hold one.
pub struct Machine {
    data: PathBuf,
    loaded: Option<Loaded>,
    next: Instant,
    autosave: Instant,
}

fn tag(rom: &[u8]) -> [u8; 20] {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in rom {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    let mut t = [0u8; 20];
    t[..4].copy_from_slice(b"DGS1");
    t[4..12].copy_from_slice(&(rom.len() as u64).to_le_bytes());
    t[12..].copy_from_slice(&h.to_le_bytes());
    t
}

fn cpath(p: &Path) -> Result<CString, String> {
    CString::new(p.as_os_str().as_encoded_bytes()).map_err(|_| "bad file name".to_owned())
}

impl Machine {
    pub fn new(data: PathBuf, audio: Audio, volume: f32) -> Self {
        let _ = OUT.set(Mutex::new(Out { audio, volume, stream: 0, format: (0, 0), muted: true }));
        // SAFETY: `sink` lives as long as the library, which is never unloaded.
        unsafe { digamma_set_audio_sink(Some(sink)) };
        Self { data, loaded: None, next: Instant::now(), autosave: Instant::now() }
    }

    #[cfg(windows)]
    pub fn stop_audio(&self) {
        unsafe { digamma_set_audio_sink(None) };
        if let Some(mut out) = out() {
            let stream = std::mem::take(&mut out.stream);
            if stream != 0 { out.audio.stream_close(stream); }
        }
    }

    /// One without sound, for tests.
    #[cfg(test)]
    pub fn silent(data: PathBuf) -> Self {
        Self { data, loaded: None, next: Instant::now(), autosave: Instant::now() }
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    /// `name` is relative to `<data>/roms`.
    pub fn load(&mut self, name: &str, resume: bool) -> Result<(), String> {
        self.unload();
        FRAME.lock().unwrap_or_else(|e| e.into_inner()).width = 0;
        // A name can also come from the persisted last-cartridge setting.
        if !app::valid_cartridge(name) {
            return Err("invalid cartridge name".into());
        }
        let system = system_of(name).ok_or("unknown cartridge type")?;
        let rom = self.data.join("roms").join(name);
        let save = self.data.join("saves").join(format!("{name}.sav"));
        let state = self.data.join("states").join(format!("{name}.state"));
        for p in [&save, &state] {
            if let Some(d) = p.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("can't make the save folder: {e}"))?;
            }
        }
        let bytes = std::fs::read(&rom).map_err(|e| format!("can't read the cartridge: {e}"))?;
        let clock_file = save.with_extension("clock");
        // If that fails, the core says what is wrong with the save.
        let _ = self.bring_in(name, system, [save.as_path(), &state, &clock_file]);
        let (r, s) = (cpath(&rom)?, cpath(&save)?);
        // SAFETY: emulator thread only; both strings are NUL terminated.
        let status = unsafe { digamma_load(system as c_int, r.as_ptr(), s.as_ptr()) };
        if status != 0 {
            // SAFETY: returns a static string.
            let msg = unsafe { CStr::from_ptr(digamma_load_message(system as c_int, status)) };
            return Err(msg.to_string_lossy().into_owned());
        }
        self.loaded = Some(Loaded { system, state, tag: tag(&bytes), clock: None, ran: false });
        if resume {
            let _ = self.load_state();
        }
        if has_clock(system) {
            let kept = read_clock(&clock_file);
            if let Some(kept) = kept {
                set_clock(system, kept);
            }
            if let Some(l) = &mut self.loaded {
                l.clock = Some((clock_file, kept.unwrap_or_default()));
            }
        }
        self.next = Instant::now();
        Ok(())
    }

    /// Gives a save from elsewhere the core's form (`brought`). The file as it came stays in `backups`; so does the state of the
    /// game that was here before, which would take the place of this one.
    fn bring_in(&self, name: &str, system: System, [save, state, clock_file]: [&Path; 3]) -> std::io::Result<()> {
        let Ok(came) = std::fs::read(save) else { return Ok(()) };
        let Some((fits, clock)) = brought::fit(system, &came, keeper::now().seconds) else { return Ok(()) };
        let (dir, stem) = (self.data.join("backups"), app::pretty(name));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(format!("{stem} as it came.sav")), &came)?;
        if state.is_file() {
            std::fs::rename(state, dir.join(format!("{stem} as it was.state")))?;
        }
        if let Some(clock) = clock {
            write_clock(clock_file, clock)?;
        }
        std::fs::write(save, fits)
    }

    /// Writes down how the cartridge's clock goes if it has been set.
    fn keep_clock(&mut self) {
        let Some(l) = &mut self.loaded else { return };
        let Some((file, kept)) = &mut l.clock else { return };
        let now = clock(l.system);
        if now != *kept && write_clock(file, now).is_ok() {
            *kept = now;
        }
    }

    /// Is this cartridge in (its `pk::rom::hash`)?
    pub fn is(&self, hash: u64) -> bool {
        self.loaded.as_ref().is_some_and(|l| l.tag[12..] == hash.to_le_bytes())
    }

    /// What the cartridge's clock has counted at `now` (Unix seconds). None = it has none.
    pub fn clock(&self, now: i64) -> Option<i64> {
        let l = self.loaded.as_ref().filter(|l| l.clock.is_some())?;
        let (since, halted) = clock(l.system);
        let count = if halted >= 0 { halted } else { (now - since).max(0) };
        // The one on a Game Boy cartridge starts over after 512 days.
        Some(if l.system == System::Gb { count % (512 * WEEK / 7) } else { count })
    }

    /// Moves the cartridge's clock on by so many seconds, or back, and lets it run from there. It can't go to before its start:
    /// then it takes the same weekday and time after it.
    pub fn move_clock(&mut self, by: i64, now: i64) {
        let (Some(count), Some(l)) = (self.clock(now), &self.loaded) else { return };
        let to = if count + by < 0 { (count + by).rem_euclid(WEEK) } else { count + by };
        set_clock(l.system, (now - to, -1));
        self.keep_clock();
    }

    pub fn save_state(&mut self) -> Result<(), String> {
        let l = self.loaded.as_ref().ok_or("no cartridge")?;
        // SAFETY: emulator thread only.
        let size = unsafe { digamma_state_size() };
        if size == 0 {
            return Err("this core has no save states".into());
        }
        let mut buf = vec![0u64; size.div_ceil(8)];
        // SAFETY: the buffer is 8-byte aligned and at least `size` bytes.
        if unsafe { digamma_state_write(buf.as_mut_ptr(), size) } != 0 {
            return Err("the state could not be captured".into());
        }
        let mut file = l.tag.to_vec();
        file.extend(buf.iter().flat_map(|w| w.to_ne_bytes()).take(size));
        let tmp = l.state.with_extension("tmp");
        std::fs::write(&tmp, &file)
            .and_then(|()| std::fs::rename(&tmp, &l.state))
            .map_err(|e| format!("can't write the state: {e}"))
    }

    /// Is the game in the middle of something, i.e. has it run? Else there is only what it saved on the cartridge.
    pub fn has_run(&self) -> bool {
        self.loaded.as_ref().is_some_and(|l| l.ran)
    }

    pub fn load_state(&mut self) -> Result<(), String> {
        let l = self.loaded.as_ref().ok_or("no cartridge")?;
        let file = std::fs::read(&l.state).map_err(|_| "no saved state".to_owned())?;
        // SAFETY: emulator thread only.
        let size = unsafe { digamma_state_size() };
        if size == 0 || file.len() != 20 + size || file[..20] != l.tag {
            return Err("that state belongs to another cartridge or version".into());
        }
        let mut buf = vec![0u64; size.div_ceil(8)];
        for (w, c) in buf.iter_mut().zip(file[20..].chunks(8)) {
            let mut b = [0u8; 8];
            b[..c.len()].copy_from_slice(c);
            *w = u64::from_ne_bytes(b);
        }
        // SAFETY: aligned buffer of `size` bytes written by this build for this cartridge.
        if unsafe { digamma_state_read(buf.as_ptr(), size) } != 0 {
            return Err("the state could not be restored".into());
        }
        if let Some(l) = &mut self.loaded {
            l.ran = true;
        }
        Ok(())
    }

    pub fn unload(&mut self) {
        self.keep_clock();
        if self.loaded.take().is_some() {
            // SAFETY: emulator thread only.
            unsafe {
                digamma_save();
                digamma_close();
            }
        }
        silence(true);
    }

    /// Cartridge battery to disk (cheap when nothing changed).
    pub fn flush(&mut self) {
        self.keep_clock();
        if self.loaded.is_some() {
            // SAFETY: emulator thread only.
            unsafe { digamma_save() };
        }
    }

    /// The work and cartridge RAM of the loaded Game Boy cartridge, for `f` to read or change.
    fn ram<R>(&mut self, f: impl FnOnce(&mut [u8], &mut [u8]) -> R) -> Option<R> {
        self.loaded.as_ref().filter(|l| l.system == System::Gb)?;
        let (mut work, mut cartridge) = ((std::ptr::null_mut(), 0), (std::ptr::null_mut(), 0));
        // SAFETY: emulator thread only; the core gives its own two arrays, which live as long as it is loaded.
        unsafe {
            if digamma_gb_memory(&mut work.0, &mut work.1, &mut cartridge.0, &mut cartridge.1) == 0 || work.0.is_null() || cartridge.0.is_null() {
                return None;
            }
            Some(f(std::slice::from_raw_parts_mut(work.0, work.1), std::slice::from_raw_parts_mut(cartridge.0, cartridge.1)))
        }
    }

    pub fn memory(&mut self) -> Option<Memory> {
        self.ram(|work, cartridge| Memory { wram: work.to_vec(), sram: cartridge.to_vec() })
    }

    /// Makes the memory `to`, if it still is `from`.
    pub fn change(&mut self, from: &Memory, to: &Memory) -> bool {
        let same = self.ram(|work, cartridge| {
            let same = work == from.wram && cartridge == from.sram && work.len() == to.wram.len() && cartridge.len() == to.sram.len();
            if same {
                work.copy_from_slice(&to.wram);
                cartridge.copy_from_slice(&to.sram);
            }
            same
        });
        if same == Some(true) && from.sram != to.sram {
            // SAFETY: emulator thread only.
            unsafe { digamma_gb_touched() };
        }
        same == Some(true)
    }

    pub fn pause(&mut self) {
        silence(true);
        self.next = Instant::now();
    }

    /// Runs the frames that are due (`speed` > 1 = fast forward) and publishes the last one.
    pub fn run(&mut self, keys: u16, speed: u32) {
        if self.loaded.is_none() {
            return;
        }
        silence(speed > 1);
        // SAFETY: emulator thread only, with a cartridge loaded.
        let period = Duration::from_secs_f64(unsafe { digamma_frame_seconds() });
        let now = Instant::now();
        if now.saturating_duration_since(self.next) > period * 6 {
            self.next = now; // fell behind (stall): don't race to catch up
        }
        let mut due = 0;
        while self.next <= now && due < 4 {
            self.next += period;
            due += 1;
        }
        let total = due * speed;
        for i in 0..total {
            // SAFETY: as above.
            unsafe { digamma_frame_with_video(keys, c_int::from(i + 1 == total)) };
        }
        if total > 0 {
            if let Some(l) = &mut self.loaded {
                l.ran = true;
            }
            self.publish();
        }
        if self.autosave.elapsed() > Duration::from_secs(10) {
            self.autosave = now;
            self.flush();
        }
    }

    fn publish(&mut self) {
        // SAFETY: borrowed until the next frame/load/close, all on this thread.
        let v = unsafe { digamma_pixels() };
        if v.rgba.is_null() || v.width == 0 || v.height == 0 || v.width > 1024 || v.height > 1024 {
            return;
        }
        let mut f = FRAME.lock().unwrap_or_else(|e| e.into_inner());
        let row = v.width as usize * 4;
        f.rgba.resize(row * v.height as usize, 0);
        for y in 0..v.height as usize {
            // SAFETY: the core's frame has `height` rows of `pitch` bytes, each holding `row` pixels.
            let src = unsafe { std::slice::from_raw_parts(v.rgba.add(y * v.pitch), row) };
            f.rgba[y * row..(y + 1) * row].copy_from_slice(src);
        }
        f.rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        f.width = v.width;
        f.height = v.height;
        f.seq += 1;
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// There is only one of each core: one test at a time.
    pub fn alone() -> std::sync::MutexGuard<'static, ()> {
        static CORES: Mutex<()> = Mutex::new(());
        CORES.lock().unwrap_or_else(|e| e.into_inner())
    }

    impl Machine {
        /// Runs so many frames at once and gives the last picture (RGBA).
        pub fn frames(&mut self, keys: u16, n: u32) -> Vec<u8> {
            for _ in 0..n {
                // SAFETY: one test at a time, cartridge loaded.
                unsafe { digamma_frame_with_video(keys, 1) };
            }
            self.loaded.as_mut().unwrap().ran = true;
            self.publish();
            FRAME.lock().unwrap().rgba.clone()
        }
    }

    /// A folder for a test's files, empty.
    pub fn folder(name: &str) -> PathBuf {
        let data = std::env::temp_dir().join(format!("game-device-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        for d in ["roms", "saves", "states"] {
            std::fs::create_dir_all(data.join(d)).unwrap();
        }
        data
    }

    fn bytes(hex: &str) -> Vec<u8> {
        let hex = hex.replace(char::is_whitespace, "");
        (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    /// A Game Boy cartridge that reads its clock into C000 (seconds, minutes, hours, days, flags) again and again, and sets
    /// the hours to what stands at C010.
    pub fn clock_cartridge() -> Vec<u8> {
        let mut rom = std::fs::read("tests/demo.gbc").unwrap();
        (rom[0x147], rom[0x149]) = (0x10, 3);
        rom[0x14D] = rom[0x134..0x14D].iter().fold(0u8, |n, b| n.wrapping_sub(*b).wrapping_sub(1));
        let code = bytes(
            "3E0A EA0000 AF EA10C0 AF EA0060 3C EA0060 2100C0 0608 78 EA0040 FA00A0 22 04 78 FE0D 20F2 FA10C0 B7 28DF 47 3E0A EA0040 78 EA00A0 AF EA10C0 18CF",
        );
        rom[0x150..0x150 + code.len()].copy_from_slice(&code);
        rom
    }

    /// A Game Boy Advance cartridge that calls itself Pokémon Emerald, so it has a clock. It reads the chip again and again and
    /// shows the seven bytes (`shown`). Its source is `tests/gba-clock.s`.
    pub fn advance_cartridge() -> Vec<u8> {
        let mut rom = vec![0; 0x400];
        rom[..4].copy_from_slice(&bytes("7E0000EA"));
        rom[0xa0..0xb3].copy_from_slice(b"CLOCK TEST\0\0BPEE01\x96");
        let code = bytes(
            "0103A0E3 011BA0E3 031081E3 B010C0E1 0243A0E3 0100A0E3 B80CC4E1 B40CC4E1 0700A0E3 B60CC4E1 0100A0E3 B40CC4E1 0500A0E3 B40CC4E1
             6510A0E3 0820A0E3 A133A0E1 013003E2 8330A0E1 043083E3 B43CC4E1 B43CC4E1 B43CC4E1 013083E3 B43CC4E1 8110A0E1 012052E2 F3FFFF1A
             0500A0E3 B60CC4E1 0654A0E3 0760A0E3 0010A0E3 0820A0E3 0430A0E3 B43CC4E1 B43CC4E1 B43CC4E1 0530A0E3 B43CC4E1 B43CD4E1 A330A0E1
             013003E2 A110A0E1 831381E1 012052E2 F2FFFF1A B210C5E0 016056E2 EDFFFF1A 0100A0E3 B40CC4E1 B40CC4E1 CEFFFFEA",
        );
        rom[0x200..0x200 + code.len()].copy_from_slice(&code);
        rom
    }

    /// What `advance_cartridge` shows: year, month, day, weekday, hour, minute, second.
    pub fn shown(picture: &[u8]) -> [i64; 7] {
        std::array::from_fn(|i| {
            let (red, green) = (i64::from(picture[4 * i]) >> 3, i64::from(picture[4 * i + 1]) >> 3);
            let byte = green << 5 | red;
            // In the hours the top bit tells the afternoon.
            let byte = if i == 4 { byte & 0x3f } else { byte };
            (byte >> 4) * 10 + (byte & 15)
        })
    }

    /// Digamma's own demo cartridge (tests/make_demo_rom.py): pictures, input, save states.
    #[test]
    fn demo_cartridge_runs_reacts_and_restores() {
        let data = folder("test");
        std::fs::copy("tests/demo.gbc", data.join("roms/demo.gbc")).unwrap();
        let _one = alone();
        let mut m = Machine::silent(data.clone());
        m.load("demo.gbc", false).unwrap();
        let idle = m.frames(0, 30);
        assert_eq!(idle.len(), 160 * 144 * 4);
        assert!(idle.chunks(4).any(|p| p != &idle[..4]), "picture is not blank");
        m.save_state().unwrap();
        let pressed = m.frames(A, 30);
        assert_ne!(idle, pressed, "A scrolls the background");
        m.load_state().unwrap();
        assert_eq!(m.frames(0, 30), idle, "the state restores the picture");
        m.unload();
        std::fs::remove_dir_all(data).unwrap();
    }

    fn now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
    }

    /// The first five bytes of the work RAM, where `clock_cartridge` puts what it reads.
    fn reading(m: &mut Machine) -> Vec<u8> {
        m.frames(0, 30);
        m.memory().unwrap().wram[..5].to_vec()
    }

    const DAY: i64 = 86400;

    #[test]
    fn the_cartridge_clock_keeps_real_time() {
        let data = folder("clock");
        std::fs::write(data.join("roms/clock.gbc"), clock_cartridge()).unwrap();
        let file = data.join("saves/clock.gbc.clock");
        let _one = alone();
        let mut m = Machine::silent(data.clone());
        for (days, low, flags) in [(1, 1, 0), (300, 44, 1), (600, 88, 0x80)] {
            std::fs::write(&file, format!("{} -1", now() - days * DAY - 2 * 3600 - 3 * 60 - 4)).unwrap();
            m.load("clock.gbc", false).unwrap();
            let r = reading(&mut m);
            assert!((4..9).contains(&r[0]) && r[1..] == [3, 2, low, flags], "{days}: {r:?}");
        }
        // The game sets the hours; the clock goes on from there, also when the Game Boy was off.
        let was = m.memory().unwrap();
        let mut to = was.clone();
        to.wram[0x10] = 10;
        assert!(m.change(&was, &to));
        reading(&mut m);
        assert_eq!(reading(&mut m)[2], 10);
        m.unload();
        let kept = read_clock(&file).unwrap();
        assert!(((now() - kept.0) - (600 * DAY + 10 * 3600 + 3 * 60)).abs() < 12 && kept.1 == -1, "{kept:?}");
        // Without a note of it, it starts at nothing.
        std::fs::remove_file(&file).unwrap();
        m.load("clock.gbc", false).unwrap();
        assert_eq!(reading(&mut m)[1..], [0, 0, 0, 0]);
        m.unload();
        assert!((now() - read_clock(&file).unwrap().0).abs() < 5);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_cartridge_clock_can_be_moved() {
        let data = folder("moved");
        std::fs::write(data.join("roms/clock.gbc"), clock_cartridge()).unwrap();
        std::fs::copy("tests/demo.gbc", data.join("roms/demo.gbc")).unwrap();
        let file = data.join("saves/clock.gbc.clock");
        let _one = alone();
        let mut m = Machine::silent(data.clone());
        // How long it has run or where it was stopped (days, hours), by how much it is moved (hours), and where it is then.
        for (days, hours, stopped, by, want) in [
            (3, 5, false, 30, (4, 11, 0)),
            (3, 5, true, -30, (1, 23, 0)),
            // Not to before its start: the same weekday and time after it.
            (0, 5, false, -8, (6, 21, 0)),
            // After 512 days it has started over, and that it did is forgotten.
            (600, 1, false, 24, (89, 1, 0)),
            (300, 0, false, -24, (299 - 256, 0, 1)),
        ] {
            let count = days * DAY + hours * 3600 + 60;
            std::fs::write(&file, if stopped { format!("{} {count}", now() - 9 * DAY) } else { format!("{} -1", now() - count) }).unwrap();
            m.load("clock.gbc", false).unwrap();
            let was = m.clock(now()).unwrap();
            assert!((was - count % (512 * DAY)).abs() < 5, "{was} {count}");
            m.move_clock(by * 3600, now());
            let r = reading(&mut m);
            assert_eq!((i64::from(r[3]), i64::from(r[2]), r[4]), want, "{days} {hours} {by}: {r:?}");
            m.unload();
            let kept = read_clock(&file).unwrap();
            assert!(kept.1 == -1 && (now() - kept.0 - m_count(&r)).abs() < 5, "it runs from there: {kept:?} {r:?}");
        }
        // A cartridge without a clock has none, and nothing happens to it.
        m.load("demo.gbc", false).unwrap();
        m.move_clock(3600, now());
        assert!(m.clock(now()).is_none());
        m.unload();
        assert!(!data.join("saves/demo.gbc.clock").exists());
        std::fs::remove_dir_all(data).unwrap();
    }

    /// The count that a reading of the clock tells.
    fn m_count(r: &[u8]) -> i64 {
        let [s, m, h, low, flags] = [r[0], r[1], r[2], r[3], r[4]].map(i64::from);
        ((((flags & 1) << 8 | low) * 24 + h) * 60 + m) * 60 + s
    }

    #[test]
    fn the_clock_of_a_game_boy_advance_cartridge_can_be_moved() {
        let data = folder("advance");
        std::fs::write(data.join("roms/clock.gba"), advance_cartridge()).unwrap();
        let _one = alone();
        let mut m = Machine::silent(data.clone());
        // It shows the computer's own date and time.
        let show = |m: &mut Machine| {
            let seen = shown(&m.frames(0, 10));
            let mut it = crate::keeper::now().stamp;
            it.replace_range(..2, "");
            (seen, it.split(['-', ' ', '.']).map(|n| n.parse::<i64>().unwrap()).collect::<Vec<_>>())
        };
        m.load("clock.gba", false).unwrap();
        let count = m.clock(now()).unwrap();
        assert!((count - now()).abs() < 2, "{count}");
        let (seen, real) = show(&mut m);
        assert!([0, 1, 2, 4].map(|i| seen[i]) == real[..4] && (seen[5] - real[4]).abs() <= 1, "{seen:?} {real:?}");
        // Moved on by two hours and a half; it stays so.
        m.move_clock(9000, now());
        m.unload();
        m.load("clock.gba", false).unwrap();
        assert!((m.clock(now()).unwrap() - now() - 9000).abs() < 2);
        let (seen, real) = show(&mut m);
        let minutes = |h: i64, m: i64| h * 60 + m;
        let ahead = (minutes(seen[4], seen[5]) - minutes(real[3], real[4])).rem_euclid(24 * 60);
        assert!((149..=151).contains(&ahead), "{seen:?} {real:?}");
        m.unload();
        std::fs::remove_dir_all(data).unwrap();
    }

    /// A save from a real cartridge or another emulator can say how far that one's clock was off.
    #[test]
    fn a_save_can_bring_its_own_clock_along() {
        let data = folder("brought");
        std::fs::write(data.join("roms/clock.gba"), advance_cartridge()).unwrap();
        // A quarter of an hour ago it was the 6th of May 2005, 7:08:09 there.
        let mut save = vec![0xff; 0x20000];
        save.extend([5, 5, 6, 5, 7, 8, 9, 0x40]);
        save.extend((now() - 900).to_le_bytes());
        std::fs::write(data.join("saves/clock.gba.sav"), save).unwrap();
        let _one = alone();
        let mut m = Machine::silent(data.clone());
        let show = |m: &mut Machine| shown(&m.frames(0, 10));
        for (resume, what) in [(false, "from the save"), (true, "from the state and the note of it")] {
            m.load("clock.gba", resume).unwrap();
            let before = m.clock(now()).unwrap() - now();
            assert!(before < -20 * 365 * DAY, "{what}: {before}");
            let seen = show(&mut m);
            assert!(seen[..5] == [5, 5, 6, 5, 7] && seen[5] == 23, "{what}: {seen:?}");
            m.save_state().unwrap();
            m.unload();
        }
        // Set to the computer's: whatever the save still says.
        for resume in [true, false] {
            m.load("clock.gba", resume).unwrap();
            m.move_clock(now() - m.clock(now()).unwrap(), now());
            m.unload();
            m.load("clock.gba", resume).unwrap();
            assert!((m.clock(now()).unwrap() - now()).abs() < 2);
            let (seen, real) = (show(&mut m), crate::keeper::now().stamp);
            assert_eq!(format!("20{:02}-{:02}-{:02} {:02}", seen[0], seen[1], seen[2], seen[4]), real[..13]);
            m.unload();
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_save_from_another_emulator_fits() {
        let data = folder("elsewhere");
        std::fs::write(data.join("roms/clock.gbc"), clock_cartridge()).unwrap();
        std::fs::write(data.join("roms/clock.gba"), advance_cartridge()).unwrap();
        let _one = alone();
        let mut m = Machine::silent(data.clone());
        // Played here already, then another game is copied over it: 3 days, 4 hours and 5 minutes on its clock, an hour ago.
        m.load("clock.gbc", false).unwrap();
        m.frames(0, 5);
        m.save_state().unwrap();
        m.unload();
        let mut came = vec![0x33; 0x8000];
        for n in [0, 5, 4, 3, 0, 0, 0, 0, 0, 0, now() as u32 - 3600, 0] {
            came.extend(n.to_le_bytes());
        }
        let file = data.join("saves/clock.gbc.sav");
        std::fs::write(&file, &came).unwrap();
        m.load("clock.gbc", true).unwrap();
        assert!(!m.has_run() && m.memory().unwrap().sram == [0x33; 0x8000], "the game that came, not the one before");
        assert_eq!(reading(&mut m)[1..], [5, 5, 3, 0]);
        m.save_state().unwrap();
        m.unload();
        assert_eq!(std::fs::read(&file).unwrap().len(), 0x8000);
        assert!(std::fs::read(data.join("backups/clock as it came.sav")).unwrap() == came);
        assert!(data.join("backups/clock as it was.state").is_file());
        // From then on it is like any other.
        m.load("clock.gbc", true).unwrap();
        assert!(m.has_run() && reading(&mut m)[1..] == [5, 5, 3, 0]);
        m.unload();
        // A Game Boy Advance one without anything behind it.
        std::fs::write(data.join("saves/clock.gba.sav"), vec![0x44; 0x20000]).unwrap();
        m.load("clock.gba", true).unwrap();
        assert!((m.clock(now()).unwrap() - now()).abs() < 2);
        m.frames(0, 5);
        m.unload();
        assert!(std::fs::read(data.join("saves/clock.gba.sav")).unwrap()[..0x20000] == [0x44; 0x20000]);
        std::fs::remove_dir_all(data).unwrap();
    }

    /// Playing without the game around it, step by step: DG_DATA, DG_ROM as below; goes on from the last state,
    /// presses DG_KEYS ("keys*frames ..."), writes the last picture to DG_OUT, and keeps state and save.
    #[test]
    #[ignore]
    fn drive() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let mut m = Machine::silent(PathBuf::from(env("DG_DATA")));
        m.load(&env("DG_ROM"), true).unwrap();
        for part in env("DG_KEYS").split_whitespace() {
            let (keys, frames) = part.split_once('*').unwrap();
            m.frames(keys.parse().unwrap(), frames.parse().unwrap());
        }
        std::fs::write(env("DG_OUT"), &FRAME.lock().unwrap().rgba).unwrap();
        if let Some(mem) = m.memory() {
            std::fs::write(env("DG_OUT") + ".wram", mem.wram).unwrap();
            std::fs::write(env("DG_OUT") + ".sram", mem.sram).unwrap();
        }
        m.save_state().unwrap();
        m.unload();
    }

    /// Looking at one cartridge frame by frame: DG_DATA = a data folder with roms/ and states/, DG_ROM = the
    /// cartridge, DG_KEYS = "keys*frames ..." (keys = a sum of core bits). Writes every frame to DG_OUT.
    #[test]
    #[ignore]
    fn trace() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let mut m = Machine::silent(PathBuf::from(env("DG_DATA")));
        m.load(&env("DG_ROM"), !env("DG_RESUME").is_empty()).unwrap();
        let mut out = Vec::new();
        for part in env("DG_KEYS").split_whitespace() {
            let (keys, frames) = part.split_once('*').unwrap();
            for _ in 0..frames.parse::<u32>().unwrap() {
                out.extend(m.frames(keys.parse().unwrap(), 1));
            }
        }
        std::fs::write(env("DG_OUT"), out).unwrap();
        // Not `unload`: nothing of the player's is written.
    }
}
