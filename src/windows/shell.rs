//! Colour the actual shell, including the rounded corners below the speaker.
//! Only use the first body material. The glass and live display are separate.
use super::{Host, Layout, LogLevel, Patch, SIX, ptr_ok, rd};

const TINT_OVERRIDE: u32 = 0xf086_53a5;
const DEFAULT: [f32; 4] = [1., 1., 1., 0.];

fn rgba(values: [f32; 4]) -> Vec<u8> {
    values.into_iter().flat_map(f32::to_le_bytes).collect()
}

fn colour(shell: u32) -> Vec<u8> {
    let [r, g, b] = crate::art::colour(shell).map(|c| {
        let v = f32::from(c) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    rgba([r, g, b, 1.])
}

// Loading the model repurposes material+0x20. The original name records
// remain at a fixed distance from the constants in each supported drawable.
// The glass has the same parameter and default, so validate the body layout
// and both neighbours of its specific entry. No scan or address guessing.
struct Body {
    relative: usize,
    texture_start: usize,
    names_back: usize,
    header: usize,
    textures: [usize; 2],
    entry: usize,
    before: usize,
    after: usize,
    offset: usize,
}

const CASE: Body = Body {
    relative: 0x40,
    texture_start: 0xa8,
    names_back: 0x730,
    header: 0x0800_0021_0000_0401,
    textures: [0xc6f4_6e79, 0x0000_0004_1e77_bf4c],
    entry: 0x40,
    before: 0x0040_0803_a98e_2243,
    after: 0x0040_2003_48a8_92c5,
    offset: 0x10,
};
const PHONE: Body = Body {
    relative: 0x80,
    texture_start: 0x158,
    names_back: 0x450,
    header: 0x0800_0044_0000_0701,
    textures: [0xc8e8_c282, 0x0000_0004_739e_3d0d],
    entry: 0x100,
    before: 0x00c0_8003_ff11_711d,
    after: 0x0040_a003_48a8_92c5,
    offset: 0x90,
};

fn locate(h: &Host, geometry: usize, layout: &Layout) -> Result<usize, &'static str> {
    let body = if layout.parts.len() == SIX.parts.len() {
        &CASE
    } else {
        &PHONE
    };
    let next = |at| rd(h, at).filter(|p| ptr_ok(*p));
    let material = next(geometry + 0x10)
        .and_then(next)
        .filter(|m| *m == geometry + body.relative)
        .ok_or("first body material")?;
    let numbers = next(material + 8).ok_or("body constants")?;
    let data = numbers + 8;
    if next(numbers) != Some(data) || next(material + 0x10) != Some(numbers + body.texture_start) {
        return Err("constant block bounds");
    }
    let names = numbers
        .checked_sub(body.names_back)
        .filter(|n| ptr_ok(*n))
        .ok_or("table range")?;
    if rd(h, names) != Some(body.header)
        || rd(h, names + 8) != Some(body.textures[0])
        || rd(h, names + 16) != Some(body.textures[1])
    {
        return Err("body texture signature");
    }
    let entry = names + body.entry;
    let descriptor = 0x0100_0003 | (body.offset << 8);
    if rd(h, entry - 8) != Some(body.before)
        || rd(h, entry) != Some((descriptor << 32) | TINT_OVERRIDE as usize)
        || rd(h, entry + 8) != Some(body.after)
    {
        return Err("body tint descriptor");
    }
    Ok(data + body.offset)
}

pub(super) struct Finish {
    geometry: usize,
    layout: &'static Layout,
    patch: Patch,
}

impl Finish {
    pub(super) fn apply(
        h: &Host,
        geometry: usize,
        layout: &'static Layout,
        shell: u32,
    ) -> Option<Self> {
        let at = match locate(h, geometry, layout) {
            Ok(at) => at,
            Err(reason) => {
                h.log(
                    LogLevel::Warn,
                    &format!("rounded shell: {reason} mismatch, keeping vertex colour"),
                );
                return None;
            }
        };
        let patch = Patch::new(at, rgba(DEFAULT), colour(shell));
        let mut current = [0; 16];
        if !h.read(at, &mut current) || current != patch.orig.as_slice() {
            h.log(
                LogLevel::Warn,
                "rounded shell: existing material override preserved",
            );
            return None;
        }
        if !patch.replace(h, &patch.orig, &patch.ours) {
            h.log(
                LogLevel::Warn,
                "rounded shell: body TintOverride write declined",
            );
            return None;
        }
        if h.read(at, &mut current) && current == patch.ours.as_slice() {
            h.log(
                LogLevel::Info,
                "rounded shell: body TintOverride applied and verified in constants",
            );
        } else {
            h.log(
                LogLevel::Warn,
                "rounded shell: body TintOverride readback failed",
            );
        }
        Some(Self {
            geometry,
            layout,
            patch,
        })
    }

    pub(super) fn update(&mut self, h: &Host, shell: u32) {
        let next = colour(shell);
        if locate(h, self.geometry, self.layout) == Ok(self.patch.at)
            && self.patch.replace(h, &self.patch.ours, &next)
        {
            self.patch.ours = next;
        }
    }

    pub(super) fn restore(self, h: &Host) {
        if locate(h, self.geometry, self.layout) == Ok(self.patch.at)
            && self.patch.replace(h, &self.patch.ours, &self.patch.orig)
        {
            h.log(LogLevel::Info, "rounded shell: body TintOverride restored");
        } else {
            h.log(
                LogLevel::Warn,
                "rounded shell: body material changed, left untouched",
            );
        }
    }
}
