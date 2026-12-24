//! Print and surface relief inside the rounded shell. The physical mesh
//! supplies the entire outside edge. The original renderer shades the keys.
use crate::{
    art, body,
    glass::{self, H, W},
    phoneswap::{LENS_H, LENS_TOP, LENS_W, LENS_X},
};

const WIDTH: f32 = body::PLATE_RIGHT - body::PLATE_LEFT;
const HEIGHT: f32 = body::PLATE_TOP - body::PLATE_BOTTOM;
const LEFT: f32 = LENS_X - LENS_W / 2. - body::PLATE_LEFT;
const TOP: f32 = body::PLATE_TOP - (body::L / 2. - LENS_TOP);

/// Project from distances relative to the original lens, preserving physical
/// image size despite the larger area now carried by the same 512 x 1024 target.
pub fn rect([x, y, w, h]: [f32; 4]) -> (usize, usize, usize, usize) {
    let col = |x: f32| ((LEFT + x) * W as f32 / WIDTH).round() as usize;
    let row = |y: f32| ((TOP + y) * H as f32 / HEIGHT).round() as usize;
    (col(x), row(y), col(x + w) - col(x), row(y + h) - row(y))
}

fn surface_uv(x: f32, z: f32) -> [f32; 2] {
    // The original perforations extend down to -60 mm. Shift the whole
    // grille up into the printable area, easing back into the adjacent
    // plastic before reaching the A/B buttons and the Start label.
    let shift = ((x - 0.011) / 0.005).clamp(0., 1.) * ((-z - 0.031) / 0.004).clamp(0., 1.);
    [
        (x / body::W + 0.5) * body::FRONT_U,
        0.5 - (z - 0.0056 * shift) / body::L,
    ]
}

/// Rebuilt on a shell or layout change. Use the baked model's colour, normals
/// and lens contour, in metres, so the print lines up with the 3D mesh.
pub fn paint(shell: u32) -> Vec<u8> {
    use crate::model::texel;

    let plain = art::colour(shell).map(f32::from);
    let surface = art::body(shell);
    let mut pixels = [13, 13, 13, 255].repeat(W * H);
    let bezel = rect([0., 0., LENS_W, LENS_H]);
    glass::shrink(&glass::lens(), (W, H), &mut pixels, W, bezel);
    const SIZE: (usize, usize) = (art::SIDE, art::SIDE);
    for (row, line) in pixels.chunks_exact_mut(W * 4).enumerate() {
        let v = (row as f32 + 0.5) / H as f32;
        let z = body::PLATE_TOP - v * HEIGHT;
        for (col, px) in line.chunks_exact_mut(4).enumerate() {
            let u = (col as f32 + 0.5) / W as f32;
            let x = body::PLATE_LEFT + u * WIDTH;
            let uv = surface_uv(x, z);
            let share = art::shell_share(uv);
            let plastic = if z > -0.001 {
                ((share - 0.3) * 2.5).clamp(0., 1.)
            } else {
                1.
            };

            let baked = texel::<4>(&surface.rgba, SIZE, uv);
            let [nx, ny, nz] = texel::<3>(art::normals(), SIZE, uv);
            let bump = (ny - nx) * 0.95 + (nz - 1.) * 0.3;
            let light = 1.09 - 0.08 * u - 0.09 * v + bump;
            let sheen = (4. + 10. * (1. - u) * (1. - v)) * (1. - 0.9 * share);
            // The shifted grille also brings the atlas's old bottom bevel
            // into view. Let only the real shell supply that curved edge.
            let edge = (body::PLATE_RIGHT - x.abs())
                .min(body::PLATE_TOP - z)
                .min(z - body::PLATE_BOTTOM);
            let edge = if x > 0. {
                edge.min(0.089 - (x - z))
            } else {
                edge
            };
            let amount = (edge / 0.0015).clamp(0., 1.);
            for k in 0..3 {
                let colour = 255. * baked[k] * light + sheen;
                let surface = plain[k] + (colour - plain[k]) * amount;
                let print = f32::from(px[k]) + 10. * (1. - u) * (1. - v);
                px[k] = (surface * plastic + print * (1. - plastic)).round() as u8;
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inset_face_is_opaque_and_preserves_lcd_dimensions() {
        let (x, y, w, h) = rect([0., 0., LENS_W, LENS_H]);
        assert!(x > 0 && y > 0 && x + w < W && y + h < H);
        let (a, b, c, d) = rect(glass::LCD);
        assert!(a > x && b > y && a + c < x + w && b + d < y + h);
        assert!((c as f32 * WIDTH / W as f32 - glass::LCD[2]).abs() < WIDTH / W as f32);
        assert!((d as f32 * HEIGHT / H as f32 - glass::LCD[3]).abs() < HEIGHT / H as f32);
        for shell in [0, 3, 11, 12] {
            let plate = paint(shell);
            assert!(plate.chunks_exact(4).all(|p| p[3] == 255));
            for i in [0, W - 1, (H - 1) * W, W * H - 1] {
                assert!(plate[4 * i..][..3].iter().any(|&c| c > 20));
            }
        }
    }

    #[test]
    fn panel_fits_the_rounded_shell_and_has_no_black_corners() {
        let plate = paint(0);
        for col in 0..W {
            let x = body::PLATE_LEFT + (col as f32 + 0.5) * WIDTH / W as f32;
            for z in [body::PLATE_TOP, body::PLATE_BOTTOM] {
                assert!(body::covers(x, z));
            }
        }
        for i in (0..W)
            .chain((H - 1) * W..H * W)
            .chain((0..H).flat_map(|row| [row * W, row * W + W - 1]))
        {
            let p = &plate[4 * i..][..4];
            assert!(
                p[3] == 255 && p[2] > p[0] && p[0] > p[1] && p[2] > 85,
                "unexpected corner colour {p:?}"
            );
        }
    }
}
