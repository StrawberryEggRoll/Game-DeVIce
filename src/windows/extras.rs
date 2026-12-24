//! Bill's PC and the Pokémon Center share a VISE tile. VISE does not expose
//! PengVIn's ATM screen watcher. Storage still goes through the original Keeper.
use crate::{
    center,
    emu::Machine,
    gfx::Canvas,
    keeper::{self, Keeper},
    pc,
};
use pengvin_mod::phone::{PRESS_ACCEPT, PRESS_BACK};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct Desk {
    pc: Option<Box<pc::Pc>>,
    center: Option<Box<center::Center>>,
    why: String,
    ledger: PathBuf,
    last: Instant,
}

impl Desk {
    pub fn open(data: &Path, k: &mut Keeper, m: &mut Machine) -> Self {
        let mut desk = Self {
            pc: None,
            center: None,
            why: String::new(),
            ledger: data.join("center"),
            last: Instant::now(),
        };
        desk.look(k, m);
        desk
    }
    fn look(&mut self, k: &mut Keeper, m: &mut Machine) {
        self.center = None;
        self.pc = None;
        match (k.read(m), k.rom()) {
            (Ok(game), Some(rom)) => {
                let mut p = pc::Pc::new(rom, game, keeper::now().seconds as u64);
                p.undo = k.last().map(str::to_string);
                self.pc = Some(Box::new(p));
            }
            (Err(why), _) => self.why = why,
            _ => self.why = keeper::NO_CARTRIDGE.to_owned(),
        }
    }
    pub fn store(&mut self, k: &mut Keeper, m: &mut Machine) {
        if self.center.is_some() {
            return;
        }
        if let Some(p) = self.pc.as_mut()
            && let Some((before, after, what)) = p.changed()
        {
            p.settled(k.store(m, &before.memory, &after.memory, &what));
            p.undo = k.last().map(str::to_string);
        }
    }
    pub fn press(&mut self, key: u32, repeat: bool, k: &mut Keeper, m: &mut Machine) -> bool {
        if let Some(c) = self.center.as_mut() {
            match c.press(key, repeat) {
                center::Ask::Leave => self.look(k, m),
                center::Ask::Store => {
                    let result = c
                        .changed()
                        .map_or(Ok(()), |(a, b, msg)| k.store(m, &a.memory, &b.memory, &msg));
                    let old = c.ledger.text();
                    c.settled(result);
                    if c.ledger.text() != old
                        && std::fs::write(&self.ledger, c.ledger.text()).is_err()
                    {
                        self.look(k, m);
                        if let Some(p) = self.pc.as_mut() {
                            p.say("Could not record today's trades.");
                        }
                    }
                }
                _ => {}
            }
            return true;
        }
        let Some(p) = self.pc.as_mut() else {
            if key == PRESS_ACCEPT {
                self.look(k, m);
            }
            return key != PRESS_BACK;
        };
        match p.press(key, repeat) {
            pc::Ask::Nothing => {}
            pc::Ask::Store => self.store(k, m),
            pc::Ask::Undo => {
                let last = k.last().unwrap_or_default().to_owned();
                match k.undo(m).and_then(|()| k.read(m)) {
                    Ok(game) => p.renew(game, &format!("Taken back: {last}")),
                    Err(e) => p.say(e),
                }
                p.undo = k.last().map(str::to_owned);
            }
            pc::Ask::Center => {
                self.store(k, m);
                if let Some(p) = self.pc.as_mut() {
                    match k.read(m) {
                        Ok(game) => {
                            let t = keeper::now();
                            let seed = (t.seconds as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                                ^ u64::from(std::process::id());
                            let ledger = center::Ledger::read(
                                &std::fs::read_to_string(&self.ledger).unwrap_or_default(),
                                t.day,
                                seed,
                            );
                            self.center =
                                Some(Box::new(center::Center::new(p.rom.clone(), game, ledger)));
                        }
                        Err(e) => p.say(e),
                    }
                }
            }
            pc::Ask::Close => return false,
        }
        true
    }
    pub fn draw(&mut self, out: &mut Vec<u8>, beat: usize) {
        if let Some(c) = self.center.as_mut() {
            c.advance(self.last.elapsed().as_millis().min(100) as u32);
            let _ = c.sounds();
            let mut canvas = Canvas::new(center::WIDTH, center::HEIGHT);
            c.draw(&mut canvas, beat);
            let mut pixels = Vec::new();
            canvas.stretched(512, 384, &mut pixels);
            for p in out.chunks_exact_mut(4) {
                p.copy_from_slice(&[20, 29, 44, 255]);
            }
            out[320 * 512 * 4..704 * 512 * 4].copy_from_slice(&pixels);
        } else {
            let mut canvas = Canvas::new(pc::WIDTH, pc::HEIGHT);
            if let Some(p) = &self.pc {
                p.draw(&mut canvas, beat);
            } else {
                pc::sorry(&mut canvas, None, &self.why);
            }
            canvas.stretched(512, 1024, out);
        }
        self.last = Instant::now();
    }
}
