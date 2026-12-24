//! Use the display's live texture on the *whole* original Game DeVIce mesh.
//! The local screen stream supplies room, with the stock phone quad at rest.
//! No pointer changes, phone colour overrides or duplicate button planes.
use super::{
    Counts, Host, LogLevel, Pad, Patch, Swap, body, buffer, glow_of, place, place_corners, ptr_ok,
    rd, stream,
};
use crate::{
    model,
    windows::{atlas, world::KEYS},
};
use std::sync::atomic::Ordering;

pub(super) const COUNTS: Counts = (10, 1200, 1200);
const VERTICES: usize = 1024;
const VB_SIZE: usize = 0x80 + VERTICES * 28;
const IB_SIZE: usize = 12 + 16 * COUNTS.0 + 4 * COUNTS.1 + 2 * COUNTS.2;
type Bounds = [[f32; 3]; 2];

pub(super) struct Model {
    lens: Bounds,
    pad: Pad,
    keys: u16,
    // Both requests go through the same guarded geometry uploader as the
    // original handset. No writes are needed just to change shell colour.
    paused: bool,
}

fn pressed(pad: Pad) -> u16 {
    model::steady(KEYS.load(Ordering::Relaxed)) & pad.keys()
}

fn verify(raw: &[u8], indices: &[u8]) -> bool {
    if raw.len() != VB_SIZE
        || indices.len() != IB_SIZE
        || !place_corners(&mut raw.to_vec(), [[0.; 3]; 2])
    {
        return false;
    }
    let word = |at| u32::from_le_bytes(indices[at..][..4].try_into().unwrap());
    if word(0) != 0x8000_000a || word(4) != 1200 || word(8) != 1200 {
        return false;
    }
    // The helper uses the same fixed shares for all ten groups, a stock
    // two-triangle quad, and only degenerate triangles in the unused slots.
    for i in 0..COUNTS.0 {
        if (word(12 + 16 * i) & 0xffff) != (119 | 119 << 7)
            || word(16 + 16 * i) != i as u32 * 120 * 0x10001
        {
            return false;
        }
    }
    for i in 0..COUNTS.1 {
        let expect = match i {
            0 => 0x8080,
            1 => 0x182,
            _ => (i as u32 / 120) << 21,
        };
        if word(body::head(COUNTS.0) + i * 4) != expect {
            return false;
        }
    }
    let places = body::head(COUNTS.0) + COUNTS.1 * 4;
    if indices[places..places + 8] != [0, 0, 1, 0, 2, 0, 3, 0] {
        return false;
    }
    for (s, kind, expected) in [
        (1, 0x26, u32::MAX),
        (2, 0x21, 0x80080200),
        (3, 0x28, 0x20000000),
        (4, 0x28, 0x2000),
        (12, 0x26, u32::MAX),
    ] {
        let Some(r) = stream(raw, VERTICES, s, kind) else {
            return false;
        };
        for (i, pixel) in raw[r].chunks_exact(4).enumerate() {
            let expect = if s == 3 && i < 4 {
                [0x20000000, 0x20002000, 0x2000, 0][i]
            } else {
                expected
            };
            if pixel != expect.to_le_bytes() {
                return false;
            }
        }
    }
    true
}

fn build(pad: Pad, keys: u16) -> body::Mesh {
    let mut mesh = body::build(0, pad);
    model::pose(&mut mesh, pad, keys, |_, _| {});
    mesh
}

fn vertices(raw: &[u8], mesh: &body::Mesh, [lo, hi]: Bounds) -> Result<Vec<u8>, String> {
    if mesh.v.len() > VERTICES || mesh.v.is_empty() {
        return Err("Game Boy vertex budget exceeded".into());
    }
    let mut out = raw.to_vec();
    // Reuse the measured screen-to-hand transform. The whole contour is
    // defined in shell space, so it extends past the old rectangle. Mode 2
    // stores (x, up, out), and place() accepts (up, out, x) for that order.
    let sx = (hi[0] - lo[0]) / (body::PLATE_RIGHT - body::PLATE_LEFT);
    let sz = (hi[1] - lo[1]) / (body::PLATE_TOP - body::PLATE_BOTTOM);
    let points = mesh
        .v
        .iter()
        .map(|v| {
            let [x, y, z] = v.p;
            [
                lo[1] + (z - body::PLATE_BOTTOM) * sz,
                lo[2] - y,
                lo[0] + (x - body::PLATE_LEFT) * sx,
            ]
        })
        .collect::<Vec<_>>();
    if points
        .iter()
        .flatten()
        .any(|v| !v.is_finite() || v.abs() > 0.2)
    {
        return Err("invalid model bounds".into());
    }
    place(&mut out, &points, &[]);
    let n = stream(raw, VERTICES, 2, 0x21)
        .ok_or("missing display normals")?
        .start;
    let u = stream(raw, VERTICES, 3, 0x28)
        .ok_or("missing display coordinates")?
        .start;
    for (i, v) in mesh.v.iter().enumerate() {
        let [x, y, z] = v.n;
        let [a, b, c, d] = v.t;
        let frame = body::pack_frame([x, z, -y], [a, c, -b, d]);
        let uv = body::pack_uv(atlas::uv(v.uv));
        out[n + i * 4..][..4].copy_from_slice(&frame.to_le_bytes());
        out[u + i * 4..][..4].copy_from_slice(&uv.to_le_bytes());
    }
    // UV1 selects the live emissive image. Preserve it and both colour layers.
    Ok(out)
}

impl Model {
    pub(super) fn update(&mut self, h: &Host, pad: Pad, patches: &mut [Patch]) {
        let keys = pressed(pad);
        if self.paused || (pad == self.pad && keys == self.keys) {
            return;
        }
        let [vb, ib, ..] = patches else {
            return;
        };
        let mesh = build(pad, keys);
        let Ok(next) = vertices(&vb.orig, &mesh, self.lens) else {
            return;
        };
        let new_indices = if self.pad == pad {
            None
        } else {
            let Some(data) = body::meshlets(&mesh, COUNTS, &ib.orig) else {
                return;
            };
            Some(data)
        };
        if next != vb.ours && !vb.replace(h, &vb.ours, &next) {
            self.paused = true;
            h.log(
                LogLevel::Warn,
                "3D control animation paused, display allocation changed",
            );
            return;
        }
        if let Some(data) = new_indices {
            if !ib.replace(h, &ib.ours, &data) {
                if !vb.replace(h, &next, &vb.ours) {
                    vb.ours = next;
                }
                self.paused = true;
                h.log(
                    LogLevel::Warn,
                    "3D control update declined, preserving previous layout",
                );
                return;
            }
            ib.ours = data;
        }
        vb.ours = next;
        self.pad = pad;
        self.keys = keys;
    }
}

impl Swap {
    pub(super) fn mount(
        &mut self,
        h: &Host,
        screen: usize,
        pad: Pad,
        lens: Bounds,
        hide: Vec<Patch>,
    ) -> Result<(), String> {
        let part = screen + 0xe0;
        let next = |a| rd(h, a).filter(|p| ptr_ok(*p));
        let vh = next(part + 0x28).ok_or("missing model vertex header")?;
        let ih = next(part).ok_or("missing model index header")?;
        let va = next(vh + 0x18).ok_or("missing model vertices")?;
        let ia = next(ih + 0x18).ok_or("missing model indices")?;
        let (VERTICES, raw) = buffer(h, va).ok_or("unreadable display vertices")? else {
            return Err("unexpected display size".into());
        };
        let mut indices = vec![0u8; IB_SIZE];
        if !h.read(ia, &mut indices) || !verify(&raw, &indices) {
            return Err("unexpected GameDevice display profile".into());
        }
        let keys = pressed(pad);
        let mesh = build(pad, keys);
        let vb_data = vertices(&raw, &mesh, lens)?;
        let ib_data = body::meshlets(&mesh, COUNTS, &indices)
            .ok_or("Game Boy mesh exceeds display capacity")?;
        let mut vb = Patch::new(va, raw, vb_data);
        let mut ib = Patch::new(ia, indices, ib_data);
        vb.attach(h, vh)?;
        ib.attach(h, ih)?;
        let mut patches = vec![vb, ib];
        patches.extend(hide);
        for p in &patches {
            let mut now = vec![0; p.orig.len()];
            if !h.read(p.at, &mut now) || now != p.orig {
                return Err("model changed before installation".into());
            }
        }
        for p in patches {
            if !p.replace(h, &p.orig, &p.ours) {
                self.patches.reverse();
                self.restore(h);
                return Err("model upload declined, restored phone".into());
            }
            self.patches.push(p);
        }
        if let Some(at) = glow_of(h, screen) {
            let own = 1f32.to_le_bytes().to_vec();
            self.glow = Some(self.patches.len());
            self.patches.push(Patch::new(at, own.clone(), own));
        }
        self.model = Some(Model {
            lens,
            pad,
            keys,
            paused: false,
        });
        self.pad = pad;
        h.log(LogLevel::Info,&format!("model swap: original 3D mesh {} vertices, {} triangles, {pad:?}, full colour atlas",mesh.v.len(),mesh.t.len()));
        Ok(())
    }
}
