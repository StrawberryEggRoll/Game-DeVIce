//! Full handheld for the standalone HUD and unmodified phone fallback.
//! The swapped model uses glass::Glass directly and never draws this image.

use super::*;

const W: usize = 512;
const H: usize = 1024;
const BYTES: usize = W * H * 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Phone,
    Hud,
}

#[derive(Clone, Copy, PartialEq)]
struct Placement {
    surface: Surface,
    zoom: f32,
}

/// Coordinates of the centre of the front face and pixels per metre.
struct Projection {
    centre: [f32; 2],
    scale: [f32; 2],
}

impl Placement {
    fn projection(self) -> Projection {
        let middle = [W as f32 / 2.0, H as f32 / 2.0];
        let [x, y, w, h] = glass::LCD;
        let z = self.zoom;
        // Fit the shell at the middle step and the face buttons at the next.
        // Leave a little room for the curved edges of the phone's own screen.
        let full = if self.surface == Surface::Hud { W as f32 } else { 480.0 };
        let scale = if z <= 0.5 {
            mix(520.0, 800.0, z * 2.0) / body::L
        } else if z <= 0.75 {
            mix(800.0, 980.0, (z - 0.5) * 4.0) / body::L
        } else {
            mix(980.0 / body::L, full / w, (z - 0.75) * 4.0)
        };
        // Keep the controls centred up to the fourth step. Move toward the
        // LCD as soon as the top of the shell would leave the picture.
        let shift = scale * soft(0.74, 1.0, z);
        let centre = [
            middle[0] - shift * (LENS_X - LENS_W / 2.0 + x + w / 2.0),
            middle[1] + shift * (body::L / 2.0 - LENS_TOP - y - h / 2.0),
        ];
        Projection { centre, scale: [scale; 2] }
    }
}

impl Projection {
    fn panel(&self) -> (usize, usize, usize, usize) {
        let [x, y, w, h] = glass::LCD;
        let left = (self.centre[0] + (LENS_X - LENS_W / 2.0 + x) * self.scale[0]).round() as usize;
        let top = (self.centre[1] - (body::L / 2.0 - LENS_TOP - y) * self.scale[1]).round() as usize;
        let width = (w * self.scale[0]).round() as usize;
        let height = (h * self.scale[1]).round() as usize;
        (left, top, width, height)
    }
}

/// Two neighbouring texels and the weight of the second, in 256ths.
fn samples(n: usize, src: usize, centre: f32, ratio: f32) -> Vec<(usize, u32)> {
    (0..n)
        .map(|i| {
            let x = (i as f32 + 0.5 - centre) * ratio + (src as f32 - 1.0) / 2.0;
            let x = x.clamp(0.0, (src - 1) as f32);
            let a = (x as usize).min(src - 2);
            (a, ((x - a as f32) * 256.0).round() as u32)
        })
        .collect()
}

struct Painted {
    picture: Picture,
    keys: u16,
}

impl Painted {
    fn new(look: Look) -> Self {
        let mut picture = Picture::paint(look);
        shadow(&mut picture.rgba, look.view.w, look.view.h);
        Self { picture, keys: 0 }
    }

    fn press(&mut self, keys: u16) -> bool {
        let keys = steady(keys);
        let pic = &mut self.picture;
        let stride = pic.look.view.w * 4;
        let mut changed = false;
        for (i, (bits, ..)) in pic.controls.iter().enumerate() {
            if (keys ^ self.keys) & bits == 0 {
                continue;
            }
            let Some((_, _, [x, y, w, h], rgba)) = pic.spots.iter().find(|s| s.0 == i && s.1 == keys & bits) else { continue };
            for row in 0..*h {
                let start = (y + row) * stride + x * 4;
                let src = &rgba[row * w * 4..][..w * 4];
                pic.rgba[start..][..src.len()].copy_from_slice(src);
            }
            changed = true;
        }
        self.keys = keys;
        changed
    }

    fn draw(&self, place: Placement, p: &Projection, out: &mut [u8]) {
        if place.zoom == 1.0 {
            out.fill(0);
            if place.surface == Surface::Phone {
                for px in out.chunks_exact_mut(4) {
                    px.copy_from_slice(&[12, 12, 18, 255]);
                }
            }
            return;
        }
        let view = self.picture.look.view;
        let src = &self.picture.rgba;
        let across = samples(W, view.w, p.centre[0], view.scale / p.scale[0]);
        let down = samples(H, view.h, p.centre[1], view.scale / p.scale[1]);
        let opaque = place.surface == Surface::Phone;
        let fade = ((1.0 - soft(0.90, 1.0, place.zoom)) * 256.0).round() as u32;
        for (row, (y, dy)) in out.chunks_exact_mut(W * 4).zip(down) {
            let a = &src[y * view.w * 4..];
            let b = &a[view.w * 4..];
            for (px, &(x, dx)) in row.chunks_exact_mut(4).zip(&across) {
                let i = x * 4;
                for k in 0..4 {
                    let line = |s: &[u8]| u32::from(s[i + k]) * (256 - dx) + u32::from(s[i + k + 4]) * dx;
                    px[k] = ((line(a) * (256 - dy) + line(b) * dy + 32768) >> 16) as u8;
                }
                let alpha = (u32::from(px[3]) * fade + 128) >> 8;
                if opaque {
                    for (c, bg) in px[..3].iter_mut().zip([12u32, 12, 18]) {
                        *c = ((u32::from(*c) * alpha + bg * (255 - alpha) + 127) / 255) as u8;
                    }
                    px[3] = 255;
                } else {
                    px[3] = alpha as u8;
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Handheld {
    painted: Option<Painted>,
    job: Option<JoinHandle<Painted>>,
    placement: Option<Placement>,
    frame: Vec<u8>,
    lcd: Lcd,
    display: (u32, f32),
}

impl Drop for Handheld {
    fn drop(&mut self) {
        // No worker may still be executing the plugin's code when VISE unloads it.
        if let Some(job) = self.job.take() {
            let _ = job.join();
        }
    }
}

impl Handheld {
    fn prepare(&mut self, shell: u32, pad: Pad) {
        let look = Look { view: View::new(H as f32), shell, pad };
        if let Some(job) = self.job.take_if(|j| j.is_finished())
            && let Ok(done) = job.join()
            && done.picture.look == look
        {
            self.painted = Some(done);
            self.placement = None;
        }
        if self.job.is_none() && self.painted.as_ref().is_none_or(|p| p.picture.look != look) {
            self.job = std::thread::Builder::new().name("game-device-shell".into()).spawn(move || Painted::new(look)).ok();
        }
    }

    /// `zoom` runs from 0 (small) through 0.5 (whole handheld) to 1 (LCD).
    pub fn render(&mut self, app: &App, shell: u32, pad: Pad, filter: u32, brightness: f32, keys: u16, zoom: f32, hud: bool, out: &mut [u8]) -> bool {
        let surface = if hud { Surface::Hud } else { Surface::Phone };
        let zoom = if zoom.is_finite() { zoom.clamp(0.0, 1.0) } else { 0.5 };
        self.compose(app, shell, pad, filter, brightness, keys, Placement { surface, zoom }, out)
    }

    fn compose(&mut self, app: &App, shell: u32, pad: Pad, filter: u32, brightness: f32, keys: u16, place: Placement, out: &mut [u8]) -> bool {
        let Some(out) = out.get_mut(..BYTES) else { return false };
        self.prepare(shell, pad);
        let Some(ready) = &mut self.painted else { return false };
        let dirty = (place.zoom < 1.0 && ready.press(keys)) || self.placement != Some(place);
        let projection = place.projection();
        if dirty {
            self.frame.resize(BYTES, 0);
            ready.draw(place, &projection, &mut self.frame);
            self.placement = Some(place);
        }
        if self.lcd.compose(app) || dirty || self.display != (filter, brightness) {
            self.display = (filter, brightness);
            let at = projection.panel();
            glass::shrink(&self.lcd.rgba, (screen::WIDTH as usize, screen::HEIGHT as usize), &mut self.frame, W, at);
            if filter != 0 {
                glass::tint(&mut self.frame, W, at, filter, self.lcd.dots);
            }
            let (x, y, w, h) = at;
            for row in y..y + h {
                for px in self.frame[(row * W + x) * 4..][..w * 4].chunks_exact_mut(4) {
                    if brightness != 1.0 {
                        for c in &mut px[..3] {
                            *c = (f32::from(*c) * brightness).round() as u8;
                        }
                    }
                    px[3] = 255;
                }
            }
        }
        out.copy_from_slice(&self.frame);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Orthographic fit check. Shader response and actual lighting are
    // launcher-dependent, so use one sample of the shell as a stand-in.
    #[test]
    fn attached_face_is_supported_by_the_mesh_at_every_distance() {
        let scale = W as f32 / (body::PLATE_RIGHT - body::PLATE_LEFT);
        let view = View { w: 600, h: 1024, scale };
        let pad = Pad::Shoulders;
        let mut scene = Scene::new(Look { view, shell: 0, pad });
        let mut app = App::new(std::env::temp_dir());
        app.roms = vec!["demo.gbc".into()];
        let mut face = vec![0; BYTES];
        let mut glass = glass::Glass::default();
        assert!(glass.render(&app, 0, 0, 1., 0, &mut face));
        let [left,top,_] = view.spot([body::PLATE_LEFT,0.,body::PLATE_TOP]);
        let h = ((body::PLATE_TOP-body::PLATE_BOTTOM)*scale).round() as usize;
        let at = (left.round() as usize,top.round() as usize,W,h);
        for lod in 0..3 {
            scene.mesh = body::in_hand(lod,pad).0;
            for v in &mut scene.mesh.v {
                v.uv = [body::FRONT_U*0.5,0.63];
            }
            scene.spots = scene.mesh.v.iter().map(|v| (view.spot(v.p),0.)).collect();
            let mut body = scene.paint([0,0,view.w,view.h]);
            let alpha = |x:usize,y:usize| body[4*(y*view.w+x)+3];
            for y in at.1..at.1+h {
                assert!(alpha(at.0,y) > 0 && alpha(at.0+W-1,y) > 0,"uncovered row {y}, LOD {lod}");
            }
            // The coarse mesh ends at -64.6 mm and the near one at -66.74.
            // At -63 mm all three should show the centre and taper at both ends.
            let y = (view.h as f32 / 2. + 0.063 * scale).round() as usize;
            assert!(alpha(300,y)>0 && alpha(40,y)==0 && alpha(560,y)==0);
            if let Some(path) = std::env::var_os("DG_PREVIEW") {
                glass::shrink(&face,(W,H),&mut body,view.w,at);
                std::fs::write(std::path::Path::new(&path).join(format!("fit-{lod}.rgba")),body).unwrap();
            }
        }
    }

    #[test]
    fn display_stays_inside_the_texture_during_zoom() {
        for surface in [Surface::Hud, Surface::Phone] {
            for i in 0..=1000 {
                let place = Placement { surface, zoom: i as f32 / 1000.0 };
                let (x, y, w, h) = place.projection().panel();
                assert!(x + w <= W && y + h <= H && w >= 160 && h >= 144);
            }
        }
    }

    #[test]
    fn windows_frames() {
        let dir = std::env::temp_dir().join(format!("gd-frames-{}", std::process::id()));
        let mut app = App::new(dir.clone());
        app.roms = vec!["demo.gbc".to_owned()];
        let mut h = Handheld::default();
        let mut out = vec![0; BYTES];
        let show = |p: &mut Handheld, keys, filter, bright, zoom, hud, pixels: &mut [u8]| {
            p.render(&app, 0, Pad::Plain, filter, bright, keys, zoom, hud, pixels)
        };
        let save = |name: &str, rgba: &[u8]| {
            if let Some(path) = std::env::var_os("DG_PREVIEW") {
                std::fs::write(std::path::Path::new(&path).join(format!("{name}.rgba")), rgba).unwrap();
            }
        };
        assert!(!show(&mut h, 0, 0, 1.0, 0.5, true, &mut out[..BYTES - 1]));
        assert!(!show(&mut h, 0, 0, 1.0, 0.5, true, &mut out));
        let start = std::time::Instant::now();
        while !show(&mut h, 0, 0, 1.0, 0.5, true, &mut out) {
            assert!(start.elapsed().as_secs() < 45, "mesh worker timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(out[3], 0, "HUD background");
        let base = out.clone();
        save("hud", &out);
        assert!(show(&mut h, emu::A | emu::UP, 0, 1.0, 0.5, true, &mut out));
        assert!(out[BYTES / 2..] != base[BYTES / 2..]);
        assert!(out[..BYTES / 2] == base[..BYTES / 2]);
        assert!(show(&mut h, 0, 0, 1.0, 0.5, true, &mut out));
        assert!(out == base, "released buttons restore the original picture");
        assert!(show(&mut h, 0, 0, 0.5, 0.5, true, &mut out));
        assert!(out[..BYTES / 2] != base[..BYTES / 2]);
        assert!(show(&mut h, 0, 4, 1.0, 0.5, true, &mut out));
        assert!(out[..BYTES / 2] != base[..BYTES / 2]);
        assert!(out[BYTES / 2..] == base[BYTES / 2..]);
        assert!(show(&mut h, 0, 0, 1.0, 0.75, false, &mut out));
        assert!(out.chunks_exact(4).all(|px| px[3] == 255));
        save("phone", &out);
        assert!(show(&mut h, 0, 0, 1.0, 1.0, true, &mut out));
        assert_eq!(out[3], 0);
        assert_eq!(out[BYTES / 2 + 3], 255);
        save("lcd", &out);
        let mut glass = glass::Glass::default();
        assert!(glass.render(&app, 0, 0, 1.0, 0, &mut out));
        let lens = out.clone();
        save("plate", &out);
        assert!(glass.render(&app, 0, 0, 1.0, emu::A | emu::UP, &mut out));
        assert!(out[..BYTES / 2] == lens[..BYTES / 2]);
        assert!(out[BYTES / 2..] != lens[BYTES / 2..]);
        save("pressed", &out);
        assert!(show(&mut h, emu::A | emu::DOWN, 0, 1.0, 0.5, true, &mut out));
        assert!(out != lens);
        assert!(glass.render(&app, 0, 0, 1.0, 0, &mut out));
        assert!(out == lens, "a cached LCD must overwrite every HUD pixel");
        let _ = std::fs::remove_dir_all(dir);
    }
}
