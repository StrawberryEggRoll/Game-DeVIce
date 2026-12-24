//! What the handheld's LCD shows, painted into one RGBA picture that is wrapped onto the model:
//! the cartridge list, the running game, the handheld's menu and its notices.

use std::path::Path;

use crate::app::{App, MENU, Screen, pretty};
use crate::{emu, font};

/// The LCD in "dots" (the GBC's own 160x144), each `K` texture pixels wide.
const DOTS_W: i32 = 160;
const DOTS_H: i32 = 144;
const K: i32 = 4;
pub const WIDTH: u32 = (DOTS_W * K) as u32;
pub const HEIGHT: u32 = (DOTS_H * K) as u32;

const BACK: [u8; 3] = [14, 22, 18];
const TEXT: [u8; 3] = [224, 240, 208];
const HOT: [u8; 3] = [255, 208, 56];

pub struct Lcd {
    pub rgba: Vec<u8>,
    /// The picture's dots across and down the whole LCD.
    pub dots: [f32; 2],
    #[cfg(windows)]
    settings_revision: Option<u64>,
    drawn: Option<(Screen, usize, u64, usize, bool)>,
}

impl Default for Lcd {
    fn default() -> Self {
        Self { #[cfg(windows)] settings_revision: None, rgba: Vec::new(), dots: [DOTS_W as f32, DOTS_H as f32], drawn: None }
    }
}

impl Lcd {
    /// Repaints if anything changed; true when `rgba` is new.
    pub fn compose(&mut self, app: &App) -> bool {
        #[cfg(windows)]
        {
            let revision = app.settings.as_ref().map(|s| s.revision);
            if revision != self.settings_revision {
                self.drawn = None;
                self.settings_revision = revision;
            }
        }
        let notice = app.notice.as_ref().filter(|(_, at)| at.elapsed().as_secs_f32() < 3.0);
        let frame = emu::FRAME.lock().unwrap_or_else(|e| e.into_inner());
        let seq = if app.screen == Screen::Library { 0 } else { frame.seq };
        let state = (app.screen, app.cursor, seq, app.roms.len(), notice.is_some());
        if self.drawn == Some(state) {
            return false;
        }
        self.drawn = Some(state);
        self.rgba.resize((WIDTH * HEIGHT * 4) as usize, 255);
        self.fill(0, 0, DOTS_W, DOTS_H, BACK);
        self.dots = [DOTS_W as f32, DOTS_H as f32];
        match app.screen {
            Screen::Library => {
                self.centred(6, "CARTRIDGES", HOT);
                self.fill(20, 16, 120, 1, TEXT);
                if app.roms.is_empty() {
                    let roms = clip(&roms_folder(&app.data), 26);
                    for (i, t) in ["NO GAMES YET.", "PUT YOUR OWN ROMS IN", if cfg!(windows) { "YOUR LAUNCHER FOLDER" } else { "MODS/.PENGVIN/DATA/" }, &roms, "THEN PRESS A."].iter().enumerate() {
                        self.centred(40 + i as i32 * 14, t, TEXT);
                    }
                }
                let first = app.cursor.saturating_sub(4).min(app.roms.len().saturating_sub(9));
                for (row, (i, name)) in app.roms.iter().enumerate().skip(first).take(9).enumerate() {
                    let y = 24 + row as i32 * 12;
                    let on = i == app.cursor;
                    if on {
                        self.fill(2, y - 2, DOTS_W - 4, 11, [52, 70, 56]);
                    }
                    self.text(6, y, &clip(&pretty(name), 25), if on { HOT } else { TEXT });
                }
            }
            Screen::Playing | Screen::Menu => {
                self.picture(&frame);
                if app.screen == Screen::Menu {
                    self.dim();
                    self.centred(12, &clip(&app.title, 26), TEXT);
                    for (i, item) in MENU.iter().enumerate() {
                        self.centred(34 + i as i32 * 16, item, if i == app.cursor { HOT } else { TEXT });
                    }
                }
            }
        }
        #[cfg(windows)]
        if let Some(panel) = &app.settings {
            self.fill(0, 0, DOTS_W, DOTS_H, BACK);
            self.centred(5, &panel.title, HOT);
            self.fill(6, 15, 148, 1, TEXT);
            for (i, row) in panel.lines.iter().enumerate() {
                let y = 21 + i as i32 * 12;
                if i == panel.row { self.fill(2, y - 2, 156, 11, [52, 70, 56]); }
                self.text(5, y, &clip(row, 25), if i == panel.row { HOT } else { TEXT });
            }
            self.centred(132, &clip(&panel.footer, 26), HOT);
        } else if app.screen != Screen::Playing {
            self.centred(133, "Y / F2  SETTINGS", TEXT);
        }
        if let Some((msg, _)) = notice {
            self.fill(0, DOTS_H - 13, DOTS_W, 13, [0, 0, 0]);
            self.centred(DOTS_H - 10, &clip(msg, 26), HOT);
        }
        true
    }

    /// The game picture, fitted to the LCD keeping its shape, nearest neighbour.
    fn picture(&mut self, f: &emu::Frame) {
        let (fw, fh) = (f.width as usize, f.height as usize);
        if fw == 0 || fh == 0 || f.rgba.len() < fw * fh * 4 {
            return;
        }
        let fit = (WIDTH as f32 / fw as f32).min(HEIGHT as f32 / fh as f32);
        let (w, h) = ((fw as f32 * fit) as usize, (fh as f32 * fit) as usize);
        let (ox, oy) = ((WIDTH as usize - w) / 2, (HEIGHT as usize - h) / 2);
        self.dots = [WIDTH as f32 / fit, HEIGHT as f32 / fit];
        for y in 0..h {
            let src = (y * fh / h) * fw * 4;
            let dst = ((oy + y) * WIDTH as usize + ox) * 4;
            for x in 0..w {
                let s = src + (x * fw / w) * 4;
                self.rgba[dst + x * 4..dst + x * 4 + 4].copy_from_slice(&f.rgba[s..s + 4]);
            }
        }
    }

    fn dim(&mut self) {
        for px in self.rgba.chunks_exact_mut(4) {
            for c in &mut px[..3] {
                *c /= 4;
            }
        }
    }

    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: [u8; 3]) {
        for py in (y * K).max(0)..((y + h) * K).min(HEIGHT as i32) {
            for px in (x * K).max(0)..((x + w) * K).min(WIDTH as i32) {
                let at = (py as usize * WIDTH as usize + px as usize) * 4;
                self.rgba[at..at + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
    }

    fn text(&mut self, x: i32, y: i32, s: &str, c: [u8; 3]) {
        for (i, ch) in s.chars().enumerate() {
            for (row, bits) in font::glyph(ch).iter().enumerate() {
                for col in 0..5 {
                    if bits & (16 >> col) != 0 {
                        self.fill(x + i as i32 * 6 + col, y + row as i32, 1, 1, c);
                    }
                }
            }
        }
    }

    fn centred(&mut self, y: i32, s: &str, c: [u8; 3]) {
        self.text((DOTS_W - s.chars().count() as i32 * 6 + 1) / 2, y, s, c);
    }
}

/// The end of the path to the cartridges. PengVIn names a mod's data folder after the mod's own folder.
fn roms_folder(data: &Path) -> String {
    let name = data.file_name().unwrap_or_default().to_string_lossy();
    if cfg!(windows) && name=="GameDevice" { return "MODS/GAMEDEVICE/ROMS".into(); }
    format!("{name}/roms")
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_owned() } else { format!("{}..", s.chars().take(n - 2).collect::<String>()) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_cartridges_folder_is_the_one_in_use() {
        let named = |data: &str| super::roms_folder(super::Path::new(data));
        assert_eq!(named("/mods/.pengvin/data/game-device"), "game-device/roms");
        assert_eq!(named("/mods/.pengvin/data/another-name/"), "another-name/roms");
    }

    #[test]
    fn long_names_are_shortened_to_fit() {
        assert_eq!(super::clip("Flying Arrows", 25), "Flying Arrows");
        assert_eq!(super::clip("abcdefgh", 6), "abcd..");
    }
}
