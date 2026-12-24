//! The shell and the live LCD share the phone's 512 × 1024 RGBA surface.
//! Give the front most of the width. Stack the other UV islands separately
//! so even the small buttons keep the detail of their engraved letters.
use crate::{
    art, body,
    glass::{self, H, W},
    model::texel,
    phoneswap::{LENS_H, LENS_TOP, LENS_W, LENS_X},
};

const PAD: usize = 4;
const N: f32 = art::SIDE as f32;

#[derive(Clone, Copy)]
struct Island {
    /// Left, top, width and height in the original UV space.
    src: [f32; 4],
    /// The matching rectangle in live texture pixels, excluding its gutter.
    dst: [usize; 4],
}

// Each extra button has its own baked patch in src/art/bake.py, including
// the plastic in the corners of the square surrounding a round key.
const fn key(row: usize, x: f32, y: f32, w: f32, h: f32) -> Island {
    Island {
        src: [(x - w / 2.) / N, (y - h / 2.) / N, w / N, h / N],
        dst: [432, 384 + row * 64, 76, 56],
    }
}

const FRONT: Island = Island {
    src: [0., 0., body::FRONT_U, 1.],
    dst: [PAD, PAD, 420, H - 2 * PAD],
};
const BACK: Island = Island {
    src: [
        body::BACK[0],
        body::BACK[1],
        body::BACK[2],
        body::BACK[2] / body::FRONT_U,
    ],
    dst: [432, 4, 76, 316],
};
const SIDE: Island = Island {
    src: body::SIDE,
    dst: [432, 328, 76, 48],
};
const ISLANDS: [Island; 13] = [
    FRONT,
    BACK,
    SIDE,
    key(0, 340., 422., 54., 54.), // X
    key(1, 394., 422., 54., 54.), // Y
    key(2, 446., 420., 50., 50.), // A on the left
    key(3, 491., 470., 36., 36.), // C
    key(4, 491., 415., 40., 40.), // small X, Y and Z
    key(5, 413., 472., 40., 40.),
    key(6, 453., 472., 40., 40.),
    key(7, 333., 471., 40., 38.), // shoulders
    key(8, 373., 471., 40., 38.),
    key(9, 353., 502., 4., 4.), // cartridge
];

impl Island {
    fn contains(self, [u, v]: [f32; 2]) -> bool {
        let [x, y, w, h] = self.src;
        const EPS: f32 = 1e-6;
        u >= x - EPS && u <= x + w + EPS && v >= y - EPS && v <= y + h + EPS
    }

    fn pixel(self, [u, v]: [f32; 2]) -> [f32; 2] {
        let [x, y, w, h] = self.src;
        let [left, top, width, height] = self.dst.map(|d| d as f32);
        [left + width * (u - x) / w, top + height * (v - y) / h]
    }
}

/// Every triangle of body::build belongs to one island, so interpolation
/// within the remapped triangle is the same as in the original material.
pub(crate) fn uv(original: [f32; 2]) -> [f32; 2] {
    let island = ISLANDS.iter().find(|i| i.contains(original));
    debug_assert!(island.is_some(), "unmapped model UV {original:?}");
    let [x, y] = island.unwrap_or(&FRONT).pixel(original);
    [x / W as f32, y / H as f32]
}

/// Distances from the lens's top left, in metres. Round the two edges
/// independently so the registration agrees with the mesh within half a pixel.
fn rect([x, y, w, h]: [f32; 4]) -> (usize, usize, usize, usize) {
    let at = |x: f32, y: f32| {
        let u = (body::W / 2. + LENS_X - LENS_W / 2. + x) / body::L;
        FRONT
            .pixel([u, (LENS_TOP + y) / body::L])
            .map(|p| p.round() as usize)
    };
    let [left, top] = at(x, y);
    let [right, bottom] = at(x + w, y + h);
    (left, top, right - left, bottom - top)
}

pub(crate) fn lcd_rect() -> (usize, usize, usize, usize) {
    rect(glass::LCD)
}

/// Compensate half the display's gain in stops. At night this leaves the
/// unlit parts at ~18% of the LCD's relative intensity. Quarter-stop steps
/// keep the smooth change of exposure from forcing a new atlas every frame.
pub(crate) fn shade_for_gain(gain: f32) -> u8 {
    (2. * gain.clamp(1., 28.).log2()).round() as u8
}

/// Shade the original surface in linear light, including its UV gutters.
/// The LCD is composited afterwards. Keep the power LED illuminated.
pub(crate) fn shade(pixels: &mut [u8], steps: u8) {
    if steps == 0 {
        return;
    }
    let scale = (-0.25 * f32::from(steps)).exp2();
    let lut: [u8; 256] = std::array::from_fn(|i| {
        let v = i as f32 / 255.;
        let linear = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        let c = scale * linear;
        let encoded = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        (encoded * 255.).round() as u8
    });
    let (x, y, w, h) = rect([0.001, 0.0174, 0.002, 0.002]);
    for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
        if (y..y + h).contains(&(i / W))
            && (x..x + w).contains(&(i % W))
            && p[0] > p[1].saturating_mul(2)
        {
            continue;
        }
        for c in &mut p[..3] {
            *c = lut[usize::from(*c)];
        }
    }
}

// The donor and baked silhouettes differ by a fraction of a millimetre.
// Blend into solid shell at the actual curved outline, including the lower
// corners where the bake has unfilled pixels. Keep the grille in place.
fn coverage(x: f32, z: f32) -> f32 {
    if x.abs() < 0.037 && z > -0.055 && z < 0.064 {
        return 1.;
    }
    let inside = |d: f32| body::covers(x.abs() + d, z + d.copysign(z));
    if inside(0.001) {
        return 1.;
    }
    (1..5).filter(|&i| inside(i as f32 * 0.0002)).count() as f32 / 5.
}

// The phone shader has no separate normal map for the keys. Make the
// moulded arrows and letters catch light from above the player's left hand.
// Restrict the reflection to the keys themselves, away from the speaker.
fn control(index: usize, x: f32, z: f32) -> bool {
    if index != 0 {
        return (3..=11).contains(&index);
    }
    let inside = |[cx, cz]: [f32; 2], [w, h]: [f32; 2]| (x - cx).abs() <= w && (z - cz).abs() <= h;
    inside(body::PAD, [body::PAD_SIZE[0]; 2])
        || inside(body::A, [body::ROUND; 2])
        || inside(body::B, [body::ROUND; 2])
        || inside(body::SELECT, body::PILL)
        || inside(body::START, body::PILL)
}

/// Built only when the shell changes. Later frames update the LCD rectangle.
pub(crate) fn paint(shell: u32) -> Vec<u8> {
    let baked = art::body(shell);
    let [r, g, b] = art::colour(shell);
    let plain = [r, g, b].map(f32::from);
    let dark = (1. - f32::from(r.max(g).max(b)) / 64.).max(0.);
    let mut pixels = [r, g, b, 255].repeat(W * H);
    let lens = rect([0., 0., LENS_W, LENS_H]);
    glass::shrink(&glass::lens(), (W, H), &mut pixels, W, lens);
    const SIZE: (usize, usize) = (art::SIDE, art::SIDE);
    for (index, island) in ISLANDS.iter().enumerate() {
        let [left, top, width, height] = island.dst;
        let [u0, v0, du, dv] = island.src;
        // Repeat border texels into the gutters. Clamp reads as well, so a
        // magnified island never samples an adjacent patch of the source.
        let coord = |p: usize, start: usize, size: usize| {
            (p.saturating_sub(start).min(size - 1) as f32 + 0.5) / size as f32
        };
        let sample = |a: f32, n: f32, f: f32| a + (n * f).clamp(0.5 / N, n - 0.5 / N);
        for row in top - PAD..top + height + PAD {
            let b = coord(row, top, height);
            let v = sample(v0, dv, b);
            for col in left - PAD..left + width + PAD {
                let a = coord(col, left, width);
                let uv = [sample(u0, du, a), v];
                let (x, z) = ((a - 0.5) * body::W, (0.5 - b) * body::L);
                let amount = match index {
                    0 | 1 => coverage(x, z),
                    2 => ((b.min(1. - b) - 0.17) * 12.).clamp(0., 1.),
                    _ => 1.,
                };
                let plastic = art::shell_share(uv);
                let glass = if index == 0
                    && (lens.0..lens.0 + lens.2).contains(&col)
                    && (lens.1..lens.1 + lens.3).contains(&row)
                {
                    ((0.7 - plastic) * 2.5).clamp(0., 1.)
                } else {
                    0.
                };
                let px = &mut pixels[(row * W + col) * 4..][..3];
                let base = texel::<4>(&baked.rgba, SIZE, uv);
                let [nx, ny, nz] = texel::<3>(art::normals(), SIZE, uv);
                let bump = (ny - nx) * 0.95 + (nz - 1.) * 0.3;
                // Keep directional highlights on raised edges without
                // lifting the black point across flat plastic.
                let mut shine =
                    5. * (1. - plastic) * (1. - dark) + (38. + 115. * dark) * (ny - nx).max(0.);
                // Only the lip of each original speaker hole reflects
                // light. Keep the recessed centre dark on black shells.
                if index == 0 && x > 0.016 && z < -0.038 {
                    let lip = (1. - ((plastic - 0.58) / 0.32).abs()).max(0.);
                    shine += 18. * dark * lip;
                }
                let key = if control(index, x, z) {
                    ((0.4 - plastic) * 3.).clamp(0., 1.)
                } else {
                    0.
                };
                let slope = 0.6 * (nx * 2. - 1.) - 0.8 * (ny * 2. - 1.);
                let reflect = (0.025 + 0.25 * slope).clamp(0., 0.18);
                for c in 0..3 {
                    let mut relief = 255. * base[c] * (1. + bump) + shine;
                    if key > 0. {
                        let cap = 255. * (1.5 * base[c] * base[c] + reflect).sqrt();
                        relief += (cap - relief) * key;
                    }
                    let surface = plain[c] + (relief - plain[c]) * amount;
                    let print = f32::from(px[c]) + 10. * (1. - a) * (1. - b);
                    px[c] = (surface + glass * (print - surface)).round() as u8;
                }
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_keeps_the_speaker_relief_and_power_light() {
        assert_eq!(art::SHELLS[11].0, "Charcoal");
        assert_eq!(art::SHELLS[20].0, "Black");
        let mut pixels = paint(20);
        let charcoal = paint(11);
        for c in 0..3 {
            assert!(pixels[c] > 0 && pixels[c] * 2 < charcoal[c]);
        }
        let mut centre = 0;
        let mut lip = 0;
        for row in 840..955 {
            for col in 325..390 {
                let g = pixels[(row * W + col) * 4 + 1];
                centre += usize::from(g <= 4);
                lip += usize::from(g >= 18);
            }
        }
        assert!(centre > 50 && lip > 50, "grille {centre}, {lip}");
        let (x, y, ..) = rect([0.002, 0.0184, 0., 0.]);
        let i = (y * W + x) * 4;
        let lamp = pixels[i..i + 4].to_vec();
        shade(&mut pixels, shade_for_gain(28.));
        assert_eq!(pixels[i..i + 4], lamp);
        assert!(pixels[i] > 240);
    }

    #[test]
    fn model_triangles_stay_in_their_own_texture_islands() {
        let mut used = [false; ISLANDS.len()];
        for pad in body::Pad::ALL {
            let mesh = body::build(0, pad);
            for triangle in mesh.t {
                let ids = triangle.map(|i| {
                    let src = mesh.v[i as usize].uv;
                    let id = ISLANDS
                        .iter()
                        .position(|s| s.contains(src))
                        .unwrap_or_else(|| panic!("no island for {src:?} on {pad:?}"));
                    let [left, top, width, height] = ISLANDS[id].dst.map(|n| n as f32);
                    let [x, y] = uv(src);
                    assert!((left - 0.01..=left + width + 0.01).contains(&(x * W as f32)));
                    assert!((top - 0.01..=top + height + 0.01).contains(&(y * H as f32)));
                    used[id] = true;
                    id
                });
                assert!(
                    ids[0] == ids[1] && ids[0] == ids[2],
                    "{pad:?} spans {ids:?}"
                );
            }
        }
        assert!(used.iter().all(|&u| u), "unused islands {used:?}");
    }

    #[test]
    fn lcd_edges_match_the_model_to_half_a_texel() {
        let (x, y, w, h) = lcd_rect();
        let [dx, dy, dw, dh] = glass::LCD;
        let project = |x: f32, y: f32| {
            let u = ((LENS_X - LENS_W / 2. + x) / body::W + 0.5) * body::FRONT_U;
            let v = (LENS_TOP + y) / body::L;
            let [u, v] = uv([u, v]);
            [u * W as f32, v * H as f32]
        };
        let [left, top] = project(dx, dy);
        let [right, bottom] = project(dx + dw, dy + dh);
        for (edge, expected) in [(x, left), (x + w, right), (y, top), (y + h, bottom)] {
            assert!((edge as f32 - expected).abs() <= 0.501);
        }
        assert!(w >= 256 && h >= 320);
    }

    #[test]
    fn each_gutter_repeats_only_its_own_island() {
        let pixels = paint(3);
        let pixel = |x: usize, y: usize| &pixels[(y * W + x) * 4..][..4];
        for island in ISLANDS {
            let [left, top, width, height] = island.dst;
            let (right, bottom) = (left + width, top + height);
            assert!(right + PAD <= W && bottom + PAD <= H);
            for y in top - PAD..bottom + PAD {
                for x in left - PAD..right + PAD {
                    if x < left || x >= right || y < top || y >= bottom {
                        assert_eq!(
                            pixel(x, y),
                            pixel(x.clamp(left, right - 1), y.clamp(top, bottom - 1)),
                            "bleed at ({x},{y}) around {:?}",
                            island.dst
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn front_is_opaque_with_a_clean_rim_and_the_original_grille() {
        let pixels = paint(0);
        if let Some(dir) = std::env::var_os("DG_PREVIEW") {
            std::fs::write(std::path::Path::new(&dir).join("atlas.rgba"), &pixels).unwrap();
        }
        assert_eq!(pixels.len(), 4 * W * H);
        assert!(pixels.chunks_exact(4).all(|p| p[3] == 255));
        let rgb = |x, y| &pixels[(y * W + x) * 4..][..3];
        let [left, top, width, height] = FRONT.dst;
        let plain = art::colour(0);
        let (lamp_x, lamp_y, ..) = rect([0.002, 0.0184, 0., 0.]);
        let lamp = rgb(lamp_x, lamp_y);
        assert!(lamp[0] > 240 && lamp[1] < 75 && lamp[2] < 75);
        let mesh = body::build(0, body::Pad::Plain);
        for v in mesh.v {
            if v.p[1] == 0.002 && FRONT.contains(v.uv) {
                let c = texel::<4>(&pixels, (W, H), uv(v.uv));
                assert!(c[2] > 0.5 && c[2] > c[0] && c[0] > c[1], "rim {v:?} {c:?}");
            }
        }
        // At the left and right UV boundaries, both neighbours of a bilinear
        // sample are the shell colour. The bottom cannot pick up key artwork.
        for y in 0..H {
            for x in [0, left, left + width - 1, left + width + PAD - 1] {
                assert_eq!(rgb(x, y), plain, "vertical rim at {x},{y}");
            }
        }
        for x in 0..left + width + PAD {
            for y in [0, top, top + height - 1, H - 1] {
                assert_eq!(rgb(x, y), plain, "horizontal rim at {x},{y}");
            }
        }
        // Perforations near the original bottom of the grille, below the
        // limit of the old rectangular faceplate.
        let mut holes = 0;
        for y in 0..height {
            let z = (0.5 - (y as f32 + 0.5) / height as f32) * body::L;
            if !(-0.060..-0.056).contains(&z) {
                continue;
            }
            for x in 0..width {
                let m = ((x as f32 + 0.5) / width as f32 - 0.5) * body::W;
                if (0.015..0.033).contains(&m) && rgb(left + x, top + y)[2] < 80 {
                    holes += 1;
                }
            }
        }
        assert!(holes > 5, "missing lower perforations");
    }
}
