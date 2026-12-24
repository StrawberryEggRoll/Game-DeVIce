//! Native PlayStation HID, XInput and the launcher's open SDL3 gamepads.
use super::sony::Sony;
use crate::keys::{Raw, VKS};
use pengvin_mod::input::*;
use std::ffi::c_void;
use std::time::{Duration, Instant};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetForegroundWindow() -> usize;
    fn GetWindowThreadProcessId(window: usize, pid: *mut u32) -> u32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetProcAddress(module: usize, name: *const i8) -> *const c_void;
}
#[link(name = "xinput9_1_0")]
unsafe extern "system" {
    fn XInputGetState(slot: u32, state: *mut State) -> u32;
}

pub fn focused() -> bool {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
    }
    pid == std::process::id()
}
pub fn key(k: u8) -> bool {
    unsafe { GetAsyncKeyState(k.into()) < 0 }
}

#[repr(C)]
#[derive(Default)]
struct State {
    packet: u32,
    buttons: u16,
    lt: u8,
    rt: u8,
    axes: [i16; 4],
}

impl State {
    fn pad(&self) -> Pad {
        let [left_x, left_y, right_x, right_y] = self.axes.map(|v| (v as f32 / 32767.).max(-1.));
        let mut buttons = 0;
        for (i, bit) in [
            PAD_DPAD_UP,
            PAD_DPAD_DOWN,
            PAD_DPAD_LEFT,
            PAD_DPAD_RIGHT,
            PAD_MENU,
            PAD_VIEW,
            PAD_LEFT_THUMB,
            PAD_RIGHT_THUMB,
            PAD_LEFT_SHOULDER,
            PAD_RIGHT_SHOULDER,
            0,
            0,
            PAD_A,
            PAD_B,
            PAD_X,
            PAD_Y,
        ]
        .into_iter()
        .enumerate()
        {
            if self.buttons & (1 << i) != 0 {
                buttons |= bit;
            }
        }
        Pad {
            buttons,
            left_x,
            left_y,
            right_x,
            right_y,
            left_trigger: self.lt as f32 / 255.,
            right_trigger: self.rt as f32 / 255.,
        }
    }
}

type Device = *mut c_void;
struct Sdl {
    lock: unsafe extern "C" fn(),
    unlock: unsafe extern "C" fn(),
    list: unsafe extern "C" fn(*mut i32) -> *mut u32,
    free: unsafe extern "C" fn(Device),
    opened: unsafe extern "C" fn(u32) -> Device,
    button: unsafe extern "C" fn(Device, i32) -> bool,
    axis: unsafe extern "C" fn(Device, i32) -> i16,
}
impl Sdl {
    fn load() -> Option<Self> {
        let name: Vec<u16> = "SDL3.dll\0".encode_utf16().collect();
        unsafe {
            let lib = GetModuleHandleW(name.as_ptr());
            if lib == 0 {
                return None;
            }
            macro_rules! get {
                ($name:literal) => {{
                    let p = GetProcAddress(lib, $name.as_ptr());
                    if p.is_null() {
                        return None;
                    }
                    std::mem::transmute(p)
                }};
            }
            Some(Self {
                lock: get!(c"SDL_LockJoysticks"),
                unlock: get!(c"SDL_UnlockJoysticks"),
                list: get!(c"SDL_GetGamepads"),
                free: get!(c"SDL_free"),
                opened: get!(c"SDL_GetGamepadFromID"),
                button: get!(c"SDL_GetGamepadButton"),
                axis: get!(c"SDL_GetGamepadAxis"),
            })
        }
    }
    fn pads(&self, ids: &mut Vec<u32>, scan: bool, merged: &mut Pad) {
        unsafe {
            (self.lock)();
            if scan {
                ids.clear();
                let mut count = 0;
                let list = (self.list)(&mut count);
                if !list.is_null() {
                    for i in 0..count.clamp(0, 16) {
                        let id = *list.add(i as usize);
                        if id != 0 {
                            ids.push(id);
                        }
                    }
                    (self.free)(list.cast());
                }
            }
            for &id in ids.iter() {
                let p = (self.opened)(id);
                if p.is_null() {
                    continue;
                }
                let mut s = State::default();
                for (i, mask) in [
                    0x1000, 0x2000, 0x4000, 0x8000, 32, 0, 16, 64, 128, 256, 512, 1, 2, 4, 8,
                ]
                .into_iter()
                .enumerate()
                {
                    if (self.button)(p, i as i32) {
                        s.buttons |= mask;
                    }
                }
                let a = |i| (self.axis)(p, i);
                s.axes = [a(0), a(1).saturating_neg(), a(2), a(3).saturating_neg()];
                s.lt = (a(4).max(0) >> 7) as u8;
                s.rt = (a(5).max(0) >> 7) as u8;
                merge(merged, s.pad());
            }
            (self.unlock)();
        }
    }
}

// A controller can also appear as a virtual Xbox pad. Merge before detecting
// button edges so two providers reporting one press still cause just one hit.
fn merge(p: &mut Pad, src: Pad) {
    p.buttons |= src.buttons;
    p.left_trigger = p.left_trigger.max(src.left_trigger);
    p.right_trigger = p.right_trigger.max(src.right_trigger);
    if src.left_x.abs().max(src.left_y.abs()) > p.left_x.abs().max(p.left_y.abs()) {
        (p.left_x, p.left_y) = (src.left_x, src.left_y);
    }
    if src.right_x.abs().max(src.right_y.abs()) > p.right_x.abs().max(p.right_y.abs()) {
        (p.right_x, p.right_y) = (src.right_x, src.right_y);
    }
}

#[derive(Default)]
pub struct Input {
    sony: Sony,
    ids: Vec<u32>,
    sdl: Option<Sdl>,
    scan: Option<Instant>,
    retry: [Option<Instant>; 4],
    started: Option<Instant>,
    seen: bool,
    block_open: bool,
}
impl Input {
    pub fn sony_connected(&self) -> bool {
        self.seen
    }
    fn read(&mut self) -> Pad {
        let now = Instant::now();
        let start = *self.started.get_or_insert(now);
        let mut merged = Pad::default();
        if let Some(sony) = self.sony.poll(now) {
            // The first overlapped report can arrive several worker ticks
            // after the Cross press that launched the tile.
            if !self.seen && now.duration_since(start) < Duration::from_millis(300) {
                self.block_open = sony.buttons & PAD_A != 0;
            }
            self.seen = true;
            merge(&mut merged, sony);
        }
        for (slot, retry) in self.retry.iter_mut().enumerate() {
            if retry.is_some_and(|t| t > now) {
                continue;
            }
            let mut state = State::default();
            if unsafe { XInputGetState(slot as u32, &mut state) } == 0 {
                merge(&mut merged, state.pad());
            } else {
                *retry = Some(now + Duration::from_millis(600));
            }
        }
        let scan = self.scan.is_none_or(|t| now >= t);
        if scan {
            self.scan = Some(now + Duration::from_millis(600));
            self.sdl = Sdl::load();
        }
        if let Some(s) = &self.sdl {
            if scan || !self.ids.is_empty() {
                s.pads(&mut self.ids, scan, &mut merged);
            }
        }
        self.block_open &= merged.buttons & PAD_A != 0;
        if self.block_open {
            merged.buttons &= !PAD_A;
        }
        merged
    }
    pub fn sample(&mut self) -> Raw {
        Raw {
            pad: self.read(),
            mouse: 0,
            vk: VKS.map(key),
        }
    }
}

#[test]
fn pad_layout() {
    let s = State {
        buttons: 0x91d1,
        lt: 127,
        rt: 255,
        axes: [0, -32768, 1, 32767],
        packet: 0,
    };
    let p = s.pad();
    assert_eq!(
        p.buttons,
        PAD_A
            | PAD_Y
            | PAD_DPAD_UP
            | PAD_MENU
            | PAD_LEFT_THUMB
            | PAD_RIGHT_THUMB
            | PAD_LEFT_SHOULDER
    );
    assert_eq!((p.left_y, p.right_y, p.right_trigger), (-1., 1., 1.));
}

#[test]
fn idle_first_slot_does_not_hide_another_pad() {
    let mut combined = Pad::default();
    merge(
        &mut combined,
        Pad {
            left_x: 0.03,
            ..Pad::default()
        },
    );
    let active = Pad {
        buttons: PAD_A | PAD_DPAD_DOWN,
        left_y: -0.9,
        right_trigger: 0.75,
        ..Pad::default()
    };
    merge(&mut combined, active);
    merge(&mut combined, active);
    merge(&mut combined, Pad::default());
    assert_eq!(combined, active);
}
