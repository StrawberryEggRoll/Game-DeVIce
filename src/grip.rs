//! Both hands on the handheld: while it is out, the player's arms, hands and fingers are laid over the
//! game's own pose. The Game Boy sits at a fixed place in front of the eyes, two-bone arms lead to it, the
//! fingers close round its back and the thumbs go to the buttons that are being pressed. With a cartridge of a
//! console that has shoulder buttons the index fingers are on those.
//!
//! The title poses every skeleton in a job on its worker threads. The job is hooked here: once it has
//! written the player's bones, both arms get theirs from this file and the title's own routine carries
//! the new pose on to the skin. The handheld hangs on a bone of the right hand (on a motorbike the left
//! one's), so it goes along.
//!
//! Where things lie in a skeleton is known thanks to KLVS (Villain Wear) and Z-ROX (Modmee), GPL-3.0-or-later.

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use pengvin_mod::detours::{DetourDesc, HOOK_OK};
use pengvin_mod::{Host, LogLevel};

use crate::body::Pad;
use crate::emu;

/// The title's "pose one skeleton" job and "carry the bones on" routine (build 1.0.2.1), and how they begin.
const JOB: usize = 0x048A_B3F0;
const JOB_BYTES: [u8; 15] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48, 0x8b, 0x41, 0x40];
const UPDATE: usize = 0x04DA_4DB0;
const UPDATE_BYTES: [u8; 16] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x8b, 0x81, 0xd4, 0x01, 0x00, 0x00, 0x85, 0xc0, 0x7e, 0x4a];
/// The player's character (a pointer), the slot of its "your skeleton?" method and where its size stands.
const PLAYER: usize = 0x0AB5_6E38;
const SKELETON_OF: usize = 0xA8;
const SIZE: usize = 0x40 + 0x1C;

/// From the eyes to the Game Boy (metres), and how far below straight ahead it is held (radians).
const FAR: f32 = 0.32;
const DOWN: f32 = 0.663;
/// On a leaning motorbike or a slope the Game Boy is turned level again, by this much at most (radians).
const LEAN: f32 = 0.6;
/// ENTITY::GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS.
const OFFSET_IN_WORLD: u64 = 0x4F1E_D7B7_E766_0CD7;
/// The eyes seen from the head bone (metres, ahead and up).
const EYES: [f32; 2] = [0.025, 0.025];
/// How near the head may come to the Game Boy while the camera hangs on it: from 0.24 on it would be in the picture (metres).
const NEAREST: f32 = 0.27;
/// Where the phone's model has its origin in the Game Boy's space (metres).
const ORIGIN: V = [0.0, 0.0137, -0.0075];
/// Seconds to take hold and to let go, and how quickly the fingers, a change of hold and the whole pose follow.
const TAKE: f32 = 0.45;
const LEAVE: f32 = 0.28;
const PRESS: f32 = 0.024;
const CHANGE: f32 = 0.10;
const FOLLOW: f32 = 0.35;
/// A tapped button is shown pressed for at least this long (seconds).
const TAP: f32 = 0.075;
/// The script thread has to say "still wanted" at least this often (milliseconds).
const BEAT: u64 = 400;

/// The ways to hold it: as it is, with the thumb farther round for the Genesis' six buttons, and with the index
/// fingers on the shoulder buttons.
const HOLD_COUNT: usize = 3;
fn hold_for(pad: Pad) -> usize {
    match pad {
        Pad::Plain => 0,
        Pad::Six => 1,
        Pad::Shoulders | Pad::Four => 2,
    }
}
/// What the thumbs can be on besides at rest, as keys, in the order of the poses below; the right one's per hold.
const RIGHT_KEYS: [&[u16]; HOLD_COUNT] = [
    &[emu::A, emu::B, emu::START],
    &[emu::TRI, emu::B, emu::START, emu::A, emu::L2, emu::R2, emu::L3],
    &[emu::A, emu::B, emu::START, emu::TRI, emu::L3],
];
const LEFT_KEYS: &[u16] = &[emu::UP, emu::DOWN, emu::LEFT, emu::RIGHT, emu::SELECT];
/// The most thumb poses there are.
const POSES: usize = 8;

/// Numbers per hand: place (3), turn (4), elbow (1), fingers (4 x 4), the index finger pressing (4), then 5 per
/// thumb pose.
const HAND: usize = 28;

include!("holds.rs");

pub type V = [f32; 3];
type Q = [f32; 4];
/// Three columns.
pub type M = [V; 3];

pub fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
pub fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn times(a: V, k: f32) -> V {
    a.map(|x| x * k)
}
pub fn unit(a: V) -> V {
    times(a, 1.0 / dot(a, a).sqrt().max(1e-9))
}
pub fn turn(m: &M, v: V) -> V {
    std::array::from_fn(|r| m[0][r] * v[0] + m[1][r] * v[1] + m[2][r] * v[2])
}
fn mul(a: &M, b: &M) -> M {
    b.map(|c| turn(a, c))
}
/// a's inverse times b.
fn from(a: &M, b: &M) -> M {
    b.map(|c| [dot(a[0], c), dot(a[1], c), dot(a[2], c)])
}
fn matrix(q: Q) -> M {
    let [x, y, z, w] = q;
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)],
        [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)],
        [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)],
    ]
}
fn quat(m: &M) -> Q {
    let t = m[0][0] + m[1][1] + m[2][2];
    let q = if t > 0.0 {
        let s = (t + 1.0).sqrt() * 2.0;
        [(m[1][2] - m[2][1]) / s, (m[2][0] - m[0][2]) / s, (m[0][1] - m[1][0]) / s, s / 4.0]
    } else {
        let i = if m[0][0] >= m[1][1] && m[0][0] >= m[2][2] { 0 } else if m[1][1] >= m[2][2] { 1 } else { 2 };
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let s = (1.0 + m[i][i] - m[j][j] - m[k][k]).max(1e-9).sqrt() * 2.0;
        let mut q = [0.0; 4];
        q[i] = s / 4.0;
        q[j] = (m[i][j] + m[j][i]) / s;
        q[k] = (m[i][k] + m[k][i]) / s;
        q[3] = (m[j][k] - m[k][j]) / s;
        q
    };
    whole(q)
}
fn whole(q: Q) -> Q {
    let l = q.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    q.map(|x| x / l)
}
fn product(a: Q, b: Q) -> Q {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
/// A turn given by its axis times its angle.
fn about(v: V) -> Q {
    let a = dot(v, v).sqrt();
    let k = if a > 1e-6 { (a / 2.0).sin() / a } else { 0.5 };
    [v[0] * k, v[1] * k, v[2] * k, (a / 2.0).cos()]
}
/// `part` of the way from a to b.
fn mix(a: Q, b: Q, part: f32) -> Q {
    let same = if (0..4).map(|i| a[i] * b[i]).sum::<f32>() < 0.0 { -part } else { part };
    whole(std::array::from_fn(|i| a[i] * (1.0 - part) + b[i] * same))
}
/// Turns that lie near one another, mixed by their shares.
fn blend(turns: impl IntoIterator<Item = (Q, f32)>) -> Q {
    let mut sum = [0.0f32; 4];
    for (q, share) in turns {
        let same = if (0..4).map(|i| sum[i] * q[i]).sum::<f32>() < 0.0 { -share } else { share };
        (0..4).for_each(|i| sum[i] += q[i] * same);
    }
    whole(sum)
}
fn joaat(name: &str) -> u32 {
    let mut h = 0u32;
    for c in name.bytes() {
        h = h.wrapping_add(u32::from(c.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The left side is worked out in a mirror (x -> -x), where it is a right hand; its bones have z reversed.
fn mirrored(v: V) -> V {
    [-v[0], v[1], v[2]]
}
fn other_bone(q: Q) -> Q {
    [-q[0], -q[1], q[2], q[3]]
}

/// A bone: where it is in the title's list, and its place and turn at rest, seen from its parent.
#[derive(Clone, Copy, Default)]
struct Bone {
    slot: usize,
    turn: Q,
    place: V,
}

/// One way for a hand to hold the Game Boy.
struct Hold {
    /// The hand's place and turn in the Game Boy's space, and how far out the elbow is.
    at: V,
    turn: Q,
    elbow: f32,
    /// The turns of `Arm::fingers`, and those of the index finger, the first four, when it presses.
    fingers: Vec<Q>,
    press: Vec<Q>,
    /// The thumb's three bones at rest and on each of the keys.
    thumb: Vec<[Q; 3]>,
    keys: &'static [u16],
}

/// Place, turn and elbow (`Hold`), as they are now.
type Grasp = (V, M, f32);

/// One arm with the ways the hand holds it, ready to use.
struct Arm {
    left: bool,
    /// The slot of the bone the collarbone hangs on.
    base: usize,
    clavicle: Bone,
    upper: Bone,
    fore: Bone,
    hand: Bone,
    wrist: [Option<usize>; 3],
    fingers: Vec<Bone>,
    thumb: [Bone; 3],
    holds: Vec<Hold>,
}

/// The character's skeleton as far as it is needed.
struct Rig {
    ped: usize,
    skel: usize,
    count: u32,
    slots: i32,
    /// The character is this much larger than its skeleton.
    size: f32,
    head: usize,
    /// The slots of the lowest bone of the neck and of the one it hangs on.
    neck: Option<[usize; 2]>,
    arms: [Arm; 2],
    /// The bone the handheld hangs on, in the right hand and in the left one.
    held: [Bone; 2],
}

/// The handheld as it is shown (its turn, and the middle of its front) and as it will be in the next frame.
#[derive(Default)]
struct Toy {
    now: Option<(M, V)>,
    next: Option<(M, V)>,
    frame: u32,
}

impl Toy {
    /// Where to show it when it belongs at `aim` by the pose the title has just made. The title sets its camera before it
    /// poses the characters, so that has to know this a frame ahead: `aim` is shown in the next frame. `frame` = how often
    /// the camera was set, as there may be more than one pose for a picture; `None` = the camera doesn't ask.
    fn show(&mut self, aim: (M, V), frame: Option<u32>) -> (M, V) {
        let now = match (self.now, self.next, frame) {
            (Some(now), _, Some(f)) if f == self.frame => now,
            (_, Some(next), Some(_)) => next,
            _ => aim,
        };
        *self = Self { now: Some(now), next: Some(aim), frame: frame.unwrap_or(0) };
        now
    }
}

/// What goes on from frame to frame.
struct Live {
    last: Instant,
    /// How much of the pose is ours, 0 to 1.
    part: f32,
    /// The eyes and the way the shoulders face, following smoothly.
    eye: Option<(V, [f32; 2])>,
    toy: Toy,
    /// How much each way to hold it counts.
    holds: [f32; HOLD_COUNT],
    /// Per side: how much each thumb pose counts in each hold, and how far the index finger is down.
    thumbs: [[[f32; POSES]; HOLD_COUNT]; 2],
    index: [f32; 2],
    /// Seconds each key is still shown pressed.
    shown: [f32; 12],
}

impl Default for Live {
    fn default() -> Self {
        let mut rest = [0.0; POSES];
        rest[0] = 1.0;
        Self { last: Instant::now(), part: 0.0, eye: None, toy: Toy::default(), holds: [1.0, 0.0, 0.0], thumbs: [[rest; HOLD_COUNT]; 2], index: [0.0; 2], shown: [0.0; 12] }
    }
}

impl Live {
    /// Forgets where the handheld was.
    fn lose(&mut self) {
        (self.eye, self.toy) = (None, Toy::default());
        *lock(&SITS) = None;
    }
}

static HOST: OnceLock<Host> = OnceLock::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HOOK: AtomicU64 = AtomicU64::new(0);
/// The skeleton to work on; 0 = none.
static SKEL: AtomicUsize = AtomicUsize::new(0);
static RIG: Mutex<Option<Arc<Rig>>> = Mutex::new(None);
static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static WANTED: AtomicBool = AtomicBool::new(false);
/// The handheld is in the left hand.
static LEFT: AtomicBool = AtomicBool::new(false);
/// The pose comes and goes at once, not gently.
static AT_ONCE: AtomicBool = AtomicBool::new(false);
/// The character whose hands these are, and how the handheld's model sits on it (its turn, and its place in metres): now
/// and in the next frame; `None` = not in both hands (yet).
static SITS: Mutex<Option<(usize, [(M, V); 2])>> = Mutex::new(None);
/// The world's way up as the character's own space sees it (f32 bits).
static UP: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(1f32.to_bits())];
/// When the script thread last ticked (milliseconds since `now_ms` was first asked).
static TICKED: AtomicU64 = AtomicU64::new(0);
/// `Live::part` for the other threads (f32 bits).
static PART: AtomicU32 = AtomicU32::new(0);
/// The handheld's keys that are down, those pressed since the last frame, and which way it is to be held.
static DOWN_NOW: AtomicU16 = AtomicU16::new(0);
static PRESSED: AtomicU16 = AtomicU16::new(0);
static HOLD: AtomicUsize = AtomicUsize::new(0);

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The buttons the handheld has now and which of them are down (any thread).
pub fn press(pad: Pad, keys: u16) {
    HOLD.store(hold_for(pad), Ordering::Relaxed);
    let was = DOWN_NOW.swap(keys, Ordering::Relaxed);
    PRESSED.fetch_or(keys & !was, Ordering::Relaxed);
}

/// The elbow and the turns of both arm bones that bring the hand to `goal`; a right arm.
fn reach(shoulder: V, goal: V, (upper, fore): (f32, f32), out: f32) -> (M, M) {
    let way = sub(goal, shoulder);
    let far = dot(way, way).sqrt();
    let u = times(way, 1.0 / far.max(1e-6));
    let d = far.clamp((upper - fore).abs() + 1e-3, (upper + fore) * 0.995);
    let c = ((upper * upper + d * d - fore * fore) / (2.0 * upper * d)).clamp(-1.0, 1.0);
    let pole = [out.sin(), -0.15, -out.cos()];
    let p = unit(sub(pole, times(u, dot(pole, u))));
    let elbow = add(times(u, upper * c), times(p, upper * (1.0 - c * c).max(0.0).sqrt()));
    let x = unit(elbow);
    let f = unit(sub(times(u, d), elbow));
    let z = unit(cross(x, f));
    ([x, cross(z, x), z], [f, cross(z, f), z])
}

/// How the Game Boy is held by someone who faces `ahead`: its back away from the eyes, its lower edge level
/// in the world, whose way up is `up`.
fn held_level(ahead: [f32; 2], up: V) -> M {
    let into = [ahead[0] * DOWN.cos(), ahead[1] * DOWN.cos(), -DOWN.sin()];
    let right = [ahead[1], -ahead[0], 0.0];
    let lift = cross(right, into);
    let level = cross(into, up);
    let lean = dot(level, lift).atan2(dot(level, right)).clamp(-LEAN, LEAN);
    let right = add(times(right, lean.cos()), times(lift, lean.sin()));
    [right, into, cross(right, into)]
}

/// Three bones' turns and the hand's, in the character's space.
struct Reached {
    clavicle: M,
    upper: M,
    fore: M,
    hand: M,
    /// Where the hand is, and where it should be (the arm may be too short).
    wrist: V,
    goal: V,
}

impl Arm {
    fn shoulder(&self, base: &(M, V)) -> (M, V) {
        let turned = mul(&base.0, &matrix(self.clavicle.turn));
        (turned, add(add(base.1, turn(&base.0, self.clavicle.place)), turn(&turned, self.upper.place)))
    }

    /// Where the hand is on the Game Boy when each hold counts this much.
    fn grasp(&self, shares: &[f32; HOLD_COUNT]) -> Grasp {
        let all = || self.holds.iter().zip(*shares);
        let at = all().fold([0.0; 3], |sum, (h, share)| add(sum, times(h.at, share)));
        (at, matrix(blend(all().map(|(h, share)| (h.turn, share)))), all().map(|(h, share)| h.elbow * share).sum())
    }

    /// Leads the hand to the Game Boy at `toy` (its turn and the middle of its front).
    fn lead(&self, base: &(M, V), toy: &(M, V), (at, turned, elbow): &Grasp) -> Reached {
        let (clavicle, mut shoulder) = self.shoulder(base);
        let (mut t, mut c) = *toy;
        if self.left {
            shoulder = mirrored(shoulder);
            c = mirrored(c);
            t = [times(mirrored(t[0]), -1.0), mirrored(t[1]), mirrored(t[2])];
        }
        let goal = add(c, turn(&t, *at));
        let mut hand = mul(&t, turned);
        let lengths = (self.fore.place[0], self.hand.place[0]);
        let (mut upper, mut fore) = reach(shoulder, goal, lengths, *elbow);
        if self.left {
            for m in [&mut upper, &mut fore, &mut hand] {
                *m = [mirrored(m[0]), mirrored(m[1]), times(mirrored(m[2]), -1.0)];
            }
        }
        let start = self.shoulder(base).1;
        let wrist = add(add(start, times(upper[0], lengths.0)), times(fore[0], lengths.1));
        Reached { clavicle, upper, fore, hand, wrist, goal: if self.left { mirrored(goal) } else { goal } }
    }
}

/// The title's list of bones for one frame.
struct Pose {
    at: usize,
    slots: usize,
}

impl Pose {
    /// # Safety
    /// `slot` is one of the list's.
    unsafe fn world(&self, slot: usize) -> (M, V) {
        let d = unsafe { ((self.at + (self.slots + 1 + slot) * 48) as *const [f32; 12]).read_unaligned() };
        (matrix([d[0], d[1], d[2], d[3]]), [d[4], d[5], d[6]])
    }

    /// Moves a bone `part` of the way to a turn and a place seen from its parent.
    ///
    /// # Safety
    /// As `world`; the title isn't using the list.
    unsafe fn put(&self, slot: usize, q: Q, place: Option<V>, part: f32) {
        let at = (self.at + slot * 48) as *mut [f32; 12];
        let mut d = unsafe { at.read_unaligned() };
        let q = mix([d[0], d[1], d[2], d[3]], q, part);
        d[..4].copy_from_slice(&q);
        if let Some(p) = place {
            for i in 0..3 {
                d[4 + i] += (p[i] - d[4 + i]) * part;
            }
        }
        unsafe { at.write_unaligned(d) }
    }

    /// Moves a bone by `by` in the character's space; it hangs on the bone in `parent`.
    ///
    /// # Safety
    /// As `put`.
    unsafe fn shift(&self, [slot, parent]: [usize; 2], by: V) {
        let (turned, _) = unsafe { self.world(parent) };
        let at = (self.at + slot * 48) as *mut [f32; 12];
        let mut d = unsafe { at.read_unaligned() };
        for (x, axis) in d[4..7].iter_mut().zip(turned) {
            *x += dot(axis, by);
        }
        unsafe { at.write_unaligned(d) }
    }
}

/// Lays both arms over the frame the title has just posed.
///
/// # Safety
/// Called from the title's job for `rig.skel`, after the title's own part.
unsafe fn lay(h: &Host, rig: &Rig, live: &mut Live) {
    let seconds = live.last.elapsed().as_secs_f32();
    live.last = Instant::now();
    if seconds > 0.5 {
        live.lose();
    }
    let seconds = seconds.min(0.1);
    let wanted = WANTED.load(Ordering::Relaxed) && now_ms().saturating_sub(TICKED.load(Ordering::Relaxed)) < BEAT;
    // Another console's cartridge: the hands move on the handheld; before they are on it they take the right hold at once.
    let change = if live.part <= 0.0 { 1.0 } else { 1.0 - (-seconds / CHANGE).exp() };
    let hold = HOLD.load(Ordering::Relaxed);
    for (i, share) in live.holds.iter_mut().enumerate() {
        *share += (f32::from(u8::from(i == hold)) - *share) * change;
    }
    let step = if AT_ONCE.load(Ordering::Relaxed) { 1.0 } else { seconds / if wanted { TAKE } else { LEAVE } };
    live.part = (live.part + if wanted { step } else { -step }).clamp(0.0, 1.0);
    PART.store(live.part.to_bits(), Ordering::Relaxed);
    if live.part <= 0.0 {
        live.lose();
        return;
    }
    let part = live.part * live.part * (3.0 - 2.0 * live.part);
    let pose = unsafe {
        let (count, slots) = (((rig.skel + 0x1D4) as *const u32).read_unaligned(), ((rig.skel + 0x1D8) as *const i32).read_unaligned());
        let at = (rig.skel as *const usize).read_unaligned();
        if count != rig.count || slots != rig.slots || at == 0 {
            return;
        }
        Pose { at, slots: slots as usize }
    };
    let bases = rig.arms.each_ref().map(|a| unsafe { pose.world(a.base) });
    let shoulders = [rig.arms[0].shoulder(&bases[0]).1, rig.arms[1].shoulder(&bases[1]).1];
    let across = sub(shoulders[0], shoulders[1]);
    let l = across[0].hypot(across[1]).max(1e-6);
    let head = unsafe { pose.world(rig.head).1 };
    // Shoulders an arm's length apart and all of it near the character's middle, or this isn't a pose.
    let near = |p: &V| p.iter().all(|x| x.abs() < 3.0);
    if !(0.1..0.8).contains(&l) || !near(&head) || !shoulders.iter().all(near) {
        live.lose();
        return;
    }
    let ahead = [-across[1] / l, across[0] / l];
    let follow = 1.0 - (-seconds / FOLLOW).exp();
    let (eye, ahead) = match live.eye {
        None => (head, ahead),
        Some((e, a)) => {
            let a = [a[0] + (ahead[0] - a[0]) * follow, a[1] + (ahead[1] - a[1]) * follow];
            let l = a[0].hypot(a[1]).max(1e-6);
            (add(e, times(sub(head, e), follow)), [a[0] / l, a[1] / l])
        }
    };
    live.eye = Some((eye, ahead));
    let k = 1.0 / rig.size;
    let toy = held_level(ahead, UP.each_ref().map(|x| f32::from_bits(x.load(Ordering::Relaxed))));
    let eyes = add(eye, times([ahead[0] * EYES[0], ahead[1] * EYES[0], EYES[1]], k));
    let aim = (toy, add(eyes, times(toy[1], FAR * k)));
    // The hand that carries the handheld goes first; if its arm is too short, the handheld is as far off as the hand.
    let carries = usize::from(LEFT.load(Ordering::Relaxed));
    let grasps = rig.arms.each_ref().map(|a| a.grasp(&live.holds));
    let r = rig.arms[carries].lead(&bases[carries], &aim, &grasps[carries]);
    let aim = (toy, add(aim.1, sub(r.wrist, r.goal)));
    let at = live.toy.show(aim, crate::steady::frame());
    let sits = |(turned, at): &(M, V)| (*turned, add(times(*at, rig.size), turn(turned, ORIGIN)));
    *lock(&SITS) = (part >= 1.0).then(|| (rig.ped, [sits(&at), sits(&aim)]));
    // Thrown forward in a hard landing, the head would come before the camera on the Game Boy: it is kept behind it.
    let over = NEAREST * k - dot(sub(at.1, head), at.0[1]);
    if over > 0.0
        && crate::steady::looks()
        && let Some(neck) = rig.neck
    {
        unsafe { pose.shift(neck, times(at.0[1], -over)) }
    }

    // Which keys the fingers show.
    let now = DOWN_NOW.load(Ordering::Relaxed) | PRESSED.swap(0, Ordering::Relaxed);
    let mut keys = 0u16;
    for (i, s) in live.shown.iter_mut().enumerate() {
        *s = if now & (1 << i) != 0 { TAP.max(*s) } else { (*s - seconds).max(0.0) };
        keys |= u16::from(*s > 0.0) << i;
    }
    let quick = 1.0 - (-seconds / PRESS).exp();
    for side in [carries, 1 - carries] {
        let arm = &rig.arms[side];
        let r = arm.lead(&bases[side], &at, &grasps[side]);
        let to = |parent: &M, m: &M| quat(&from(parent, m));
        let wrist = to(&r.fore, &r.hand);
        unsafe {
            pose.put(arm.clavicle.slot, arm.clavicle.turn, Some(arm.clavicle.place), part);
            pose.put(arm.upper.slot, to(&r.clavicle, &r.upper), Some(arm.upper.place), part);
            pose.put(arm.fore.slot, to(&r.upper, &r.fore), Some(arm.fore.place), part);
            pose.put(arm.hand.slot, wrist, Some(arm.hand.place), part);
            // The bones that spread the wrist's turn along the forearm.
            let turned = 2.0 * wrist[0].atan2(wrist[3]);
            let turned = if turned > std::f32::consts::PI { turned - std::f32::consts::TAU } else if turned < -std::f32::consts::PI { turned + std::f32::consts::TAU } else { turned };
            for (slot, share) in arm.wrist.iter().zip([0.905, 0.5, 0.27]) {
                if let Some(slot) = slot {
                    pose.put(*slot, about([turned * share, 0.0, 0.0]), None, part);
                }
            }
        }
        // The index finger is on its shoulder button only where there are any.
        let shoulder = if arm.left { emu::L2 } else { emu::R2 };
        let down = &mut live.index[side];
        *down += (f32::from(u8::from(hold == hold_for(Pad::Shoulders) && keys & shoulder != 0)) - *down) * quick;
        let down = *down;
        for (i, bone) in arm.fingers.iter().enumerate() {
            let own = |h: &Hold| h.press.get(i).map_or(h.fingers[i], |p| mix(h.fingers[i], *p, down));
            let q = blend(arm.holds.iter().zip(live.holds).map(|(h, share)| (own(h), share)));
            unsafe { pose.put(bone.slot, q, Some(bone.place), part) }
        }
        // The thumb: in each hold a blend of its poses, all of it on whatever is pressed.
        let mut thumb = [[[0.0; 4]; 3]; HOLD_COUNT];
        for ((h, w), out) in arm.holds.iter().zip(&mut live.thumbs[side]).zip(&mut thumb) {
            let down = h.keys.iter().filter(|k| keys & **k != 0).count();
            for (i, w) in w.iter_mut().enumerate() {
                let goal = match i.checked_sub(1).map(|i| h.keys.get(i)) {
                    None => f32::from(u8::from(down == 0)),
                    Some(Some(k)) if keys & k != 0 => 1.0 / down as f32,
                    _ => 0.0,
                };
                *w += (goal - *w) * quick;
            }
            *out = std::array::from_fn(|b| blend(h.thumb.iter().zip(*w).map(|(p, w)| (p[b], w))));
        }
        for (b, bone) in arm.thumb.iter().enumerate() {
            let q = blend(thumb.iter().zip(live.holds).map(|(t, share)| (t[b], share)));
            unsafe { pose.put(bone.slot, q, Some(bone.place), part) }
        }
        if side == carries {
            // The handheld seen from this hand.
            let turned = from(&r.hand, &at.0);
            let place = |p: V| {
                let d = sub(add(at.1, turn(&at.0, p)), r.wrist);
                r.hand.map(|axis| dot(axis, d))
            };
            unsafe { pose.put(rig.held[side].slot, quat(&turned), Some(place(times(ORIGIN, k))), part) }
        }
    }
    // SAFETY: the title's own routine on its own skeleton, as the job itself calls it.
    unsafe {
        let update: extern "win64" fn(usize) = std::mem::transmute(h.title_base() + UPDATE);
        update(rig.skel);
    }
}

unsafe extern "win64" fn job(a: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: the title's own job (through any other mod's hook) and its own arguments; it reads this too.
    let (skel, r) = unsafe {
        let skel = ((a + 0x30) as *const usize).read_unaligned();
        let f: unsafe extern "win64" fn(usize, usize, usize, usize) -> usize = std::mem::transmute(ORIGINAL.load(Ordering::Acquire));
        (skel, f(a, b, c, d))
    };
    if skel != 0
        && skel == SKEL.load(Ordering::Acquire)
        && let Some(h) = HOST.get()
        && let Some(rig) = lock(&RIG).clone().filter(|r| r.skel == skel)
    {
        let mut live = lock(&LIVE);
        let live = live.get_or_insert_with(Live::default);
        // SAFETY: the title has just posed this skeleton on this thread.
        if h.memory_ext().run_guarded(|| unsafe { lay(h, &rig, live) }).is_err() {
            SKEL.store(0, Ordering::Release);
        }
    }
    r
}

/// The title's own code at `at` begins like that, whatever hook another mod has there.
pub fn known(h: &Host, at: usize, want: &[u8]) -> bool {
    let mut b = vec![0u8; want.len()];
    let t = &h.raw().detours_more;
    // SAFETY: the host fills `b` with the title's own bytes.
    unsafe { (t.original_bytes)(t.ctx, h.title_base() + at, b.as_mut_ptr(), b.len()) && b == want }
}

/// Puts `to` (same signature) in front of the title's routine at `at`; `original` leads on to that one. Gives the hook.
pub fn detour(h: &Host, at: usize, to: usize, original: &'static AtomicUsize) -> Result<u64, String> {
    let at = h.title_base() + at;
    // Kerosene keeps a jump of its own in places (`jmp [rip]`, then where to), which the host can't move: the hook goes
    // where that one leads, so both run.
    let theirs = read::<14>(h, at).filter(|b| b[..6] == [0xFF, 0x25, 0, 0, 0, 0]);
    let desc = DetourDesc {
        size: DetourDesc::SIZE_V1_6,
        flags: 0,
        target: theirs.map_or(at, |b| usize::from_le_bytes(b[6..].try_into().unwrap())),
        expected: std::ptr::null(),
        expected_len: 0,
        detour: to,
        out_original: original.as_ptr(),
    };
    let mut handle = 0u64;
    let t = &h.raw().detours;
    // SAFETY: the caller's routine has the right signature; `original` is set before the detour goes live.
    let code = unsafe { (t.install)(t.ctx, &raw const desc, &raw mut handle) };
    if code == HOOK_OK { Ok(handle) } else { Err(format!("the hook was refused ({code})")) }
}

/// Takes a hook out, if there is one.
pub fn undo(h: &Host, hook: &AtomicU64) {
    let handle = hook.swap(0, Ordering::AcqRel);
    if handle != 0 {
        let t = &h.raw().detours;
        // SAFETY: our own handle.
        unsafe { (t.remove)(t.ctx, handle) };
    }
}

fn hook(h: &Host) -> Result<(), String> {
    if HOOK.load(Ordering::Acquire) != 0 {
        return Ok(());
    }
    let _ = HOST.set(*h);
    if !known(h, JOB, &JOB_BYTES) || !known(h, UPDATE, &UPDATE_BYTES) {
        return Err("not the game version it was made for".into());
    }
    HOOK.store(detour(h, JOB, job as *const () as usize, &ORIGINAL)?, Ordering::Release);
    Ok(())
}

/// Lets go at once and takes the hook out.
pub fn stop(h: &Host) {
    WANTED.store(false, Ordering::Relaxed);
    SKEL.store(0, Ordering::Release);
    undo(h, &HOOK);
}

/// The character, and how the handheld sits on it: now and in the next frame.
pub fn sits() -> Option<(usize, [(M, V); 2])> {
    *lock(&SITS)
}

pub fn read<const N: usize>(h: &Host, at: usize) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    (at != 0 && h.memory().read(at, &mut b)).then_some(b)
}
fn pointer(h: &Host, at: usize) -> Option<usize> {
    read::<8>(h, at).map(|b| u64::from_le_bytes(b) as usize).filter(|p| *p > 0xFFFF)
}

impl Rig {
    /// Learns the player's skeleton (script thread).
    fn read(h: &Host, ped: usize, skel: usize) -> Option<Self> {
        let u32_at = |at: usize| read::<4>(h, at).map(u32::from_le_bytes);
        let data = pointer(h, skel + 0x18)?;
        let (count, slots) = (u32_at(skel + 0x1D4)?, u32_at(skel + 0x1D8)? as i32);
        let bones = usize::from(u16::from_le_bytes(read::<2>(h, data + 0x6C)?));
        let table = u32_at(data + 0x18)? as usize;
        if !(1..=4096).contains(&slots) || !(100..=4096).contains(&bones) || !(1..=16384).contains(&table) || count > 8192 {
            return None;
        }
        let list = |at: usize, bytes: usize| {
            let mut b = vec![0u8; bytes];
            h.memory().read(at, &mut b).then_some(b)
        };
        let names = list(pointer(h, data + 0x20)?, table * 8)?;
        let rest = list(pointer(h, data + 0x28)?, bones * 0x50)?;
        let parents = list(pointer(h, data + 0x40)?, bones * 2)?;
        let where_ = list(pointer(h, skel)? + (2 * slots as usize + 1) * 48, bones * 2)?;
        let slot = |i: usize| Some(i16::from_le_bytes([where_[2 * i], where_[2 * i + 1]])).filter(|s| *s >= 0 && i32::from(*s) < slots).map(|s| s as usize);
        let index = |name: &str| {
            let want = joaat(name).to_le_bytes();
            names.chunks_exact(8).find(|c| c[..4] == want).map(|c| u32::from_le_bytes([c[4], c[5], c[6], c[7]]) as usize).filter(|i| *i < bones)
        };
        let bone = |name: &str| {
            let i = index(name)?;
            let f = |k: usize| f32::from_le_bytes(rest[i * 0x50 + 4 * k..][..4].try_into().unwrap());
            Some(Bone { slot: slot(i)?, turn: [f(0), f(1), f(2), f(3)], place: [f(4), f(5), f(6)] })
        };
        let size = 1.0 + f32::from_le_bytes(read::<4>(h, ped + SIZE)?);
        if !(0.7..1.3).contains(&size) {
            return None;
        }
        let above = |i: usize| Some(usize::from(u16::from_le_bytes([parents[2 * i], parents[2 * i + 1]]))).filter(|i| *i < bones);
        let palm = bone("skel_r_finger11")?.place[0];
        let numbers = HOLDS.iter().min_by(|a, b| (a.0 - palm).abs().total_cmp(&(b.0 - palm).abs())).map_or(&HOLDS[0].1, |h| &h.1);
        let arm = |left: bool| {
            let name = |what: &str| format!("{}_{what}", if left { "l" } else { "r" });
            let part = |what: &str| bone(&format!("skel_{}", name(what)));
            let own = |q: Q| if left { other_bone(q) } else { q };
            let bend = |a: f32| about([0.0, 0.0, -a]);
            let mut fingers = Vec::new();
            for f in 1..5 {
                for joint in 0..4 {
                    fingers.push(part(&format!("finger{f}{joint}"))?);
                }
            }
            let finger = |f: usize, a: &[f32]| [fingers[4 * f].turn, own(product(about([0.0, a[0], 0.0]), bend(a[1]))), own(bend(a[2])), own(bend(a[3]))];
            let thumb = [part("finger00")?, part("finger01")?, part("finger02")?];
            // The thumb's own turn at rest, as a right hand's.
            let first = own(thumb[0].turn);
            let hold = |(hands, right): (&[&[f32]; 2], &'static [u16])| {
                let n = hands[usize::from(left)];
                Hold {
                    at: [n[0], n[1], n[2]],
                    turn: [n[3], n[4], n[5], n[6]],
                    elbow: n[7],
                    fingers: (0..4).flat_map(|f| finger(f, &n[8 + 4 * f..])).collect(),
                    press: finger(0, &n[24..]).to_vec(),
                    thumb: n[HAND..].chunks_exact(5).map(|a| [own(product(first, about([a[0], a[1], a[2]]))), own(bend(a[3])), own(bend(a[4]))]).collect(),
                    keys: if left { LEFT_KEYS } else { right },
                }
            };
            let holds = numbers.iter().zip(RIGHT_KEYS).map(hold).collect();
            Some(Arm {
                left,
                base: slot(above(index(&format!("skel_{}", name("clavicle")))?)?)?,
                clavicle: part("clavicle")?,
                upper: part("upperarm")?,
                fore: part("forearm")?,
                hand: part("hand")?,
                wrist: ["wrist01", "wrist02", "wrist03"].map(|w| bone(&format!("rb_{}", name(w))).map(|b| b.slot)),
                fingers,
                thumb,
                holds,
            })
        };
        let arms = [arm(false)?, arm(true)?];
        // The neck starts where the arms do.
        let down: Vec<_> = std::iter::successors(index("skel_head"), |i| above(*i)).take(8).map_while(slot).collect();
        let neck = down.windows(2).find(|w| w[1] == arms[0].base).map(|w| [w[0], w[1]]);
        Some(Self { ped, skel, count, slots, size, head: bone("skel_head")?.slot, neck, arms, held: [bone("ph_r_hand")?, bone("ph_l_hand")?] })
    }
}

/// The world's way up in the character's space (script thread).
fn up(h: &Host, [a, b]: [u64; 2]) -> Option<V> {
    let height = |p: V| {
        let [x, y, z] = p.map(|v| u64::from(v.to_bits()));
        // SAFETY: called on the title's script thread; the arguments are plain values.
        unsafe { h.natives().call::<2>(OFFSET_IN_WORLD, &[a, b, x | y << 32, z]) }.map(|r| f32::from_bits(r[1] as u32))
    };
    let foot = height([0.0; 3])?;
    let up = [height([1.0, 0.0, 0.0])? - foot, height([0.0, 1.0, 0.0])? - foot, height([0.0, 0.0, 1.0])? - foot];
    (0.9..1.1).contains(&dot(up, up)).then(|| unit(up))
}

/// The script thread's side.
#[derive(Default)]
pub struct Grip {
    /// The character and skeleton in `RIG`.
    of: (usize, usize),
    /// Why it can't be done with this game or character; said once.
    off: bool,
}

impl Grip {
    /// Once per script tick; `on` = the handheld is out and in the hand of this character, `true` = in the
    /// left one. `able` = the character is well.
    pub fn tick(&mut self, h: &Host, on: Option<([u64; 2], bool)>, able: bool, at_once: bool) {
        AT_ONCE.store(at_once, Ordering::Relaxed);
        let held = on.is_some() && able && !self.off;
        if let Some((ped, left)) = on {
            LEFT.store(left, Ordering::Relaxed);
            for (to, x) in UP.iter().zip(up(h, ped).unwrap_or([0.0, 0.0, 1.0])) {
                to.store(x.to_bits(), Ordering::Relaxed);
            }
        }
        TICKED.store(now_ms(), Ordering::Relaxed);
        WANTED.store(held, Ordering::Relaxed);
        if !able {
            self.forget();
            return;
        }
        if !held {
            if self.of.1 != 0 && f32::from_bits(PART.load(Ordering::Relaxed)) <= 0.0 {
                self.forget();
            }
            return;
        }
        let now = pointer(h, h.title_base() + PLAYER).and_then(|ped| {
            let method = pointer(h, pointer(h, ped)? + SKELETON_OF)?;
            // SAFETY: the character's own method, which only hands out a pointer; under the host's guard.
            let skel = unsafe { h.memory().call_win64(method, &[ped as u64]) }.ok()? as usize;
            (skel > 0xFFFF).then_some((ped, skel))
        });
        let Some(now) = now else {
            self.forget();
            return;
        };
        if now == self.of {
            return;
        }
        self.forget();
        let rig = hook(h).and_then(|()| Rig::read(h, now.0, now.1).ok_or_else(|| "an unknown skeleton".into()));
        match rig {
            Ok(rig) => {
                h.log(LogLevel::Info, &format!("hands: ready, size {:.3}, {} bones", rig.size, rig.count));
                *lock(&RIG) = Some(Arc::new(rig));
                self.of = now;
                WANTED.store(true, Ordering::Relaxed);
                SKEL.store(now.1, Ordering::Release);
            }
            Err(why) => {
                self.off = true;
                WANTED.store(false, Ordering::Relaxed);
                h.log(LogLevel::Warn, &format!("hands: the game's own pose stays, {why}"));
            }
        }
    }

    /// Lets go of the skeleton at once.
    pub fn forget(&mut self) {
        if self.of.1 == 0 {
            return;
        }
        SKEL.store(0, Ordering::Release);
        self.of = (0, 0);
        *lock(&LIVE) = None;
        *lock(&SITS) = None;
        PART.store(0, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: V, b: V, by: f32) -> bool {
        dot(sub(a, b), sub(a, b)).sqrt() < by
    }

    fn arm(left: bool) -> Arm {
        let z = if left { -1.0 } else { 1.0 };
        let own = |q: Q| if left { other_bone(q) } else { q };
        let bone = |turn: Q, place: V| Bone { slot: 0, turn, place };
        Arm {
            left,
            base: 0,
            clavicle: bone(own(whole([0.13, 0.75, -0.26, 0.6])), [-0.038, 0.063, -0.023 * z]),
            upper: bone([0.0, 0.0, 0.0, 1.0], [0.166, 0.0, 0.0]),
            fore: bone([0.0, 0.0, 0.0, 1.0], [0.2995, 0.0, 0.0]),
            hand: bone([0.0, 0.0, 0.0, 1.0], [0.2588, 0.0, 0.0]),
            wrist: [None; 3],
            fingers: Vec::new(),
            thumb: [Bone::default(); 3],
            holds: Vec::new(),
        }
    }

    fn grasp() -> Grasp {
        ([0.08, 0.03, -0.128], matrix(whole([0.6, -0.3, 0.2, 0.7])), 0.35)
    }

    #[test]
    fn the_hand_arrives_where_the_grip_wants_it() {
        for left in [false, true] {
            let a = arm(left);
            let base = (matrix(whole([0.1, 0.2, 0.68, 0.7])), [-0.05, 0.36, 0.29]);
            let shoulder = a.shoulder(&base).1;
            // Somewhere within reach, turned a little.
            let toy = (matrix(whole([-0.3, 0.05, 0.02, 0.95])), add(shoulder, [if left { 0.15 } else { -0.15 }, 0.33, -0.05]));
            let r = a.lead(&base, &toy, &grasp());
            let side = if left { mirrored(grasp().0) } else { grasp().0 };
            assert!(near(r.wrist, add(toy.1, turn(&toy.0, side)), 1e-4), "{left}: {:?}", r.wrist);
            for m in [r.upper, r.fore, r.hand] {
                assert!(near(cross(m[0], m[1]), m[2], 1e-4), "{left}: not a turn");
            }
            // The elbow bends the way elbows do: about its own z, forwards.
            let bend = from(&r.upper, &r.fore);
            assert!(bend[0][1] > 0.1 && bend[0][2].abs() < 1e-4, "{left}: {bend:?}");
        }
    }

    #[test]
    fn a_shifted_bone_goes_where_it_is_told() {
        // Two bones' own places, a spare one, and the same two in the character's space: the second hangs on the first.
        let neck = whole([0.2, -0.5, 0.1, 0.7]);
        let mut list = [[0.0f32; 12]; 5];
        list[1] = [0.0, 0.0, 0.0, 1.0, 0.1, 0.02, -0.03, 7.0, 1.0, 1.0, 1.0, 7.0];
        list[3][..7].copy_from_slice(&[neck[0], neck[1], neck[2], neck[3], 0.0, 0.05, 0.6]);
        let place = |l: &[[f32; 12]; 5]| turn(&matrix(neck), [l[1][4], l[1][5], l[1][6]]);
        let (was, by) = (list, [0.01, -0.14, 0.09]);
        // SAFETY: the list above, with both slots in it.
        unsafe { Pose { at: list.as_mut_ptr() as usize, slots: 2 }.shift([1, 0], by) };
        assert!(near(place(&list), add(place(&was), by), 1e-6), "{:?}", list[1]);
        assert!((0..5).all(|i| (0..12).all(|j| list[i][j] == was[i][j] || (i == 1 && (4..7).contains(&j)))));
    }

    #[test]
    fn the_left_hand_is_the_right_one_in_a_mirror() {
        let toy = (matrix(whole([-0.3, 0.0, 0.0, 0.95])), [0.0, 0.7, 0.2]);
        let hands = [false, true].map(|left| {
            let a = arm(left);
            let base = (matrix([0.0, 0.0, 0.0, 1.0]), [0.0, 0.36, 0.29]);
            a.lead(&base, &toy, &grasp()).hand
        });
        assert!(near(hands[0][0], mirrored(hands[1][0]), 1e-4) && near(hands[0][1], mirrored(hands[1][1]), 1e-4));
    }

    #[test]
    fn the_game_boy_is_level_on_a_leaning_bike() {
        let ahead = [0.6, 0.8];
        let straight = held_level(ahead, [0.0, 0.0, 1.0]);
        assert!(near(straight[0], [0.8, -0.6, 0.0], 1e-6) && straight[1][2] < -0.5 && straight[2][2] > 0.5);
        for up in [[0.1, 0.0, 1.0], [-0.2, 0.1, 0.9], [0.0, 0.3, 1.0]].map(unit) {
            let toy = held_level(ahead, up);
            assert!(dot(toy[0], up).abs() < 1e-5, "{up:?}: not level");
            assert!(near(toy[1], straight[1], 1e-6) && near(cross(toy[0], toy[1]), toy[2], 1e-5), "{up:?}: turned away");
        }
        // Upside down it stays with the hands.
        assert!(dot(held_level(ahead, [0.0, 0.0, -1.0])[0], straight[0]) > 0.8);
    }

    #[test]
    fn turns_come_back_from_matrices() {
        for q in [[0.1, 0.2, 0.3, 0.9], [0.9, 0.1, -0.2, 0.05], [0.0, 0.95, 0.1, -0.1], [0.1, -0.1, 0.99, 0.0]] {
            let q = whole(q);
            let r = quat(&matrix(q));
            assert!((0..4).map(|i| q[i] * r[i]).sum::<f32>().abs() > 0.9999, "{q:?} {r:?}");
        }
        assert_eq!(joaat("skel_r_hand"), joaat("SKEL_R_Hand"));
    }

    #[test]
    fn every_hold_is_complete() {
        for (palm, holds) in &HOLDS {
            assert!((0.04..0.1).contains(palm));
            for (hands, right) in holds.iter().zip(RIGHT_KEYS) {
                for (hand, keys) in hands.iter().zip([right, LEFT_KEYS]) {
                    assert!(hand.len() == HAND + 5 * (1 + keys.len()) && keys.len() < POSES && hand.iter().all(|x| x.is_finite()));
                    assert!((hand[3..7].iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-3);
                }
            }
        }
    }

    #[test]
    fn a_finger_is_on_every_button() {
        for pad in Pad::ALL {
            let hold = hold_for(pad);
            let shoulders = if hold == hold_for(Pad::Shoulders) { emu::L2 | emu::R2 } else { 0 };
            let on = RIGHT_KEYS[hold].iter().chain(LEFT_KEYS).fold(shoulders, |all, k| all | k);
            assert_eq!(pad.keys() & !on, 0, "{pad:?}");
        }
    }

    #[test]
    fn halfway_between_two_holds_is_in_the_middle() {
        let hold = |x: f32, turn: Q| Hold { at: [x, 0.0, 0.0], turn, elbow: x, fingers: Vec::new(), press: Vec::new(), thumb: Vec::new(), keys: &[] };
        let q = |a: f32| about([0.0, 0.0, a]);
        // The same turn has two signs.
        let a = Arm { holds: vec![hold(1.0, q(0.2)), hold(5.0, q(1.0)), hold(3.0, q(0.6).map(|x| -x))], ..arm(false) };
        let (at, turned, elbow) = a.grasp(&[0.5, 0.0, 0.5]);
        assert!(near(at, [2.0, 0.0, 0.0], 1e-5) && (elbow - 2.0).abs() < 1e-5 && near(turned[0], [0.4f32.cos(), 0.4f32.sin(), 0.0], 1e-4), "{at:?} {turned:?}");
    }

    #[test]
    fn the_handheld_is_shown_where_the_camera_was_told() {
        let aim = |x: f32| ([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], [x, 0.0, 0.0]);
        let (mut toy, mut told) = (Toy::default(), None);
        for frame in 1..20u32 {
            // Now and then the title makes two poses for one picture.
            for pose in 0..1 + frame % 3 / 2 {
                let shown = toy.show(aim(frame as f32 + 0.1 * pose as f32), Some(frame));
                assert!(told.is_none_or(|t| t == shown), "{frame}");
            }
            told = toy.next;
            assert_eq!(told.map(|t| t.1[0].floor()), Some(frame as f32));
        }
        // Without the camera's hook there is nobody to tell.
        assert!((0..5).all(|x| toy.show(aim(x as f32), None) == aim(x as f32)));
    }
}
