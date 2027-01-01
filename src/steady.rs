//! The look at the Game Boy without a tremor.
//!
//! The title knows exactly where characters and things are (it counts from cells of 32 m), but it works out its cameras in
//! plain world coordinates, whose steps are 0.25 to 0.5 mm out on the map. A camera that hangs on something which moves a
//! little jumps from one step to the next, and this close to the handheld each of them is several pixels. The title also
//! sets the camera before it poses the characters, so a camera on the handheld is a frame behind the hands. So just before
//! the title uses its camera, the place and the way it faces are worked out again: exactly, and for the pose that comes next.
//!
//! Whoever sits in a car is put in their seat again after that: on the steel plates of a bridge a tenth of a millimetre
//! beside the first time, in a crash centimetres. The player then stays where they were when the camera was set; the next
//! picture has them where they belong.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use pengvin_mod::{Host, LogLevel};

use crate::grip::{self, M, V, add, cross, dot, read, sub, turn, unit};

/// The title's "this is the picture's camera" routine and its "entity of this handle" (build 1.0.2.1), and how they begin.
const FINAL: usize = 0x00F5_1CB0;
const FINAL_BYTES: [u8; 18] = [0x56, 0x57, 0x48, 0x81, 0xec, 0xf8, 0, 0, 0, 0xc5, 0x78, 0x29, 0xbc, 0x24, 0xe0, 0, 0, 0];
pub const ENTITY: usize = 0x0043_72D0;
pub const ENTITY_BYTES: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0x48, 0x83, 0x39, 0x00, 0x0f, 0x84];
/// Its "put them in their seat" routine and its "number of this frame", and how they begin.
const SEAT: usize = 0x0023_6800;
const SEAT_BYTES: [u8; 23] =
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x48, 0xf6, 0x81, 0x54, 0x01, 0, 0, 0x01];
const NUMBER: usize = 0x03EB_1EF0;
const NUMBER_BYTES: [u8; 7] = [0x8b, 0x05, 0x4e, 0xd0, 0xd0, 0x06, 0xc3];
/// Where that number stands, and in a seat who sits there and the three axes and the place they get.
const NUMBER_AT: usize = 0x0ABB_EF44;
const SITTER: usize = 0x48;
const SEATED: usize = 0x50;
/// Where an entity keeps its three axes and its place.
const MATRIX: usize = 0x40;
/// The size of a cell, and the most the title's rounding moves a camera (metres).
const CELL: f32 = 32.0;
const ROUNDED: f32 = 0.002;
/// The most the second time in the seat may be beside the first (metres; 18 mm in a crash at 65 km/h), and the most it may be
/// turned: farther on they have been put somewhere else.
const BESIDE: f32 = 0.1;
const TURNED: f32 = 0.2;

static HOST: OnceLock<Host> = OnceLock::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HOOK: AtomicU64 = AtomicU64::new(0);
static SEAT_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SEAT_HOOK: AtomicU64 = AtomicU64::new(0);
/// How often the title has set its camera.
static FRAME: AtomicU32 = AtomicU32::new(0);
/// The handheld's entity while the camera hangs on it (0 = it doesn't), and where the camera is and what it looks at in the
/// handheld's own space (f32 bits).
static HELD: AtomicUsize = AtomicUsize::new(0);
static EYE: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
static AT: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
/// The player whose hands the camera was set for (0 = it wasn't), and in which frame and where they were.
static PLAYER: AtomicUsize = AtomicUsize::new(0);
static STOOD: Mutex<(u32, [u8; 64])> = Mutex::new((0, [0; 64]));

/// Three axes and a place as the title keeps them: x and y from the middle of a cell, and which cell.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    axes: M,
    at: V,
    cell: [i16; 2],
}

fn near(a: V, b: V, most: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < most)
}

impl Pose {
    fn of(b: &[u8; 64]) -> Self {
        let f = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let v = |i: usize| [f(i), f(i + 4), f(i + 8)];
        Self { axes: [v(0), v(16), v(32)], at: v(48), cell: [60, 62].map(|i| i16::from_le_bytes([b[i], b[i + 1]])) }
    }

    /// Writes its axes and its place over `b`, which keeps its cell.
    fn put(&self, b: &mut [u8; 64]) {
        let at = self.place(Self::of(b).cell);
        for (i, v) in self.axes.iter().chain([&at]).enumerate() {
            for (j, x) in v.iter().enumerate() {
                b[16 * i + 4 * j..][..4].copy_from_slice(&x.to_le_bytes());
            }
        }
    }

    /// Its place counted from `cell`.
    fn place(&self, cell: [i16; 2]) -> V {
        let cells = |i: usize| (i32::from(self.cell[i]) - i32::from(cell[i])) as f32 * CELL;
        add(self.at, [cells(0), cells(1), 0.0])
    }

    /// What sits on this one with that turn at that place.
    fn with(&self, (axes, at): &(M, V)) -> Self {
        Self { axes: axes.map(|a| turn(&self.axes, a)), at: add(self.at, turn(&self.axes, *at)), cell: self.cell }
    }

    /// The camera that hangs on this one at `eye` and looks at `at`, upright by `up` (in the world).
    fn camera(&self, eye: V, at: V, up: V) -> Self {
        let ahead = unit(turn(&self.axes, sub(at, eye)));
        let right = unit(cross(ahead, up));
        Self { axes: [right, ahead, cross(right, ahead)], at: add(self.at, turn(&self.axes, eye)), cell: self.cell }
    }

    /// They are the same but for the title's rounding, which moves a camera by up to `ROUNDED`, and both ends of its look at
    /// something `far` away.
    fn rounded(&self, other: &Self, far: f32) -> bool {
        near(self.place(other.cell), other.at, ROUNDED)
            && self.axes.iter().zip(other.axes).all(|(a, b)| near(*a, b, 2.0 * ROUNDED / far.max(0.05)))
    }
}

/// Puts `now` where `was` is, if it is only a little beside it.
fn settle(was: &[u8; 64], now: &mut [u8; 64]) -> bool {
    let (was, is) = (Pose::of(was), Pose::of(now));
    let same = near(was.place(is.cell), is.at, BESIDE) && was.axes.iter().zip(is.axes).all(|(a, b)| near(*a, b, TURNED));
    if same {
        was.put(now);
    }
    same
}

/// How often the title has set its camera, or `None` if nobody counts.
pub fn frame() -> Option<u32> {
    (HOOK.load(Ordering::Acquire) != 0).then(|| FRAME.load(Ordering::Relaxed))
}

/// The picture's camera hangs on the handheld.
pub fn looks() -> bool {
    HELD.load(Ordering::Acquire) != 0
}

/// Once per script tick: the handheld, and where the picture's camera hangs on it and looks at; `None` = it doesn't.
pub fn hang(h: &Host, on: Option<([u64; 2], V, V)>) {
    #[repr(C, align(16))]
    struct Handle([u64; 2]);
    let Some((handle, eye, at)) = on.filter(|_| hook(h)) else {
        HELD.store(0, Ordering::Release);
        PLAYER.store(0, Ordering::Release);
        return;
    };
    let handle = Handle(handle);
    // SAFETY: the title's own routine (checked), on its script thread as its natives call it; it only looks the handle up.
    let held = unsafe { h.memory().call_win64(h.title_base() + ENTITY, &[(&raw const handle) as u64]) };
    for (to, x) in EYE.iter().chain(&AT).zip(eye.into_iter().chain(at)) {
        to.store(x.to_bits(), Ordering::Relaxed);
    }
    HELD.store(held.unwrap_or(0) as usize, Ordering::Release);
}

/// The handheld in the pose that comes next, if `held` is what the last one made of it.
fn next(h: &Host, held: &Pose) -> Option<Pose> {
    let (player, [now, next]) = grip::sits()?;
    let stands = read(h, player + MATRIX)?;
    let ped = Pose::of(&stands);
    let now = ped.with(&now);
    let same = near(now.place(held.cell), held.at, 1e-4) && now.axes.iter().zip(held.axes).all(|(a, b)| near(*a, b, 1e-3));
    same.then(|| {
        if let Some(n) = number(h) {
            *STOOD.lock().unwrap_or_else(|e| e.into_inner()) = (n, stands);
            PLAYER.store(player, Ordering::Release);
        }
        ped.with(&next)
    })
}

/// The number of the title's frame.
fn number(h: &Host) -> Option<u32> {
    read::<4>(h, h.title_base() + NUMBER_AT).map(u32::from_le_bytes)
}

/// Keeps the player where the camera has them, if it was set in this frame.
fn stay(h: &Host, seat: usize) -> Option<()> {
    let (n, was) = *STOOD.lock().unwrap_or_else(|e| e.into_inner());
    let mut now = read::<64>(h, seat + SEATED)?;
    if number(h)? != n || !settle(&was, &mut now) {
        return None;
    }
    // SAFETY: the title's own seat, which it has just filled in for its routine, on its own thread.
    unsafe { h.memory().write(seat + SEATED, &now) }.then_some(())
}

unsafe extern "win64" fn sit(seat: usize) {
    let player = PLAYER.load(Ordering::Acquire);
    if player != 0
        && let Some(h) = HOST.get()
        && read::<8>(h, seat + SITTER).is_some_and(|b| usize::from_le_bytes(b) == player)
    {
        stay(h, seat);
    }
    // SAFETY: the title's own routine (through any other mod's hook) and its own argument.
    unsafe {
        let f: unsafe extern "win64" fn(usize) = std::mem::transmute(SEAT_ORIGINAL.load(Ordering::Acquire));
        f(seat);
    }
}

/// Puts the title's camera `cam` where it belongs, if it is the one on the handheld.
fn steady(h: &Host, cam: usize, held: usize) -> Option<()> {
    let [eye, at] = [&EYE, &AT].map(|v| v.each_ref().map(|x| f32::from_bits(x.load(Ordering::Relaxed))));
    let look = sub(at, eye);
    let mut b = read::<64>(h, cam)?;
    let (own, held) = (Pose::of(&b), Pose::of(&read(h, held + MATRIX)?));
    if !held.camera(eye, at, [0.0, 0.0, 1.0]).rounded(&own, dot(look, look).sqrt()) {
        return None;
    }
    // It leans as the handheld does, which is level but for the last frame's bump.
    let held = next(h, &held).unwrap_or(held);
    held.camera(eye, at, held.axes[2]).put(&mut b);
    // SAFETY: the title's own camera, which it has just filled in for its routine, on its own thread.
    unsafe { h.memory().write(cam, &b) }.then_some(())
}

unsafe extern "win64" fn set(cam: usize) {
    FRAME.fetch_add(1, Ordering::Relaxed);
    let held = HELD.load(Ordering::Acquire);
    if held != 0
        && let Some(h) = HOST.get()
    {
        steady(h, cam, held);
    }
    // SAFETY: the title's own routine (through any other mod's hook) and its own argument.
    unsafe {
        let f: unsafe extern "win64" fn(usize) = std::mem::transmute(ORIGINAL.load(Ordering::Acquire));
        f(cam);
    }
}

/// Puts the hooks in, once; `false` = it can't be done with this game.
fn hook(h: &Host) -> bool {
    static TRIED: AtomicBool = AtomicBool::new(false);
    if HOOK.load(Ordering::Acquire) != 0 || TRIED.swap(true, Ordering::Relaxed) {
        return HOOK.load(Ordering::Acquire) != 0;
    }
    let _ = HOST.set(*h);
    let hook = if grip::known(h, FINAL, &FINAL_BYTES) && grip::known(h, ENTITY, &ENTITY_BYTES) {
        grip::detour(h, FINAL, set as *const () as usize, &ORIGINAL)
    } else {
        Err("not the game version it was made for".into())
    };
    match hook {
        Ok(hook) => {
            HOOK.store(hook, Ordering::Release);
            // Without this one a car on a bridge can still shake it by a pixel.
            if grip::known(h, SEAT, &SEAT_BYTES)
                && grip::known(h, NUMBER, &NUMBER_BYTES)
                && let Ok(hook) = grip::detour(h, SEAT, sit as *const () as usize, &SEAT_ORIGINAL)
            {
                SEAT_HOOK.store(hook, Ordering::Release);
            }
        }
        Err(why) => h.log(LogLevel::Warn, &format!("steady: {why}; the look at the Game Boy trembles a little")),
    }
    HOOK.load(Ordering::Acquire) != 0
}

/// Takes the hooks out.
pub fn stop(h: &Host) {
    HELD.store(0, Ordering::Release);
    PLAYER.store(0, Ordering::Release);
    grip::undo(h, &SEAT_HOOK);
    grip::undo(h, &HOOK);
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYE: V = [0.0, -0.3337, 0.0075];
    const AT: V = [0.0, -0.0137, 0.0075];
    const UP: V = [0.0, 0.0, 1.0];

    /// Turned round by `way`, looking down by `down`, leaning by `lean`.
    fn held(at: V, cell: [i16; 2], way: f32, down: f32, lean: f32) -> Pose {
        let into = [way.sin() * down.cos(), way.cos() * down.cos(), -down.sin()];
        let level = Pose { axes: [[1.0, 0.0, 0.0], into, UP], at, cell }.camera([0.0; 3], [0.0, 1.0, 0.0], UP).axes;
        let (s, c) = lean.sin_cos();
        let right: V = std::array::from_fn(|i| level[0][i] * c + level[2][i] * s);
        Pose { axes: [right, into, cross(right, into)], at, cell }
    }

    /// The same as the title has it, whose cameras are in world coordinates.
    fn titles(c: &Pose) -> Pose {
        let cells = c.cell.map(|n| f32::from(n) * CELL);
        Pose { at: [c.at[0] + cells[0] - cells[0], c.at[1] + cells[1] - cells[1], c.at[2]], ..*c }
    }

    #[test]
    fn the_handheld_stays_put_in_the_picture_however_it_moves() {
        let corner = |h: &Pose| {
            let c = h.camera(EYE, AT, h.axes[2]);
            let d = sub(add(h.at, turn(&h.axes, [0.04, 0.01, -0.07])), c.at);
            c.axes.map(|a| dot(a, d))
        };
        let first = corner(&held([3.0, 5.0, 6.0], [-73, -172], 0.3, 0.6, 0.0));
        for i in 0..200 {
            let i = i as f32;
            let now = corner(&held([15.9 - i * 0.16, i * 0.01, 6.0 + i.sin()], [-73, -172], i * 0.1, 0.6 + 0.2 * i.cos(), 0.5 * i.sin()));
            assert!(near(first, now, 1e-5), "{i}: {first:?} {now:?}");
        }
    }

    #[test]
    fn only_the_titles_rounding_is_put_right() {
        let mut moved = 0.0f32;
        for i in 0..200 {
            let i = i as f32;
            let h = held([15.9 - i * 0.16, i * 0.0713, 6.0], [-73, -172], i * 0.1, 0.6, 0.0);
            let (c, far) = (h.camera(EYE, AT, UP), 0.32);
            let t = titles(&c);
            moved = moved.max((t.at[1] - c.at[1]).abs());
            assert!(c.rounded(&t, far), "{i}");
            // One cell on, the same place.
            let next = Pose { at: [t.at[0] - CELL, t.at[1], t.at[2]], cell: [-72, -172], ..t };
            assert!(c.rounded(&next, far), "{i}");
            assert!(!c.rounded(&Pose { at: add(t.at, [0.0, 0.0, 0.01]), ..t }, far) && !c.rounded(&Pose { cell: [-72, -172], ..t }, far));
            let aside = h.camera(EYE, add(AT, [0.02, 0.0, 0.0]), UP);
            assert!(!aside.rounded(&t, far), "{i}");
        }
        assert!((1e-4..1e-3).contains(&moved), "the title's steps out there: {moved}");
    }

    #[test]
    fn a_little_beside_the_seat_is_put_right() {
        let bytes = |p: &Pose, rest: u8| {
            let mut b = [0u8; 64];
            (0..3).for_each(|i| b[12 + 16 * i] = rest);
            (0..2).for_each(|i| b[60 + 2 * i..][..2].copy_from_slice(&p.cell[i].to_le_bytes()));
            p.put(&mut b);
            b
        };
        let was = held([15.9999, -3.5, 6.0], [-24, -23], 0.7, 0.0, 0.01);
        let beside = |d: V| Pose { at: add(was.at, d), ..was };
        let first = bytes(&was, 1);
        // A tenth of a millimetre beside it, across the edge of a cell, and thrown about in a crash.
        let thrown = Pose { axes: held(was.at, was.cell, 0.72, 0.03, 0.05).axes, ..beside([-0.018, 0.001, 0.011]) };
        for p in [beside([1.4e-4, -0.9e-4, 0.0]), Pose { at: add(was.at, [1e-4 - CELL, 0.0, 0.0]), cell: [-23, -23], ..was }, thrown] {
            let mut b = bytes(&p, 2);
            assert!(settle(&first, &mut b));
            let now = Pose::of(&b);
            assert!(near(now.place(was.cell), was.at, 4e-6) && now.axes == was.axes && now.cell == p.cell, "{now:?}");
            assert_eq!([b[12], b[28], b[44]], [2; 3]);
        }
        // They have been put somewhere else.
        for p in [beside([0.0, 0.11, 0.0]), Pose { axes: held(was.at, was.cell, 1.0, 0.0, 0.01).axes, ..was }, Pose { cell: [-23, -23], ..was }] {
            let mut b = bytes(&p, 2);
            assert!(!settle(&first, &mut b) && b == bytes(&p, 2), "{p:?}");
        }
    }

    #[test]
    fn a_camera_keeps_its_cell_and_the_rest_of_its_bytes() {
        let mut b = [0u8; 64];
        (0..4).for_each(|i| b[12 + 16 * i..][..4].copy_from_slice(&[7, 0, 9, 0]));
        let p = held([15.75, -3.5, 6.0], [6, 9], 1.0, 0.4, 0.1);
        p.put(&mut b);
        assert_eq!(Pose::of(&b), Pose { at: [-16.25, -3.5, 6.0], cell: [7, 9], ..p });
        assert!((0..4).all(|i| b[12 + 16 * i..][..4] == [7, 0, 9, 0]));
    }
}
