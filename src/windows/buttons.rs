//! Render the fork's actual high-detail keys into the attached face. The
//! phone body material has no slot for their colour, normal and roughness
//! maps. Use the same meshes, textures, tilt and key travel as the HUD.
use super::{Look, Pad, Scene, View, body, controls, soft, steady};
use crate::glass::{H, W};

fn project(x: f32, z: f32) -> [f32; 2] {
    [
        (x - body::PLATE_LEFT) * W as f32 / (body::PLATE_RIGHT - body::PLATE_LEFT),
        (body::PLATE_TOP - z) * H as f32 / (body::PLATE_TOP - body::PLATE_BOTTOM),
    ]
}

struct Cap {
    bits: u16,
    rect: [usize; 4],
    plastic: Vec<u8>,
    poses: Vec<(u16, Vec<u8>)>,
}

impl Cap {
    fn new(bits: u16, [x, z]: [f32; 2], [a, b]: [f32; 2], face: &[u8]) -> Self {
        // Include the moulded recess, without touching the next key.
        let border = 0.00145;
        let [left, top] = project(x - a - border, z + b + border).map(|v| v.floor() as usize);
        let [right, bottom] = project(x + a + border, z - b - border).map(|v| v.ceil() as usize);
        let w = right.min(W) - left;
        let h = bottom.min(H) - top;
        let plastic = (top..top + h)
            .flat_map(|y| face[4 * (y * W + left)..][..4 * w].iter().copied())
            .collect();
        Self {
            bits,
            rect: [left, top, w, h],
            plastic,
            poses: Vec::new(),
        }
    }

    fn draw(&mut self, scene: &mut Scene, pose: u16, face: &mut [u8]) {
        let [left, top, w, h] = self.rect;
        let pixels = if let Some((_, img)) = self.poses.iter().find(|(key, _)| *key == pose) {
            img
        } else {
            if pose != 0 {
                scene.press(pose);
                project_scene(scene);
            }
            let mut img = scene.paint(self.rect);
            // Blend the outer millimetre of plastic into the body. Never
            // blend over a previous pose, including when a key is released.
            for (i, px) in img.chunks_exact_mut(4).enumerate() {
                let (x, y) = (i % w, i / w);
                let edge = x.min(w - 1 - x).min(y.min(h - 1 - y));
                let share = soft(0., 8., edge as f32);
                for (c, &base) in px.iter_mut().zip(&self.plastic[i * 4..]) {
                    *c = super::mix(base.into(), (*c).into(), share).round() as u8;
                }
            }
            self.poses.push((pose, img));
            &self.poses.last().unwrap().1
        };
        for (y, row) in pixels.chunks_exact(4 * w).enumerate() {
            face[4 * ((top + y) * W + left)..][..4 * w].copy_from_slice(row);
        }
    }
}

fn project_scene(scene: &mut Scene) {
    for ((point, _), vertex) in scene.spots.iter_mut().zip(&scene.mesh.v) {
        let [x, y, z] = vertex.p;
        let [col, row] = project(x, z);
        *point = [col, row, 1. - y];
    }
}

pub(crate) struct Buttons {
    scene: Scene,
    caps: Vec<Cap>,
    keys: u16,
}

impl Buttons {
    pub fn new(shell: u32, pad: Pad, face: &mut [u8]) -> Self {
        let mut scene = Scene::new(Look {
            view: View::new(H as f32),
            shell,
            pad,
        });
        scene.attached = true;
        project_scene(&mut scene);
        let mut caps: Vec<_> = controls(pad)
            .into_iter()
            .map(|(bits, at, half)| Cap::new(bits, at, half, face))
            .collect();
        for cap in &mut caps {
            cap.draw(&mut scene, 0, face);
        }
        Self {
            scene,
            caps,
            keys: 0,
        }
    }

    pub fn pad(&self) -> Pad {
        self.scene.pad
    }

    pub fn press(&mut self, keys: u16, face: &mut [u8]) {
        let keys = steady(keys);
        for cap in &mut self.caps {
            if (keys ^ self.keys) & cap.bits != 0 {
                cap.draw(&mut self.scene, keys & cap.bits, face);
            }
        }
        self.keys = keys;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::App, emu::System, glass::Glass};

    #[test]
    fn every_key_has_detail_and_returns_to_rest_across_cartridge_changes() {
        let mut app = App::new(std::env::temp_dir());
        app.roms = vec!["demo.gbc".into()];
        let mut glass = Glass::default();
        let mut out = vec![0; 4 * W * H];
        let mut original = None;
        for sys in [
            System::Gb,
            System::Snes,
            System::Genesis,
            System::Gba,
            System::Gb,
        ] {
            app.system = Some(sys);
            let pad = Pad::of(app.system);
            assert!(glass.render(&app, 0, 0, 1., 0, &mut out));
            let rest = out.clone();
            let plain = original.get_or_insert_with(|| rest.clone());
            assert_eq!(rest == *plain, pad.rounds().len() == 2);
            if let Some(path) = std::env::var_os("DG_PREVIEW") {
                std::fs::write(
                    std::path::Path::new(&path).join(format!("keys-{pad:?}.rgba")),
                    &out,
                )
                .unwrap();
            }
            for (bits, at, half) in controls(pad) {
                let [x, y, w, h] = Cap::new(bits, at, half, &rest).rect;
                let mut levels = [false; 256];
                for row in y + h / 4..y + 3 * h / 4 {
                    for col in x + w / 4..x + 3 * w / 4 {
                        levels[rest[4 * (row * W + col)] as usize] = true;
                    }
                }
                assert!(
                    levels.iter().filter(|v| **v).count() >= 12,
                    "flat {pad:?} key {bits}"
                );
                for k in (1..=bits).filter(|k| k & !bits == 0 && steady(*k) == *k) {
                    assert!(glass.render(&app, 0, 0, 1., k, &mut out));
                    let mut changed = 0;
                    for (i, (a, b)) in out.chunks_exact(4).zip(rest.chunks_exact(4)).enumerate() {
                        if a != b {
                            assert!((x..x + w).contains(&(i % W)) && (y..y + h).contains(&(i / W)));
                            changed += 1;
                        }
                    }
                    assert!(changed > 50, "no visible travel on {pad:?} key {k}");
                    assert!(glass.render(&app, 0, 0, 1., 0, &mut out));
                    assert!(out == rest, "stuck {pad:?} key {k}");
                }
            }
        }
    }
}
