//! What the handheld is doing: the cartridge list, the game, the handheld's own menu.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::consoles::Console;
use crate::emu::{self, Machine};

pub const FOLDERS: [&str; 6] = ["GB", "GBC", "GBA", "NES", "SNES", "Genesis"];
pub const MENU: [&str; 6] = ["Resume", "Save state", "Load state", "Restart game", "Cartridges", "Put away"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Library,
    Playing,
    Menu,
}

pub struct App {
    pub data: PathBuf,
    /// The handheld is out (or coming out).
    pub out: bool,
    #[cfg(windows)]
    pub settings: Option<crate::windows::settings::Panel>,
    pub from_pause: bool,
    pub since: Instant,
    pub screen: Screen,
    pub roms: Vec<String>,
    pub cursor: usize,
    pub title: String,
    pub system: Option<emu::System>,
    pub console: Option<Console>,
    pub notice: Option<(String, Instant)>,
}

/// Names in the last-cartridge file must have the same form as scanner results.
pub fn valid_cartridge(name: &str) -> bool {
    let (dir, file) = name.split_once('/').map_or((None, name), |(d, n)| (Some(d), n));
    dir.is_none_or(|d| FOLDERS.contains(&d))
        && !file.contains('/')
        && (!cfg!(windows) || !file.contains(['\\', ':']))
        && emu::system_of(file).is_some()
}

/// Every cartridge in the folders, by name.
pub fn scan(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for sub in std::iter::once("").chain(FOLDERS) {
        let Ok(rd) = std::fs::read_dir(dir.join(sub)) else { continue };
        for e in rd.flatten() {
            let Ok(name) = e.file_name().into_string() else { continue };
            if e.path().is_file() && emu::system_of(&name).is_some() {
                found.push(if sub.is_empty() { name } else { format!("{sub}/{name}") });
            }
        }
    }
    found.sort_by_key(|n| pretty(n).to_lowercase());
    found
}

/// File name without folder, extension and region tags.
pub fn pretty(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
    let cut = stem.find([' ', '_']).and_then(|_| stem.find(" (")).unwrap_or(stem.len());
    stem[..cut].to_owned()
}

impl App {
    pub fn new(data: PathBuf) -> Self {
        for f in FOLDERS {
            let _ = std::fs::create_dir_all(data.join("roms").join(f));
        }
        let mut app = Self {
            data,
            out: false,
            #[cfg(windows)]
            settings: None,
            from_pause: false,
            since: Instant::now(),
            screen: Screen::Library,
            roms: Vec::new(),
            cursor: 0,
            title: String::new(),
            system: None,
            console: None,
            notice: None,
        };
        // The handheld has the last cartridge's buttons before that one runs: it's seen coming out of the pocket.
        if let Some(last) = app.last().filter(|l| app.data.join("roms").join(l).is_file()) {
            app.put_in(&last);
        }
        app
    }

    pub fn say(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now()));
    }

    fn library(&mut self) {
        self.roms = scan(&self.data.join("roms"));
        let last = self.last();
        self.cursor = self.roms.iter().position(|r| Some(r) == last.as_ref()).unwrap_or(0);
        self.screen = Screen::Library;
    }

    fn put_in(&mut self, name: &str) {
        self.system = emu::system_of(name);
        self.console = Console::of(name);
    }

    /// Whose buttons count: the running game's. The handheld's own menu and list have the same ones with every
    /// game: A picks, B goes back.
    pub fn layout(&self) -> Option<emu::System> {
        self.system.filter(|_| self.screen == Screen::Playing)
    }

    fn last(&self) -> Option<String> {
        std::fs::read_to_string(self.data.join("last")).ok()
            .map(|s| s.trim().to_owned()).filter(|s| valid_cartridge(s))
    }

    /// Takes the handheld out. Quick Resume: straight back into the last game.
    pub fn open(&mut self, machine: &mut Machine) {
        self.since = Instant::now();
        self.library();
        if let Some(last) = self.last().filter(|l| self.roms.contains(l)) {
            self.start(machine, &last, true);
        }
    }

    pub fn start(&mut self, machine: &mut Machine, name: &str, resume: bool) {
        match machine.load(name, resume) {
            Ok(()) => {
                self.title = pretty(name);
                self.put_in(name);
                self.screen = Screen::Playing;
                let _ = std::fs::write(self.data.join("last"), name);
            }
            Err(e) => {
                self.say(e);
                self.screen = Screen::Library;
            }
        }
    }

    /// Put away (hotkey, menu, death): remember where the game was.
    pub fn close(&mut self, machine: &mut Machine) {
        if machine.is_loaded() {
            let _ = machine.save_state();
            machine.unload();
        }
    }

    /// A menu / list key press (emu bits).
    pub fn press(&mut self, machine: &mut Machine, key: u16) {
        match self.screen {
            Screen::Library => {
                let n = self.roms.len();
                match key {
                    emu::UP if n > 0 => self.cursor = (self.cursor + n - 1) % n,
                    emu::DOWN if n > 0 => self.cursor = (self.cursor + 1) % n,
                    emu::LEFT => self.cursor = self.cursor.saturating_sub(8),
                    emu::RIGHT if n > 0 => self.cursor = (self.cursor + 8).min(n - 1),
                    emu::A | emu::START => {
                        if let Some(name) = self.roms.get(self.cursor).cloned() {
                            self.start(machine, &name, true);
                        } else {
                            self.library(); // empty list: look again
                        }
                    }
                    emu::B => self.out = false,
                    _ => {}
                }
            }
            Screen::Menu => match key {
                emu::UP => self.cursor = (self.cursor + MENU.len() - 1) % MENU.len(),
                emu::DOWN => self.cursor = (self.cursor + 1) % MENU.len(),
                emu::B => self.screen = Screen::Playing,
                emu::A | emu::START => self.choose(machine),
                _ => {}
            },
            Screen::Playing => {}
        }
    }

    fn choose(&mut self, machine: &mut Machine) {
        match self.cursor {
            0 => self.screen = Screen::Playing,
            1 => {
                let r = machine.save_state().map(|()| "State saved".to_owned());
                self.say(r.unwrap_or_else(|e| e));
                self.screen = Screen::Playing;
            }
            2 => {
                let r = machine.load_state().map(|()| "State loaded".to_owned());
                self.say(r.unwrap_or_else(|e| e));
                self.screen = Screen::Playing;
            }
            3 => {
                if let Some(name) = self.last() {
                    self.start(machine, &name, false);
                }
            }
            4 => {
                self.close(machine);
                self.library();
            }
            _ => self.out = false,
        }
    }

    pub fn open_menu(&mut self) {
        if self.screen == Screen::Playing {
            self.screen = Screen::Menu;
            self.cursor = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_folder_extension_and_tags() {
        assert_eq!(pretty("GBC/Some Game (USA) (Rev 1).gbc"), "Some Game");
        assert_eq!(pretty("demo.gb"), "demo");
    }

    #[test]
    fn cartridge_names_follow_the_host_path_rules() {
        assert!(valid_cartridge("GBC/Example.gbc"));
        for name in ["../test.gb", "/test.gb", "GB/../test.gb", "other/test.gb"] {
            assert!(!valid_cartridge(name));
        }
        for name in ["GBC/Title: Part 2.gbc", r"GBC/Title\Part 2.gbc"] {
            assert_eq!(valid_cartridge(name), !cfg!(windows));
        }
    }

    #[cfg(unix)]
    #[test]
    fn unix_scanned_names_work_for_quick_resume() {
        let data = std::env::temp_dir().join(format!("game-device-unix-names-{}", std::process::id()));
        let app = App::new(data.clone());
        let name = r"GBC/Title: Chapter\2.gbc";
        std::fs::write(data.join("roms").join(name), "").unwrap();
        std::fs::write(data.join("last"), name).unwrap();
        assert_eq!(scan(&data.join("roms")), [name]);
        assert_eq!(app.last().as_deref(), Some(name));
        assert!(App::new(data.clone()).system.is_some());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_last_cartridge_is_in_from_the_start() {
        let data = std::env::temp_dir().join(format!("game-device-last-{}", std::process::id()));
        assert_eq!(App::new(data.clone()).system, None);
        std::fs::write(data.join("last"), "SNES/Some Game.sfc\n").unwrap();
        assert_eq!(App::new(data.clone()).system, None, "that file is gone");
        std::fs::write(data.join("roms/SNES/Some Game.sfc"), "").unwrap();
        let app = App::new(data.clone());
        assert_eq!((app.system, app.layout()), (Some(emu::System::Snes), None));
        let _ = std::fs::remove_dir_all(data);
    }
}
