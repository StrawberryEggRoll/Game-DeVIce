//! The picture on the phone's glass while it is the Game Boy: the black lens with the LCD in it, the
//! power light and the print around it. The Windows model can also use a complete atlas.

use pengvin_mod::phone::{SCREEN_HEIGHT, SCREEN_WIDTH};

use crate::app::App;
use crate::art;
use crate::filter;
use crate::phoneswap::{LENS_H, LENS_W};
use crate::screen::{self, Lcd};

/// The picture's size.
pub const W: usize = SCREEN_WIDTH as usize;
pub const H: usize = SCREEN_HEIGHT as usize;
/// The LCD on the lens, in metres from the lens's top left corner: left, top, width, height.
pub const LCD: [f32; 4] = [0.0085, 0.0030, 0.0500, 0.0450];

#[derive(Default)]
pub struct Glass {
    lcd: Lcd,
    rgba: Vec<u8>,
    filter: u32,
    #[cfg(windows)]
    brightness: f32,
    #[cfg(windows)]
    shell: u32,
    #[cfg(windows)]
    full_model: bool,
    #[cfg(windows)]
    daylight: Vec<u8>,
    #[cfg(windows)]
    shade: u8,
    #[cfg(windows)]
    buttons: Option<crate::model::buttons::Buttons>,
    /// The last picture didn't get onto the glass.
    again: bool,
}

/// Lens metres to picture pixels.
fn px(x: f32) -> usize {
    (x / LENS_W * W as f32).round() as usize
}
fn py(y: f32) -> usize {
    (y / LENS_H * H as f32).round() as usize
}

#[cfg(not(windows))]
fn lcd_rect() -> (usize, usize, usize, usize) {
    let (x, y) = (px(LCD[0]), py(LCD[1]));
    (x, y, px(LCD[0] + LCD[2]) - x, py(LCD[1] + LCD[3]) - y)
}

#[cfg(windows)]
fn lcd_rect() -> (usize, usize, usize, usize) {
    crate::windows::plate::rect(LCD)
}

impl Glass {
    #[cfg(windows)]
    pub fn set_model(&mut self, full: bool) {
        if self.full_model != full {
            self.full_model = full;
            self.daylight.clear();
            self.buttons = None;
            self.rgba.clear();
            self.again();
        }
    }

    #[cfg(windows)]
    pub fn set_shade(&mut self, shade: u8) {
        if self.full_model && shade != self.shade {
            self.shade = shade;
            self.rgba.clear();
            self.again();
        }
    }

    fn display(&self) -> (usize, usize, usize, usize) {
        #[cfg(windows)]
        if self.full_model {
            return crate::windows::atlas::lcd_rect();
        }
        lcd_rect()
    }

    /// Asks for a whole new picture next time (the glass went dark in between).
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// The last picture didn't arrive: make it once more.
    pub fn again(&mut self) {
        self.again = true;
    }

    /// The new picture, or None when nothing changed.
    pub fn compose(&mut self, app: &App, filter: u32) -> Option<&[u8]> {
        let fresh = self.lcd.compose(app);
        if !std::mem::take(&mut self.again) && !fresh && std::mem::replace(&mut self.filter, filter) == filter {
            return None;
        }
        self.filter = filter;
        if self.rgba.is_empty() {
            #[cfg(not(windows))]
            {
                self.rgba = lens();
            }
            #[cfg(windows)]
            {
                if self.full_model {
                    // Always shade a clean copy, including when the LCD is
                    // paused. Only a new shell needs another model bake.
                    if self.daylight.is_empty() {
                        self.daylight = crate::windows::atlas::paint(self.shell);
                    }
                    self.rgba.clone_from(&self.daylight);
                    crate::windows::atlas::shade(&mut self.rgba, self.shade);
                } else {
                    self.rgba = crate::windows::plate::paint(self.shell);
                }
            }
        }
        let at = self.display();
        shrink(&self.lcd.rgba, (screen::WIDTH as usize, screen::HEIGHT as usize), &mut self.rgba, W, at);
        if filter != 0 {
            tint(&mut self.rgba, W, at, filter, self.lcd.dots);
        }
        #[cfg(not(windows))]
        crate::glow::drawn(&self.rgba, W, at);
        Some(&self.rgba)
    }

    /// VISE reuses the same output buffer across display changes. Even when
    /// the game is paused we must replace the previous HUD or fallback image.
    #[cfg(windows)]
    pub fn render(&mut self, app: &App, shell: u32, filter: u32, brightness: f32, keys: u16, out: &mut [u8]) -> bool {
        let Some(out) = out.get_mut(..W * H * 4) else { return false };
        let pad = crate::body::Pad::of(app.system);
        if self.shell != shell || (!self.full_model && self.buttons.as_ref().is_none_or(|b| b.pad() != pad)) {
            self.shell = shell;
            self.daylight.clear();
            self.buttons = None;
            self.rgba.clear();
            self.again();
        }
        if self.brightness != brightness {
            self.brightness = brightness;
            self.again();
        }
        if self.compose(app, filter).is_some() && brightness != 1.0 {
            let (x, y, w, h) = self.display();
            for row in y..y + h {
                for px in self.rgba[(row * W + x) * 4..][..w * 4].chunks_exact_mut(4) {
                    for c in &mut px[..3] {
                        *c = (f32::from(*c) * brightness).round() as u8;
                    }
                }
            }
        }
        if !self.full_model {
            let buttons = self
                .buttons
                .get_or_insert_with(|| crate::model::buttons::Buttons::new(shell, pad, &mut self.rgba));
            buttons.press(keys, &mut self.rgba);
        }
        out.copy_from_slice(&self.rgba);
        true
    }
}

/// The lens with its print and the power light, without the LCD.
pub fn lens() -> Vec<u8> {
    let mut rgba = art::lens();
    // Left of the three waves.
    let (cx, cy, r) = (0.0020, 0.0184, 0.0009);
    for y in py(cy - r)..=py(cy + r) {
        for x in px(cx - r)..=px(cx + r) {
            let (dx, dy) = (x as f32 / W as f32 * LENS_W - cx, y as f32 / H as f32 * LENS_H - cy);
            if dx * dx + dy * dy <= r * r {
                rgba[(y * W + x) * 4..][..3].copy_from_slice(&[255, 48, 36]);
            }
        }
    }
    rgba
}

/// Fits `src` into `at` (x, y, width, height) of a picture `wide` pixels across: the average of the pixels each texel covers,
/// so that no line of the game's picture gets lost or doubled.
pub fn shrink(src: &[u8], (sw, sh): (usize, usize), out: &mut [u8], wide: usize, (x0, y0, w, h): (usize, usize, usize, usize)) {
    let spans = |n: usize, full: usize| -> Vec<(usize, usize, u32, u32)> {
        // First and last source pixel and their weights in 1/256.
        (0..n)
            .map(|i| {
                let (a, b) = (i * full * 256 / n, (i + 1) * full * 256 / n);
                let (p, q) = (a / 256, ((b - 1) / 256).min(full - 1));
                if p == q {
                    (p, q, 256, 0)
                } else {
                    (p, q, (256 - a % 256) as u32, (b - q * 256) as u32)
                }
            })
            .collect()
    };
    let (cols, rows) = (spans(w, sw), spans(h, sh));
    for (y, &(r0, r1, v0, v1)) in rows.iter().enumerate() {
        let line = &mut out[((y0 + y) * wide + x0) * 4..][..w * 4];
        for (px, &(c0, c1, u0, u1)) in line.chunks_exact_mut(4).zip(&cols) {
            let mut sum = [0u32; 3];
            let mut all = 0;
            for r in r0..=r1 {
                let v = if r == r0 {
                    v0
                } else if r == r1 {
                    v1
                } else {
                    256
                };
                for c in c0..=c1 {
                    let k = v * if c == c0 {
                        u0
                    } else if c == c1 {
                        u1
                    } else {
                        256
                    } / 256;
                    let s = &src[(r * sw + c) * 4..][..3];
                    all += k;
                    for i in 0..3 {
                        sum[i] += k * u32::from(s[i]);
                    }
                }
            }
            for i in 0..3 {
                px[i] = (sum[i] / all.max(1)) as u8;
            }
        }
    }
}

/// Lays a display filter over the LCD at `at` of a picture `wide` pixels across; `dots` = its picture's dots across and down.
pub fn tint(out: &mut [u8], wide: usize, (x0, y0, w, h): (usize, usize, usize, usize), filter: u32, dots: [f32; 2]) {
    let (across, down) = filter::gaps(filter);
    // How much light a texel keeps, by how much of it the gaps between the dots cover.
    let keep = |n: usize, dots: f32, k: f32| -> Vec<f32> {
        // The gaps' total width from 0 to `t` dots.
        let until = |t: f32| t.floor() * filter::GAP + (t.fract() - (1.0 - filter::GAP)).max(0.0);
        (0..n)
            .map(|i| {
                let (a, b) = (i as f32 * dots / n as f32, (i + 1) as f32 * dots / n as f32);
                1.0 - k * (until(b) - until(a)) / (b - a)
            })
            .collect()
    };
    let (cols, rows) = (keep(w, dots[0], across), keep(h, dots[1], down));
    for (y, row) in rows.iter().enumerate() {
        for (x, px) in out[((y0 + y) * wide + x0) * 4..][..w * 4].chunks_exact_mut(4).enumerate() {
            let c = filter::colour(filter, [f32::from(px[0]), f32::from(px[1]), f32::from(px[2])]);
            for k in 0..3 {
                px[k] = (c[k] * row * cols[x]) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_keeps_a_flat_colour_and_stays_inside() {
        let src = [10, 20, 30, 255].repeat(640 * 576);
        let mut out = vec![0; W * H * 4];
        shrink(&src, (640, 576), &mut out, W, (7, 9, 400, 800));
        assert_eq!(out[(9 * W + 7) * 4..][..3], [10, 20, 30]);
        assert_eq!(out[(808 * W + 406) * 4..][..3], [10, 20, 30]);
        assert_eq!(out[(809 * W + 406) * 4], 0);
        assert_eq!(out[(808 * W + 407) * 4], 0);
    }

    #[test]
    fn the_lcd_lies_on_the_lens() {
        assert!(px(LCD[0] + LCD[2]) <= W && py(LCD[1] + LCD[3]) <= H);
    }

    #[cfg(windows)]
    #[test]
    fn all_shells_preserve_the_lcd_and_keys() {
        use crate::{body, windows::atlas};
        let mut app = App::new(std::env::temp_dir());
        app.roms = vec!["Demo.gbc".to_owned()];
        let mut glass = Glass::default();
        glass.set_model(true);
        let mut out = vec![0; W * H * 4];
        let mut reference = Vec::new();
        let (x, y, w, h) = atlas::lcd_rect();
        for shell in 0..art::SHELLS.len() as u32 {
            assert!(glass.render(&app, shell, 0, 1., 0, &mut out));
            if let Some(dir) = std::env::var_os("DG_PREVIEW") {
                std::fs::write(
                    std::path::PathBuf::from(dir).join(format!("palette-{shell}.rgba")),
                    &out,
                )
                .unwrap();
            }
            if shell == 0 {
                reference.clone_from(&out);
                continue;
            }
            for row in y..y + h {
                let start = 4 * (row * W + x);
                assert!(out[start..][..4 * w] == reference[start..][..4 * w]);
            }
            for [cx, cz] in [body::PAD, body::A, body::B, body::START, body::SELECT] {
                let [u, v] = atlas::uv([(cx + body::W / 2.) / body::L, 0.5 - cz / body::L]);
                let start = 4 * ((v * H as f32) as usize * W + (u * W as f32) as usize);
                assert_eq!(
                    out[start..][..4],
                    reference[start..][..4],
                    "shell {shell}, key {cx},{cz}"
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn lighting_preserves_live_lcd_and_never_accumulates_on_pause() {
        use crate::windows::atlas;
        let mut app = App::new(std::env::temp_dir());
        app.roms = vec!["Demo.gbc".to_owned()];
        let mut glass = Glass::default();
        glass.set_model(true);
        let mut out = vec![0; W * H * 4];
        let (x, y, w, h) = atlas::lcd_rect();
        let night = atlas::shade_for_gain(28.);
        assert_eq!(atlas::shade_for_gain(1.), 0);
        assert_eq!(night, 10);
        for shell in [0, 8, 20] {
            assert!(glass.render(&app, shell, 1, 0.85, 0, &mut out));
            let day = out.clone();
            glass.set_shade(night);
            assert!(glass.render(&app, shell, 1, 0.85, 0, &mut out));
            assert!(out[0] < day[0] / 2 && out[2] < day[2] / 2);
            assert!(out.chunks_exact(4).all(|p| p[3] == 255));
            for row in y..y + h {
                let start = 4 * (row * W + x);
                assert!(out[start..][..w * 4] == day[start..][..w * 4]);
            }
            let dark = out.clone();
            for level in [night, 5, 1, night, night] {
                glass.set_shade(level);
                assert!(glass.render(&app, shell, 1, 0.85, 0, &mut out));
                if level == night {
                    assert!(out == dark);
                }
            }
            // Switching shells in the dark must also invalidate the cached base.
            assert!(glass.render(&app, 3, 1, 0.85, 0, &mut out));
            assert!(out != dark);
            assert!(glass.render(&app, shell, 1, 0.85, 0, &mut out));
            assert!(out == dark);
            glass.set_shade(0);
            assert!(glass.render(&app, shell, 1, 0.85, 0, &mut out));
            assert!(out == day);
        }
    }

    #[cfg(windows)]
    #[test]
    fn switching_to_the_complete_model_keeps_controls_in_3d_and_lcd_live() {
        use crate::windows::atlas;
        let mut app = App::new(std::env::temp_dir());
        app.roms = vec!["Demo.gbc".to_owned()];
        let mut glass = Glass::default();
        let mut out = vec![0; W * H * 4];
        assert!(glass.render(&app, 8, 0, 1., 0, &mut out));
        let initial = out.clone();
        glass.set_model(true);
        assert!(glass.render(&app, 8, 0, 1., 0, &mut out));
        let (x, y, w, h) = atlas::lcd_rect();
        let base = atlas::paint(8);
        assert!(out != initial && out != base);
        for (i, p) in out.chunks_exact(4).enumerate() {
            if !(x..x + w).contains(&(i % W)) || !(y..y + h).contains(&(i / W)) {
                assert_eq!(p, &base[i * 4..][..4]);
            }
        }
        let gold = out.clone();
        if let Some(dir) = std::env::var_os("DG_PREVIEW") {
            std::fs::write(std::path::PathBuf::from(dir).join("gold-lcd.rgba"), &gold).unwrap();
        }
        assert!(glass.render(&app, 8, 0, 1., crate::emu::A, &mut out));
        assert!(gold == out && glass.buttons.is_none());
        assert!(glass.render(&app, 0, 0, 1., 0, &mut out));
        assert!(out != gold);
        for row in y..y + h {
            let start = 4 * (row * W + x);
            assert!(out[start..][..4 * w] == gold[start..][..4 * w]);
        }
        glass.set_model(false);
        assert!(glass.render(&app, 8, 0, 1., 0, &mut out));
        assert!(out == initial);
    }

    #[cfg(windows)]
    #[test]
    fn only_the_lcd_changes_with_brightness_or_filter_on_the_inset_face() {
        let mut app = App::new(std::env::temp_dir());
        app.roms = vec!["demo.gbc".to_owned()];
        let mut glass = Glass::default();
        let mut bezel = crate::windows::plate::paint(0);
        crate::model::buttons::Buttons::new(0, crate::body::Pad::Plain, &mut bezel);
        let (x, y, w, h) = lcd_rect();
        let mut out = vec![0; W * H * 4];
        assert!(!glass.render(&app, 0, 0, 1., 0, &mut out[..W * H * 4 - 1]));
        let mut plain = Vec::new();
        for (filter, light) in [(0, 1.), (0, 0.5), (4, 2.), (0, 1.)] {
            assert!(glass.render(&app, 0, filter, light, 0, &mut out));
            for (i, pixel) in out.chunks_exact(4).enumerate() {
                assert_eq!(pixel[3], 255);
                if !(x..x + w).contains(&(i % W)) || !(y..y + h).contains(&(i / W)) {
                    assert_eq!(pixel, &bezel[4 * i..][..4], "unexpected art at pixel {i}");
                }
            }
            assert!(out != bezel);
            if plain.is_empty() {
                plain = out.clone();
            } else {
                assert_eq!(plain == out, filter == 0 && light == 1.);
            }
        }
        assert!(glass.render(&app, 3, 0, 1., 0, &mut out));
        assert_ne!(&out[..4], &plain[..4]);
        for row in y..y + h {
            let at = 4 * (row * W + x);
            assert!(out[at..at + 4 * w] == plain[at..at + 4 * w]);
        }
        assert!(glass.render(&app, 0, 0, 1., 0, &mut out));
        assert!(out == plain);
    }
}
