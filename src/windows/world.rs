//! Phone model, grip and camera. Called only from VISE's script tick.
//! A streamed display can carry the complete original mesh and texture.
//! The stock display retains the older inset mode.
use crate::{body::Pad, grip, phoneswap, zoom};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{LazyLock, Mutex};

pub static LENS_ACTIVE: AtomicBool = AtomicBool::new(false);
pub static FULL_MODEL: AtomicBool = AtomicBool::new(false);
pub static SHELL_SHADE: AtomicU8 = AtomicU8::new(0);
pub static KEYS: AtomicU16 = AtomicU16::new(0);
pub static ENABLED: AtomicBool = AtomicBool::new(false);
pub static PAD: AtomicUsize = AtomicUsize::new(0);
pub static SHELL: AtomicU32 = AtomicU32::new(0);
pub static ZOOM: AtomicU32 = AtomicU32::new(0);
pub enum LogLevel {
    Info,
    Warn,
}

// Matches windows/world.cpp. The table is copied while VISE owns the plugin.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct Host {
    api: usize,
    base: usize,
    size: usize,
    invoke: extern "C" fn(usize, u64, *const u64, usize, *mut u64, usize) -> i32,
    transfer: extern "C" fn(usize, usize, usize) -> i32,
    game_call: extern "C" fn(usize, *const u64, usize, *mut u64) -> i32,
    pose: extern "C" fn(extern "C" fn(usize), usize) -> i32,
    log: extern "C" fn(usize, i32, *const u8, usize),
    hook: extern "C" fn(usize, usize, *const u8, usize, usize, *mut usize) -> u64,
    unhook: extern "C" fn(usize, u64) -> i32,
    sync: extern "C" fn(usize, usize, usize, i32) -> i32,
}
impl Host {
    pub fn title_base(&self) -> usize {
        self.base
    }
    pub fn sync_geometry(&self, cpu: usize, len: usize, upload: bool) -> bool {
        (self.sync)(self.base, cpu, len, i32::from(upload)) != 0
    }
    pub fn natives(&self) -> &Self {
        self
    }
    pub fn memory(&self) -> &Self {
        self
    }
    pub fn memory_ext(&self) -> &Self {
        self
    }
    pub fn log(&self, l: LogLevel, s: &str) {
        let line = format!("[GameDevice] {s}");
        (self.log)(
            self.api,
            i32::from(matches!(l, LogLevel::Warn)),
            line.as_ptr(),
            line.len(),
        );
    }
    pub unsafe fn call<const N: usize>(&self, hash: u64, args: &[u64]) -> Option<[u64; N]> {
        let mut ret = [0; N];
        ((self.invoke)(
            self.api,
            hash,
            args.as_ptr(),
            args.len(),
            ret.as_mut_ptr(),
            N,
        ) != 0)
            .then_some(ret)
    }
    pub fn read(&self, at: usize, out: &mut [u8]) -> bool {
        at >= 65536
            && at.checked_add(out.len()).is_some()
            && (self.transfer)(out.as_mut_ptr() as usize, at, out.len()) != 0
    }
    pub unsafe fn write(&self, at: usize, bytes: &[u8]) -> bool {
        at >= 65536
            && at.checked_add(bytes.len()).is_some()
            && (self.transfer)(at, bytes.as_ptr() as usize, bytes.len()) != 0
    }
    pub unsafe fn call_win64(&self, at: usize, args: &[u64]) -> Result<u64, ()> {
        let mut out = 0;
        if at.wrapping_sub(self.base) >= self.size {
            return Err(());
        }
        ((self.game_call)(at, args.as_ptr(), args.len(), &mut out) != 0)
            .then_some(out)
            .ok_or(())
    }
    pub fn run_guarded<F: FnOnce()>(&self, run: F) -> Result<(), ()> {
        extern "C" fn thunk<F: FnOnce()>(p: usize) {
            // Synchronous call, at most once. Never unwind across the SEH wrapper.
            let pair = unsafe { &mut *(p as *mut (Option<F>, bool)) };
            if let Some(f) = pair.0.take() {
                pair.1 = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_ok();
            }
        }
        let mut job = (Some(run), false);
        let ok = (self.pose)(thunk::<F>, std::ptr::from_mut(&mut job) as usize);
        (ok != 0 && job.1).then_some(()).ok_or(())
    }
    pub fn install(
        &self,
        rva: usize,
        expected: &[u8],
        cb: usize,
        original: *mut usize,
    ) -> Result<u64, String> {
        let handle = (self.hook)(
            self.api,
            rva,
            expected.as_ptr(),
            expected.len(),
            cb,
            original,
        );
        (handle != 0)
            .then_some(handle)
            .ok_or("VISE declined the skeleton hook".into())
    }
    pub fn remove(&self, id: u64) -> bool {
        (self.unhook)(self.api, id) != 0
    }
}

// Remember each diagnostic for one handset session. In particular, a missing
// drawable can last hundreds of script ticks while the phone is streaming.
#[derive(Copy, Clone)]
enum Stage {
    Disabled,
    Handset,
    Player,
    Ragdoll,
    Camera,
    Model,
    Entity,
    Handler,
    Geometry,
    Split,
    Apply,
    Picture,
    Active,
    Waiting,
}

#[derive(Default)]
struct World {
    host: Option<Host>,
    phone: [u64; 2],
    swap: phoneswap::Swap,
    camera: zoom::Zoom,
    grip: grip::Grip,
    ticks: u32,
    retry_in: u32,
    reported: u32,
    light: f32,
}
impl World {
    fn once(&mut self, h: &Host, stage: Stage, level: LogLevel, message: &str) {
        let bit = 1u32 << stage as u32;
        if self.reported & bit == 0 {
            self.reported |= bit;
            h.log(level, message);
        }
    }
    fn reset(&mut self) {
        LENS_ACTIVE.store(false, Release);
        FULL_MODEL.store(false, Release);
        SHELL_SHADE.store(0, Release);
        if let Some(h) = self.host.take() {
            self.camera.stop(&h);
            self.grip.forget();
            grip::stop(&h);
            self.swap.restore(&h);
        }
        *self = Self::default();
    }
    // Release the rig and model on a temporary loss of the player. Keep the
    // session's diagnostics until the handset changes or the app closes.
    fn suspend(&mut self) {
        if self.host.is_some() {
            let (phone, reported) = (self.phone, self.reported);
            self.reset();
            self.phone = phone;
            self.reported = reported;
        }
    }
    // The prop and its attached screen can stream in independently. Never
    // publish LENS_ACTIVE until both passed the checks and both edits succeeded.
    fn try_swap(&mut self, h: &Host) {
        self.ticks = self.ticks.saturating_add(1);
        if self.ticks == 240 {
            self.once(
                h,
                Stage::Waiting,
                LogLevel::Info,
                "model still unavailable, keeping the rendered handheld and retrying less often",
            );
        }
        if self.retry_in > 0 {
            self.retry_in -= 1;
            return;
        }
        self.retry_in = if self.ticks < 240 { 7 } else { 59 };
        let phone = self.phone;
        let Some([model]) =
            (unsafe { h.call::<1>(0x6DEF_2C9A_2589_560C, &phone) }).filter(|m| m[0] != 0)
        else {
            self.once(
                h,
                Stage::Model,
                LogLevel::Warn,
                "waiting for the handset model from GET_ENTITY_MODEL",
            );
            return;
        };
        let Some(obj) = phoneswap::find_entity(h, (phone[0], phone[1]), model) else {
            self.once(
                h,
                Stage::Entity,
                LogLevel::Warn,
                &format!("no verified object-pool entry for handset model {model:#018x}, retrying"),
            );
            return;
        };
        let mut bytes = [0u8; 8];
        let readable = h.read(obj + 0x28, &mut bytes);
        let handle = usize::from_le_bytes(bytes);
        if !readable || !(65536..0x7fff_ffff_0000).contains(&handle) || handle & 7 != 0 {
            self.once(
                h,
                Stage::Handler,
                LogLevel::Warn,
                "waiting for the handset drawable handler",
            );
            return;
        }
        self.swap.phone = Some(obj);
        match self.swap.shared_buffers(h, handle) {
            Err(why) => {
                self.once(
                    h,
                    Stage::Geometry,
                    LogLevel::Warn,
                    &format!("handset {model:#018x} swap deferred, {why}, retrying"),
                );
                return;
            }
            Ok(false) => {
                self.once(
                    h,
                    Stage::Split,
                    LogLevel::Info,
                    "separate GPU buffers, verifying launcher support for geometry uploads",
                );
            }
            Ok(true) => {}
        }
        if let Err(why) = self.swap.apply(h, handle, Pad::ALL[PAD.load(Relaxed)]) {
            self.retry_in = 59;
            self.once(
                h,
                Stage::Apply,
                LogLevel::Warn,
                &format!("handset {model:#018x} model swap deferred, {why}"),
            );
            return;
        }
        self.swap.light(h, obj);
        if !self.swap.lit() {
            self.swap.restore(h);
            self.retry_in = 59;
            self.once(
                h,
                Stage::Picture,
                LogLevel::Warn,
                "could not fit the attached screen, restored phone geometry before retrying",
            );
            return;
        }
        let full = self.swap.full_model();
        FULL_MODEL.store(full, Release);
        LENS_ACTIVE.store(true, Release);
        self.once(
            h,
            Stage::Active,
            LogLevel::Info,
            if full {
                "full Game Boy model active, original shell atlas and raised 3D controls"
            } else {
                "stock display fallback, inset colour and tinted rim (check GameDevice screen stream)"
            },
        );
    }
    fn tick(&mut self, h: Host, phone: [u64; 2]) {
        if self.phone != phone {
            self.reset();
            self.phone = phone;
        }
        self.once(
            &h,
            Stage::Handset,
            LogLevel::Info,
            "verified handset on build 1.0.2.1, starting grip and camera",
        );
        let Some(ped) =
            (unsafe { h.call::<2>(0x6471_F11F_F69D_8A77, &[]) }).filter(|p| (p[0] | p[1]) != 0)
        else {
            self.once(
                &h,
                Stage::Player,
                LogLevel::Warn,
                "handset view suspended, no player handle",
            );
            self.suspend();
            return;
        };
        let left = unsafe { h.call::<2>(0xECDA_45FE_2912_BC38, &ped) } == Some(phone);
        let sitting = unsafe { h.call::<1>(0xE2DA_35F4_6685_4298, &[ped[0], ped[1], 0]) }
            .is_some_and(|v| v[0] & 255 != 0);
        let ragdoll =
            unsafe { h.call::<1>(0xA7E3_A4AA_B81B_1688, &ped) }.is_some_and(|v| v[0] & 255 != 0);
        if ragdoll {
            self.once(
                &h,
                Stage::Ragdoll,
                LogLevel::Info,
                "handset view suspended during ragdoll",
            );
            self.suspend();
            return;
        }
        self.host = Some(h);
        self.grip.tick(&h, Some((ped, left)), true, sitting);
        self.swap.shell = SHELL.load(Relaxed);
        if !self.swap.active() {
            self.try_swap(&h);
        }
        let level = f32::from_bits(ZOOM.load(Relaxed)).clamp(0., 1.) * 4.;
        let i = (level as usize).min(3);
        let z = zoom::STEPS[i] + (level - i as f32) * (zoom::STEPS[i + 1] - zoom::STEPS[i]);
        // When the live model is unmodified the LCD zoom is already in the
        // phone picture. Frame the original phone once instead of zooming twice.
        let physical = self.swap.lit();
        self.camera
            .tick(&h, Some(phone), if physical { z } else { 1.95 }, true);
        if !self.camera.is_on() {
            self.once(
                &h,
                Stage::Camera,
                LogLevel::Warn,
                "handset camera unavailable, retrying camera creation",
            );
        }
        if !physical {
            return;
        }
        // VISE has no screen readback. Keep the LCD's exposure compensation,
        // but counter it on the physical parts sharing the live material.
        let hour = unsafe { h.call::<1>(0x3D4E_6E66_37D3_0DF7, &[]) }.map_or(12, |v| v[0] as u32);
        let target = if (7..19).contains(&hour) { 1. } else { 28. };
        self.light = if self.light == 0. {
            target
        } else {
            self.light + (target - self.light) * 0.05
        };
        self.swap.keep(&h, self.light);
        SHELL_SHADE.store(
            super::atlas::shade_for_gain(self.swap.applied_glow()),
            Release,
        );
        self.swap.fit(&h, Pad::ALL[PAD.load(Relaxed)]);
    }
}
static WORLD: LazyLock<Mutex<World>> = LazyLock::new(Mutex::default);
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gd_world_tick(h: *const Host, lo: u64, hi: u64) {
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if h.is_null() || (lo | hi) == 0 {
            w.reset();
        } else if !ENABLED.load(Acquire) {
            w.suspend();
            w.once(
                unsafe { &*h },
                Stage::Disabled,
                LogLevel::Info,
                "model, camera and grip disabled, check model in settings.ini",
            );
        } else {
            w.tick(unsafe { *h }, [lo, hi]);
        }
    }));
    if result.is_err() {
        ENABLED.store(false, Release);
        if let Some(host) = w.host {
            host.log(
                LogLevel::Warn,
                "world update failed, disabling the model, camera and grip",
            );
        }
        w.reset();
    }
}

#[cfg(test)]
#[path = "world_test.rs"]
mod tests;

#[cfg(test)]
#[path = "swap_test.rs"]
mod swap_test;
