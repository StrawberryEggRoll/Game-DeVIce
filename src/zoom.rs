//! The look at the Game Boy: a camera that hangs on the handheld itself, straight in front of its face, so
//! the handheld is square and in the middle of the screen however close the view is and however the
//! character breathes or moves.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use pengvin_mod::{Host, LogLevel};

use crate::glass::LCD;
use crate::phoneswap::LENS_TOP;
use crate::steady;

const CREATE_CAMERA_WITH_PARAMS: u64 = 0xD81D_29F4_6746_6460;
const DOES_CAM_EXIST: u64 = 0x89B0_28FB_EAC5_2BA8;
const DESTROY_CAM: u64 = 0x2802_AEBA_B198_1F49;
const ATTACH_CAM_TO_ENTITY: u64 = 0x904F_5A6D_023F_2080;
const POINT_CAM_AT_ENTITY: u64 = 0xF8B2_C59E_03D7_9819;
const SET_CAM_FOV: u64 = 0x7726_2BD6_D899_91A6;
const SET_CAM_NEAR_CLIP: u64 = 0x8D59_EC9B_56DB_FD7D;
const SET_CAM_FOCUS_DISTANCE: u64 = 0xE48A_98CD_EE0C_D449;
const DRAW_LIGHT_WITH_RANGE: u64 = 0xF206_D80B_2D26_1FB3;
const RENDER_SCRIPT_CAMS: u64 = 0x1B6B_D1B0_CCD7_EE98;
const OFFSET_IN_WORLD: u64 = 0x4F1E_D7B7_E766_0CD7;
const GAMEPLAY_CAM_COORD: u64 = 0xF467_A691_A6AC_DFDF;
const ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const DEFAULT_SCRIPTED_CAMERA: u64 = 0x0192_86A9;

pub const MIN: f32 = 1.0;
pub const MAX: f32 = 7.0;
/// What the zoom button steps through, and what the steps are called.
pub const STEPS: [f32; 5] = [1.0, 1.5, 2.1, 3.2, 6.6];
pub const NAMES: [&str; 5] = ["Natural", "Closer", "Whole Game Boy", "Screen and buttons", "Screen only"];
/// The step that shows all of the handheld as large as it fits. Over the pause menu the painted one is that large at this zoom.
pub const WHOLE: f32 = STEPS[2];
/// What the zoom button steps through over the pause menu.
pub const FLAT_STEPS: [f32; 7] = [1.0, 1.5, WHOLE, 2.6, 3.2, 4.6, 6.6];
/// The view angle at a zoom of 1 (degrees, the game's own when it looks at a phone).
const VIEW: f32 = 51.0;
/// The Game Boy's front in the phone model's space (metres), and how far in front of it the camera is.
const FRONT: [f32; 3] = [0.0, -0.0137, 0.0075];
const FAR: f32 = 0.32;
/// The title's cameras take no view angle below 0.2 (degrees here): from there on the camera moves closer.
const LEAST_VIEW: f32 = 11.6;
/// Nothing farther than this in front of the handheld is drawn (metres): thumbs and sleeves are, the character's head isn't.
const IN_FRONT: f32 = 0.12;
/// The LCD's upper edge and its middle, above the Game Boy's middle (metres), and the margin around it.
pub const LCD_TOP: f32 = crate::body::L / 2.0 - LENS_TOP - LCD[1];
const LCD_MIDDLE: f32 = LCD_TOP - LCD[3] / 2.0;
const MARGIN: f32 = 0.0006;
/// How quickly a zoom step is taken (seconds).
const QUICK: f32 = 0.09;
/// Where a character's head is above its middle, and how near the game's own camera is to it when it looks at a phone: 1.3
/// down to 0.4 (metres). Behind the character it is 1.9 and more away.
const HEAD: f32 = 0.62;
const NEAR: f32 = 1.5;

pub struct Zoom {
    id: Option<u64>,
    on: bool,
    /// The zoom shown now, on its way to the wanted one.
    now: f32,
    last: Instant,
    /// How strong the lamp is.
    lamp: f32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self { id: None, on: false, now: 1.0, last: Instant::now(), lamp: 0.0 }
    }
}

fn call<const N: usize>(h: &Host, hash: u64, args: &[u64]) -> Option<[u64; N]> {
    // SAFETY: only called on the title's script thread; the arguments are plain values.
    unsafe { h.natives().call::<N>(hash, args) }
}

fn pack(p: [f32; 3]) -> [u64; 2] {
    [u64::from(p[0].to_bits()) | u64::from(p[1].to_bits()) << 32, u64::from(p[2].to_bits())]
}

/// The view angle (degrees) that shows things `zoom` times as large as `fov` does.
fn narrow(fov: f32, zoom: f32) -> f32 {
    2.0 * ((fov.to_radians() / 2.0).tan() / zoom).atan().to_degrees()
}

/// What is seen at `zoom`, in metres on the handheld: half the view's height, and how far above the
/// handheld's middle its middle is. That is 0 while all of the handheld fits; closer, the LCD stays in view
/// with as much of the buttons below it as fits.
pub fn view(zoom: f32) -> (f32, f32) {
    let half = FAR * (VIEW.to_radians() / 2.0).tan() / zoom;
    (half, (LCD_TOP + MARGIN - half).clamp(0.0, LCD_MIDDLE))
}

/// The camera for `zoom`: its view angle (degrees) and how far in front of the handheld it is.
fn camera(zoom: f32) -> (f32, f32) {
    let angle = narrow(VIEW, zoom).max(LEAST_VIEW);
    (angle, view(zoom).0 / (angle.to_radians() / 2.0).tan())
}

/// The game's own camera is at the character's head: it looks at the phone (or it is always there, in first person).
pub fn at_head(h: &Host, ped: [u64; 2]) -> bool {
    let place = |r: [u64; 2]| [f32::from_bits(r[0] as u32), f32::from_bits((r[0] >> 32) as u32), f32::from_bits(r[1] as u32)];
    let (Some(cam), Some(ped)) = (call::<2>(h, GAMEPLAY_CAM_COORD, &[]), call::<2>(h, ENTITY_COORDS, &[ped[0], ped[1], 0])) else { return true };
    let ([a, b, c], [x, y, z]) = (place(cam), place(ped));
    (a - x).hypot(b - y).hypot(c - z - HEAD) < NEAR
}

/// The next step after `zoom`.
pub fn next(zoom: f32) -> f32 {
    next_of(&STEPS, zoom)
}

/// The same among other steps.
pub fn next_of(steps: &[f32], zoom: f32) -> f32 {
    steps.iter().copied().find(|z| *z > zoom * 1.03).unwrap_or(steps[0])
}

/// The light over the character's shoulder that shows hands and buttons: its place seen from the handheld
/// (metres), its colour and how far it reaches.
const LAMP: [f32; 3] = [0.08, -0.34, 0.26];
const LAMP_COLOUR: [u64; 3] = [255, 240, 224];
const LAMP_REACH: f32 = 1.2;
/// Its strength where the scene can't be metered.
const LAMP_PLAIN: f32 = 20.0;
/// How much a lamp of strength 1 adds to the picture's mean light, at most (0.62 in the open).
const LAMP_ADDS: f32 = 0.85;
/// The title's auto exposure (build 1.0.2.1): stops, the picture's mean light, and the light it exposes for
/// (stops and that one always go together).
const STOPS: usize = 0x0765_980C;
const MEAN_LIGHT: usize = 0x0765_9814;
const EXPOSED_FOR: usize = 0x0765_995C;

/// How many lights are in the title's list for the next picture. It empties the list once per frame: before this mod's tick,
/// but every few seconds only after it.
const LIGHTS: usize = 0x088C_D814;

/// The lamp as it was drawn last: the call, how many lights there were with it, and in which frame.
static LAMP_NOW: Mutex<Option<([u64; 7], u32, u32)>> = Mutex::new(None);
static FRAME: AtomicU32 = AtomicU32::new(0);

fn lights(h: &Host) -> u32 {
    let (base, mut b) = (h.title_base(), [0u8; 4]);
    if base != 0 && h.memory().read(base + LIGHTS, &mut b) { u32::from_le_bytes(b) } else { 0 }
}

/// Before every script of a frame, on the title's script thread: draws the lamp again where the title has just thrown it away
/// with the last picture's lights. `true` = that may still happen in this frame.
pub fn watch(h: &Host, frame: u32) -> bool {
    FRAME.store(frame, Ordering::Relaxed);
    let mut now = LAMP_NOW.lock().unwrap_or_else(|e| e.into_inner());
    let Some((lamp, with, drawn)) = now.as_mut() else { return false };
    let there = lights(h) >= *with;
    if *drawn == frame && !there {
        call::<1>(h, DRAW_LIGHT_WITH_RANGE, lamp);
        *with = lights(h);
        return false;
    }
    there
}

/// The mean light of the title's picture.
fn mean_light(h: &Host) -> Option<f32> {
    let base = h.title_base();
    let get = |at: usize| {
        let mut b = [0u8; 4];
        (base != 0 && h.memory().read(base + at, &mut b)).then(|| f32::from_le_bytes(b)).filter(|v| v.is_finite())
    };
    let (stops, mean, light) = (get(STOPS)?, get(MEAN_LIGHT)?, get(EXPOSED_FOR)?);
    ((5.0..25.0).contains(&(stops.exp2() * light)) && (1e-3..1e7).contains(&mean)).then_some(mean)
}

/// How strong the lamp has to be in a scene of this mean light (without it): much stronger than the night,
/// hardly there by day.
fn lamp(scene: f32) -> f32 {
    22.0 * (scene.max(0.8) / 1.2).powf(0.55)
}

impl Zoom {
    /// Once per tick; `held` = the handheld's entity while it is to be looked at, `now` = this camera can take over from the
    /// game's own. Both ways it is a cut: a glide would go through the character's head.
    pub fn tick(&mut self, h: &Host, held: Option<[u64; 2]>, zoom: f32, now: bool) {
        let seconds = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();
        let Some([a, b]) = held else {
            self.stop(h);
            return;
        };
        self.now = if self.on { self.now + (zoom - self.now) * (1.0 - (-seconds / QUICK).exp()) } else { zoom };
        let f = |v: f32| u64::from(v.to_bits());
        let (angle, far) = camera(self.now);
        let up = FRONT[2] + view(self.now).1;
        let exists = |id: u64| call::<1>(h, DOES_CAM_EXIST, &[id]).is_some_and(|r| r[0] & 0xff != 0);
        if !self.id.is_some_and(exists) {
            // Where it will hang: the title's cameras start from a place in the world.
            let [xy, z] = pack([FRONT[0], FRONT[1] - far, up]);
            let Some([xy, z]) = call::<2>(h, OFFSET_IN_WORLD, &[a, b, xy, z]) else { return };
            self.id = call::<1>(h, CREATE_CAMERA_WITH_PARAMS, &[DEFAULT_SCRIPTED_CAMERA, xy, z & 0xffff_ffff, 0, 0, f(angle), 1, 2])
                .map(|r| r[0] & 0xffff_ffff)
                .filter(|&id| exists(id));
        }
        let Some(id) = self.id else { return };
        let (eye, front) = ([FRONT[0], FRONT[1] - far, up], [FRONT[0], FRONT[1], up]);
        let ([ex, ez], [ax, az]) = (pack(eye), pack(front));
        call::<1>(h, ATTACH_CAM_TO_ENTITY, &[id, a, b, ex, ez, 1]);
        call::<1>(h, POINT_CAM_AT_ENTITY, &[id, a, b, ax, az, 1]);
        call::<1>(h, SET_CAM_FOV, &[id, f(angle)]);
        call::<1>(h, SET_CAM_NEAR_CLIP, &[id, f(far - IN_FRONT)]);
        // Sharp where the handheld is, not where the floor behind it is.
        call::<1>(h, SET_CAM_FOCUS_DISTANCE, &[id, f(far)]);
        self.light(h, [a, b], seconds);
        if !self.on && now {
            self.on = true;
            call::<1>(h, RENDER_SCRIPT_CAMS, &[1, 0, 0, 1, 0, 0]);
            h.log(LogLevel::Info, &format!("zoom: on, {zoom:.1}"));
        }
        steady::hang(h, self.on.then_some(([a, b], eye, front)));
    }

    /// The lamp, which lasts for one frame.
    fn light(&mut self, h: &Host, [a, b]: [u64; 2], seconds: f32) {
        let want = mean_light(h).map_or(LAMP_PLAIN, |m| lamp(m - self.lamp * LAMP_ADDS));
        self.lamp = if self.on { self.lamp + (want - self.lamp) * (1.0 - (-seconds / 0.6).exp()) } else { want };
        let f = |v: f32| u64::from(v.to_bits());
        let [xy, z] = pack(LAMP);
        let Some([xy, z]) = call::<2>(h, OFFSET_IN_WORLD, &[a, b, xy, z]) else { return };
        let [red, green, blue] = LAMP_COLOUR;
        let lamp = [xy, z & 0xffff_ffff, red, green, blue, f(LAMP_REACH), f(self.lamp)];
        call::<1>(h, DRAW_LIGHT_WITH_RANGE, &lamp);
        *LAMP_NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some((lamp, lights(h), FRAME.load(Ordering::Relaxed)));
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The zoom that is shown now.
    pub fn shown(&self) -> f32 {
        self.now
    }

    /// Back to the game's own camera.
    pub fn stop(&mut self, h: &Host) {
        *LAMP_NOW.lock().unwrap_or_else(|e| e.into_inner()) = None;
        steady::hang(h, None);
        let on = std::mem::take(&mut self.on);
        if on {
            call::<1>(h, RENDER_SCRIPT_CAMS, &[0, 0, 0, 1, 0, 0]);
            h.log(LogLevel::Info, "zoom: off");
        }
        if let Some(id) = self.id.take() {
            call::<1>(h, DESTROY_CAM, &[id, 0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lamp_outshines_the_night_and_not_the_day() {
        let share = |scene: f32| lamp(scene) * 0.62 / (scene + lamp(scene) * 0.62);
        assert!(share(1.2) > 0.85 && share(4000.0) < 0.3 && lamp(0.0) > 10.0);
        assert!((0..60).all(|i| lamp(1.2f32.powi(i)) <= lamp(1.2f32.powi(i + 1))));
    }

    #[test]
    fn twice_the_zoom_is_half_the_width() {
        assert!((narrow(50.0, 1.0) - 50.0).abs() < 1e-3);
        let t = |a: f32| (a.to_radians() / 2.0).tan();
        assert!((t(narrow(50.0, 2.0)) * 2.0 - t(50.0)).abs() < 1e-4);
    }

    #[test]
    fn the_camera_comes_closer_only_where_the_title_stops_narrowing() {
        for i in 0..=60 {
            let z = MIN + (MAX - MIN) * i as f32 / 60.0;
            let (angle, far) = camera(z);
            assert!(angle >= LEAST_VIEW && far > IN_FRONT + 0.09 && far <= FAR + 1e-5);
            assert!(angle > LEAST_VIEW + 0.01 || far < FAR, "{z}");
            assert!(((angle.to_radians() / 2.0).tan() * far - view(z).0).abs() < 1e-5);
        }
        assert!((camera(2.0).1 - FAR).abs() < 1e-5);
    }

    #[test]
    fn the_button_goes_round_the_steps() {
        let mut z = STEPS[0];
        for want in STEPS.into_iter().skip(1).chain([STEPS[0]]) {
            z = next(z);
            assert!((z - want).abs() < 1e-6);
        }
        assert!((next(1.8) - 2.1).abs() < 1e-6 && (next(MAX) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_whole_handheld_or_the_whole_lcd_is_in_view() {
        for z in STEPS {
            let (half, up) = view(z);
            if z <= 2.1 {
                assert!(up == 0.0 && half > crate::body::L / 2.0, "{z}: {half}");
            }
            assert!(up + half > LCD_TOP && up - half < LCD_TOP - LCD[3], "{z}: {half} {up}");
        }
        // The step with the buttons: the D-pad and A / B too.
        let (half, up) = view(STEPS[3]);
        assert!(up - half < -0.0325);
    }
}
