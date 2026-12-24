//! The Polished Crystal game as the phone's save editor and the Pokémon Center use it: found, read, changed and
//! stored on the emulator thread while the handheld is away. The files are copied before the first change after
//! the player played, and the changes of this session can be taken back.

use std::ffi::c_char;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::app;
use crate::emu::Machine;
use crate::pk::game::{Game, Memory};
use crate::pk::rom::Rom;

/// How many copies of the files stay, and how many changes can be taken back.
const COPIES: usize = 10;
const STEPS: usize = 20;
pub const NO_CARTRIDGE: &str = "This works with Pokemon Polished Crystal 3.2.3. Put the cartridge in the Game Boy's roms folder.";

struct Step {
    before: Memory,
    after: Memory,
    what: String,
}

pub struct Keeper {
    data: PathBuf,
    /// The cartridge file (relative to roms/) and what is read from it.
    cartridge: Option<(String, Arc<Rom>)>,
    steps: Vec<Step>,
    /// The memory after our own last change; anything else has to be copied first.
    ours: Option<Memory>,
}

impl Keeper {
    pub fn new(data: PathBuf) -> Self {
        Self { data, cartridge: None, steps: Vec::new(), ours: None }
    }

    /// The right cartridge: the one played last, else the first one in the folders.
    pub fn rom(&mut self) -> Option<Arc<Rom>> {
        let roms = self.data.join("roms");
        let last = std::fs::read_to_string(self.data.join("last")).map(|s| s.trim().to_owned()).unwrap_or_default();
        let known = self.cartridge.as_ref().filter(|c| roms.join(&c.0).is_file()).map(|c| c.0.clone());
        if known.as_ref() != Some(&last) || known.is_none() {
            let found = |n: String| Rom::read(&roms.join(&n)).map(|r| (n, Arc::new(r)));
            if let Some(c) = found(last) {
                self.cartridge = Some(c);
            } else if known.is_none() {
                self.cartridge = app::scan(&roms).into_iter().find_map(found);
            }
        }
        self.cartridge.as_ref().map(|c| c.1.clone())
    }

    /// Runs `f` with the cartridge in the machine, where the player left it.
    fn with<R>(&mut self, machine: &mut Machine, f: impl FnOnce(&mut Self, &mut Machine) -> Result<R, String>) -> Result<R, String> {
        if machine.is_loaded() {
            return Err(if machine.is_linked() { "Pull the link cable first." } else { "Put the Game Boy away first." }.into());
        }
        self.rom().ok_or(NO_CARTRIDGE)?;
        let name = self.cartridge.as_ref().map(|c| c.0.clone()).unwrap_or_default();
        machine.load(&name, true)?;
        let r = f(self, machine);
        machine.unload();
        r
    }

    /// The player's game now, or why it can't be changed.
    pub fn read(&mut self, machine: &mut Machine) -> Result<Game, String> {
        self.with(machine, |_, m| {
            let memory = m.memory().ok_or("This cartridge has no save to edit.")?;
            Game::find(memory, m.has_run()).map_err(str::to_owned)
        })
    }

    /// Stores `after` in place of `before`, which has to be the game as it still is.
    pub fn store(&mut self, machine: &mut Machine, before: &Memory, after: &Memory, what: &str) -> Result<(), String> {
        if before == after {
            return Ok(());
        }
        self.with(machine, |k, m| k.change(m, before, after))?;
        self.steps.push(Step { before: before.clone(), after: after.clone(), what: what.to_owned() });
        if self.steps.len() > STEPS {
            self.steps.remove(0);
        }
        Ok(())
    }

    fn change(&mut self, m: &mut Machine, before: &Memory, after: &Memory) -> Result<(), String> {
        const MOVED: &str = "The game went on meanwhile. Open this again.";
        if m.memory().as_ref() != Some(before) {
            return Err(MOVED.into());
        }
        if self.ours.as_ref() != Some(before)
            && let Some((name, _)) = &self.cartridge
        {
            copy(&self.data, name, EDIT).map_err(|e| format!("No copy of the save could be made, so nothing is changed: {e}"))?;
        }
        if !m.change(before, after) {
            return Err(MOVED.into());
        }
        m.store()?;
        self.ours = Some(after.clone());
        Ok(())
    }

    /// What `undo` would take back.
    pub fn last(&self) -> Option<&str> {
        self.steps.last().map(|s| s.what.as_str())
    }

    /// Takes the last change back, unless the player has played on since.
    pub fn undo(&mut self, machine: &mut Machine) -> Result<(), String> {
        let Some(step) = self.steps.pop() else { return Err("There is nothing to take back.".into()) };
        let done = self.with(machine, |k, m| k.change(m, &step.after, &step.before));
        if done.is_err() {
            self.steps.clear();
            return Err("You have played on since, so that can't be taken back.".into());
        }
        done
    }
}

/// What a copy was made before; it stands in the file's name.
pub const EDIT: &str = "";
pub const LOAD: &str = "before Load state ";
pub const RESUME: &str = "where it was ";
pub const CABLE: &str = "before the link cable ";

/// Copies a cartridge's save and state to backups/. Of each kind the newest ones stay.
pub fn copy(data: &Path, name: &str, why: &str) -> io::Result<()> {
    let dir = data.join("backups");
    std::fs::create_dir_all(&dir)?;
    let (start, when) = (format!("{} {why}", app::pretty(name)), now().stamp);
    for (folder, end) in [("saves", "sav"), ("states", "state")] {
        let from = data.join(folder).join(format!("{name}.{end}"));
        if from.is_file() {
            std::fs::copy(from, dir.join(format!("{start}{when}.{end}")))?;
        }
        // Between the start and the end of its name is only the date.
        let ours = |p: &PathBuf| {
            let name = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix(&start)?.strip_suffix(end)?.strip_suffix('.'));
            name.is_some_and(|date| date.len() == when.len() && date.starts_with(|c: char| c.is_ascii_digit()))
        };
        let mut old: Vec<_> = std::fs::read_dir(&dir)?.flatten().map(|e| e.path()).filter(ours).collect();
        old.sort();
        for p in old.iter().rev().skip(COPIES) {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(())
}

/// The local date.
pub struct Now {
    /// "2026-12-23 01.20.05"
    pub stamp: String,
    /// Days since 1970.
    pub day: i64,
    /// Since 1970, UTC.
    pub seconds: i64,
    /// Since Sunday, 0:00.
    pub week: i64,
}

#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: i64,
    zone: *const c_char,
}

unsafe extern "C" {
    fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
}

pub fn now() -> Now {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    // SAFETY: the C library's own struct (glibc, 64 bit), filled by it.
    let t = unsafe {
        let mut t: Tm = std::mem::zeroed();
        localtime_r(&secs, &mut t);
        t
    };
    Now {
        stamp: format!("{:04}-{:02}-{:02} {:02}.{:02}.{:02}", t.year + 1900, t.mon + 1, t.mday, t.hour, t.min, t.sec),
        day: (secs + t.gmtoff).div_euclid(86_400),
        seconds: secs,
        week: ((i64::from(t.wday) * 24 + i64::from(t.hour)) * 60 + i64::from(t.min)) * 60 + i64::from(t.sec),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pc::{Ask, Pc};
    use pengvin_mod::phone::*;

    #[test]
    fn of_every_kind_of_copy_the_newest_stay() {
        let data = crate::emu::tests::folder("copies");
        let backups = data.join("backups");
        std::fs::create_dir_all(&backups).unwrap();
        std::fs::write(data.join("saves/Gold.gbc.sav"), "now").unwrap();
        let others = ["Gold as it came.sav", "Gold Digger 2026-01-01 10.00.00.sav", "Gold before Load state 2026-01-01 10.00.00.sav", "Gold 2026-01-01 10.00.00.state"];
        for name in others {
            std::fs::write(backups.join(name), name).unwrap();
        }
        for day in 1..=12 {
            std::fs::write(backups.join(format!("Gold 2026-02-{day:02} 10.00.00.sav")), "").unwrap();
        }
        copy(&data, "Gold.gbc", EDIT).unwrap();
        let mut left: Vec<_> = std::fs::read_dir(&backups).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.retain(|n| !others.contains(&n.as_str()));
        left.sort();
        assert_eq!((left.len(), left[0].as_str()), (COPIES, "Gold 2026-02-04 10.00.00.sav"));
        assert_eq!(std::fs::read(backups.join(&left[COPIES - 1])).unwrap(), b"now");
        assert!(others.iter().all(|n| backups.join(n).is_file()));
        copy(&data, "Gold.gbc", LOAD).unwrap();
        assert_eq!(std::fs::read_dir(&backups).unwrap().count(), COPIES + others.len() + 1);
        std::fs::remove_dir_all(data).unwrap();
    }

    /// The presses of DG_PRESSES on the save editor for the game in DG_DATA, for real: read, stored, undone.
    #[test]
    #[ignore]
    fn edit() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let mut m = Machine::silent(PathBuf::from(env("DG_DATA")));
        let mut k = Keeper::new(PathBuf::from(env("DG_DATA")));
        let start = std::time::Instant::now();
        let game = k.read(&mut m).unwrap();
        println!("read in {:?}, live {}", start.elapsed(), game.live);
        let mut pc = Pc::new(k.rom().unwrap(), game, 5);
        for ch in env("DG_PRESSES").chars() {
            let key = match ch {
                'u' => PRESS_UP,
                'd' => PRESS_DOWN,
                'l' => PRESS_LEFT,
                'r' => PRESS_RIGHT,
                'a' => PRESS_ACCEPT,
                'b' => PRESS_BACK,
                'x' => PRESS_FIRST,
                _ => PRESS_SECOND,
            };
            match pc.press(key, false) {
                Ask::Store | Ask::Close => {
                    if let Some((before, after, what)) = pc.changed() {
                        let start = std::time::Instant::now();
                        let r = k.store(&mut m, &before.memory, &after.memory, &what);
                        println!("stored \"{what}\" in {:?}: {r:?}", start.elapsed());
                        pc.settled(r);
                    }
                }
                Ask::Undo => {
                    println!("undo {:?}: {:?}", k.last().map(str::to_owned), k.undo(&mut m));
                    pc.renew(k.read(&mut m).unwrap(), "");
                }
                Ask::Center | Ask::Nothing => {}
            }
        }
    }
}
