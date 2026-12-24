//! The handheld over the pause menu, where there is no phone to hold: the same model and textures as in the
//! player's hands, painted here into a picture once it is wanted, with the LCD's picture on top. A button
//! that goes down only changes its own spot of the picture.

use std::ops::Range;
use std::thread::JoinHandle;

#[cfg(not(windows))]
use pengvin_mod::overlay::{MeshVertex, Overlay};

#[cfg(windows)]
#[path = "windows_render.rs"]
mod windows_render;
#[cfg(windows)]
pub use windows_render::Handheld;
#[cfg(windows)]
#[path = "windows/buttons.rs"]
pub(crate) mod buttons;

use crate::app::App;
use crate::body::{self, Mesh, Pad};
use crate::grip::{V, cross, dot, unit};
use crate::phoneswap::{LENS_H, LENS_TOP, LENS_W, LENS_X};
use crate::screen::{self, Lcd};
use crate::{art, emu, glass};

/// From the eye to the front in metres, and how far the handheld leans back.
const FAR: f32 = 0.42;
const LEAN: f32 = 0.09;
/// Samples per pixel, each way.
const FINE: usize = 2;
/// How far the round buttons go down, the pills, and the pad's ends.
const DEEP: [f32; 3] = [0.0013, 0.0005, 0.0011];
/// Room around the handheld for its shadow, as a share of its length.
const ROOM: f32 = 0.05;

/// The keys that move together, their middle on the front and their half size: the pad, the pills, the round buttons.
fn controls(pad: Pad) -> Vec<(u16, [f32; 2], [f32; 2])> {
    let mut all = vec![
        (emu::UP | emu::DOWN | emu::LEFT | emu::RIGHT, body::PAD, [body::PAD_SIZE[0]; 2]),
        (emu::SELECT, body::SELECT, body::PILL),
        (emu::START, body::START, body::PILL),
    ];
    all.extend(pad.rounds().iter().map(|b| (b.key, b.at, [b.r; 2])));
    all
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// Rises from 0 at `a` to 1 at `b`.
fn soft(a: f32, b: f32, x: f32) -> f32 {
    let k = ((x - a) / (b - a)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// The four texels around a spot of a picture with `N` bytes each, 0 to 1.
pub(crate) fn texel<const N: usize>(t: &[u8], (w, h): (usize, usize), [u, v]: [f32; 2]) -> [f32; N] {
    let (x, y) = ((u * w as f32 - 0.5).clamp(0.0, w as f32 - 1.0), (v * h as f32 - 0.5).clamp(0.0, h as f32 - 1.0));
    let (i, j) = ((x as usize).min(w - 2), (y as usize).min(h - 2));
    let (fx, fy) = (x - i as f32, y - j as f32);
    let at = |i: usize, j: usize, k: usize| f32::from(t[(j * w + i) * N + k]);
    std::array::from_fn(|k| mix(mix(at(i, j, k), at(i + 1, j, k), fx), mix(at(i, j + 1, k), at(i + 1, j + 1, k), fx), fy) / 255.0)
}

/// The picture's size and how the model lies on it.
#[derive(Clone, Copy, PartialEq)]
struct View {
    w: usize,
    h: usize,
    /// Pixels per metre at the front's middle.
    scale: f32,
}

impl View {
    /// With a handheld `tall` pixels long.
    fn new(tall: f32) -> Self {
        let scale = tall / body::L;
        let side = |m: f32| ((m + body::L * ROOM * 2.0) * scale).ceil() as usize;
        Self { w: side(body::W), h: side(body::L), scale }
    }

    /// Where a place on the model is: the pixel, and how much nearer than `FAR` it looks.
    fn spot(&self, [x, y, z]: V) -> V {
        // The Windows HUD and fallback phone image use a front projection.
        if cfg!(windows) {
            return [self.w as f32 / 2.0 + x * self.scale, self.h as f32 / 2.0 - z * self.scale, 1.0 - y];
        }
        let (s, c) = LEAN.sin_cos();
        let (y, z) = (y * c + z * s, z * c - y * s);
        let k = FAR / (FAR + y);
        [self.w as f32 / 2.0 + x * k * self.scale, self.h as f32 / 2.0 - z * k * self.scale, k]
    }

    /// A control's part of the picture: left, top, width, height.
    fn part(&self, at: [f32; 2], half: [f32; 2]) -> [usize; 4] {
        let edge = 0.0012;
        let [x0, y0, _] = self.spot([at[0] - half[0] - edge, 0.0, at[1] + half[1] + edge]);
        let [x1, y1, _] = self.spot([at[0] + half[0] + edge, 0.0, at[1] - half[1] - edge]);
        [x0 as usize, y0 as usize, (x1 - x0) as usize, (y1 - y0) as usize]
    }
}

/// What is to be painted: how large, the shell's colour and the buttons.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    view: View,
    shell: u32,
    pad: Pad,
}

/// The model in one pose, ready to be painted.
struct Scene {
    view: View,
    pad: Pad,
    #[cfg(windows)]
    attached: bool,
    mesh: Mesh,
    /// Per vertex: its place on the picture, and how far down its button is (0 to 1).
    spots: Vec<(V, f32)>,
    shell: Vec<u8>,
    lens: Vec<u8>,
}

/// What a sample shows: nearness, triangle, and the shares of its second and third corner.
type Hit = (f32, u32, f32, f32);

impl Scene {
    fn new(Look { view, shell, pad }: Look) -> Self {
        let mut scene = Self {
            view, pad,
            #[cfg(windows)]
            attached: false,
            mesh: Mesh::default(), spots: Vec::new(), shell: art::body(shell).rgba, lens: glass::lens()
        };
        scene.press(0);
        scene
    }

    /// Puts these keys down.
    fn press(&mut self, keys: u16) {
        self.mesh = body::build(0, self.pad);
        self.spots.clear();
        pose(&mut self.mesh, self.pad, keys, |p, down| self.spots.push((self.view.spot(p), down)));
    }
}

/// Apply the same key travel and D-pad tilt to the in-hand and preview meshes.
pub(crate) fn pose(mesh: &mut Mesh, pad: Pad, keys: u16, mut record: impl FnMut(V, f32)) {
    let controls = controls(pad);
    for v in &mut mesh.v {
        let mut down = 0.0;
        for (i, (bits, at, half)) in controls.iter().enumerate() {
            let off = [v.p[0] - at[0], v.p[2] - at[1]];
            if keys & bits == 0 || v.p[1] >= 0.0 || off[0].abs() > half[0] * 1.05 || off[1].abs() > half[1] * 1.05 {
                continue;
            }
            if i > 0 {
                down = 1.0;
                v.p[1] += DEEP[usize::from(i < 3)];
                continue;
            }
            let way = |more: u16, less: u16| f32::from(i8::from(keys & more != 0) - i8::from(keys & less != 0));
            let tilt = [way(emu::RIGHT, emu::LEFT) / half[0], way(emu::UP, emu::DOWN) / half[1]];
            down = tilt[0] * off[0] + tilt[1] * off[1];
            v.p[1] += DEEP[2] * down;
            let n = v.n;
            v.n = unit([n[0] - DEEP[2] * tilt[0] * n[1], n[1], n[2] - DEEP[2] * tilt[1] * n[1]]);
        }
        record(v.p, down);
    }
}

impl Scene {
    /// The colours of a part of the picture, each with its alpha.
    fn paint(&self, [left, top, w, h]: [usize; 4]) -> Vec<u8> {
        let mut near: Vec<Hit> = vec![(0.0, 0, 0.0, 0.0); w * h * FINE * FINE];
        for (i, t) in self.mesh.t.iter().enumerate() {
            let corner = |k: usize| {
                let [x, y, d] = self.spots[t[k] as usize].0;
                [(x - left as f32) * FINE as f32, (y - top as f32) * FINE as f32, d]
            };
            fill([corner(0), corner(1), corner(2)], i as u32, (w * FINE, h * FINE), &mut near);
        }
        let mut out = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0f32; 4];
                for s in 0..FINE * FINE {
                    let hit = near[(y * FINE + s / FINE) * w * FINE + x * FINE + s % FINE];
                    if hit.0 > 0.0 {
                        let c = self.colour(hit);
                        (0..3).for_each(|k| sum[k] += c[k]);
                        sum[3] += 1.0;
                    }
                }
                let n = sum[3].max(1.0);
                out.extend([0, 1, 2].map(|k| ((sum[k] / n).min(1.0).sqrt() * 255.0 + 0.5) as u8));
                out.push((sum[3] * 255.0 / (FINE * FINE) as f32) as u8);
            }
        }
        out
    }

    /// The light that comes from a spot of the model.
    fn colour(&self, (near, t, k1, k2): Hit) -> V {
        let i = self.mesh.t[t as usize].map(|i| i as usize);
        // Shares on the model itself, not on the picture.
        let mut share = [1.0 - k1 - k2, k1, k2];
        if !cfg!(windows) {
            share = std::array::from_fn(|a| share[a] * self.spots[i[a]].0[2] / near);
        }
        let v = i.map(|i| &self.mesh.v[i]);
        let blend = |f: &dyn Fn(usize) -> f32| (0..3).map(|k| f(k) * share[k]).sum::<f32>();
        let of = |f: &dyn Fn(usize) -> V| -> V { std::array::from_fn(|a| blend(&|k| f(k)[a])) };
        let (p, n) = (of(&|k| v[k].p), unit(of(&|k| v[k].n)));
        let along = of(&|k| [v[k].t[0], v[k].t[1], v[k].t[2]]);
        let uv = [blend(&|k| v[k].uv[0]), blend(&|k| v[k].uv[1])];
        let down = blend(&|k| self.spots[i[k]].1).max(0.0);

        const SIDE: (usize, usize) = (art::SIDE, art::SIDE);
        let base: [f32; 4] = texel(&self.shell, SIDE, uv);
        let mut c = [base[0], base[1], base[2]];
        // The lens is what isn't shell above the controls. Its print is finer than the shell's texture.
        let (x, y) = ((p[0] - LENS_X) / LENS_W + 0.5, (body::L / 2.0 - LENS_TOP - p[2]) / LENS_H);
        let face = p[1].abs() < 0.00004 && p[2] > body::PAD[1] + 0.012;
        let glassy = if face { 1.0 - ((art::shell_share(uv) - 0.5) * 2.5 + 0.5).clamp(0.0, 1.0) } else { 0.0 };
        if glassy > 0.0 && (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
            let print: [f32; 4] = texel(&self.lens, (glass::W, glass::H), [x, y]);
            c = std::array::from_fn(|k| mix(c[k], print[k], glassy));
        }
        // A little lighter while it is down, as there is no thumb to show it.
        let c = c.map(|v| v * v * (1.0 + 2.6 * down));

        // The texture's own bumps.
        let side = f32::copysign(1.0, blend(&|k| v[k].t[3]));
        let up = cross(n, along).map(|a| -a * side);
        let bump: [f32; 3] = texel(art::normals(), SIDE, uv);
        let bump = bump.map(|b| b * 2.0 - 1.0);
        let n = unit(std::array::from_fn(|a| along[a] * bump[0] + up[a] * bump[1] + n[a] * bump[2]));
        let [rough] = texel::<1>(art::roughness(), SIDE, uv);
        let rough = mix(rough.clamp(0.2, 1.0), 0.16 + rough * 0.3, glassy);

        // The eye, in the model's space.
        let (s, cos) = LEAN.sin_cos();
        let eye = unit([-p[0], -FAR * cos - p[1], -FAR * s - p[2]]);
        // Light from above, softly from the sides, and a strong lamp up on the left.
        let around = mix(0.20, 0.52, n[2] * 0.5 + 0.5) * mix(0.75, 1.0, -n[1]);
        let near_lamp = mix(1.25, 0.72, (p[0] / body::W + 0.5) * 0.35 + (0.5 - p[2] / body::L) * 0.65);
        let mut out = c.map(|v| v * around);
        for (from, light, tone) in [([-0.55, -1.0, 0.95], 0.85 * near_lamp, [1.0, 0.97, 0.92]), ([0.95, -0.75, 0.10], 0.22, [0.86, 0.93, 1.0])] {
            let from = unit(from);
            let lit = dot(n, from).max(0.0) * light;
            let half = unit(std::array::from_fn(|a| from[a] + eye[a]));
            let (a2, nh) = (rough.powi(4), dot(n, half).max(0.0));
            let d = a2 / (nh * nh * (a2 - 1.0) + 1.0).powi(2);
            let shine = (0.04 + 0.96 * (1.0 - dot(half, eye).max(0.0)).powi(5)) * d * 0.25;
            for k in 0..3 {
                out[k] += (c[k] + shine) * lit * tone[k];
            }
        }
        // A bright window mirrored in the lens, and the sheen of plastic seen from the side.
        let back = 2.0 * dot(n, eye);
        let mirror: V = std::array::from_fn(|a| n[a] * back - eye[a]);
        let (mx, mz) = (mirror[0] / -mirror[1].min(-0.1), mirror[2] / -mirror[1].min(-0.1));
        let window = soft(0.10, 0.34, mz - mx * 0.8) * glassy * 0.045;
        let sheen = (1.0 - dot(n, eye).max(0.0)).powi(4) * 0.25 * (1.0 - rough);
        #[cfg(windows)]
        if self.attached && p[1] < -0.00015 {
            // The in-world glass attenuates small dark details. A soft
            // reflection from above the left hand picks out the embossed
            // letters and arrows using the model's original normal map.
            let facing = (-n[1]).max(0.);
            let slope = 0.8 * n[2] - 0.6 * n[0];
            let reflection = (0.027 + 0.25 * slope).clamp(0., 0.18) * facing;
            return out.map(|v| 1.65 * v + reflection + sheen);
        }
        out.map(|v| v + window + sheen)
    }
}

/// Marks the samples that a triangle covers and is the nearest at. Corners: sample across, down, nearness.
/// Only faces that turn toward the viewer count.
fn fill([a, b, c]: [V; 3], id: u32, (w, h): (usize, usize), near: &mut [Hit]) {
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if area > -1e-6 {
        return;
    }
    let low = a[1].min(b[1]).min(c[1]);
    let high = a[1].max(b[1]).max(c[1]);
    for y in (low - 0.5).ceil().max(0.0) as usize..((high + 0.5).floor().max(0.0) as usize).min(h) {
        // Each corner's share runs evenly along the line: its value at the first sample, and its step.
        let share = |p: V, q: V| {
            let at = |x: f32| ((x - p[0]) * (q[1] - p[1]) - (q[0] - p[0]) * (y as f32 + 0.5 - p[1])) / -area;
            (at(0.5), (q[1] - p[1]) / -area)
        };
        let (k1, k2) = (share(c, a), share(a, b));
        let k0 = (1.0 - k1.0 - k2.0, -k1.1 - k2.1);
        let mut span: Range<f32> = 0.0..w as f32 - 1.0;
        for (v, d) in [k0, k1, k2] {
            if d > 0.0 {
                span.start = span.start.max(-v / d);
            } else if d < 0.0 {
                span.end = span.end.min(-v / d);
            } else if v < 0.0 {
                span.end = -1.0;
            }
        }
        if span.end < span.start {
            continue;
        }
        for x in span.start.ceil() as usize..=span.end as usize {
            let (s1, s2) = (k1.0 + k1.1 * x as f32, k2.0 + k2.1 * x as f32);
            let d = a[2] * (1.0 - s1 - s2) + b[2] * s1 + c[2] * s2;
            let old = &mut near[y * w + x];
            if d > old.0 {
                *old = (d, id, s1, s2);
            }
        }
    }
}

/// Lays a soft shadow of the picture under it, a little lower.
fn shadow(rgba: &mut [u8], w: usize, h: usize) {
    let r = (h as f32 * ROOM * 0.30) as usize;
    let mut dark: Vec<f32> = (0..w * h).map(|i| if i / w >= r { f32::from(rgba[(i - r * w) * 4 + 3]) / 255.0 } else { 0.0 }).collect();
    let mut line = Vec::new();
    for (n, len, step, next) in [(h, w, 1, w), (w, h, w, 1)].repeat(3) {
        for row in 0..n {
            line.clear();
            line.extend((0..len).map(|i| dark[row * next + i * step]));
            let at = |i: usize| line.get(i).copied().unwrap_or(0.0);
            let mut sum: f32 = (0..r).map(at).sum();
            for i in 0..len {
                sum += at(i + r) - if i > r { at(i - r - 1) } else { 0.0 };
                dark[row * next + i * step] = (sum / (2 * r + 1) as f32).max(0.0);
            }
        }
    }
    for (px, dark) in rgba.chunks_exact_mut(4).zip(dark) {
        let own = f32::from(px[3]) / 255.0;
        let all = own + (1.0 - own) * dark * 0.6;
        for c in &mut px[..3] {
            *c = (f32::from(*c) * own / all.max(1e-3)) as u8;
        }
        px[3] = (all * 255.0) as u8;
    }
}

/// The handheld's picture, and the spots of its controls with keys down.
struct Picture {
    look: Look,
    controls: Vec<(u16, [f32; 2], [f32; 2])>,
    rgba: Vec<u8>,
    /// Which control, its keys that are down, its part of the picture and that part's colours.
    spots: Vec<(usize, u16, [usize; 4], Vec<u8>)>,
}

impl Picture {
    fn paint(look: Look) -> Self {
        let view = look.view;
        let View { w, h, .. } = view;
        let mut scene = Scene::new(look);
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(6);
        let step = h.div_ceil(threads);
        let mut rgba = std::thread::scope(|s| {
            let scene = &scene;
            let parts: Vec<_> = (0..h).step_by(step).map(|y| s.spawn(move || scene.paint([0, y, w, step.min(h - y)]))).collect();
            parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect::<Vec<u8>>()
        });
        if !cfg!(windows) {
            shadow(&mut rgba, w, h);
        }
        let (mut spots, controls) = (Vec::new(), controls(look.pad));
        for (i, &(bits, at, half)) in controls.iter().enumerate() {
            let part = view.part(at, half);
            let [x, y, pw, ph] = part;
            spots.push((i, 0, part, (y..y + ph).flat_map(|y| rgba[(y * w + x) * 4..][..pw * 4].iter().copied()).collect()));
            // Every way the pad can go, or just down.
            for keys in (1..=bits).filter(|k| k & !bits == 0 && steady(*k) == *k) {
                scene.press(keys);
                spots.push((i, keys, part, scene.paint(part)));
            }
        }
        Self { look, controls, rgba, spots }
    }
}

/// The pad can't go both ways at once.
pub(crate) fn steady(mut keys: u16) -> u16 {
    for both in [emu::UP | emu::DOWN, emu::LEFT | emu::RIGHT] {
        if keys & both == both {
            keys &= !both;
        }
    }
    keys
}

#[cfg(not(windows))]
#[derive(Default)]
pub struct Handheld {
    picture: Option<Picture>,
    job: Option<JoinHandle<Picture>>,
    canvas: u32,
    /// The keys that the canvas shows.
    keys: u16,
    lcd: Lcd,
    /// The LCD's picture as large as on the screen, its canvas, size and filter.
    small: Vec<u8>,
    small_canvas: u32,
    small_as: (usize, usize, u32),
}

#[cfg(not(windows))]
impl Handheld {
    /// Has the picture for a screen this high ready; false while it is being painted and there is no older one to
    /// show meanwhile.
    pub fn ready(&mut self, o: &Overlay, shell: u32, pad: Pad) -> bool {
        let view = View::new((o.height * 0.83).min(1800.0));
        let look = Look { view, shell, pad };
        if self.picture.as_ref().is_some_and(|p| p.look == look) {
            return true;
        }
        let older = self.picture.as_ref().is_some_and(|p| p.look.view == view);
        let Some(job) = self.job.take_if(|j| j.is_finished()) else {
            self.job.get_or_insert_with(|| std::thread::spawn(move || Picture::paint(look)));
            return older;
        };
        let Some(picture) = job.join().ok().filter(|p| p.look == look) else { return older };
        o.canvas_destroy(std::mem::take(&mut self.canvas));
        self.canvas = o.canvas_create(view.w as u32, view.h as u32).unwrap_or(0);
        o.canvas_update(self.canvas, &picture.rgba, view.w as u32 * 4);
        self.keys = 0;
        self.picture = Some(picture);
        true
    }

    /// Draws it, `up` = 0 still below the screen to 1 in its place.
    pub fn draw(&mut self, o: &Overlay, app: &App, filter: u32, up: f32, keys: u16) {
        let Some(picture) = &self.picture else { return };
        let view = picture.look.view;
        let keys = steady(keys);
        for (i, (bits, ..)) in picture.controls.iter().enumerate() {
            let now = keys & bits;
            if now != self.keys & bits
                && let Some((_, _, [x, y, w, h], rgba)) = picture.spots.iter().find(|s| (s.0, s.1) == (i, now))
            {
                o.canvas_update_rect(self.canvas, *x as u32, *y as u32, *w as u32, *h as u32, rgba, *w as u32 * 4);
            }
        }
        self.keys = keys;
        let below = (1.0 - up).powi(3) * o.height * 1.02;
        let at = [((o.width - view.w as f32) / 2.0).round(), ((o.height - view.h as f32) / 2.0 + below).round()];
        o.canvas_draw(self.canvas, at[0], at[1], view.w as f32, view.h as f32, [1.0; 4]);

        // The LCD, as large as it is on the screen, so that its dots stay even.
        let [x, y, w, h] = glass::LCD;
        let place = |u: f32, v: f32| {
            let [px, py, _] = view.spot([LENS_X - LENS_W / 2.0 + x + w * u, 0.0, body::L / 2.0 - LENS_TOP - y - h * v]);
            [at[0] + px, at[1] + py]
        };
        let size = ((place(1.0, 0.5)[0] - place(0.0, 0.5)[0]).round() as usize, (place(0.5, 1.0)[1] - place(0.5, 0.0)[1]).round() as usize);
        let new = self.small_as != (size.0, size.1, filter);
        if (self.small_as.0, self.small_as.1) != size || self.small_canvas == 0 {
            o.canvas_destroy(std::mem::take(&mut self.small_canvas));
            self.small_canvas = o.canvas_create(size.0 as u32, size.1 as u32).unwrap_or(0);
            self.small = vec![255; size.0 * size.1 * 4];
        }
        self.small_as = (size.0, size.1, filter);
        if self.lcd.compose(app) || new {
            let all = (0, 0, size.0, size.1);
            glass::shrink(&self.lcd.rgba, (screen::WIDTH as usize, screen::HEIGHT as usize), &mut self.small, size.0, all);
            if filter != 0 {
                glass::tint(&mut self.small, size.0, all, filter, self.lcd.dots);
            }
            o.canvas_update(self.small_canvas, &self.small, size.0 as u32 * 4);
        }
        const N: u32 = 8;
        let spots = (0..(N + 1) * (N + 1)).map(|i| [(i % (N + 1)) as f32 / N as f32, (i / (N + 1)) as f32 / N as f32]);
        let vertex = |[u, v]: [f32; 2]| {
            let [x, y] = place(u, v);
            MeshVertex { x, y, u, v, r: 1.0, g: 1.0, b: 1.0, a: 1.0 }
        };
        let quads = (0..N * N).flat_map(|i| {
            let a = i / N * (N + 1) + i % N;
            [a, a + 1, a + N + 2, a, a + N + 2, a + N + 1]
        });
        o.draw_mesh(self.small_canvas, &spots.map(vertex).collect::<Vec<_>>(), &quads.collect::<Vec<_>>());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(tall: f32, shell: u32, pad: Pad) -> Picture {
        Picture::paint(Look { view: View::new(tall), shell, pad })
    }

    #[test]
    fn the_picture_shows_the_handheld_in_its_middle() {
        let p = picture(200.0, 13, Pad::Plain);
        let View { w, h, .. } = p.look.view;
        let px = |x: usize, y: usize| -> [u8; 4] { p.rgba[(y * w + x) * 4..][..4].try_into().unwrap() };
        assert_eq!(p.rgba.len(), w * h * 4);
        assert_eq!(px(0, 0)[3], 0);
        // The lens is dark, the red shell below it is not.
        let (lens, shell) = (px(w / 2, h / 4), px(w / 2, h * 6 / 10));
        assert_eq!((lens[3], shell[3]), (255, 255));
        assert!(lens[0] < 90 && shell[0] > 100 && shell[0] > shell[1] + 50, "{lens:?} {shell:?}");
    }

    #[test]
    fn every_way_to_press_has_its_spot() {
        for pad in Pad::ALL {
            let p = picture(200.0, 0, pad);
            let of = |i: usize| p.spots.iter().filter(|s| s.0 == i).map(|s| s.1).collect::<Vec<_>>();
            assert_eq!(of(0).len(), 9);
            for (i, (bits, ..)) in p.controls.iter().enumerate().skip(1) {
                assert_eq!(of(i), [0, *bits]);
            }
            // All it has but L and R, which are on the back.
            let all = p.controls.iter().fold(0, |all, c| all | c.0);
            assert_eq!(all, pad.keys() & !if pad.shoulders() { emu::L2 | emu::R2 } else { 0 });
            for (i, keys, [x, y, w, h], rgba) in &p.spots {
                assert!(x + w <= p.look.view.w && y + h <= p.look.view.h && rgba.len() == w * h * 4);
                // Well inside the shell: nothing of the shadow in it.
                assert!(rgba.chunks_exact(4).all(|px| px[3] == 255));
                let up = p.spots.iter().find(|s| (s.0, s.1) == (*i, 0)).unwrap();
                assert!(*keys == 0 || up.3 != *rgba, "{pad:?} {keys:#x}: looks the same pressed");
            }
        }
        assert_eq!(steady(emu::UP | emu::DOWN | emu::LEFT | emu::A), emu::LEFT | emu::A);
    }

    /// `DG_LOOK=FILE [DG_TALL=1200] [DG_SHELL=0] [DG_PAD=0] [DG_KEYS=0] cargo test … look -- --ignored`: writes the
    /// picture.
    #[test]
    #[ignore]
    fn look() {
        let number = |name: &str, or: u32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
        let started = std::time::Instant::now();
        let mut p = picture(number("DG_TALL", 1200) as f32, number("DG_SHELL", 0), Pad::ALL[number("DG_PAD", 0) as usize]);
        let View { w: wide, h: high, .. } = p.look.view;
        println!("{wide}x{high} in {:?}", started.elapsed());
        let keys = number("DG_KEYS", 0) as u16;
        for (i, (bits, ..)) in p.controls.iter().enumerate() {
            let (_, _, [x, y, w, h], rgba) = p.spots.iter().find(|s| (s.0, s.1) == (i, keys & bits)).unwrap();
            for row in 0..*h {
                p.rgba[((y + row) * wide + x) * 4..][..w * 4].copy_from_slice(&rgba[row * w * 4..][..w * 4]);
            }
        }
        std::fs::write(std::env::var("DG_LOOK").unwrap(), &p.rgba).unwrap();
    }
}
