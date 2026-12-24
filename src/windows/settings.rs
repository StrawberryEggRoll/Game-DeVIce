//! The settings screen lives on the LCD so it is available with both hosts.
use crate::{
    app::{App, Screen},
    clock,
    consoles::*,
    emu::*,
    keeper::Keeper,
};
use std::fmt::Write;
use std::path::{Path, PathBuf};

pub struct Panel {
    pub title: String,
    pub row: usize,
    pub lines: Vec<String>,
    pub footer: String,
    pub revision: u64,
}
pub struct Settings {
    pub values: Values,
    pub extras: bool,
    pub world: bool,
    file: PathBuf,
    scope: usize,
    row: usize,
    revision: u64,
    confirm: bool,
}

impl Settings {
    pub fn read(data: &Path) -> Self {
        let file = data.join("settings.ini");
        let mut values = Values::read(data.join("consoles"));
        let mut extras = false;
        let mut world = true;
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let (k, v) = (k.trim(), v.trim());
            match k {
                "extras" => extras = v == "1",
                "model" => world = v != "0",
                _ => {
                    if let Some(i) = SETTINGS.iter().position(|s| s.key == k)
                        && let Some(n) = SETTINGS[i].parse(v)
                    {
                        values.set_main(i, n);
                    }
                }
            }
        }
        let mut s = Self {
            values,
            extras,
            world,
            file,
            scope: 0,
            row: 0,
            revision: 0,
            confirm: false,
        };
        if !s.file.exists() {
            s.keep();
        }
        s
    }
    fn keep(&mut self) -> bool {
        let profiles_saved = self.values.keep();
        let mut text = format!(
            "model={}\nextras={}\n",
            u8::from(self.world),
            u8::from(self.extras)
        );
        for (i, s) in SETTINGS.iter().enumerate() {
            let _ = writeln!(text, "{}={}", s.key, s.text(self.values.main(i)));
        }
        let tmp = self.file.with_extension("ini.tmp");
        std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(tmp, &self.file))
            .is_ok()
            && profiles_saved
    }
    fn system(&self) -> Option<Console> {
        self.scope.checked_sub(1).map(|i| Console::ALL[i])
    }

    /// The library retains the last cartridge's physical button layout,
    /// but no cartridge is running there. Its shell uses the shared default.
    fn shell_override(&self, app: &App) -> Option<Console> {
        app.console
            .filter(|&c| app.screen != Screen::Library && self.values.own(c, SHELL).is_some())
    }

    /// Preview the profile shown on the LCD. Once the panel closes, return
    /// to the loaded cartridge's colour, including after Quick Resume.
    pub fn shell(&self, app: &App) -> u32 {
        let profile = if app.settings.is_some() {
            self.system()
        } else {
            self.shell_override(app)
        };
        profile.map_or_else(|| self.values.main(SHELL), |c| self.values.of(c, SHELL)) as u32
    }

    fn panel(&mut self, app: &mut App, footer: &str) {
        let system = self.system();
        let mut lines = vec![format!(
            "Profile  {}",
            system.map_or("All systems", Console::name)
        )];
        for (i, s) in SETTINGS.iter().enumerate() {
            let own = system.and_then(|c| self.values.own(c, i));
            let label = ["Shell", "Filter", "Light", "Volume", "Zoom", "Close"][i];
            let v = s.text(own.unwrap_or_else(|| self.values.main(i)));
            lines.push(format!(
                "{}{label}  {v}",
                if own.is_some() { "*" } else { "" }
            ));
        }
        lines.push(if self.confirm {
            "Press A to set clocks".into()
        } else {
            "Set RTC".into()
        });
        lines.push(format!(
            "Pokemon extras  {}",
            if self.extras { "On" } else { "Off" }
        ));
        let footer = if self.row != SHELL + 1 || footer == "CANNOT SAVE SETTINGS" {
            footer
        } else if system.is_none() && self.shell_override(app).is_some() {
            "PREVIEW  GAME HAS OVERRIDE"
        } else if system.is_some() && (app.screen == Screen::Library || system != app.console) {
            "PREVIEW  F/X USE DEFAULT"
        } else if self.shell_override(app).is_some() {
            "F/X  USE ALL SYSTEMS"
        } else {
            footer
        };
        self.revision += 1;
        app.settings = Some(Panel {
            title: "SETTINGS".into(),
            row: self.row,
            lines,
            footer: footer.to_owned(),
            revision: self.revision,
        });
    }
    pub fn open(&mut self, app: &mut App) {
        app.notice = None;
        self.row = 0;
        // The first visit must edit the same colour that is on the model.
        self.scope = self.shell_override(app).map_or(0, |c| c as usize + 1);
        self.confirm = false;
        self.panel(app, "LEFT/RIGHT     B TO EXIT");
    }
    pub fn turn(
        &mut self,
        app: &mut App,
        m: &mut Machine,
        keeper: &mut Keeper,
        keys: u16,
        reset: bool,
    ) {
        if keys & B != 0 {
            app.settings = None;
            return;
        }
        let mut footer = "LEFT/RIGHT    F/X RESET".to_owned();
        let system = self.system();
        if keys & (UP | DOWN) != 0 {
            self.row = (self.row + if keys & UP != 0 { 8 } else { 1 }) % 9;
            self.confirm = false;
        } else if keys & (LEFT | RIGHT | A | START) != 0 || reset {
            let delta = if keys & LEFT != 0 { -1 } else { 1 };
            match self.row {
                0 => self.scope = (self.scope as i32 + delta).rem_euclid(7) as usize,
                7 => {
                    if keys & (A | START) == 0 {
                        return;
                    }
                    if m.is_loaded() {
                        footer = "OPEN FROM CARTRIDGES".into();
                    } else if system.is_some_and(|c| !c.has_clocks()) {
                        footer = "NO CARTRIDGE CLOCKS".into();
                    } else if !self.confirm {
                        self.confirm = true;
                        footer = "FOR SELECTED PROFILE".into();
                    } else {
                        let list = clock::go(keeper, m, &app.data, system, true);
                        footer = format!(
                            "{} OF {} CLOCKS SET",
                            list.iter().filter(|c| c.time.is_ok()).count(),
                            list.len()
                        );
                        self.confirm = false;
                    }
                }
                8 => {
                    self.extras = !reset && !self.extras;
                    footer = "RESTART FOR PHONE TILE".into();
                }
                row => {
                    let i = row - 1;
                    let s = &SETTINGS[i];
                    if let Some(c) = system {
                        self.values.set(
                            c,
                            i,
                            (!reset).then(|| s.step(self.values.of(c, i), delta)),
                        );
                    } else {
                        self.values.set_main(
                            i,
                            if reset {
                                s.first
                            } else {
                                s.step(self.values.main(i), delta)
                            },
                        );
                    }
                }
            }
            if !self.keep() {
                footer = "CANNOT SAVE SETTINGS".into();
            }
        } else {
            return;
        }
        self.panel(app, &footer);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_and_inactive_profiles_preview_the_visible_shell() {
        let data = crate::emu::tests::folder("win-shell-preview");
        let mut a = App::new(data.clone());
        let mut prefs = Settings::read(&data);
        let mut m = Machine::silent(data.clone());
        let mut keeper = Keeper::new(data.clone());
        // A cartridge has been unloaded but still determines the physical keys.
        a.console = Some(Console::Gba);
        prefs.values.console = a.console;
        prefs.values.set_main(SHELL, 18.);
        prefs.values.set(Console::Gba, SHELL, Some(3.));
        assert_eq!(prefs.shell(&a), 18);
        prefs.open(&mut a);
        assert_eq!(prefs.system(), None);
        for key in [RIGHT, RIGHT, RIGHT] {
            prefs.turn(&mut a, &mut m, &mut keeper, key, false);
        }
        assert_eq!(prefs.system(), Some(Console::Gba));
        assert_eq!(prefs.shell(&a), 3);
        prefs.turn(&mut a, &mut m, &mut keeper, B, false);
        assert_eq!(prefs.shell(&a), 18);
        a.screen = Screen::Playing;
        assert_eq!(prefs.shell(&a), 3);
        a.console = Some(Console::Gbc);
        assert_eq!(prefs.shell(&a), 18);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn failed_profile_save_is_reported_and_retried() {
        let data = crate::emu::tests::folder("win-profile-retry");
        let mut prefs = Settings::read(&data);
        prefs.values.set(Console::Gba, SHELL, Some(3.));
        assert!(prefs.keep());
        let blocked = data.join("consoles.tmp");
        std::fs::create_dir(&blocked).unwrap();
        prefs.values.set(Console::Gba, SHELL, Some(8.));
        assert!(!prefs.keep());
        assert_eq!(
            Settings::read(&data).values.own(Console::Gba, SHELL),
            Some(3.)
        );
        std::fs::remove_dir(blocked).unwrap();
        assert!(prefs.keep());
        assert_eq!(
            Settings::read(&data).values.own(Console::Gba, SHELL),
            Some(8.)
        );
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn profiles_round_trip() {
        let data = crate::emu::tests::folder("win-prefs");
        let mut app = App::new(data.clone());
        let mut prefs = Settings::read(&data);
        let mut m = Machine::silent(data.clone());
        let mut keeper = Keeper::new(data.clone());
        prefs.open(&mut app);
        if let Some(dir) = std::env::var_os("DG_PREVIEW") {
            let mut lcd = crate::screen::Lcd::default();
            lcd.compose(&app);
            std::fs::write(Path::new(&dir).join("settings.rgba"), lcd.rgba).unwrap();
        }
        for k in [RIGHT, DOWN, RIGHT, B] {
            prefs.turn(&mut app, &mut m, &mut keeper, k, false);
        }
        assert!(app.settings.is_none());
        let v = Settings::read(&data).values;
        assert_eq!(v.own(Console::Gb, SHELL), Some(1.));
        assert_eq!(v.main(SHELL), 0.);
        let _ = std::fs::remove_dir_all(data);
    }
}
