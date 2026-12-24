//! The Game Boy's looks: textures painted from wikiti's 3D model (CC-BY 4.0, see `art/bake.py`) and the
//! shell colours.

use crate::body;
use crate::skin::Art;

/// The body textures' side.
pub const SIDE: usize = 512;
/// Per texel: what isn't shell, and how much shell colour to add (128 = once).
static BODY: &[u8; SIDE * SIDE * 4] = include_bytes!("art/body.bin");
static NORMAL: &[u8; SIDE * SIDE * 3] = include_bytes!("art/normal.bin");
static ROUGH: &[u8; SIDE * SIDE] = include_bytes!("art/rough.bin");
/// The print on the lens, for the phone's glass: (count, r, g, b) runs.
static LENS: &[u8] = include_bytes!("art/lens.bin");

#[cfg(not(windows))]
/// Nintendo's own colours first, then some more.
pub const SHELLS: [(&str, [u8; 3]); 20] = [
    ("Atomic Purple", [112, 84, 172]),
    ("Grape", [80, 54, 146]),
    ("Berry", [214, 36, 92]),
    ("Teal", [0, 176, 184]),
    ("Dandelion", [250, 198, 20]),
    ("Kiwi", [126, 194, 40]),
    ("Ice Blue", [146, 202, 232]),
    ("Midnight Blue", [30, 46, 104]),
    ("Gold", [198, 160, 82]),
    ("Silver", [172, 176, 184]),
    ("Classic Grey", [194, 190, 180]),
    ("Charcoal", [44, 44, 48]),
    ("White", [232, 230, 224]),
    ("Cherry Red", [192, 24, 32]),
    ("Orange", [238, 108, 26]),
    ("Pink", [242, 136, 172]),
    ("Mint", [146, 222, 186]),
    ("Forest Green", [30, 96, 60]),
    ("Royal Blue", [34, 84, 196]),
    ("Chocolate", [96, 62, 44]),
];

#[cfg(windows)]
/// Keep existing indices stable for saved console profiles. Leave headroom
/// for highlights and keep a little blue in Black to show the moulding.
pub const SHELLS: [(&str, [u8; 3]); 21] = [
    ("Atomic Purple", [94, 34, 178]),
    ("Grape", [60, 14, 129]),
    ("Berry", [196, 6, 66]),
    ("Teal", [0, 142, 155]),
    ("Dandelion", [237, 162, 3]),
    ("Kiwi", [77, 171, 4]),
    ("Ice Blue", [63, 166, 224]),
    ("Midnight Blue", [9, 23, 95]),
    ("Gold", [186, 119, 22]),
    ("Silver", [145, 151, 164]),
    ("Classic Grey", [162, 157, 147]),
    ("Charcoal", [36, 37, 41]),
    ("White", [216, 214, 209]),
    ("Cherry Red", [182, 4, 14]),
    ("Orange", [229, 68, 3]),
    ("Pink", [231, 59, 133]),
    ("Mint", [51, 194, 134]),
    ("Forest Green", [6, 82, 30]),
    ("Royal Blue", [10, 44, 201]),
    ("Chocolate", [82, 38, 15]),
    ("Black", [10, 11, 13]),
];

pub fn names() -> [&'static str; SHELLS.len()] {
    SHELLS.map(|s| s.0)
}

pub fn colour(shell: u32) -> [u8; 3] {
    SHELLS.get(shell as usize).unwrap_or(&SHELLS[0]).1
}

/// The body's colour texture with this shell.
pub fn body(shell: u32) -> Art {
    let c = colour(shell).map(u32::from);
    // On near-black plastic the baked grain can exceed the base colour.
    // Scale it with the pigment, leaving the artwork on non-shell texels alone.
    #[cfg(not(windows))]
    let dark = 0;
    #[cfg(windows)]
    let dark = 64u32.saturating_sub(c[0].max(c[1]).max(c[2]));
    let texel = |t: &[u8; 4]| {
        let share = u32::from(t[3]);
        let grain = 128 - dark * share.min(128) / 64;
        let k: [u8; 3] = std::array::from_fn(|i| ((u32::from(t[i]) * grain + c[i] * share) / 128).min(255) as u8);
        [k[0], k[1], k[2], 255]
    };
    Art { w: SIDE, h: SIDE, rgba: BODY.as_chunks::<4>().0.iter().flat_map(texel).collect() }
}

pub fn normal() -> Art {
    Art { w: SIDE, h: SIDE, rgba: NORMAL.as_chunks::<3>().0.iter().flat_map(|n| [n[0], n[1], n[2], 255]).collect() }
}

/// The same without an alpha: 3 bytes per texel.
pub fn normals() -> &'static [u8] {
    NORMAL
}

/// How rough the body is, 1 byte per texel.
pub fn roughness() -> &'static [u8] {
    ROUGH
}

/// How much of the body's texture is shell around a spot, 0 to 1.
pub fn shell_share([u, v]: [f32; 2]) -> f32 {
    let (x, y) = ((u * SIDE as f32 - 0.5).clamp(0.0, SIDE as f32 - 1.001), (v * SIDE as f32 - 0.5).clamp(0.0, SIDE as f32 - 1.001));
    let (i, j) = (x as usize, y as usize);
    let (fx, fy) = (x.fract(), y.fract());
    let at = |i: usize, j: usize| f32::from(BODY[(j * SIDE + i) * 4 + 3].min(128)) / 128.0;
    (at(i, j) * (1.0 - fx) + at(i + 1, j) * fx) * (1.0 - fy) + (at(i, j + 1) * (1.0 - fx) + at(i + 1, j + 1) * fx) * fy
}

/// How it shines: metal, roughness, (no visible effect), and in alpha how much of the phone case's own tint
/// lies over the colour: none.
pub fn shine() -> Art {
    Art { w: SIDE, h: SIDE, rgba: ROUGH.iter().flat_map(|r| [0, *r, 128, 0]).collect() }
}

/// The lens as an RGBA picture of the phone's glass.
pub fn lens() -> Vec<u8> {
    LENS.as_chunks::<4>().0.iter().flat_map(|r| std::iter::repeat_n([r[1], r[2], r[3], 255], usize::from(r[0]))).flatten().collect()
}

/// The front in this shell, `h` texels tall with a see-through surround, and its width.
pub fn front(shell: u32, h: usize) -> (usize, Vec<u8>) {
    const FINE: usize = 4;
    let art = body(shell);
    let w = (h as f32 * body::W / body::L).round() as usize;
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for s in 0..FINE * FINE {
                let at = |i: usize, s: usize, n: usize| (i as f32 + (s as f32 + 0.5) / FINE as f32) / n as f32;
                let (u, v) = (at(x, s % FINE, w), at(y, s / FINE, h));
                if body::covers((u - 0.5) * body::W, (0.5 - v) * body::L) {
                    let o = ((v * SIDE as f32) as usize * SIDE + (u * body::FRONT_U * SIDE as f32) as usize) * 4;
                    for k in 0..4 {
                        sum[k] += u32::from(art.rgba[o + k]);
                    }
                }
            }
            let n = (sum[3] / 255).max(1);
            out.extend([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, (sum[3] / (FINE * FINE) as u32) as u8]);
        }
    }
    (w, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_have_their_size() {
        assert_eq!(body(3).rgba.len(), SIDE * SIDE * 4);
        assert_eq!(normal().rgba.len(), SIDE * SIDE * 4);
        assert_eq!(lens().len(), (pengvin_mod::phone::SCREEN_WIDTH * pengvin_mod::phone::SCREEN_HEIGHT * 4) as usize);
        let (w, px) = front(0, 100);
        assert_eq!((w, px.len()), (59, 59 * 100 * 4));
        assert!(px[3] < 128 && px[(50 * 59 + 30) * 4 + 3] == 255);
    }

    #[test]
    fn the_shell_colour_shows_on_the_shell_only() {
        let (red, blue) = (body(13).rgba, body(18).rgba);
        let at = |u: f32, v: f32| ((v * SIDE as f32) as usize * SIDE + (u * SIDE as f32) as usize) * 4;
        // Below the lens, left; and the middle of the lens.
        assert_ne!(red[at(0.1, 0.55)..][..3], blue[at(0.1, 0.55)..][..3]);
        assert_eq!(red[at(0.3, 0.25)..][..3], blue[at(0.3, 0.25)..][..3]);
    }
}
