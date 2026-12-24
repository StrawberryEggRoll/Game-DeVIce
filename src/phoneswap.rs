//! Phone -> Game Boy Color: while the handheld is out, the model of the phone in the character's hand is
//! the Game Boy's (`body`), written over the phone's own in the game's memory, and its screen quad is the
//! Game Boy's lens and print. Put away = the original bytes go back.
//!
//! How (build 1.0.2.1): the held phone is an object in the pool whose header pointer sits at title +
//! 0xABBE2E8 (stride 0x110); entity +0x20 archetype (+0x60 = model key), +0x28 handler. Handler +0x8 is the
//! model, +0x10 of that its geometry: eight parts at +0x290 or six at +0x230, 0x40 bytes each, with the triangles
//! (meshlets: `body::meshlets`) at +0 and the vertex buffer at +0x28. A vertex buffer: u32 0x4042, stream
//! table (offset / 2 << 8 | format), box offset f32x3 +0x60, axis mode +0x6C, box step f32x3 +0x70, 8-byte
//! position words from +0x80 (24/24/16-bit; after Modmee's notes), then the other streams.
//!
//! The lit display is a separate attached model. A stock quad carries the lens.
//! With the Windows stream installed the display can carry the entire textured
//! handheld. The handset parts are then hidden while the app is open.
//!
//! The model belongs to every phone of its kind, so any other one on screen at that moment changes too.

#[cfg(windows)]
use crate::windows::world::{Host, LogLevel};
#[cfg(not(windows))]
use pengvin_mod::{Host, LogLevel};

use crate::body::{self, Pad};

#[cfg(windows)]
#[path = "windows/shell.rs"]
mod shell;
#[cfg(windows)]
#[path = "windows/mounted.rs"]
mod mounted;

const OBJECT_POOL: usize = 0x0ABB_E2E8;
/// Parts of other objects that move with them, such as the picture on the phone; +0x100 = the whole.
const ATTACHED_POOL: usize = 0x0ABB_E810;
const TEXTURE_NAME: usize = 0x050E_2130;
const TEXTURE_NAME_BYTES: [u8; 16] = [0x0f, 0xb6, 0x41, 0x04, 0x48, 0x8d, 0x15, 0xe5, 0xad, 0x1b, 0x04, 0x48, 0x8b, 0x04, 0xc2, 0x48];
/// The phone body's own colour, and its metal and roughness.
const CLEAN: u64 = 0xa7de_d8cf_adfb_de6e;
const SHINE: u64 = 0x92df_2e0c_70c2_2fba;
const ENTITY_TO_GUID: usize = 0x002A_6520;
const ENTITY_TO_GUID_BYTES: [u8; 16] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0xc5, 0xf8, 0x57, 0xc0, 0x48, 0x89, 0xd6];

// Phone model space (metres): x = width, y = thickness (screen faces -y), z = length (+z = top).
/// The lens (the black glass around the LCD) on the Game Boy's face: the phone's screen quad.
pub const LENS_W: f32 = 0.0668;
pub const LENS_H: f32 = 0.0580;
/// From the shell's top edge to the lens.
pub const LENS_TOP: f32 = 0.0053;
/// The live picture's glow: the name of that number among its material's (hash, then its size and place).
const GLOW: [u32; 2] = [0x5eeb_ed48, 0x0040_1803];
/// How far the surface stands out of the face.
#[cfg(not(windows))]
const LENS_OUT: f32 = 0.0004;
#[cfg(windows)]
const LENS_OUT: f32 = body::PLATE_OUT;
pub const LENS_X: f32 = -0.00012;

/// Meshlets, triangles and vertex places, followed by what the part becomes.
type Counts = (usize, usize, usize);
const PARTS: [(Counts, Part); 8] = [
    ((9, 1026, 991), Part::Body(0)),
    ((2, 208, 171), Part::Gone),
    ((1, 2, 4), Part::Glass),
    ((5, 328, 517), Part::Body(1)),
    ((1, 66, 74), Part::Gone),
    ((1, 2, 4), Part::Glass),
    ((1, 64, 101), Part::Body(2)),
    ((1, 2, 4), Part::Glass),
];

struct Layout {
    offset: usize,
    parts: &'static [(Counts, Part)],
    glass: usize,
    // The vertex count can be lower than the number of meshlet vertex places.
    vertices: Option<&'static [usize]>,
}

const EIGHT: Layout = Layout { offset: 0x290, parts: &PARTS, glass: 2, vertices: None };

// This handset combines the shell and trim at each of its three detail levels.
#[cfg(windows)]
const SIX: Layout = Layout {
    offset: 0x230,
    parts: &[
        ((20, 2240, 2385), Part::Body(0)),
        ((1, 92, 81), Part::Glass),
        ((12, 1192, 1518), Part::Body(1)),
        ((1, 52, 44), Part::Glass),
        ((7, 521, 791), Part::Body(2)),
        ((1, 42, 36), Part::Glass),
    ],
    glass: 1,
    vertices: Some(&[2326, 81, 1492, 44, 782, 36]),
};

impl Layout {
    fn at(&self, geometry: usize, i: usize) -> usize {
        geometry + self.offset + i * 0x40
    }

    fn check_part(&self, h: &Host, geometry: usize, i: usize) -> Result<usize, String> {
        let at = self.at(geometry, i);
        let c = rd(h, at + 8).ok_or_else(|| format!("cannot read part {i}"))?;
        let have = (c & 0xffff, c >> 16 & 0xffff, c >> 40);
        let expected = self.parts[i].0;
        if have != expected {
            return Err(format!("part {i} at +{:#x} expected {expected:?}, saw {have:?}", at - geometry));
        }
        Ok(at)
    }
}

#[derive(Clone, Copy)]
enum Part {
    /// The phone's shell: the Game Boy at this level of detail.
    Body(usize),
    /// The phone's trim: not there.
    Gone,
    /// The dark glass behind the live picture: not there either, the lens is painted on the shell. It says
    /// where the live picture is.
    Glass,
}

/// One stretch of the model: what was there and what is there now.
struct Patch {
    at: usize,
    orig: Vec<u8>,
    ours: Vec<u8>,
    #[cfg(windows)]
    geometry: Option<Geometry>,
}

// A streamed vertex or meshlet buffer. The GPU value is an identity token
// only. All reads and writes are through the verified system allocation.
#[cfg(windows)]
#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    header: usize,
    gpu: usize,
    layout: usize,
}

#[cfg(windows)]
impl Geometry {
    fn read(h: &Host, header: usize, at: usize, len: usize) -> Option<Self> {
        if !ptr_ok(header) || rd(h, header + 0x18)? != at || !ptr_ok(at) {
            return None;
        }
        let layout = rd(h, header + 8)?;
        let capacity = (layout & 0xffff_ffff) * ((layout >> 32) & 0xfff);
        let bind = layout >> 48;
        let gpu = rd(h, header + 0x38)?;
        if len == 0 || len > capacity || capacity > 16 * 1024 * 1024 || bind & 4 != 0 || !ptr_ok(gpu) {
            return None;
        }
        Some(Self { header, gpu, layout })
    }
}

impl Patch {
    fn new(at: usize, orig: Vec<u8>, ours: Vec<u8>) -> Self {
        Self { at, orig, ours, #[cfg(windows)] geometry: None }
    }

    #[cfg(windows)]
    fn attach(&mut self, h: &Host, header: usize) -> Result<(), String> {
        let len = self.ours.len();
        let geometry = Geometry::read(h, header, self.at, len)
            .ok_or("unrecognized geometry allocation")?;
        if geometry.gpu != self.at && !h.sync_geometry(self.at, len, false) {
            return Err("launcher or streamed buffer is not supported for GPU uploads".into());
        }
        self.geometry = Some(geometry);
        Ok(())
    }

    // Compare before every edit, including rollback, so a newly streamed
    // object at the same address cannot inherit another object's vertices.
    fn replace(&self, h: &Host, before: &[u8], after: &[u8]) -> bool {
        if before.len() != after.len() || before.len() != self.orig.len() { return false; }
        #[cfg(windows)]
        if let Some(geom) = self.geometry {
            if Geometry::read(h, geom.header, self.at, after.len()) != Some(geom) { return false; }
        }
        let mut now = vec![0; before.len()];
        if !h.memory().read(self.at, &mut now) || now != before { return false; }
        // SAFETY: the caller checked the layout, stream identity and old bytes.
        if !unsafe { h.memory().write(self.at, after) } { return false; }
        #[cfg(windows)]
        if self.geometry.is_some_and(|geom| geom.gpu != self.at) &&
            !h.sync_geometry(self.at, after.len(), true) {
            // Keep the original CPU bytes on a failed restore. Otherwise undo
            // only this attempted edit, leaving the previous patch restorable.
            if after != self.orig && h.read(self.at, &mut now) && now == after {
                unsafe { h.write(self.at, before); }
            }
            return false;
        }
        true
    }
}

/// One level of the body among the patches: which one holds its triangles (its vertices come next), and the
/// phone's numbers for it.
#[derive(Clone, Copy)]
struct Level {
    patch: usize,
    lod: usize,
    counts: (usize, usize, usize),
}

/// The body material's pictures as the renderer sees them: numbers in the list of all textures. Slot 0 is
/// the phone's colour and slot 5 how it shines, both in a format the host can't repaint. Slot 3, the worn
/// look, and slot 1, the tint mask, it can: while the Game Boy is out slot 0 shows slot 3's picture and
/// slot 5 slot 1's (metal, roughness, -, tint).
struct Colour {
    table: usize,
    /// Slot, whose picture it gets, its own number, the number it has from us (0 = none yet).
    slots: [(usize, usize, u32, u32); 2],
}

#[derive(Default)]
pub struct Swap {
    patches: Vec<Patch>,
    colour: Option<Colour>,
    /// Where the live picture goes: its corners in the picture's own space, while it is still to be found.
    lens: Option<[[f32; 3]; 2]>,
    /// Which of the patches is the live picture's glow.
    glow: Option<usize>,
    /// The body's levels, where the middle of its front is in the phone's space, and the buttons it has now.
    levels: Vec<Level>,
    face: [f32; 3],
    pad: Pad,
    #[cfg(windows)]
    pub shell: u32,
    #[cfg(windows)]
    finish: Option<shell::Finish>,
    #[cfg(windows)]
    model: Option<mounted::Model>,
    tint: u32,
    pub tries: u32,
    /// The held phone's entity.
    pub phone: Option<usize>,
}

fn rd(h: &Host, a: usize) -> Option<usize> {
    let mut b = [0u8; 8];
    (a >= 0x1_0000 && h.memory().read(a, &mut b)).then(|| u64::from_le_bytes(b) as usize)
}
fn r32(h: &Host, a: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    (a >= 0x1_0000 && h.memory().read(a, &mut b)).then(|| u32::from_le_bytes(b))
}
fn ptr_ok(v: usize) -> bool {
    (0x1_0000..0x7FFF_FFFF_0000).contains(&v) && v & 7 == 0
}

fn guid_of(h: &Host, base: usize, ent: usize) -> Option<(u64, u64)> {
    #[repr(align(16))]
    struct A([u64; 2]);
    let mut out = A([0; 2]);
    let ptr = std::ptr::from_mut(&mut out.0) as u64;
    // SAFETY: the title's entity-to-handle routine (bytes checked), a live pool entry, a 16-aligned out buffer;
    // the host runs it under a fault guard.
    unsafe { h.memory().call_win64(base + ENTITY_TO_GUID, &[ent as u64, ptr, 2]) }.ok()?;
    Some((out.0[0], out.0[1]))
}

/// A pool of entities: where it is, the size of one and which are in use.
fn pool(h: &Host, at: usize, stride: usize) -> Option<(usize, Vec<bool>)> {
    let pool = rd(h, h.title_base() + at).filter(|v| ptr_ok(*v))?;
    let storage = rd(h, pool).filter(|v| ptr_ok(*v))?;
    let cap = r32(h, pool + 12)? as usize;
    let slots = rd(h, pool + 0x28).filter(|v| ptr_ok(*v))?;
    let mask = r32(h, pool + 0x30)?;
    if r32(h, pool + 8)? as usize != stride || cap == 0 || cap > 65536 || mask == 0 {
        return None;
    }
    let mut b = vec![0u8; 4 * cap];
    let ok = h.memory().read(slots, &mut b);
    ok.then(|| (storage, b.as_chunks::<4>().0.iter().map(|s| u32::from_le_bytes(*s) & mask == mask).collect()))
}

/// The live picture attached to `phone`, either the stock quad or the expanded display.
fn picture_of(h: &Host, phone: usize) -> Result<(usize, usize), &'static str> {
    const STRIDE: usize = 0x130;
    let next = |a: usize| rd(h, a).filter(|v| ptr_ok(*v));
    let (storage, used) = pool(h, ATTACHED_POOL, STRIDE).ok_or("attached screen pool unavailable")?;
    // Unused rows may be unmapped even while the screen is live.
    let mut missing = "no screen attached to this handset";
    (0..used.len()).filter(|i| used[*i]).find_map(|i| {
        let row = storage + i * STRIDE;
        if rd(h, row + 0x100) != Some(phone) { return None; }
        missing = "attached object has no readable screen quad";
        let geometry = next(next(next(row + 0x28)? + 8)? + 0x10)?;
        let part = geometry + 0xE0;
        let c = rd(h, part + 8)?;
        let counts = (c & 0xffff, c >> 16 & 0xffff, c >> 40);
        #[cfg(windows)]
        let supported = counts == (1, 2, 4) || counts == mounted::COUNTS;
        #[cfg(not(windows))]
        let supported = counts == (1, 2, 4);
        supported.then_some(())?;
        Some((next(next(part + 0x28)? + 0x18)?, geometry))
    }).ok_or(missing)
}

/// Where the live picture's glow stands: geometry +0x48 leads to the material's numbers, which begin after
/// their own address; the list of their names ends where that address is.
fn glow_of(h: &Host, geometry: usize) -> Option<usize> {
    let numbers = rd(h, geometry + 0x48).filter(|v| ptr_ok(*v))?;
    let mut names = [0u8; 0x240];
    let want: [u8; 8] = (u64::from(GLOW[0]) | u64::from(GLOW[1]) << 32).to_le_bytes();
    let known = h.memory().read(numbers - names.len(), &mut names) && names.chunks_exact(8).any(|c| c == want);
    let at = numbers + 8 + (GLOW[1] >> 8 & 0x3fff) as usize;
    (known && rd(h, numbers) == Some(numbers + 8) && r32(h, at) == Some(1f32.to_bits())).then_some(at)
}

/// Spreads the picture's four corners (axis mode 2: x, y, z as they are) from `low` to `high`; false when
/// they aren't a flat upright quad about the middle.
fn place_corners(raw: &mut [u8], [low, high]: [[f32; 3]; 2]) -> bool {
    let mut flat = [0u8; 0x80];
    flat.copy_from_slice(&raw[..0x80]);
    if flat[0x6C..0x70] != [2, 0, 0, 0] {
        return false;
    }
    flat[0x6C] = 1;
    // Mode 1 hands out (s1, s2, s0): turn them back.
    let Some(pts) = decode(&flat, &raw[0x80..], 4) else { return false };
    let pts: Vec<[f32; 3]> = pts.iter().map(|p| [p[2], p[0], p[1]]).collect();
    if pts.iter().any(|p| !(0.02..0.06).contains(&p[0].abs()) || !(0.04..0.09).contains(&p[1].abs()) || p[2].abs() > 0.001) {
        return false;
    }
    let to = |p: &[f32; 3]| {
        let q = [if p[0] > 0.0 { high[0] } else { low[0] }, if p[1] > 0.0 { high[1] } else { low[1] }, low[2]];
        [q[1], q[2], q[0]]
    };
    let (bx, w) = encode(&flat, &pts.iter().map(to).collect::<Vec<_>>(), &[]);
    raw[0x60..0x6C].copy_from_slice(&bx[..0xC]);
    raw[0x70..0x80].copy_from_slice(&bx[0x10..]);
    raw[0x80..0x80 + w.len()].copy_from_slice(&w);
    true
}

/// The held phone's entity: an object-pool entry of model `key` whose handle is `handle`.
pub fn find_entity(h: &Host, handle: (u64, u64), key: u64) -> Option<usize> {
    let base = h.title_base();
    let mut b = [0u8; 16];
    if base == 0 || !h.memory().read(base + ENTITY_TO_GUID, &mut b) || b != ENTITY_TO_GUID_BYTES {
        return None;
    }
    #[cfg(windows)]
    {
        // The 1.0.2.1 VISE menu resolves the aligned two-slot GUID this way.
        // Require the reverse lookup and the model to agree before using it.
        #[repr(align(16))]
        struct Aligned([u64; 2]);
        let guid = Aligned([handle.0, handle.1]);
        let ptr = guid.0.as_ptr() as u64;
        if let Ok(entity) = unsafe { h.call_win64(base + 0x0043_72D0, &[ptr]) } {
            let e = entity as usize;
            if ptr_ok(e) && let Some(arch) = rd(h, e + 0x20).filter(|a| ptr_ok(*a))
                && rd(h, arch + 0x60) == Some(key as usize) && guid_of(h, base, e) == Some(handle) {
                return Some(e);
            }
        }
    }
    let (storage, used) = pool(h, OBJECT_POOL, 0x110)?;
    for (i, _) in used.iter().enumerate().filter(|u| *u.1) {
        let e = storage + i * 0x110;
        let Some(arch) = rd(h, e + 0x20).filter(|a| ptr_ok(*a)) else { continue };
        if rd(h, arch + 0x60).map(|k| k as u64) != Some(key) {
            continue;
        }
        if guid_of(h, base, e) == Some(handle) {
            return Some(e);
        }
    }
    None
}

pub fn vb_count(hdr: &[u8]) -> Option<usize> {
    let u = |o: usize| u32::from_le_bytes(hdr[o..o + 4].try_into().unwrap());
    if hdr.len() < 0x80 || u(0) != 0x4042 {
        return None;
    }
    let mut mn = u32::MAX;
    for s in 1..23usize {
        let v = u(s * 4);
        let off = (v >> 8) * 2;
        if v != 0 && s * 4 < 0x5C && off > 0x80 && off < mn {
            mn = off;
        }
    }
    let n = (mn != u32::MAX).then(|| (mn - 0x80) / 8)? as usize;
    (1..=20_000).contains(&n).then_some(n)
}

fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

/// Model-space positions of a block (header `hdr`, words `w`).
fn decode(hdr: &[u8], w: &[u8], n: usize) -> Option<Vec<[f32; 3]>> {
    let off = [f32_at(hdr, 0x60), f32_at(hdr, 0x64), f32_at(hdr, 0x68)];
    let rot = u32::from_le_bytes(hdr[0x6C..0x70].try_into().unwrap());
    let sc = [f32_at(hdr, 0x70), f32_at(hdr, 0x74), f32_at(hdr, 0x78)];
    if rot != 1 {
        return None; // the phone's blocks are all mode 1; anything else isn't ours to touch
    }
    Some(
        (0..n)
            .map(|i| {
                let o = i * 8;
                let q = |k: usize| u32::from(u16::from_le_bytes([w[o + 2 * k], w[o + 2 * k + 1]]));
                let c = [(q(1) << 8) | (q(0) >> 8), (q(2) << 8) | (q(0) & 255), q(3)];
                let s: [f32; 3] = std::array::from_fn(|k| c[k] as f32 * sc[k] + off[k]);
                [s[1], s[2], s[0]] // mode 1: model = (s1, s2, s0)
            })
            .collect(),
    )
}

/// Box bytes (+0x60..+0x80, keeping the axis mode and the last word) and words for model-space points; the box
/// has room for the points `also`.
fn encode(hdr: &[u8], pts: &[[f32; 3]], also: &[[f32; 3]]) -> ([u8; 0x20], Vec<u8>) {
    let order = |p: &[f32; 3]| [f64::from(p[2]), f64::from(p[0]), f64::from(p[1])];
    let stored: Vec<[f64; 3]> = pts.iter().map(order).collect();
    let tops = [f64::from((1u32 << 24) - 1), f64::from((1u32 << 24) - 1), f64::from((1u32 << 16) - 1)];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for s in stored.iter().copied().chain(also.iter().map(order)) {
        for k in 0..3 {
            lo[k] = lo[k].min(s[k]);
            hi[k] = hi[k].max(s[k]);
        }
    }
    let sc: [f64; 3] = std::array::from_fn(|k| ((hi[k] - lo[k]) / tops[k]).max(1e-9));
    let mut bx = [0u8; 0x20];
    bx.copy_from_slice(&hdr[0x60..0x80]);
    for k in 0..3 {
        bx[k * 4..k * 4 + 4].copy_from_slice(&(lo[k] as f32).to_le_bytes());
        bx[0x10 + k * 4..0x14 + k * 4].copy_from_slice(&(sc[k] as f32).to_le_bytes());
    }
    // Quantize against the f32 box the game will actually read.
    let lo32: [f64; 3] = std::array::from_fn(|k| f64::from(lo[k] as f32));
    let sc32: [f64; 3] = std::array::from_fn(|k| f64::from(sc[k] as f32));
    let mut w = Vec::with_capacity(pts.len() * 8);
    for s in &stored {
        let c: [u32; 3] = std::array::from_fn(|k| ((s[k] - lo32[k]) / sc32[k]).round().clamp(0.0, tops[k]) as u32);
        let w0 = ((c[0] & 0xff) << 8) | (c[1] & 0xff);
        for v in [w0, c[0] >> 8, c[1] >> 8, c[2]] {
            w.extend_from_slice(&(v as u16).to_le_bytes());
        }
    }
    (bx, w)
}

/// The bytes of a stream of a vertex buffer of `n` vertices, 4 bytes each, if it has the format `kind`.
fn stream(raw: &[u8], n: usize, s: usize, kind: u32) -> Option<std::ops::Range<usize>> {
    let v = u32::from_le_bytes(raw[s * 4..s * 4 + 4].try_into().unwrap());
    let at = (v >> 8) as usize * 2;
    (v & 0xff == kind && at >= 0x80 && at + 4 * n <= raw.len()).then(|| at..at + 4 * n)
}

/// The whole vertex buffer at `at`: its header, positions and the other streams.
fn buffer(h: &Host, at: usize) -> Option<(usize, Vec<u8>)> {
    let mut hdr = [0u8; 0x80];
    if !h.memory().read(at, &mut hdr) {
        return None;
    }
    let n = vb_count(&hdr)?;
    let end = (1..23)
        .map(|s| u32::from_le_bytes(hdr[s * 4..s * 4 + 4].try_into().unwrap()))
        .filter(|v| *v != 0 && (v >> 8) * 2 > 0x80)
        .map(|v| (v >> 8) as usize * 2 + 4 * n)
        .max()?;
    if end > 256*1024 || end < 0x80 + n*8 { return None; }
    let mut raw = vec![0u8; end];
    h.memory().read(at, &mut raw).then_some((n, raw))
}

fn points(raw: &[u8], n: usize) -> Option<Vec<[f32; 3]>> {
    decode(&raw[..0x80], &raw[0x80..], n)
}

fn place(raw: &mut [u8], pts: &[[f32; 3]], also: &[[f32; 3]]) {
    let (bx, w) = encode(&raw[..0x80], pts, also);
    raw[0x60..0x80].copy_from_slice(&bx);
    raw[0x80..0x80 + w.len()].copy_from_slice(&w);
}

/// The Game Boy at level `lod` with these buttons in place of the phone's own vertices `raw` and triangles `old`:
/// the triangles without the console's own buttons, with them, and the vertices.
fn body_for(raw: &[u8], old: &[u8], Level { lod, counts, .. }: Level, pad: Pad, face: [f32; 3], tint: u32) -> Result<[Vec<u8>; 3], String> {
    let n = vb_count(&raw[..0x80]).ok_or("unknown vertex buffer")?;
    // Even the smallest six-part body has room for the original curved
    // silhouette. Keep the eight-part handset's tighter per-LOD budgets.
    let detail = if cfg!(windows) && counts != PARTS[lod * 3].0 { 0 } else { lod };
    let (mut mesh, shell_end) = body::in_hand(detail, pad);
    if mesh.v.len() > n {
        return Err(format!("{} vertices don't fit in {n}", mesh.v.len()));
    }
    let put = |p: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| face[k] + p[k]) };
    let at = |k: usize| mesh.v[if k < mesh.v.len() { k } else { 0 }];
    let mut ours = raw.to_vec();
    // The same box with every console's buttons, so that the shell's numbers stay the same.
    let all: Vec<[f32; 3]> = Pad::ALL.iter().flat_map(|p| body::in_hand(detail, *p).0.v).map(|v| put(v.p)).collect();
    place(&mut ours, &(0..n).map(|k| put(at(k).p)).collect::<Vec<_>>(), &all);
    // The VISE donor material still uses the phone atlas. The old Game Boy
    // UVs stretched its camera and case print across the entire front. Use
    // one point per material. The six-part case uses a normal and material
    // mask. The eight-part model has a white tintable swatch and dark trim.
    let uv = |k: usize| {
        if !cfg!(windows) { return body::pack_uv(at(k).uv); }
        let (plastic, keys) = if counts == PARTS[lod * 3].0 {
            ([0.64160156, 0.04003906], [0.09863281, 0.15332031])
        } else {
            ([0.33251953, 0.12158203], [0.031, 0.171])
        };
        body::pack_uv(if k < shell_end { plastic } else { keys })
    };
    // Colour, normal, the two texture spots.
    for (s, kind, value) in [
        (1, 0x26, &(|k| if k < shell_end { tint } else { u32::MAX }) as &dyn Fn(usize) -> u32),
        (2, 0x21, &|k| body::pack_frame(at(k).n, at(k).t)),
        (3, 0x28, &uv),
        (4, 0x28, &uv),
    ] {
        let r = stream(raw, n, s, kind).ok_or_else(|| format!("stream {s} isn't what it was"))?;
        for (k, b) in ours[r].chunks_exact_mut(4).enumerate() {
            b.copy_from_slice(&value(k).to_le_bytes());
        }
    }
    let full = body::meshlets(&mesh, counts, old).ok_or("unknown triangle data")?;
    mesh.t.truncate(mesh.same);
    let bare = body::meshlets(&mesh, counts, old).ok_or("unknown triangle data")?;
    Ok([bare, full, ours])
}

/// The material's picture table: shader group +0x80 is the body's material, +0x10 of it the list of texture
/// references and +0x30 its data for the renderer, whose +0x10 is the table. Checked by the textures' names.
fn colour_of(h: &Host, geometry: usize) -> Option<Colour> {
    let next = |a: usize| rd(h, a).filter(|v| ptr_ok(*v));
    let name = |slot: usize| -> Option<u64> {
        let r = rd(h, next(geometry + 0x90)? + 8 * slot)?;
        let r = (r >> 63 == 1).then_some(r & (usize::MAX >> 1)).filter(|v| ptr_ok(*v))?;
        // SAFETY: the title's "name of this texture" routine (bytes checked below), a live texture reference;
        // the host runs it under a fault guard.
        unsafe { h.memory().call_win64(h.title_base() + TEXTURE_NAME, &[r as u64]) }.ok()
    };
    let mut b = [0u8; 16];
    if !h.memory().read(h.title_base() + TEXTURE_NAME, &mut b) || b != TEXTURE_NAME_BYTES {
        return None;
    }
    if [name(0)?, name(3)?, name(5)?, name(1)?] != [CLEAN, crate::skin::COLOUR, SHINE, crate::skin::MASK] {
        return None;
    }
    let table = next(next(geometry + 0xB0)? + 0x10)?;
    Some(Colour { table, slots: [(0, 3, r32(h, table)?, 0), (5, 1, r32(h, table + 20)?, 0)] })
}

impl Colour {
    fn put(&self, h: &Host, slot: usize, v: u32) -> bool {
        // SAFETY: a number in the material's own table, found through checked pointers.
        unsafe { h.memory().write(self.table + 4 * slot, &v.to_le_bytes()) }
    }

    /// Once per tick: the numbers change when the textures stream.
    fn keep(&mut self, h: &Host) {
        for i in 0..self.slots.len() {
            let (slot, from, own, ours) = self.slots[i];
            let (Some(now), Some(want)) = (r32(h, self.table + 4 * slot), r32(h, self.table + 4 * from)) else { return };
            if want == 0 || now == want {
                continue;
            }
            let own = if now == ours { own } else { now };
            self.slots[i] = (slot, from, own, if self.put(h, slot, want) { want } else { ours });
        }
    }

    fn restore(&self, h: &Host) {
        for (slot, _, own, ours) in self.slots {
            if ours != 0 && r32(h, self.table + 4 * slot) == Some(ours) {
                self.put(h, slot, own);
            }
        }
    }
}

impl Swap {
    fn layout(&self, _h: &Host) -> &'static Layout {
        #[cfg(windows)]
        if let Some(arch) = self.phone.and_then(|e| rd(_h, e + 0x20)).filter(|a| ptr_ok(*a))
            && rd(_h, arch + 0x60) == Some(0xf16c_7bad_368c_5ade) {
            return &SIX;
        }
        &EIGHT
    }

    // Identify a separate GPU copy before drawing. The individual streams
    // and their upload support are preflighted together in apply().
    #[cfg(windows)]
    pub fn shared_buffers(&self, h: &Host, handler: usize) -> Result<bool, String> {
        let next = |a| rd(h, a).filter(|v| ptr_ok(*v));
        let geometry = next(handler + 8).and_then(|root| next(root + 0x10))
            .ok_or("handset geometry unavailable")?;
        let direct = |slot: usize| {
            let header = next(slot)?;
            Some(next(header + 0x18)? == next(header + 0x38)?)
        };
        let layout = self.layout(h);
        let mut shared = true;
        for (i, &(_, part)) in layout.parts.iter().enumerate() {
            let at = layout.check_part(h, geometry, i)?;
            if matches!(part, Part::Body(_)) {
                shared &= direct(at).ok_or_else(|| format!("part {i} missing meshlet allocation"))?;
            }
            shared &= direct(at + 0x28).ok_or_else(|| format!("part {i} missing vertex allocation"))?;
        }
        let (_, screen) = picture_of(h, self.phone.ok_or("handset missing")?)?;
        shared &= direct(screen + 0xE0 + 0x28).ok_or("missing screen allocation")?;
        if rd(h, screen + 0xE0 + 8).is_some_and(|c| (c & 0xffff) == mounted::COUNTS.0) {
            shared &= direct(screen + 0xE0).ok_or("missing screen triangles")?;
        }
        Ok(shared)
    }

    /// Makes the live picture on `phone` the lens, once it is there.
    pub fn light(&mut self, h: &Host, phone: usize) {
        let Some(lens) = self.lens else { return };
        let Ok((vertices, geometry)) = picture_of(h, phone) else { return };
        let Some((4, raw)) = buffer(h, vertices) else { return };
        let mut ours = raw.clone();
        if !place_corners(&mut ours, lens) {
            return;
        }
        let patch = Patch::new(vertices, raw, ours);
        #[cfg(windows)]
        let patch = {
            let mut patch = patch;
            let Some(header) = rd(h, geometry + 0xE0 + 0x28) else { return };
            if patch.attach(h, header).is_err() { return; }
            patch
        };
        let ok = patch.replace(h, &patch.orig, &patch.ours);
        if !ok { return; }
        self.patches.push(patch);
        self.lens = None;
        let glow = glow_of(h, geometry);
        h.log(LogLevel::Info, &format!("model swap: the live picture is the lens ({ok}), its glow {}", if glow.is_some() { "found" } else { "unknown" }));
        if let Some(at) = glow {
            let own = 1f32.to_le_bytes().to_vec();
            self.glow = Some(self.patches.len());
            self.patches.push(Patch::new(at, own.clone(), own));
        }
    }

    /// Once per tick while the handheld is out; `glow` = how strongly its LCD shines (a phone's screen: 1).
    pub fn keep(&mut self, h: &Host, glow: f32) {
        if let Some(c) = &mut self.colour {
            c.keep(h);
        }
        if let Some(p) = self.glow.and_then(|i| self.patches.get_mut(i)) {
            let want = glow.to_le_bytes();
            // SAFETY: the number `glow_of` found by its name in the live picture's material.
            if p.ours != want && r32(h, p.at).is_some_and(|v| v.to_le_bytes() == p.ours.as_slice()) && unsafe { h.memory().write(p.at, &want) } {
                p.ours = want.to_vec();
            }
        }
    }

    #[cfg(windows)]
    pub fn lit(&self) -> bool { self.active() && self.lens.is_none() }

    #[cfg(windows)]
    pub fn full_model(&self) -> bool { self.model.is_some() }

    /// Only compensate for display gain we actually managed to write.
    #[cfg(windows)]
    pub fn applied_glow(&self) -> f32 {
        self.glow.and_then(|i| self.patches.get(i))
            .and_then(|p| p.ours.as_slice().try_into().ok())
            .map_or(1., f32::from_le_bytes)
    }

    pub fn active(&self) -> bool {
        !self.patches.is_empty()
    }

    // Tint all shell vertices, including the sides and rear, on materials
    // that support vertex colour. PengVIn supplies its own coloured texture.
    fn shell_tint(&self) -> u32 {
        #[cfg(windows)]
        {
            let [r, g, b] = crate::art::colour(self.shell);
            u32::from_le_bytes([r, g, b, 255])
        }
        #[cfg(not(windows))]
        { u32::MAX }
    }

    /// Updates the controls or the shell colour while the handheld is out.
    pub fn fit(&mut self, h: &Host, pad: Pad) {
        #[cfg(windows)]
        if let Some(m) = &mut self.model {
            m.update(h, pad, &mut self.patches);
            return;
        }
        let tint = self.shell_tint();
        // Front key layouts change in the textured print on Windows. Only
        // the rear shoulder buttons require a different set of triangles.
        let same_shape = self.pad == pad || (cfg!(windows) && self.pad.shoulders() == pad.shoulders());
        if !self.active() || (same_shape && self.tint == tint) {
            return;
        }
        #[cfg(windows)]
        if self.tint != tint && let Some(finish) = &mut self.finish {
            finish.update(h, self.shell);
        }
        let colour_only = same_shape;
        self.pad = pad;
        self.tint = tint;
        let mut done = 0;
        for level in self.levels.clone() {
            let [triangles, vertices, ..] = &mut self.patches[level.patch..] else { continue };
            // The game may have streamed the model out and reused its place.
            let still = |p: &Patch| {
                let mut now = vec![0u8; p.ours.len()];
                h.memory().read(p.at, &mut now) && now == p.ours
            };
            let Ok([bare, full, places]) = body_for(&vertices.orig, &triangles.orig, level, pad, self.face, tint) else { continue };
            if !still(triangles) || !still(vertices) {
                continue;
            }
            if colour_only {
                if vertices.replace(h, &vertices.ours, &places) {
                    vertices.ours = places;
                    done += 1;
                }
                continue;
            }
            // The card may draw in between: first the old buttons' triangles go, then the new ones' vertices
            // come, then their triangles. The shell stays what it is all the while.
            // Retain the last *successful* write for rollback even on partial failure.
            {
                if !triangles.replace(h, &triangles.ours, &bare) { continue; }
                triangles.ours = bare;
                if !vertices.replace(h, &vertices.ours, &places) { continue; }
                vertices.ours = places;
                if !triangles.replace(h, &triangles.ours, &full) { continue; }
                triangles.ours = full;
                done += 1;
            }
        }
        h.log(LogLevel::Info, &format!("model swap: buttons {pad:?}, {done} of {} levels", self.levels.len()));
    }

    /// Makes the phone whose handler is `handler` the Game Boy with these buttons; Err says what was missing.
    pub fn apply(&mut self, h: &Host, handler: usize, pad: Pad) -> Result<(), String> {
        if self.active() {
            return Ok(());
        }
        let next = |a: usize| rd(h, a).filter(|v| ptr_ok(*v));
        let geometry = next(handler + 8).and_then(|root| next(root + 0x10)).ok_or("the phone's model isn't there yet")?;
        // Everything is read and made first, so that nothing changes unless all of it can.
        let layout = self.layout(h);
        let mut found = Vec::with_capacity(layout.parts.len());
        for (i, &(counts, part)) in layout.parts.iter().enumerate() {
            let at = layout.check_part(h, geometry, i)?;
            let info = next(at).ok_or("no triangles")?;
            let data = next(info + 0x18).ok_or("no triangle data")?;
            let vertices = next(at + 0x28).and_then(|d| next(d + 0x18)).ok_or("no vertex buffer")?;
            let (n, raw) = buffer(h, vertices).ok_or_else(|| format!("part {i}: unknown vertex buffer at {vertices:#x}"))?;
            if let Some(expected) = layout.vertices && n != expected[i] {
                return Err(format!("part {i} expected {} vertices, saw {n}", expected[i]));
            }
            let pts = points(&raw, n).ok_or_else(|| format!("part {i}: unknown axis mode"))?;
            found.push((counts, part, data, vertices, raw, pts));
        }
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &found[0].5 {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        // Where the middle of the Game Boy's face goes: a third of what it is thicker stands out toward the
        // viewer, the rest lies in the hand.
        let face = [(lo[0] + hi[0]) / 2.0, lo[1] - (body::T - (hi[1] - lo[1])) / 3.0, (lo[2] + hi[2]) / 2.0];
        let put = |p: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| face[k] + p[k]) };
        // The live picture's space: x and up like the phone's, z out of the glass, from the glass's middle.
        let glass = &found[layout.glass].5;
        let span = |k: usize| glass.iter().fold([f32::MAX, f32::MIN], |s, p| [s[0].min(p[k]), s[1].max(p[k])]);
        let mid = |k: usize| (span(k)[0] + span(k)[1]) / 2.0;
        let corner = |x: f32, z: f32| {
            let p = put([x, -LENS_OUT, z]);
            [p[0] - mid(0), p[2] - mid(2), mid(1) - p[1]]
        };
        // Convert shell coordinates to the attached screen. On the six-part
        // case the 72 x 118 mm calibration rectangle measured 1086 x 1783 px
        // against the body's 1175 x 1982 px, with the two origins offset.
        #[cfg(windows)]
        let lens = {
            let panel = |x, z| if layout.parts.len() == SIX.parts.len() {
                corner(0.00010 + x * 0.98733, -0.002055 + z * 0.98255)
            } else {
                corner(x, z)
            };
            [panel(body::PLATE_LEFT, body::PLATE_BOTTOM), panel(body::PLATE_RIGHT, body::PLATE_TOP)]
        };
        #[cfg(not(windows))]
        let top = body::L / 2.0 - LENS_TOP;
        #[cfg(not(windows))]
        let lens = [corner(LENS_X - LENS_W / 2.0, top - LENS_H), corner(LENS_X + LENS_W / 2.0, top)];
        #[cfg(windows)]
        {
            let (_, screen) = picture_of(h, self.phone.ok_or("handset missing")?)?;
            let c = rd(h, screen + 0xE0 + 8).ok_or("missing screen descriptor")?;
            if (c & 0xffff, c >> 16 & 0xffff, c >> 40) == mounted::COUNTS {
                let mut hide = Vec::with_capacity(found.len());
                for (i, (_, _, _, vertices, raw, pts)) in found.into_iter().enumerate() {
                    let at = layout.check_part(h, geometry, i)?;
                    let mut collapsed = raw.clone();
                    place(&mut collapsed, &vec![put([0., body::T / 2., 0.]); pts.len()], &[]);
                    let mut p = Patch::new(vertices, raw, collapsed);
                    p.attach(h, next(at + 0x28).ok_or("missing handset vertices")?)?;
                    hide.push(p);
                }
                return self.mount(h, screen, pad, lens, hide);
            }
        }
        let tint = self.shell_tint();
        let (mut patches, mut levels) = (Vec::new(), Vec::new());
        for (i, (counts, part, data, vertices, raw, pts)) in found.into_iter().enumerate() {
            let ours = match part {
                Part::Gone | Part::Glass => {
                    let mut ours = raw.clone();
                    place(&mut ours, &vec![put([0.0, body::T / 2.0, 0.0]); pts.len()], &[]);
                    ours
                }
                Part::Body(lod) => {
                    let mut old = vec![0u8; body::head(counts.0) + 4 * counts.1 + 2 * counts.2];
                    if !h.memory().read(data, &mut old) {
                        return Err(format!("part {i}: its triangles can't be read"));
                    }
                    let level = Level { patch: patches.len(), lod, counts };
                    let [_, new, ours] = body_for(&raw, &old, level, pad, face, tint).map_err(|why| format!("part {i}: {why}"))?;
                    levels.push(level);
                    patches.push(Patch::new(data, old, new));
                    ours
                }
            };
            patches.push(Patch::new(vertices, raw, ours));
        }
        #[cfg(windows)]
        {
            let (vertices, screen) = picture_of(h, self.phone.ok_or("handset missing")?)?;
            let (4, raw) = buffer(h, vertices).ok_or("missing screen quad")? else {
                return Err("unknown screen quad".into());
            };
            let mut panel = Patch::new(vertices, raw.clone(), raw);
            panel.attach(h, next(screen + 0xE0 + 0x28).ok_or("missing screen buffer")?)?;
            if !place_corners(&mut panel.ours, lens) { return Err("unsupported screen layout".into()); }
            let mut parts = patches.iter_mut();
            for (i, &(_, part)) in layout.parts.iter().enumerate() {
                let at = layout.check_part(h, geometry, i)?;
                if matches!(part, Part::Body(_)) {
                    parts.next().ok_or("missing meshlet patch")?
                        .attach(h, next(at).ok_or("missing meshlets")?)?;
                }
                parts.next().ok_or("missing vertex patch")?
                    .attach(h, next(at + 0x28).ok_or("missing vertex data")?)?;
            }
            for p in &patches {
                let mut now = vec![0; p.orig.len()];
                if !h.memory().read(p.at, &mut now) || now != p.orig { return Err("phone streamed out".into()); }
            }
        }
        let done = patches.iter().take_while(|p| p.replace(h, &p.orig, &p.ours)).count();
        let bad = patches.len() - done;
        h.log(LogLevel::Info, &format!("model swap: {} parts, {} patches, {bad} failed, buttons {pad:?}, phone {lo:.3?}..{hi:.3?}", layout.parts.len(), patches.len()));
        patches.truncate(done);
        (self.patches, self.levels, self.face, self.pad) = (patches, levels, face, pad);
        self.tint = tint;
        self.lens = Some(lens);
        if bad != 0 {
            self.restore(h);
            return Err("could not change all parts of the phone".into());
        }
        #[cfg(windows)]
        { self.finish = shell::Finish::apply(h, geometry, layout, self.shell); }
        #[cfg(not(windows))]
        { self.colour = colour_of(h, geometry);
        if self.colour.is_none() {
            h.log(LogLevel::Warn, "model swap: unknown body material, the shell keeps the phone's colour");
        }
        }
        self.keep(h, 1.0);
        Ok(())
    }

    /// Puts the phone's own model back, where the memory still holds ours (the game may have streamed the
    /// model out and reused it).
    pub fn restore(&mut self, h: &Host) {
        #[cfg(windows)]
        if self.model.take().is_some() {
            // Unhide the phone and restore its two screen triangles before
            // putting the original vertex stream back.
            self.patches.reverse();
        }
        #[cfg(windows)]
        if let Some(finish) = self.finish.take() {
            finish.restore(h);
        }
        if let Some(c) = self.colour.take() {
            c.restore(h);
        }
        self.lens = None;
        self.glow = None;
        self.phone = None;
        self.levels.clear();
        let (mut put, all) = (0, self.patches.len());
        for p in self.patches.drain(..) {
            put += u32::from(p.replace(h, &p.ours, &p.orig));
        }
        if all > 0 {
            h.log(LogLevel::Info, &format!("model swap: put back {put} of {all}"));
        }
    }
}
