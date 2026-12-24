//! What the handheld is doing: the cartridge list, the game, the handheld's own menu.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::consoles::Console;
use crate::emu::{self, Machine, Start};

pub const FOLDERS: [&str; 6] = ["GB", "GBC", "GBA", "NES", "SNES", "Genesis"];
/// So long a question is there before it takes an answer: it comes up while the player presses the game's buttons.
const READ_FIRST: Duration = Duration::from_millis(700);

/// The rows of the handheld's menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Resume,
    SaveState,
    LoadState,
    Restart,
    Cartridges,
    PullCable,
    PutAway,
}

impl Item {
    pub fn name(self) -> &'static str {
        ["Resume", "Save state", "Load state", "Restart game", "Cartridges", "Pull the link cable", "Put away"][self as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Library,
    Playing,
    Menu,
    /// Whether the link cable is to go in although the two cartridges don't match.
    Ask,
}

pub struct App {
    pub data: PathBuf,
    /// The handheld is out (or coming out).
    pub out: bool,
    pub from_pause: bool,
    pub screen: Screen,
    pub roms: Vec<String>,
    pub cursor: usize,
    pub title: String,
    pub system: Option<emu::System>,
    pub console: Option<Console>,
    pub notice: Option<(String, Instant)>,
    /// A link cable is in, and the player wants it out (`cable`).
    pub cable: bool,
    pub pulls: bool,
    /// Why the game stands still.
    pub waits: Option<&'static str>,
    /// The games here and at the other end when they don't match, and what the player says to that.
    pub both: [String; 2],
    pub answer: Option<bool>,
    asked: Instant,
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
            from_pause: false,
            screen: Screen::Library,
            roms: Vec::new(),
            cursor: 0,
            title: String::new(),
            system: None,
            console: None,
            notice: None,
            cable: false,
            pulls: false,
            waits: None,
            both: Default::default(),
            answer: None,
            asked: Instant::now(),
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

    /// The line at the bottom of the screen.
    pub fn line(&self) -> Option<&str> {
        let said = self.notice.as_ref().filter(|(_, at)| at.elapsed().as_secs_f32() < 3.0);
        said.map(|n| n.0.as_str()).or(self.waits.filter(|_| self.screen == Screen::Playing))
    }

    /// Asks whether these two games are to be linked although they don't match.
    pub fn ask(&mut self, both: [String; 2]) {
        (self.screen, self.cursor, self.both, self.asked) = (Screen::Ask, 0, both, Instant::now());
    }

    pub fn menu(&self) -> Vec<Item> {
        use Item::*;
        let mut all = vec![Resume, SaveState, LoadState, Restart, Cartridges, PullCable, PutAway];
        all.retain(|i| *i != PullCable || self.cable);
        all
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
        std::fs::read_to_string(self.data.join("last")).ok().map(|s| s.trim().to_owned())
    }

    /// Takes the handheld out. Quick Resume: straight back into the last game. With the link cable in, that was only standing still.
    pub fn open(&mut self, machine: &mut Machine) {
        if machine.is_linked() {
            self.screen = Screen::Playing;
            return;
        }
        self.library();
        if let Some(last) = self.last().filter(|l| self.roms.contains(l)) {
            self.start(machine, &last, true);
        }
    }

    pub fn start(&mut self, machine: &mut Machine, name: &str, resume: bool) {
        match machine.load(name, resume) {
            Ok(at) => {
                if at == Start::OtherSave {
                    self.say("Started from your save");
                }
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

    /// The handheld is away (hotkey, menu, death). With the link cable in the game stands still, and so does the one at the other
    /// end.
    pub fn rest(&mut self, machine: &mut Machine) {
        if machine.is_linked() { machine.pause() } else { self.close(machine) }
    }

    /// Takes the cartridge out: remember where the game was.
    fn close(&mut self, machine: &mut Machine) {
        if machine.is_loaded() {
            let _ = machine.store();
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
            Screen::Menu => {
                let menu = self.menu();
                match key {
                    emu::UP => self.cursor = (self.cursor + menu.len() - 1) % menu.len(),
                    emu::DOWN => self.cursor = (self.cursor + 1) % menu.len(),
                    emu::B => self.screen = Screen::Playing,
                    emu::A | emu::START => self.choose(machine, menu[self.cursor.min(menu.len() - 1)]),
                    _ => {}
                }
            }
            Screen::Ask if self.asked.elapsed() < READ_FIRST => {}
            // No comes first.
            Screen::Ask => match key {
                emu::UP | emu::DOWN | emu::LEFT | emu::RIGHT => self.cursor = 1 - self.cursor.min(1),
                emu::A | emu::B | emu::START => {
                    self.answer = Some(key != emu::B && self.cursor == 1);
                    self.screen = Screen::Playing;
                }
                _ => {}
            },
            Screen::Playing => {}
        }
    }

    fn choose(&mut self, machine: &mut Machine, item: Item) {
        match item {
            Item::Resume => self.screen = Screen::Playing,
            Item::SaveState => {
                let r = machine.save_state().map(|()| "State saved".to_owned());
                self.say(r.unwrap_or_else(|e| e));
                self.screen = Screen::Playing;
            }
            Item::LoadState => {
                let r = machine.load_state().map(|()| "State loaded".to_owned());
                self.say(r.unwrap_or_else(|e| e));
                self.screen = Screen::Playing;
            }
            Item::Restart => {
                if let Some(name) = self.last() {
                    self.start(machine, &name, false);
                }
            }
            Item::Cartridges => {
                self.close(machine);
                self.library();
            }
            Item::PullCable => {
                self.pulls = true;
                self.screen = Screen::Playing;
            }
            Item::PutAway => self.out = false,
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
    fn the_link_cable_is_in_the_menu_while_there_is_one() {
        let data = std::env::temp_dir().join(format!("game-device-menu-{}", std::process::id()));
        let (mut app, mut machine) = (App::new(data.clone()), Machine::silent(data.clone()));
        app.screen = Screen::Playing;
        app.open_menu();
        assert_eq!((app.menu().len(), app.menu()[5]), (6, Item::PutAway));
        app.cable = true;
        assert_eq!((app.menu().len(), app.menu()[5], app.menu()[6]), (7, Item::PullCable, Item::PutAway));
        (0..5).for_each(|_| app.press(&mut machine, emu::DOWN));
        app.press(&mut machine, emu::A);
        assert!(app.pulls && app.screen == Screen::Playing && app.line().is_none());
        // Why the game stands still is only said in the game, and after what else there is to say.
        app.waits = Some("Waiting for other player");
        assert_eq!(app.line(), Some("Waiting for other player"));
        app.say("State saved");
        assert_eq!(app.line(), Some("State saved"));
        (app.notice, app.screen) = (None, Screen::Menu);
        assert_eq!(app.line(), None);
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
