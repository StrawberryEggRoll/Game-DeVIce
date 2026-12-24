//! The settings, and the consoles that can have their own: what is changed on a console's page (`page`) counts only while one
//! of its cartridges is in. Everything else goes by the main settings, which PengVIn keeps and shows.

use std::fmt::Write;
use std::path::PathBuf;
use std::sync::LazyLock;

use crate::emu::{self, System};
use crate::{art, filter, keys, zoom};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Console {
    Gb,
    Gbc,
    Gba,
    Nes,
    Snes,
    Genesis,
}

impl Console {
    pub const ALL: [Self; 6] = [Self::Gb, Self::Gbc, Self::Gba, Self::Nes, Self::Snes, Self::Genesis];

    pub fn name(self) -> &'static str {
        ["Game Boy", "Game Boy Color", "Game Boy Advance", "NES", "Super Nintendo", "Genesis"][self as usize]
    }

    /// The console that a cartridge file is for, by its ending: a `.gb` one is for the Game Boy, also when its game has colours.
    pub fn of(name: &str) -> Option<Self> {
        Some(match emu::system_of(name)? {
            System::Gb if name.to_ascii_lowercase().ends_with(".gbc") => Self::Gbc,
            System::Gb => Self::Gb,
            System::Gba => Self::Gba,
            System::Nes => Self::Nes,
            System::Snes => Self::Snes,
            System::Genesis => Self::Genesis,
        })
    }

    /// Can its cartridges have a clock?
    pub fn has_clocks(self) -> bool {
        matches!(self, Self::Gb | Self::Gbc | Self::Gba)
    }
}

pub enum Kind {
    Choice(Vec<&'static str>),
    Slider { from: f64, to: f64, step: f64 },
}

pub struct Setting {
    /// What PengVIn keeps the main one under.
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub kind: Kind,
    /// What it is until the player changes it. A choice's value is its place in the list.
    pub first: f64,
}

/// Places in `SETTINGS`.
pub const SHELL: usize = 0;
pub const FILTER: usize = 1;
pub const BRIGHT: usize = 2;
pub const VOLUME: usize = 3;
pub const OPENS: usize = 4;
pub const AWAY: usize = 5;
pub const COUNT: usize = 6;

/// The zoom the handheld opens with: a step (`zoom::NAMES`), or first of all the last one used.
const LAST_USED: &str = "The last one used";

pub static SETTINGS: LazyLock<[Setting; COUNT]> = LazyLock::new(|| {
    [
        Setting {
            key: "shell",
            label: "Shell colour",
            about: "The colour of the Game Boy Color's case.",
            kind: Kind::Choice(art::names().to_vec()),
            first: 0.0,
        },
        Setting {
            key: "filter",
            label: "Display filter",
            about: "How the handheld's screen looks.",
            kind: Kind::Choice(filter::NAMES.to_vec()),
            first: 0.0,
        },
        Setting {
            key: "bright",
            label: "Screen brightness",
            about: "How brightly the handheld's screen shines.",
            kind: Kind::Slider { from: 0.2, to: 3.0, step: 0.1 },
            first: 1.0,
        },
        Setting { key: "volume", label: "Volume", about: "Game sound.", kind: Kind::Slider { from: 0.0, to: 1.0, step: 0.05 }, first: 0.8 },
        Setting {
            key: "opens",
            label: "Zoom when it opens",
            about: "How close you look at the Game Boy when it comes out. From there the zoom button takes the next step and the right stick zooms smoothly.",
            kind: Kind::Choice(std::iter::once(LAST_USED).chain(zoom::NAMES).collect()),
            first: 3.0,
        },
        Setting {
            key: "away",
            label: "Put away with",
            about: "Controller buttons that put the Game Boy Color away. Hold both a moment.",
            kind: Kind::Choice(keys::AWAY.to_vec()),
            first: 0.0,
        },
    ]
});

impl Setting {
    /// The value so many steps on from `v`: round and round through the choices, on a slider as far as its ends.
    pub fn step(&self, v: f64, by: i32) -> f64 {
        match &self.kind {
            Kind::Choice(names) => f64::from((v as i32 + by).rem_euclid(names.len() as i32)),
            Kind::Slider { step, .. } => self.near(v + f64::from(by) * step),
        }
    }

    /// The nearest value that it can have.
    pub fn near(&self, v: f64) -> f64 {
        match &self.kind {
            Kind::Choice(names) => v.round().clamp(0.0, names.len() as f64 - 1.0),
            // Rounded, or the steps add up to 0.30000000000000004.
            Kind::Slider { from, to, step } => ((from + ((v - from) / step).round() * step) * 1000.0).round().clamp(from * 1000.0, to * 1000.0) / 1000.0,
        }
    }

    pub fn text(&self, v: f64) -> String {
        match &self.kind {
            Kind::Choice(names) => names.get(v as usize).copied().unwrap_or_default().to_owned(),
            Kind::Slider { .. } => format!("{v}"),
        }
    }

    pub(crate) fn parse(&self, text: &str) -> Option<f64> {
        match &self.kind {
            Kind::Choice(names) => names.iter().position(|n| *n == text).map(|i| i as f64),
            Kind::Slider { .. } => text.parse().ok().filter(|v: &f64| v.is_finite()).map(|v| self.near(v)),
        }
    }
}

/// What everything is set to.
pub struct Values {
    /// The console whose cartridge is in.
    pub console: Option<Console>,
    main: [f64; COUNT],
    own: [[Option<f64>; COUNT]; Console::ALL.len()],
    file: PathBuf,
    /// Something isn't in the file yet.
    changed: bool,
}

impl Values {
    /// With the consoles' own values as they are kept in `file`: "Console: Setting = value", line by line.
    pub fn read(file: PathBuf) -> Self {
        let mut own = [[None; COUNT]; Console::ALL.len()];
        for line in std::fs::read_to_string(&file).unwrap_or_default().lines() {
            let Some(((console, label), value)) = line.split_once(" = ").and_then(|(left, value)| Some((left.split_once(": ")?, value))) else { continue };
            let console = Console::ALL.iter().position(|c| c.name() == console);
            let setting = SETTINGS.iter().position(|s| s.label == label);
            if let (Some(c), Some(s)) = (console, setting) {
                own[c][s] = SETTINGS[s].parse(value.trim());
            }
        }
        Self { console: None, main: std::array::from_fn(|i| SETTINGS[i].first), own, file, changed: false }
    }

    /// Writes the consoles' own values down if they have changed.
    pub fn keep(&mut self) -> bool {
        if !self.changed {
            return true;
        }
        let mut text = String::new();
        for (console, own) in Console::ALL.iter().zip(&self.own) {
            for (setting, value) in SETTINGS.iter().zip(own) {
                if let Some(v) = value {
                    let _ = writeln!(text, "{}: {} = {}", console.name(), setting.label, setting.text(*v));
                }
            }
        }
        // A failed write must not discard the previous profile or mark a
        // pending change as saved. The settings panel will report the error.
        let tmp = self.file.with_added_extension("tmp");
        let saved = std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(tmp, &self.file))
            .is_ok();
        self.changed = !saved;
        saved
    }

    pub fn set_main(&mut self, i: usize, v: f64) {
        self.main[i] = v;
    }

    pub fn main(&self, i: usize) -> f64 {
        self.main[i]
    }

    /// A console's own value; None = it goes by the main setting.
    pub fn own(&self, console: Console, i: usize) -> Option<f64> {
        self.own[console as usize][i]
    }

    pub fn of(&self, console: Console, i: usize) -> f64 {
        self.own(console, i).unwrap_or(self.main[i])
    }

    /// Gives a console its own value, or with None the main one back.
    pub fn set(&mut self, console: Console, i: usize, v: Option<f64>) {
        let own = &mut self.own[console as usize][i];
        self.changed |= *own != v;
        *own = v;
    }

    /// What counts now, with the cartridge that is in.
    pub fn now(&self, i: usize) -> f64 {
        self.console.map_or(self.main[i], |c| self.of(c, i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cartridge_is_for_the_console_that_its_ending_says() {
        for (name, want) in [
            ("GB/x.gb", Console::Gb),
            ("GBC/x.gbc", Console::Gbc),
            ("X.GBC", Console::Gbc),
            ("x.gba", Console::Gba),
            ("x.nes", Console::Nes),
            ("x.sfc", Console::Snes),
            ("x.gen", Console::Genesis),
        ] {
            assert_eq!(Console::of(name), Some(want), "{name}");
        }
        assert_eq!(Console::of("x.txt"), None);
    }

    #[test]
    fn sliders_stop_at_their_ends_and_choices_go_round() {
        let (volume, filter) = (&SETTINGS[VOLUME], &SETTINGS[FILTER]);
        assert_eq!([volume.step(0.8, 1), volume.step(1.0, 1), volume.step(0.05, -1), volume.step(0.0, -1)], [0.85, 1.0, 0.0, 0.0]);
        let last = filter::NAMES.len() as f64 - 1.0;
        assert_eq!([filter.step(0.0, -1), filter.step(last, 1), filter.step(1.0, 1)], [last, 0.0, 2.0]);
        // All the way up and down again without crumbs.
        let bright = &SETTINGS[BRIGHT];
        let up: Vec<String> = (0..28).scan(0.2, |v, _| Some(bright.text(std::mem::replace(v, bright.step(*v, 1))))).collect();
        assert_eq!((up[0].as_str(), up[1].as_str(), up[8].as_str(), up[27].as_str()), ("0.2", "0.3", "1", "2.9"));
        assert!(up.iter().all(|t| t.len() <= 3), "{up:?}");
        for s in SETTINGS.iter() {
            assert_eq!(s.parse(&s.text(s.first)), Some(s.first), "{}", s.label);
            assert_eq!(s.near(s.first), s.first, "{}", s.label);
        }
    }

    #[test]
    fn a_consoles_own_values_stay_and_count_only_for_it() {
        let file = std::env::temp_dir().join(format!("game-device-values-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut v = Values::read(file.clone());
        v.set_main(VOLUME, 0.5);
        v.set(Console::Gbc, VOLUME, Some(0.3));
        v.set(Console::Snes, FILTER, Some(8.0));
        v.set(Console::Snes, SHELL, Some(2.0));
        v.keep();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("Game Boy Color: Volume = 0.3\n") && text.contains("Super Nintendo: Display filter = CRT scanlines\n"), "{text}");
        let mut v = Values::read(file.clone());
        assert_eq!((v.now(VOLUME), v.of(Console::Gbc, VOLUME), v.of(Console::Gb, VOLUME)), (0.8, 0.3, 0.8));
        v.console = Some(Console::Snes);
        assert_eq!((v.now(FILTER), v.now(SHELL), v.now(VOLUME)), (8.0, 2.0, 0.8));
        // Back to the main setting; lines that say nothing are passed over.
        v.set(Console::Snes, FILTER, None);
        v.keep();
        let mut text = std::fs::read_to_string(&file).unwrap();
        text += "Game Boy: Colour = 3\nnonsense\nNES: Volume = loud\nNES: Display filter = gone\n";
        std::fs::write(&file, text).unwrap();
        let v = Values::read(file.clone());
        assert!(v.own(Console::Snes, FILTER).is_none() && v.own(Console::Snes, SHELL) == Some(2.0));
        assert!((0..COUNT).all(|i| v.own(Console::Nes, i).is_none() && v.own(Console::Gb, i).is_none()));
        std::fs::remove_file(file).unwrap();
    }
}
