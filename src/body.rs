//! The Game Boy Color's shape, made here from its measurements, in the form the title keeps a model in:
//! vertices with a packed normal and a texture spot, and triangles in small groups (meshlets).
//!
//! Space: metres, x right, z up, both from the middle of the front; y goes into the device, the front
//! face lies at 0 (the title's phone faces -y too). Outward faces turn counter-clockwise.

use std::collections::HashMap;
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, TAU};

use crate::emu::{self, System};

/// Width, length and depth of the shell; a little flatter than the real one's 27 mm, for the fingers.
pub const W: f32 = 0.0789;
pub const L: f32 = 0.1335;
pub const T: f32 = 0.022;

// Keep the rectangular screen inside the shell, including the two slopes
// on the coarsest LOD. The actual curved mesh supplies the entire outline.
#[cfg(windows)]
pub const PLATE_LEFT: f32 = -0.03675;
#[cfg(windows)]
pub const PLATE_RIGHT: f32 = -PLATE_LEFT;
#[cfg(windows)]
pub const PLATE_TOP: f32 = 0.0642;
#[cfg(windows)]
pub const PLATE_BOTTOM: f32 = -0.0561;
// Depth of the attached display above the body.
#[cfg(windows)]
pub const PLATE_OUT: f32 = 0.0026;

/// The front on the texture: the whole height, square texels. Then the back, then the side (its height is
/// the depth), then the plain patches. `art/bake.py` paints the same places.
pub const FRONT_U: f32 = W / L;
pub const BACK: [f32; 3] = [0.600, 0.0, 0.390];
pub const SIDE: [f32; 4] = [0.610, 0.680, 0.370, 0.060];
/// Below that: the pictures of the buttons that other consoles have besides (their middles), the round ones, but for
/// C, with the hollow around them and the shell where they go; and a plain dark patch.
const X_CAP: [f32; 2] = texel(340, 422);
const Y_CAP: [f32; 2] = texel(394, 422);
const A_LEFT: [f32; 2] = texel(446, 420);
const C_CAP: [f32; 2] = texel(491, 470);
const LITTLE_CAPS: [[f32; 2]; 3] = [texel(491, 415), texel(413, 472), texel(453, 472)];
const L_CAP: [f32; 2] = texel(333, 471);
const R_CAP: [f32; 2] = texel(373, 471);
/// L and R have this many of the front's texels per metre.
const LR: f32 = 0.686;
const DARK: [f32; 2] = texel(353, 502);
const fn texel(x: u16, y: u16) -> [f32; 2] {
    [x as f32 / 512.0, y as f32 / 512.0]
}

/// Middles of the controls on the front, in the model's x and z, and sizes: the pad's half arm length and
/// width, the round buttons' radius, the pills' half size. From wikiti's model, like the outline.
pub const PAD: [f32; 2] = [-0.02327, -0.02269];
pub const PAD_SIZE: [f32; 2] = [0.00880, 0.00300];
pub const A: [f32; 2] = [0.02870, -0.01950];
pub const B: [f32; 2] = [0.01453, -0.02446];
pub const ROUND: f32 = 0.00452;
pub const SELECT: [f32; 2] = [-0.00555, -0.04477];
pub const START: [f32; 2] = [0.00555, -0.04477];
pub const PILL: [f32; 2] = [0.00358, 0.00102];
/// The hollow around a button of that size, from its middle to its picture's edge.
const HOLLOW: f32 = 0.0064;
/// The Genesis' small buttons, above the large ones.
const SMALL: f32 = 0.0036;

/// A round button: its key, its middle on the front, its radius and the middle of its picture.
#[derive(Clone, Copy, Debug)]
pub struct Round {
    pub key: u16,
    pub at: [f32; 2],
    pub r: f32,
    cap: [f32; 2],
    /// The front's picture has the hollow around it; else the button brings its own.
    painted: bool,
}

const fn painted(key: u16, at: [f32; 2], cap: [f32; 2]) -> Round {
    Round { key, at, r: ROUND, cap, painted: true }
}
const fn added(key: u16, at: [f32; 2], r: f32, cap: [f32; 2]) -> Round {
    Round { key, at, r, cap, painted: false }
}
const A_CAP: [f32; 2] = front(A[0], A[1]);
const B_CAP: [f32; 2] = front(B[0], B[1]);

/// The buttons on the handheld: those of the console whose cartridge is in. A and B, the pad, Select and
/// Start are always in the same places.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pad {
    /// Game Boy, Game Boy Color and NES: the handheld's own.
    #[default]
    Plain,
    /// Game Boy Advance: L and R besides, on the back in the corners of the ledge, beside the cartridge.
    Shoulders,
    /// Super Nintendo: L and R, and Y and X above B and A.
    Four,
    /// Genesis: A, B and C, and the small X, Y and Z above them. B is where it was, C where A was.
    Six,
}

impl Pad {
    pub const ALL: [Self; 4] = [Self::Plain, Self::Shoulders, Self::Four, Self::Six];

    pub fn of(system: Option<System>) -> Self {
        match system {
            Some(System::Gba) => Self::Shoulders,
            Some(System::Snes) => Self::Four,
            Some(System::Genesis) => Self::Six,
            Some(System::Gb | System::Nes) | None => Self::Plain,
        }
    }

    /// The round buttons; first the two that the front's picture has.
    pub fn rounds(self) -> &'static [Round] {
        const PLAIN: [Round; 2] = [painted(emu::A, A, A_CAP), painted(emu::B, B, B_CAP)];
        const FOUR: [Round; 4] = [
            PLAIN[0],
            PLAIN[1],
            added(emu::TRI, [0.03030, -0.00600], ROUND, X_CAP),
            added(emu::L3, [0.01610, -0.01100], ROUND, Y_CAP),
        ];
        const SIX: [Round; 6] = [
            painted(emu::TRI, A, C_CAP),
            PLAIN[1],
            added(emu::A, [0.00036, -0.02942], ROUND, A_LEFT),
            added(emu::L2, [0.00190, -0.01730], SMALL, LITTLE_CAPS[0]),
            added(emu::R2, [0.01610, -0.01240], SMALL, LITTLE_CAPS[1]),
            added(emu::L3, [0.03020, -0.00740], SMALL, LITTLE_CAPS[2]),
        ];
        match self {
            Self::Plain | Self::Shoulders => &PLAIN,
            Self::Four => &FOUR,
            Self::Six => &SIX,
        }
    }

    /// Whether it has L (the key `L2`) and R (`R2`) on the back.
    pub fn shoulders(self) -> bool {
        matches!(self, Self::Shoulders | Self::Four)
    }

    /// All the keys it has.
    pub fn keys(self) -> u16 {
        let shoulders = if self.shoulders() { emu::L2 | emu::R2 } else { 0 };
        self.rounds().iter().fold(0xcf | shoulders, |keys, b| keys | b.key)
    }
}

/// The right half of the outline, in millimetres, from the middle of the bottom up to the top; per level.
const EDGE: [&[[f32; 2]]; 3] = [
    &[
        [0.0, -66.74], [8.0, -66.47], [15.41, -65.80], [20.96, -64.95], [25.33, -64.03], [28.76, -63.18], [31.48, -62.31],
        [33.54, -61.42], [35.08, -60.54], [36.26, -59.65], [37.15, -58.77], [38.00, -57.65], [38.74, -56.11], [39.15, -54.34],
        [39.37, -51.80], [39.45, -48.50], [39.45, 63.74], [39.22, 64.89], [38.57, 65.86], [37.60, 66.51], [36.45, 66.74],
    ],
    &[[0.0, -66.7], [17.0, -65.6], [28.8, -63.2], [35.1, -60.5], [38.6, -56.4], [39.45, -49.5], [39.45, 64.3], [38.6, 66.2], [36.6, 66.7]],
    &[[25.3, -64.6], [38.5, -55.5], [39.45, 63.8], [36.6, 66.7]],
];

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub p: [f32; 3],
    pub n: [f32; 3],
    pub uv: [f32; 2],
    /// Along the texture's u, and whether v runs with (1) or against (-1) `n x t`; made by [`tangents`].
    pub t: [f32; 4],
}

#[derive(Default)]
pub struct Mesh {
    pub v: Vec<Vertex>,
    pub t: Vec<[u32; 3]>,
    /// How many of the triangles, from the first on, are the same with every console's buttons.
    pub same: usize,
}

const fn front(x: f32, z: f32) -> [f32; 2] {
    [(x / W + 0.5) * FRONT_U, 0.5 - z / L]
}

/// The back as seen from behind, so mirrored.
fn back(x: f32, z: f32) -> [f32; 2] {
    [BACK[0] + (0.5 - x / W) * BACK[2], BACK[1] + (0.5 - z / L) * BACK[2] * L / W]
}

/// The front's picture for a control at `at`, drawn in a little so that its walls don't show the shell.
fn within(at: [f32; 2], x: f32, z: f32) -> [f32; 2] {
    front(at[0] + (x - at[0]) * 0.93, at[1] + (z - at[1]) * 0.93)
}

/// A round button's picture; `tight` draws it in.
fn picture(b: &Round, tight: f32) -> impl Fn(f32, f32) -> [f32; 2] {
    let (at, cap, k) = (b.at, b.cap, tight / L);
    move |x, z| [cap[0] + (x - at[0]) * k, cap[1] - (z - at[1]) * k]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
    v.map(|c| c / l)
}

/// A closed outline, counter-clockwise as seen from the front: points and their outward directions.
type Outline = Vec<([f32; 2], [f32; 2])>;

/// The shell's outline at a level of detail; directions weighted by length, so that long edges stay flat.
fn shell_outline(lod: usize) -> Outline {
    let half = EDGE[lod];
    let mm = |[x, z]: [f32; 2]| [x / 1000.0, z / 1000.0];
    let left = half.iter().rev().filter(|p| p[0] > 0.0).map(|[x, z]| [-x, *z]);
    let p: Vec<[f32; 2]> = half.iter().copied().chain(left).map(mm).collect();
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (p[(i + n - 1) % n], p[(i + 1) % n]);
            let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
            let l = dx.hypot(dz);
            (p[i], [dz / l, -dx / l])
        })
        .collect()
}

/// Whether the shell covers this spot, seen from the front.
pub fn covers(x: f32, z: f32) -> bool {
    let (x, z) = (x.abs() * 1000.0, z * 1000.0);
    EDGE[0].windows(2).any(|e| {
        let ([x0, z0], [x1, z1]) = (e[0], e[1]);
        (z0..z1).contains(&z) && x < x0 + (x1 - x0) * (z - z0) / (z1 - z0)
    })
}

/// A rounded rectangle from its middle and half size; radii top right, top left, bottom left, bottom right;
/// `steps` pieces per corner.
fn rounded([hx, hz]: [f32; 2], r: [f32; 4], steps: usize) -> Outline {
    let corners = [(hx - r[0], hz - r[0]), (r[1] - hx, hz - r[1]), (r[2] - hx, r[2] - hz), (hx - r[3], r[3] - hz)];
    let mut out = Vec::new();
    for (k, (cx, cz)) in corners.into_iter().enumerate() {
        for s in 0..=steps {
            let a = FRAC_PI_2 * (k as f32 + s as f32 / steps as f32);
            out.push(([cx + r[k] * a.cos(), cz + r[k] * a.sin()], [a.cos(), a.sin()]));
        }
    }
    out
}

fn circle(r: f32, n: usize) -> Outline {
    (0..n)
        .map(|k| {
            let a = TAU * k as f32 / n as f32;
            ([r * a.cos(), r * a.sin()], [a.cos(), a.sin()])
        })
        .collect()
}

impl Mesh {
    fn add(&mut self, p: [f32; 3], n: [f32; 3], uv: [f32; 2]) -> u32 {
        self.v.push(Vertex { p, n: unit(n), uv, t: [0.0; 4] });
        self.v.len() as u32 - 1
    }

    /// A face from its corners, counter-clockwise from outside, all in one plane.
    fn face(&mut self, p: &[[f32; 3]], uv: impl Fn(f32, f32) -> [f32; 2]) {
        let (a, b): ([f32; 3], [f32; 3]) = (std::array::from_fn(|k| p[1][k] - p[0][k]), std::array::from_fn(|k| p[2][k] - p[0][k]));
        let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let i: Vec<u32> = p.iter().map(|p| self.add(*p, n, uv(p[0], p[2]))).collect();
        for k in 1..i.len() - 1 {
            self.t.push([i[0], i[k], i[k + 1]]);
        }
    }

    /// Fills a convex ring of vertices as a strip; `ring` runs counter-clockwise from outside.
    fn cap(&mut self, ring: &[u32]) {
        let (mut a, mut b) = (0, ring.len() - 1);
        while b - a > 1 {
            self.t.push([ring[a], ring[a + 1], ring[b]]);
            a += 1;
            if b - a > 1 {
                self.t.push([ring[a], ring[b - 1], ring[b]]);
                b -= 1;
            }
        }
    }

    /// Bands between rings of an outline, front to back. Each ring: how far inside the outline, y, its
    /// normal's share outward and along y, and its texture spot. Rings that share a place start a new part.
    fn bands(&mut self, at: [f32; 2], o: &Outline, rings: &[(f32, f32, [f32; 2], &dyn Fn(f32, f32) -> [f32; 2])]) -> Vec<Vec<u32>> {
        let ids: Vec<Vec<u32>> = rings
            .iter()
            .map(|&(inset, y, [out, along], uv)| {
                o.iter()
                    .map(|&([x, z], [nx, nz])| {
                        let (x, z) = (at[0] + x - nx * inset, at[1] + z - nz * inset);
                        self.add([x, y, z], [nx * out, along, nz * out], uv(x, z))
                    })
                    .collect()
            })
            .collect();
        for k in 0..o.len() {
            let j = (k + 1) % o.len();
            for (r, pair) in ids.windows(2).enumerate() {
                if (rings[r].0, rings[r].1) == (rings[r + 1].0, rings[r + 1].1) {
                    continue;
                }
                let (f, b) = (&pair[0], &pair[1]);
                self.t.push([f[k], b[k], b[j]]);
                self.t.push([f[k], b[j], f[j]]);
            }
        }
        ids
    }

    /// A straight-sided button with a flat top, standing `h` out of the front.
    fn stud(&mut self, at: [f32; 2], o: &Outline, h: f32) {
        let uv = |x: f32, z: f32| within(at, x, z);
        let soft = (h * 0.3).min(0.0004);
        let ids = self.bands(at, o, &[(soft, -h, [0.35, -1.0], &uv), (0.0, soft - h, [1.0, -0.4], &uv), (0.0, 0.0005, [1.0, 0.0], &uv)]);
        self.cap(&ids[0]);
    }

    /// A round button with a slightly domed top.
    fn dome(&mut self, b: &Round, n: usize, h: f32) {
        let (r, uv) = (b.r, picture(b, 0.93));
        let ids = self.bands(b.at, &circle(r, n), &[(r * 0.10, 0.0002 - h, [0.30, -1.0], &uv), (0.0, 0.0008 - h, [1.0, -0.25], &uv), (0.0, 0.0005, [1.0, 0.0], &uv)]);
        self.cap(&ids[0]);
    }

    /// The same from farther away.
    fn knob(&mut self, b: &Round, n: usize, h: f32) {
        let uv = picture(b, 0.93);
        let ids = self.bands(b.at, &circle(b.r, n), &[(0.0002, -h, [0.45, -1.0], &uv), (0.0, 0.0005, [1.0, -0.2], &uv)]);
        self.cap(&ids[0]);
    }

    /// A round button at a level of detail; from far away it is only its picture.
    fn button(&mut self, b: &Round, lod: usize) {
        let small = b.r < ROUND;
        match lod {
            0 => self.dome(b, if small { 10 } else { 16 }, 0.0021 * b.r / ROUND),
            1 if !small => self.knob(b, 6, 0.0019),
            _ => {}
        }
    }

    /// The hollow around a button that the front's picture doesn't have, just in front of it.
    fn hollow(&mut self, b: &Round) {
        let (h, y) = (HOLLOW * b.r / ROUND, -0.00008);
        let [x, z] = b.at;
        self.face(&[[x - h, y, z - h], [x + h, y, z - h], [x + h, y, z + h], [x - h, y, z + h]], picture(b, 1.0));
    }

    /// L (`side` = -1) or R (1): a button round the edge of the back, in the corner of the ledge beside the
    /// cartridge. A line from its inner end over the back and the edge to its front end, drawn along the edge.
    fn shoulder(&mut self, side: f32, lod: usize) {
        // Millimetres: x, y and the line's place on the picture, with its outward direction in x and y.
        const NEAR: [([f32; 3], [f32; 2]); 6] = [
            ([30.2, 21.9, -7.3], [-1.0, 0.1]),
            ([30.9, 25.2, -4.9], [-0.45, 0.9]),
            ([38.2, 25.2, 2.4], [0.3, 0.95]),
            ([40.6, 23.0, 4.7], [0.93, 0.37]),
            ([40.6, 12.8, 6.9], [0.9, -0.44]),
            ([39.0, 12.0, 7.4], [-0.1, -1.0]),
        ];
        const FAR: [([f32; 3], [f32; 2]); 3] = [([30.2, 25.0, -7.0], [-0.2, 1.0]), ([40.4, 25.0, 5.0], [0.7, 0.7]), ([40.4, 12.4, 7.4], [1.0, -0.1])];
        // Along the edge: z, how far drawn in, and the direction's share upward.
        const ENDS: [(f32, f32, f32); 4] = [(35.5, 0.9, -0.8), (36.5, 0.0, -0.15), (46.3, 0.0, 0.15), (49.0, 1.7, 0.85)];
        let (line, ends): (&[_], &[_]) = if lod == 0 { (&NEAR, &ENDS) } else { (&FAR, &[ENDS[0], ENDS[3]]) };
        let cap = if side < 0.0 { L_CAP } else { R_CAP };
        let mid = (ENDS[0].0 + ENDS[3].0) / 2.0;
        let rows: Vec<Vec<u32>> = ends
            .iter()
            .map(|&(z, inset, up)| {
                line.iter()
                    .map(|&([x, y, along], [nx, ny])| {
                        // Only the back and the outside draw in; the rest is in the shell.
                        let p = [(x - inset * nx.max(0.0)) * side / 1000.0, (y - inset * ny.max(0.0)) / 1000.0, z / 1000.0];
                        // Seen from behind, so R's picture runs the other way.
                        let uv = [cap[0] - along * side / 1000.0 / L * LR, cap[1] - (z - mid) / 1000.0 / L * LR];
                        self.add(p, [nx * side, ny, up], uv)
                    })
                    .collect()
            })
            .collect();
        let mut quad = |a: u32, b: u32, c: u32, d: u32| {
            for t in [[a, b, c], [a, c, d]] {
                self.t.push(if side < 0.0 { [t[0], t[2], t[1]] } else { t });
            }
        };
        for pair in rows.windows(2) {
            for k in 0..line.len() - 1 {
                quad(pair[0][k + 1], pair[0][k], pair[1][k], pair[1][k + 1]);
            }
        }
        if lod == 0 {
            // Its lower and upper end, as far as they stand out of the shell.
            let (low, high) = (&rows[0], &rows[ends.len() - 1]);
            quad(low[0], low[1], low[2], low[3]);
            quad(low[0], low[3], low[4], low[5]);
            quad(high[3], high[2], high[1], high[0]);
            quad(high[5], high[4], high[3], high[0]);
        }
    }

    /// The cross pad: half arm length, half arm width, height.
    fn cross(&mut self, at: [f32; 2], l: f32, a: f32, h: f32, edge: f32) {
        let ring = |l: f32, a: f32| -> [[f32; 2]; 12] {
            [[l, -a], [l, a], [a, a], [a, l], [-a, l], [-a, a], [-l, a], [-l, -a], [-a, -a], [-a, -l], [a, -l], [a, -a]]
                .map(|[x, z]| [at[0] + x, at[1] + z])
        };
        let (low, top) = (ring(l, a), ring(l - edge, a - edge));
        let spot = |x: f32, z: f32| within(at, x, z);
        for k in 0..12 {
            let j = (k + 1) % 12;
            let [p, q, r, s] = [low[k], low[j], top[j], top[k]];
            self.face(&[[p[0], 0.0005, p[1]], [q[0], 0.0005, q[1]], [q[0], edge - h, q[1]], [p[0], edge - h, p[1]]], spot);
            if edge > 0.0 {
                self.face(&[[p[0], edge - h, p[1]], [q[0], edge - h, q[1]], [r[0], -h, r[1]], [s[0], -h, s[1]]], spot);
            }
        }
        let t = |k: usize| [top[k][0], -h, top[k][1]];
        for f in [[0, 1, 2, 11], [3, 4, 5, 2], [6, 7, 8, 5], [9, 10, 11, 8], [11, 2, 5, 8]] {
            self.face(&f.map(t), spot);
        }
    }
}

impl Mesh {
    /// The direction of the texture's u at each vertex, from the triangles around it.
    fn tangents(&mut self) {
        let mut sum = vec![([0f32; 3], [0f32; 3]); self.v.len()];
        for t in &self.t {
            let [a, b, c] = t.map(|i| self.v[i as usize]);
            let d = |p: [f32; 3], q: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| q[k] - p[k]) };
            let (e, f) = (d(a.p, b.p), d(a.p, c.p));
            let (u1, v1, u2, v2) = (b.uv[0] - a.uv[0], b.uv[1] - a.uv[1], c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]);
            let s = u1 * v2 - u2 * v1;
            if s.abs() < 1e-9 {
                continue;
            }
            for i in t {
                let (along, down) = &mut sum[*i as usize];
                for k in 0..3 {
                    along[k] += (e[k] * v2 - f[k] * v1) * s.signum();
                    down[k] += (f[k] * u1 - e[k] * u2) * s.signum();
                }
            }
        }
        for (v, (along, down)) in self.v.iter_mut().zip(sum) {
            let n = v.n;
            let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let flat = |a: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| a[k] - n[k] * dot(a, n)) };
            let mut t = flat(unit(along));
            if dot(t, t) < 0.01 {
                // No direction of its own: any will do.
                t = flat(if n[0].abs() < 0.7 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] });
            }
            let t = unit(t);
            let side = [n[1] * t[2] - n[2] * t[1], n[2] * t[0] - n[0] * t[2], n[0] * t[1] - n[1] * t[0]];
            v.t = [t[0], t[1], t[2], if dot(side, down) > 0.0 { 1.0 } else { -1.0 }];
        }
    }
}

/// The handheld at level of detail 0 (close up), 1 or 2, with these buttons. What all have in common comes first.
pub fn build(lod: usize, pad: Pad) -> Mesh {
    assemble(lod, pad, true).0
}

/// Windows projects the textured front controls onto the attached face.
/// Leave the untextured duplicate out of the donor mesh at every LOD.
pub fn in_hand(lod: usize, pad: Pad) -> (Mesh, usize) {
    assemble(lod, pad, !cfg!(windows))
}

/// The shell vertices come first, then the controls and cartridge.
fn assemble(lod: usize, pad: Pad, front_keys: bool) -> (Mesh, usize) {
    let lod = lod.min(2);
    let mut m = Mesh::default();
    let outline = shell_outline(lod);
    // The side's picture runs up the outline from the middle of the bottom, both ways.
    let up = |x: f32, z: f32| SIDE[0] + SIDE[2] * ((z / L + 0.5) * 0.7 + (1.0 - x.abs() / W * 2.0) * if z > 0.0 { 0.3 } else { -0.3 } + 0.15).clamp(0.0, 1.0);
    let side = |y: f32| move |x: f32, z: f32| [up(x, z), SIDE[1] + SIDE[3] * (y / T)];
    let q = FRAC_1_SQRT_2;
    // Rounded edges: radius f in front; behind, where hands cover it, one slope g inward and h deep.
    let (f, g, h) = (0.0020, 0.0018, 0.0036);
    let k = 1.0 - q;
    let ids = if lod < 2 {
        m.bands(
            [0.0; 2],
            &outline,
            &[
                (f, 0.0, [0.0, -1.0], &front),
                (f * k, f * k, [q, -q], &front),
                (0.0, f, [1.0, 0.0], &front),
                (0.0, f, [1.0, 0.0], &side(f)),
                (0.0, T - h, [1.0, 0.0], &side(T - h)),
                (0.0, T - h, [1.0, 0.0], &back),
                (g, T, [0.0, 1.0], &back),
            ],
        )
    } else {
        m.bands([0.0; 2], &outline, &[(f, 0.0, [0.3, -1.0], &front), (0.0, f, [1.0, 0.0], &front), (0.0, f, [1.0, 0.0], &back), (g, T, [0.3, 1.0], &back)])
    };
    m.cap(&ids[0]);
    let mut behind = ids[ids.len() - 1].clone();
    behind.reverse();
    m.cap(&behind);
    let shell_end = m.v.len();
    if front_keys && lod < 2 {
        let near = lod == 0;
        m.cross(PAD, PAD_SIZE[0], PAD_SIZE[1], 0.0023, if near { 0.0005 } else { 0.0 });
        for b in &pad.rounds()[..2] {
            m.button(b, lod);
        }
        if near {
            for at in [SELECT, START] {
                m.stud(at, &rounded(PILL, [PILL[1] * 0.98; 4], 2), 0.0008);
            }
        }
    }
    if lod == 0 {
        // The cartridge's end in the top.
        let (x, z, y0, y1) = (0.0285, L / 2.0 + 0.0002, T - 0.0105, T - 0.0025);
        m.face(&[[-x, y0, z], [x, y0, z], [x, y1, z], [-x, y1, z]], |_, _| DARK);
    }
    m.same = m.t.len();
    if front_keys {
        for b in pad.rounds().iter().filter(|b| !b.painted) {
            m.hollow(b);
            m.button(b, lod);
        }
    }
    if pad.shoulders() {
        for side in [-1.0, 1.0] {
            m.shoulder(side, lod);
        }
    }
    m.tangents();
    (m, shell_end)
}

/// A normal and tangent as the title packs them: the normal's octahedral map, 10 bits each way; the
/// tangent's angle, 10 bits, against the usual direction made from the normal (Duff et al. 2017); the side
/// its texture's v runs to; a bit that is always set. Worked out from the phone's own vertices.
pub fn pack_frame(n: [f32; 3], t: [f32; 4]) -> u32 {
    let s = n[0].abs() + n[1].abs() + n[2].abs();
    let (mut a, mut b) = (n[0] / s, n[1] / s);
    if n[2] < 0.0 {
        (a, b) = ((1.0 - b.abs()) * 1f32.copysign(a), (1.0 - a.abs()) * 1f32.copysign(b));
    }
    let q = |v: f32| ((v * 0.5 + 0.5) * 1023.0).round().clamp(0.0, 1023.0) as u32;
    let sign = 1f32.copysign(n[2]);
    let c = -1.0 / (sign + n[2]);
    let x = [1.0 + sign * n[0] * n[0] * c, sign * n[0] * n[1] * c, -sign * n[0]];
    let y = [n[1] * x[2] - n[2] * x[1], n[2] * x[0] - n[0] * x[2], n[0] * x[1] - n[1] * x[0]];
    let dot = |a: [f32; 3]| a[0] * t[0] + a[1] * t[1] + a[2] * t[2];
    let turn = (-dot(y).atan2(dot(x)) / TAU).rem_euclid(1.0);
    let angle = (turn * 1024.0).round() as u32 & 1023;
    q(a) | q(b) << 10 | (angle | u32::from(t[3] > 0.0) << 10 | 1 << 11) << 20
}

/// A texture spot as the title packs it: fixed point, 8192 to the whole picture.
pub fn pack_uv([u, v]: [f32; 2]) -> u32 {
    let q = |v: f32| (v * 8192.0).round().clamp(0.0, 32767.0) as u32;
    q(u) | q(v) << 16
}

/// The head of the phone's meshlet data: how many meshlets, triangles and vertex places, then per meshlet
/// four words: its size (see [`size`]) in the low half and culling in the high one, first vertex place | first
/// triangle << 16, culling, culling (its low 12 bits).
pub fn head(count: usize) -> usize {
    12 + 16 * count
}

/// How a meshlet says how many vertex places and triangles it has.
fn size((places, tris): (usize, usize)) -> Option<u32> {
    let less = |n: usize| (1..=128).contains(&n).then(|| n as u32 - 1);
    Some(less(places)? | less(tris)? << 7)
}

/// Meshlet data in place of `old`: the same head but for the culling numbers (those of the phone's first
/// meshlet, which is never culled by its direction), because the title also keeps the shares elsewhere;
/// then the triangles and the vertex numbers. Room that the mesh doesn't fill repeats the last triangle.
/// None when `old` isn't of the shape `(meshlets, triangles, vertex places)` or the mesh doesn't fit.
pub fn meshlets(mesh: &Mesh, (count, tris, places): (usize, usize, usize), old: &[u8]) -> Option<Vec<u8>> {
    if old.len() != head(count) + 4 * tris + 2 * places {
        return None;
    }
    let word = |o: usize| u32::from_le_bytes([old[o], old[o + 1], old[o + 2], old[o + 3]]);
    if (word(0), word(4), word(8)) != (count as u32 | 0x8000_0000, tris as u32, places as u32) {
        return None;
    }
    // Room per meshlet: (vertex places, triangles).
    let first = |i: usize| if i < count { (word(16 + 16 * i) as usize & 0xffff, word(16 + 16 * i) as usize >> 16) } else { (places, tris) };
    let room: Vec<(usize, usize)> =
        (0..count).map(|i| Some((first(i + 1).0.checked_sub(first(i).0)?, first(i + 1).1.checked_sub(first(i).1)?))).collect::<Option<_>>()?;
    if (0..count).any(|i| Some(word(12 + 16 * i) & 0xffff) != size(room[i])) {
        return None;
    }
    let mut groups: Vec<(Vec<[u32; 3]>, Vec<u32>)> = vec![Default::default()];
    let mut seen: HashMap<u32, u32> = HashMap::new();
    let mut todo = mesh.t.iter();
    let mut next = todo.next();
    while let Some(t) = next {
        let (most_v, most_t) = *room.get(groups.len() - 1)?;
        let (list, vertices) = groups.last_mut()?;
        let new = t.iter().filter(|i| !seen.contains_key(i)).count();
        if list.len() + 1 > most_t.min(128) || vertices.len() + new > most_v.min(128) {
            groups.push(Default::default());
            seen.clear();
            continue;
        }
        list.push(t.map(|i| {
            *seen.entry(i).or_insert_with(|| {
                vertices.push(i);
                vertices.len() as u32 - 1
            })
        }));
        next = todo.next();
    }
    groups.resize_with(count, Default::default);
    let mut out = old[..head(count)].to_vec();
    for i in 1..count {
        for (o, culling) in [(12, 0xffff_0000), (20, u32::MAX), (24, 0xfff)] {
            let w = word(o) & culling | word(16 * i + o) & !culling;
            out[16 * i + o..][..4].copy_from_slice(&w.to_le_bytes());
        }
    }
    for (i, (t, _)) in groups.iter().enumerate() {
        for k in 0..room[i].1 {
            let [a, b, c] = t.get(k).or(t.last()).copied().unwrap_or_default();
            out.extend((a | b << 7 | c << 14 | (i as u32) << 21).to_le_bytes());
        }
    }
    for (i, (_, v)) in groups.iter().enumerate() {
        for k in 0..room[i].0 {
            out.extend((v.get(k).or(v.last()).copied().unwrap_or(0) as u16).to_le_bytes());
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The phone's parts: meshlets, triangles, vertex places, vertices.
    const ROOM: [(usize, usize, usize, usize); 3] = [(9, 1026, 991, 934), (5, 328, 517, 512), (1, 64, 101, 74)];

    fn all() -> impl Iterator<Item = (usize, Pad)> {
        (0..3).flat_map(|lod| Pad::ALL.map(|pad| (lod, pad)))
    }

    #[cfg(windows)]
    #[test]
    fn all_four_screen_corners_fit_inside_every_shell_outline() {
        for lod in 0..3 {
            let outline = shell_outline(lod);
            for x in [PLATE_LEFT, PLATE_RIGHT] {
                for z in [PLATE_BOTTOM, PLATE_TOP] {
                    for i in 0..outline.len() {
                        let [a, b] = outline[i].0;
                        let [c, d] = outline[(i + 1) % outline.len()].0;
                        let cross = (c - a) * (z - b) - (d - b) * (x - a);
                        assert!(cross > 0., "LOD {lod} edge {i}, corner ({x}, {z})");
                    }
                }
            }
        }
    }

    #[test]
    fn every_level_fits_in_the_phones_place() {
        for (lod, pad) in all() {
            let (m, t, p, v) = ROOM[lod];
            let mesh = build(lod, pad);
            println!("lod {lod} {pad:?}: {} triangles ({} always), {} vertices", mesh.t.len(), mesh.same, mesh.v.len());
            assert!(mesh.v.len() <= v && mesh.t.len() <= t);
            // The phone's own shares, (first vertex place, first triangle) per meshlet.
            let shares: &[(u32, u32)] = match lod {
                0 => &[(0, 0), (0x7c, 0x80), (0xf5, 0x100), (0x160, 0x180), (0x1e0, 0x1f7), (0x260, 0x26b), (0x2e0, 0x2ea), (0x33c, 0x36a), (0x3bc, 0x3e5)],
                1 => &[(0, 0), (0x80, 0x64), (0xfe, 0xb9), (0x17e, 0x105), (0x1fd, 0x144)],
                _ => &[(0, 0)],
            };
            let mut old = vec![0u8; head(m) + 4 * t + 2 * p];
            let share = |i: usize| shares.get(i).map_or((p, t), |s| (s.0 as usize, s.1 as usize));
            let sizes: Vec<(usize, usize)> = (0..m).map(|i| (share(i + 1).0 - share(i).0, share(i + 1).1 - share(i).1)).collect();
            let meshlet = |i: usize| [0x3000_0000 + (i as u32) * 0x10000 | size(sizes[i]).unwrap(), shares[i].0 | shares[i].1 << 16, 0x7f_f7ff + i as u32, 0x7ff];
            let words = [m as u32 | 0x8000_0000, t as u32, p as u32].into_iter().chain((0..m).flat_map(meshlet));
            for (o, w) in old.chunks_exact_mut(4).zip(words) {
                o.copy_from_slice(&w.to_le_bytes());
            }
            let data = meshlets(&mesh, (m, t, p), &old).unwrap_or_else(|| panic!("lod {lod} {pad:?} doesn't fit"));
            assert_eq!(data.len(), old.len());
            // What the title reads back from it: as many triangles from each meshlet as its size says.
            let word = |o: usize| u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
            let place = |k: usize| u32::from(u16::from_le_bytes([data[head(m) + 4 * t + 2 * k], data[head(m) + 4 * t + 2 * k + 1]]));
            let mut read: Vec<[u32; 3]> = Vec::new();
            for i in 0..m {
                let (w, (first_v, first_t)) = (word(12 + 16 * i), share(i));
                let (most_v, most_t) = ((w & 127) as usize + 1, (w >> 7 & 127) as usize + 1);
                assert!((most_v, most_t) == sizes[i] && w >> 16 == 0x3000 && word(20 + 16 * i) == 0x7f_f7ff);
                for k in first_t..first_t + most_t {
                    let w = word(head(m) + 4 * k);
                    let corners = [0, 7, 14].map(|s| (w >> s & 127) as usize);
                    assert!((w >> 21) as usize == i && corners.iter().all(|c| *c < most_v), "lod {lod} {pad:?}: triangle {k} of meshlet {i}");
                    read.push(corners.map(|c| place(first_v + c)));
                }
            }
            let mut want = mesh.t.clone();
            read.retain(|t| t[0] != t[1]);
            want.sort();
            read.sort();
            read.dedup();
            assert!(read == want, "lod {lod} {pad:?}: other triangles");
        }
    }

    /// So that nothing flickers when a cartridge of another console goes in.
    #[test]
    fn the_shell_is_the_same_with_every_pad() {
        for (lod, pad) in all() {
            let (m, plain) = (build(lod, pad), build(lod, Pad::Plain));
            assert!(plain.same == plain.t.len() && m.same == plain.same && m.t[..m.same] == plain.t[..]);
            for (a, b) in m.v.iter().zip(&plain.v) {
                assert!(a.p == b.p && a.n == b.n, "lod {lod} {pad:?}");
            }
        }
    }

    #[test]
    fn only_consoles_that_had_them_get_more_buttons() {
        for system in [None, Some(System::Gb), Some(System::Nes)] {
            assert_eq!(Pad::of(system), Pad::Plain);
        }
        let own = emu::UP | emu::DOWN | emu::LEFT | emu::RIGHT | emu::SELECT | emu::START | emu::A | emu::B;
        assert_eq!(Pad::Plain.keys(), own);
        assert_eq!(Pad::of(Some(System::Gba)).keys(), own | emu::L2 | emu::R2);
        assert_eq!(Pad::of(Some(System::Snes)).keys(), 0xfff);
        assert_eq!(Pad::of(Some(System::Genesis)).keys(), 0xfff);
        assert!(!Pad::Plain.shoulders() && !Pad::Six.shoulders());
        assert!(Pad::ALL.iter().enumerate().all(|(i, pad)| i == *pad as usize));
    }

    #[test]
    fn buttons_have_room_between_them() {
        for pad in Pad::ALL {
            let all = pad.rounds();
            for (i, a) in all.iter().enumerate() {
                assert!(a.at[0].abs() + a.r < W / 2.0 - 0.003 && a.at[1] + a.r < 0.0, "{a:?}: off the shell or under the lens");
                for b in &all[..i] {
                    let gap = (a.at[0] - b.at[0]).hypot(a.at[1] - b.at[1]) - a.r - b.r;
                    assert!(gap > 0.003, "{a:?} {b:?}: {gap}");
                }
            }
        }
    }

    #[test]
    fn faces_turn_outward() {
        for (lod, pad) in all() {
            let m = build(lod, pad);
            for t in &m.t {
                let [a, b, c] = t.map(|i| m.v[i as usize]);
                let (d, e): ([f32; 3], [f32; 3]) = (std::array::from_fn(|k| b.p[k] - a.p[k]), std::array::from_fn(|k| c.p[k] - a.p[k]));
                let n = unit([d[1] * e[2] - d[2] * e[1], d[2] * e[0] - d[0] * e[2], d[0] * e[1] - d[1] * e[0]]);
                let s: f32 = (0..3).map(|k| n[k] * (a.n[k] + b.n[k] + c.n[k])).sum();
                assert!(s > 0.0, "lod {lod} {pad:?}: {a:?} {b:?} {c:?}");
            }
        }
    }

    #[test]
    fn normals_pack_like_the_titles() {
        assert_eq!(pack_frame([0.0, 0.0, 1.0], [1.0, 0.0, 0.0, -1.0]) & 0xf_ffff, 0x80200);
        assert_eq!(pack_frame([0.0, 1.0, 0.0], [1.0, 0.0, 0.0, -1.0]) & 0xf_ffff, 0xffe00);
        assert_eq!(pack_frame([0.0, -1.0, 0.0], [1.0, 0.0, 0.0, -1.0]) & 0xf_ffff, 0x200);
        assert_eq!(pack_frame([1.0, 0.0, 0.0], [1.0, 0.0, 0.0, -1.0]) & 0xf_ffff, 0x803ff);
    }

    /// Vertices of the phone as the title has them: normal, tangent, packed.
    #[test]
    fn tangents_pack_like_the_titles() {
        assert_eq!(pack_frame([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0, -1.0]) >> 20, 0xa00);
        for (lod, pad) in all() {
            for v in build(lod, pad).v {
                let d = v.n[0] * v.t[0] + v.n[1] * v.t[1] + v.n[2] * v.t[2];
                assert!(d.abs() < 1e-3 && (v.t[0] * v.t[0] + v.t[1] * v.t[1] + v.t[2] * v.t[2] - 1.0).abs() < 1e-3, "{v:?}");
            }
        }
    }

    /// For `art/bake.py`: `cargo test -- --ignored` writes the close-up mesh to src/art/body.txt.
    #[test]
    #[ignore]
    fn write_mesh() {
        use std::fmt::Write as _;
        let m = build(0, Pad::Plain);
        let mut s = String::new();
        for t in &m.t {
            for v in t.map(|i| m.v[i as usize]) {
                let _ = writeln!(s, "{} {} {} {} {} {} {} {}", v.p[0], v.p[1], v.p[2], v.n[0], v.n[1], v.n[2], v.uv[0], v.uv[1]);
            }
        }
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/art/body.txt"), s).unwrap();
    }

    #[test]
    fn texture_spots_stay_on_the_picture() {
        for (lod, pad) in all() {
            assert!(build(lod, pad).v.iter().all(|v| v.uv.iter().all(|c| (0.0..=1.0).contains(c))));
        }
    }
}
