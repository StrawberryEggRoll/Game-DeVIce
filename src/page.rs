//! A console's page in the settings: the mod's settings once more, for that console's cartridges only, and the button that sets
//! their clocks. Also the card that says what "Set RTC" in the list itself has done.

use std::time::Instant;

use pengvin_mod::input::{MOUSE_LEFT, MOUSE_RIGHT};
use pengvin_mod::overlay::Overlay;
use pengvin_mod::phone::{PRESS_ACCEPT, PRESS_BACK, PRESS_DOWN, PRESS_FIRST, PRESS_LEFT, PRESS_RIGHT, PRESS_UP};

use crate::card::{BACK, By, DARK, DIM, Feel, GREEN, GREY, HEAD, LIST, Mouse, ON, PITCH, Pen, RED, ROW, SIDE, TEXT, WHITE};
use crate::clock::Found;
use crate::consoles::{COUNT, Console, Kind, SETTINGS, Values};
use crate::keeper;
use crate::keys::Raw;

pub const SET_RTC: &str = "Set RTC";

/// The first row sets the clocks, the others are the settings.
const ROWS: usize = COUNT + 1;
/// How many cartridges are named on the right.
const MOST: usize = 3;
/// The card about "Set RTC" in the list: how far from the screen's right edge and top it starts (under PengVIn's own words about
/// the button), how wide it is, how many cartridges it names and how many seconds it stays.
const TOLD: [f32; 2] = [740.0, 460.0];
const TOLD_WIDE: f32 = 680.0;
const TOLD_MOST: usize = 4;
const TOLD_FOR: f32 = 7.0;
/// In a row, from its right end: a slider's bar (from, to) and number.
const BAR: [f32; 2] = [298.0, 118.0];
const NUMBER: f32 = 63.0;

/// What the clocks of a console's cartridges are wanted for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Look(Console),
    Set(Console),
}

pub struct Page {
    open: Option<Console>,
    row: usize,
    /// It was opened in the pause menu, so it closes with it.
    paused: bool,
    /// The cartridges with a clock; None until they were looked at, and whether that was asked for.
    clocks: Option<Vec<Found>>,
    asked: bool,
    feel: Feel,
    /// The slider that the mouse holds.
    drags: Option<usize>,
    /// The screen it was drawn on last.
    screen: (f32, f32),
    /// What "Set RTC" in the list has done, when, and whether that was in the pause menu, with which it goes too.
    told: Option<(Vec<Found>, Instant, bool)>,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            open: None,
            row: 0,
            paused: false,
            clocks: None,
            asked: false,
            feel: Feel::default(),
            drags: None,
            screen: (1920.0, 1080.0),
            told: None,
        }
    }
}

impl Page {
    pub fn open(&mut self, console: Console, paused: bool) {
        *self = Self { open: Some(console), paused, feel: self.feel.anew(), screen: self.screen, ..Self::default() };
    }

    pub fn close(&mut self) {
        self.open = None;
        self.clocks = None;
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Is there anything to draw?
    pub fn shows(&self) -> bool {
        self.is_open() || self.told.is_some()
    }

    /// The clocks of all cartridges were set.
    pub fn tell(&mut self, clocks: Vec<Found>, paused: bool) {
        self.told = Some((clocks, Instant::now(), paused));
    }

    /// Notes what the player uses before the page opens.
    pub fn used(&mut self, raw: &Raw) {
        self.feel.used(raw);
    }

    pub fn pointer(&mut self) -> Option<bool> {
        self.feel.pointer(self.is_open())
    }

    /// What was found in the console's cartridges.
    pub fn found(&mut self, console: Console, clocks: Vec<Found>) {
        if self.open == Some(console) {
            self.clocks = Some(clocks);
        }
    }

    /// One turn of the emulator thread: takes what is pressed (None = the window isn't in front), where the pointer is
    /// (`keys::pointer`) and how far the mouse was moved.
    pub fn turn(&mut self, raw: Option<&Raw>, pointer: Option<(f32, f32)>, moved: u32, paused: bool, values: &mut Values) -> Option<Ask> {
        let console = self.open?;
        if self.paused && !paused {
            self.close();
            return None;
        }
        if console.has_clocks() && !std::mem::replace(&mut self.asked, true) {
            return Some(Ask::Look(console));
        }
        let keys = raw.map_or(0, |r| r.page() | if r.restore() { PRESS_FIRST } else { 0 });
        for press in self.feel.presses(keys, raw) {
            if let Some(ask) = self.press(press, console, values) {
                return Some(ask);
            }
            if !self.is_open() {
                return None;
            }
        }
        self.point(raw.map_or(0, |r| r.mouse), pointer, moved, console, values)
    }

    fn press(&mut self, key: u32, console: Console, values: &mut Values) -> Option<Ask> {
        let setting = self.row.checked_sub(1);
        match key {
            PRESS_UP => self.row = (self.row + ROWS - 1) % ROWS,
            PRESS_DOWN => self.row = (self.row + 1) % ROWS,
            PRESS_BACK => self.close(),
            PRESS_ACCEPT if setting.is_none() => return console.has_clocks().then_some(Ask::Set(console)),
            PRESS_LEFT | PRESS_RIGHT | PRESS_ACCEPT => {
                if let Some(i) = setting
                    && (key != PRESS_ACCEPT || matches!(SETTINGS[i].kind, Kind::Choice(_)))
                {
                    self.step(i, if key == PRESS_LEFT { -1 } else { 1 }, console, values);
                }
            }
            PRESS_FIRST => {
                if let Some(i) = setting {
                    values.set(console, i, None);
                }
            }
            _ => {}
        }
        None
    }

    fn step(&self, i: usize, by: i32, console: Console, values: &mut Values) {
        let now = values.of(console, i);
        let to = SETTINGS[i].step(now, by);
        // At its end a slider stays what it is: the main one's or its own.
        if to != now {
            values.set(console, i, Some(to));
        }
    }

    /// The mouse: a row lights up under the pointer, a click chooses, a slider follows while it is held, the right button closes.
    fn point(&mut self, buttons: u32, pointer: Option<(f32, f32)>, moved: u32, console: Console, values: &mut Values) -> Option<Ask> {
        if buttons & MOUSE_LEFT == 0 {
            self.drags = None;
        }
        let Mouse { at: (px, py), click, .. } = self.feel.mouse(buttons, pointer, moved, self.screen)?;
        let slide = |i: usize, values: &mut Values| {
            if let Kind::Slider { from, to, .. } = SETTINGS[i].kind {
                let part = f64::from((px - (LIST[1] - BAR[0])) / (BAR[0] - BAR[1])).clamp(0.0, 1.0);
                values.set(console, i, Some(SETTINGS[i].near(from + part * (to - from))));
            }
        };
        if let Some(i) = self.drags {
            slide(i, values);
            return None;
        }
        if click & MOUSE_RIGHT != 0 {
            self.close();
            return None;
        }
        let row = ((py - HEAD) / ROW).floor();
        if !(LIST[0]..LIST[1]).contains(&px) || !(0.0..ROWS as f32).contains(&row) {
            return None;
        }
        self.row = row as usize;
        if click & MOUSE_LEFT == 0 {
            return None;
        }
        let Some(i) = self.row.checked_sub(1) else { return self.press(PRESS_ACCEPT, console, values) };
        let right = LIST[1] - px;
        match SETTINGS[i].kind {
            Kind::Choice(_) => self.step(i, if (BACK + ON) / 2.0 < right && right < BACK + 24.0 { -1 } else { 1 }, console, values),
            Kind::Slider { .. } if (BAR[1] - 14.0..BAR[0] + 14.0).contains(&right) => {
                self.drags = Some(i);
                slide(i, values);
            }
            Kind::Slider { .. } => {}
        }
        None
    }

    /// Is there a clock to set, as far as is known?
    fn able(&self, console: Console) -> bool {
        console.has_clocks() && self.clocks.as_ref().is_none_or(|c| !c.is_empty())
    }

    /// What the row that sets the clocks says at its end.
    fn clock_words(&self, console: Console, real: i64) -> String {
        match self.clocks.as_deref() {
            _ if !console.has_clocks() => "no clock".into(),
            None => "...".into(),
            Some([]) => "no clock".into(),
            Some([one]) => one.time.as_ref().map_or_else(|_| "no game yet".into(), |t| t.words(real)),
            Some(all) => format!("{} cartridges", all.len()),
        }
    }

    /// Is what "Set RTC" has done still there to read?
    fn tells(&mut self, paused: bool) -> bool {
        if self.told.as_ref().is_some_and(|t| t.1.elapsed().as_secs_f32() >= TOLD_FOR || t.2 && !paused) {
            self.told = None;
        }
        self.told.is_some()
    }

    pub fn draw(&mut self, o: &Overlay, values: &Values, paused: bool) {
        self.screen = (o.width, o.height);
        let real = keeper::now().week;
        let tells = self.tells(paused);
        let Some(console) = self.open else {
            if tells {
                self.say(o, real);
            }
            return;
        };
        let pen = Pen::page(o, console.name(), "Only for these cartridges");
        for row in 0..ROWS {
            let (top, on) = (HEAD + row as f32 * ROW, row == self.row);
            pen.bar(top, on);
            let Some(i) = row.checked_sub(1) else {
                let able = self.able(console);
                let colour = |c| if on { DARK } else if able { c } else { DIM };
                pen.row(LIST[0] + 16.0, top, SET_RTC, colour(WHITE), 0);
                pen.row(LIST[1] - ON + 8.0, top, &self.clock_words(console, real), colour(GREY), 2);
                continue;
            };
            let (setting, own, value) = (&SETTINGS[i], values.own(console, i).is_some(), values.of(console, i));
            // Its own value: bright, with a red mark. The main one's: grey.
            if own {
                pen.rect(LIST[0], top + 1.0, 5.0, ROW - 3.0, RED);
            }
            let (label, colour) = if on { (DARK, DARK) } else { (WHITE, if own { WHITE } else { GREY }) };
            pen.row(LIST[0] + 16.0, top, setting.label, label, 0);
            match setting.kind {
                Kind::Choice(_) => {
                    pen.row(LIST[1] - BACK - 28.0, top, &setting.text(value), colour, 2);
                    pen.row(LIST[1] - BACK, top, "<", colour, 1);
                    pen.row(LIST[1] - ON, top, ">", colour, 1);
                }
                Kind::Slider { from, to, .. } => {
                    let (left, wide, at) = (LIST[1] - BAR[0], BAR[0] - BAR[1], top + ROW / 2.0 - 5.0);
                    let full = ((value - from) / (to - from)) as f32 * wide;
                    pen.rect(left, at, wide, 10.0, [0.42, 0.34, 0.35, 1.0]);
                    pen.rect(left, at, full, 10.0, if own || on { RED } else { [0.68, 0.17, 0.17, 1.0] });
                    pen.rect(left + full - 1.5, at - 4.0, 3.0, 18.0, if on { DARK } else { WHITE });
                    pen.row(LIST[1] - NUMBER, top, &setting.text(value), colour, 1);
                }
            }
        }
        self.side(&pen, console, values, real);
        pen.hints(&self.hints(console, values));
    }

    /// What there is to say about the row, on the right.
    fn side(&self, pen: &Pen, console: Console, values: &Values, real: i64) {
        let mut at = pen.heading(self.row.checked_sub(1).map_or(SET_RTC, |i| SETTINGS[i].label));
        let mut say = |text: &str, colour| at = pen.say(SIDE, at, text, colour);
        if let Some(i) = self.row.checked_sub(1) {
            say(SETTINGS[i].about, GREY);
            match values.own(console, i) {
                Some(_) => say(&format!("Only for {}. The main setting is: {}", console.name(), SETTINGS[i].text(values.main(i))), WHITE),
                None => say(&format!("As in the main settings. What you change here is only for {}.", console.name()), DIM),
            }
            return;
        }
        if !console.has_clocks() {
            say("These cartridges have no clock, so there is nothing to set.", GREY);
            return;
        }
        let what = if console == Console::Gba { "date" } else { "weekday" };
        say(&format!("Sets the clock in these cartridges to the real {what} and time. It keeps running, also while the game is off."), GREY);
        let Some(clocks) = &self.clocks else { return };
        if clocks.is_empty() {
            say("None of your cartridges for it has a clock.", WHITE);
        }
        pen.clocks(SIDE[0], at, SIDE[1] - SIDE[0], clocks, MOST, real);
    }

    /// The card about "Set RTC" in the list.
    fn say(&self, o: &Overlay, real: i64) {
        let Some((clocks, since, _)) = &self.told else { return };
        let age = since.elapsed().as_secs_f32();
        let s = o.height / 1080.0;
        let pen = Pen::new(o, s, (o.width - TOLD[0] * s).round(), (TOLD[1] * s).round(), (age / 0.15).min((TOLD_FOR - age) / 0.6).clamp(0.0, 1.0));
        let shown = clocks.len().min(TOLD_MOST) as f32 * CLOCK + if clocks.len() > TOLD_MOST || clocks.is_empty() { PITCH + 10.0 } else { 0.0 };
        pen.card(TOLD_WIDE, 84.0 + shown);
        pen.text(28.0, 26.0, SET_RTC, 34.0, WHITE, 0);
        if clocks.is_empty() {
            pen.text(28.0, 78.0, "None of your cartridges has a clock.", TEXT, GREY, 0);
        }
        pen.clocks(28.0, 78.0, TOLD_WIDE - 56.0, clocks, TOLD_MOST, real);
    }

    fn hints(&self, console: Console, values: &Values) -> String {
        let [accept, restore, back] = match self.feel.by {
            By::Pad => ["A", "X", "B"],
            By::Keys => ["Enter", "F", "Esc"],
            By::Mouse => ["Click", "F", "Right click"],
        };
        let mut hints = Vec::new();
        match self.row.checked_sub(1) {
            None if self.able(console) => hints.push(format!("{accept}: set to the real time")),
            Some(i) if values.own(console, i).is_some() => hints.push(format!("{restore}: main setting again")),
            _ => {}
        }
        hints.push(format!("{back}: back"));
        hints.join("        ")
    }
}

/// With a capital letter.
fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |first| first.to_uppercase().collect::<String>() + c.as_str())
}

/// A cartridge's two lines (`Pen::clocks`).
const CLOCK: f32 = 2.0 * PITCH + 10.0;

impl Pen<'_> {
    /// Cartridges and the time in their games, the first `most` of them.
    fn clocks(&self, x: f32, mut y: f32, wide: f32, clocks: &[Found], most: usize, real: i64) {
        for found in clocks.iter().take(most) {
            let (words, colour) = match &found.time {
                Ok(t) if t.is_real(real) => (format!("{}, the real time", t.words(real)), GREEN),
                Ok(t) => (format!("{} in the game", t.words(real)), GREY),
                Err(why) => (sentence(why), GREY),
            };
            self.text(x, y, &self.cut(&found.name, TEXT, wide), TEXT, WHITE, 0);
            self.text(x, y + PITCH, &self.cut(&words, TEXT, wide), TEXT, colour, 0);
            y += CLOCK;
        }
        if clocks.len() > most {
            self.text(x, y, &format!("and {} more", clocks.len() - most), TEXT, GREY, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::{HIGH, WIDE, place};
    use crate::consoles::{BRIGHT, FILTER, SHELL, VOLUME};
    use crate::keys::tests::{ESC, key, pad};
    use pengvin_mod::input::{PAD_A, PAD_B, PAD_DPAD_DOWN, PAD_DPAD_LEFT, PAD_DPAD_RIGHT, PAD_DPAD_UP, PAD_X};

    struct Rig {
        page: Page,
        values: Values,
        at: Option<(f32, f32)>,
    }

    impl Rig {
        fn open(console: Console) -> Self {
            let mut page = Page::default();
            page.open(console, true);
            Self { page, values: Values::read(std::env::temp_dir().join("game-device-no-such-file")), at: None }
        }

        fn turn(&mut self, raw: &Raw) -> Option<Ask> {
            self.page.turn(Some(raw), self.at, 0, true, &mut self.values)
        }

        /// The mouse is moved so far while the pointer doesn't show.
        fn moves(&mut self, moved: u32) -> Option<bool> {
            assert_eq!(self.page.turn(Some(&pad(0.0, 0.0, 0)), self.at, moved, true, &mut self.values), None);
            self.page.pointer()
        }

        /// Pressed and let go.
        fn tap(&mut self, buttons: &[u32]) -> Option<Ask> {
            let mut last = None;
            for b in buttons {
                last = self.turn(&pad(0.0, 0.0, *b));
                assert_eq!(self.turn(&pad(0.0, 0.0, 0)), None);
            }
            last
        }

        fn own(&self, i: usize) -> Option<f64> {
            self.values.own(self.page.open.unwrap(), i)
        }

        /// The mouse at a place in a row: so far from its right end.
        fn mouse(&mut self, row: usize, right: f32, buttons: u32) -> Option<Ask> {
            let (wide, high) = self.page.screen;
            let (s, x, y) = place((wide, high));
            self.at = Some(((x + (LIST[1] - right) * s) / wide, (y + (HEAD + (row as f32 + 0.5) * ROW) * s) / high));
            let mut raw = pad(0.0, 0.0, 0);
            raw.mouse = buttons;
            self.turn(&raw)
        }
    }

    #[test]
    fn the_press_that_opens_it_does_nothing_else() {
        let mut r = Rig::open(Console::Gbc);
        let held = pad(0.0, 0.0, PAD_A);
        assert_eq!(r.turn(&held), Some(Ask::Look(Console::Gbc)), "first of all it wants to know the clocks");
        assert_eq!((r.turn(&held), r.turn(&held), r.turn(&pad(0.0, 0.0, 0))), (None, None, None));
        assert_eq!(r.tap(&[PAD_A]), Some(Ask::Set(Console::Gbc)));
        // A console whose cartridges have no clock asks for nothing.
        let mut r = Rig::open(Console::Snes);
        assert_eq!((r.turn(&held), r.tap(&[PAD_A])), (None, None));
        assert!(r.page.is_open());
    }

    #[test]
    fn values_change_for_this_console_only() {
        let mut r = Rig::open(Console::Snes);
        r.values.set_main(VOLUME, 0.5);
        r.turn(&pad(0.0, 0.0, 0));
        // Down to the display filter: two on, one back, then the volume.
        r.tap(&[PAD_DPAD_DOWN, PAD_DPAD_DOWN, PAD_DPAD_RIGHT, PAD_DPAD_RIGHT, PAD_DPAD_LEFT]);
        assert_eq!((r.own(FILTER), r.own(SHELL)), (Some(1.0), None));
        r.tap(&[PAD_A]);
        assert_eq!(r.own(FILTER), Some(2.0), "A takes the next one too");
        r.tap(&[PAD_DPAD_DOWN, PAD_DPAD_DOWN, PAD_DPAD_LEFT, PAD_A]);
        assert_eq!((r.own(VOLUME), r.values.of(Console::Gb, VOLUME)), (Some(0.45), 0.5));
        // X: the main setting again. At the end of a slider nothing becomes its own.
        r.tap(&[PAD_X]);
        assert_eq!((r.own(VOLUME), r.values.of(Console::Snes, VOLUME)), (None, 0.5));
        r.values.set_main(VOLUME, 1.0);
        r.tap(&[PAD_DPAD_RIGHT]);
        assert_eq!(r.own(VOLUME), None);
        // Up over the first row to the last one; on the keyboard Esc goes back.
        r.tap(&[PAD_DPAD_UP; 5]);
        assert_eq!(r.page.row, ROWS - 1);
        r.turn(&key(ESC));
        assert!(!r.page.is_open());
    }

    #[test]
    fn it_closes_with_the_pause_menu_and_with_b() {
        let mut r = Rig::open(Console::Nes);
        assert_eq!(r.page.turn(None, None, 0, true, &mut r.values), None);
        assert!(r.page.is_open(), "the window is only not in front");
        r.page.turn(None, None, 0, false, &mut r.values);
        assert!(!r.page.is_open());
        let mut r = Rig::open(Console::Nes);
        r.turn(&pad(0.0, 0.0, 0));
        r.tap(&[PAD_B]);
        assert!(!r.page.is_open());
        assert_eq!(r.tap(&[PAD_A]), None);
    }

    #[test]
    fn the_card_is_in_the_middle_of_every_screen() {
        assert_eq!(place((1920.0, 1080.0)), (1.0, 340.0, 214.0));
        for screen in [(1280.0, 800.0), (3840.0, 2160.0), (3440.0, 1440.0), (1024.0, 768.0)] {
            let (s, x, y) = place(screen);
            assert!(x > 0.0 && y > 0.0 && (2.0 * x + WIDE * s - screen.0).abs() <= 1.0 && (2.0 * y + HIGH * s - screen.1).abs() <= 1.0, "{screen:?}");
        }
    }

    #[test]
    fn it_can_be_used_with_the_mouse() {
        mouse((1920.0, 1080.0));
        mouse((1280.0, 800.0));
    }

    fn mouse(screen: (f32, f32)) {
        let mut r = Rig::open(Console::Gb);
        r.page.screen = screen;
        // Held for the game, the pointer jumps about; that and a bump are nothing. Once the mouse is moved it shows.
        r.mouse(3, 400.0, 0);
        r.mouse(2, 400.0, 0);
        assert_eq!((r.moves(5), r.moves(6), r.page.row), (None, None, 0));
        assert_eq!((r.moves(1), r.moves(9)), (Some(true), None));
        // Where it happens to be is no choice yet.
        r.mouse(2, 400.0, 0);
        r.mouse(2, 400.0, 0);
        assert_eq!(r.page.row, 0);
        r.mouse(3, 400.0, 0);
        assert_eq!(r.page.row, 3);
        // A choice goes on wherever it is clicked, except on the arrow back.
        for (right, want) in [(400.0, 1.0), (ON, 2.0), (BACK, 1.0)] {
            r.mouse(FILTER + 1, right, MOUSE_LEFT);
            r.mouse(FILTER + 1, right, MOUSE_LEFT);
            r.mouse(FILTER + 1, right, 0);
            assert_eq!(r.own(FILTER), Some(want), "{right}");
        }
        // The slider follows while it is held, also past its ends and off its row.
        r.mouse(BRIGHT + 1, BAR[0], MOUSE_LEFT);
        assert_eq!(r.own(BRIGHT), Some(0.2));
        r.mouse(BRIGHT + 3, (BAR[0] + BAR[1]) / 2.0, MOUSE_LEFT);
        assert_eq!((r.own(BRIGHT), r.page.row), (Some(1.6), BRIGHT + 1));
        r.mouse(BRIGHT + 1, 0.0, MOUSE_LEFT);
        assert_eq!(r.own(BRIGHT), Some(3.0));
        r.mouse(BRIGHT + 1, BAR[0], 0);
        assert_eq!(r.own(BRIGHT), Some(3.0), "let go");
        // Next to the bar a click only chooses the row.
        r.mouse(VOLUME + 1, 500.0, MOUSE_LEFT);
        r.mouse(VOLUME + 1, 500.0, 0);
        assert_eq!((r.own(VOLUME), r.page.row), (None, VOLUME + 1));
        assert_eq!(r.mouse(0, 300.0, MOUSE_LEFT), Some(Ask::Set(Console::Gb)));
        r.mouse(0, 300.0, 0);
        // A slider that was let go where the pointer stood still, or outside the window, is let go.
        r.mouse(BRIGHT + 1, BAR[0], MOUSE_LEFT);
        r.mouse(BRIGHT + 1, BAR[0], 0);
        assert!(r.page.drags.is_none());
        r.mouse(BRIGHT + 1, BAR[1], MOUSE_LEFT);
        r.at = None;
        r.turn(&pad(0.0, 0.0, 0));
        assert!(r.page.drags.is_none() && r.own(BRIGHT) == Some(3.0));
        // With the pad again the pointer goes, and it doesn't matter where it goes.
        r.mouse(0, 300.0, 0);
        assert_eq!(r.page.pointer(), None);
        r.tap(&[PAD_DPAD_DOWN]);
        assert_eq!((r.page.row, r.page.pointer()), (1, Some(false)));
        r.mouse(5, 300.0, 0);
        assert_eq!((r.page.row, r.page.pointer()), (1, None));
        // A click lets it out and does nothing else; the right button closes the page.
        r.mouse(0, 300.0, MOUSE_LEFT);
        r.mouse(0, 300.0, 0);
        assert_eq!((r.page.row, r.page.pointer()), (1, Some(true)));
        r.mouse(3, 200.0, MOUSE_RIGHT);
        assert_eq!((r.page.is_open(), r.page.pointer()), (false, Some(false)));
        // Opened with a click it shows at once.
        let mut click = pad(0.0, 0.0, 0);
        click.mouse = MOUSE_LEFT;
        r.page.used(&click);
        r.page.open(Console::Gb, true);
        assert_eq!(r.page.pointer(), Some(true));
    }

    #[test]
    fn its_hints_name_the_buttons_that_the_player_uses() {
        let mut page = Page::default();
        let mut values = Values::read(std::env::temp_dir().join("game-device-no-such-file"));
        let hints = |page: &Page, values: &Values| page.hints(Console::Gb, values);
        // Opened with a key.
        page.used(&key(ESC));
        page.used(&pad(0.0, 0.0, 0));
        page.open(Console::Gb, true);
        assert_eq!(hints(&page, &values), "Enter: set to the real time        Esc: back");
        page.used(&pad(0.0, 0.0, PAD_X));
        assert_eq!(hints(&page, &values), "A: set to the real time        B: back");
        values.set(Console::Gb, SHELL, Some(2.0));
        page.row = SHELL + 1;
        assert_eq!(hints(&page, &values), "X: main setting again        B: back");
        page.feel.by = By::Mouse;
        assert_eq!(hints(&page, &values), "F: main setting again        Right click: back");
        // A console without clocks, on the row that would set them, and one whose cartridges have none.
        page.row = 0;
        assert_eq!(page.hints(Console::Nes, &values), "Right click: back");
        page.found(Console::Gb, vec![]);
        assert_eq!(hints(&page, &values), "Right click: back");
    }

    #[test]
    fn what_was_said_goes_with_the_pause_menu() {
        let mut page = Page::default();
        assert!(!page.shows() && !page.tells(true));
        page.tell(vec![], true);
        assert!(page.shows() && page.tells(true) && page.tells(true));
        assert!(!page.tells(false) && !page.shows() && !page.tells(true));
        // Outside the pause menu only the time counts.
        page.tell(vec![], false);
        assert!(page.tells(false) && page.tells(true));
        page.told.as_mut().unwrap().1 -= std::time::Duration::from_secs_f32(TOLD_FOR);
        assert!(!page.tells(false) && !page.shows());
    }

    #[test]
    fn the_row_tells_the_time() {
        let real = keeper::now().week;
        let mut page = Page::default();
        page.open(Console::Gbc, false);
        assert_eq!(page.clock_words(Console::Gbc, real), "...");
        let none = |name: &str| Found { name: name.into(), time: Err("start your game first".into()) };
        page.found(Console::Gba, vec![]);
        assert!(page.clocks.is_none(), "that was for another one");
        page.found(Console::Gbc, vec![none("a")]);
        assert_eq!(page.clock_words(Console::Gbc, real), "no game yet");
        page.found(Console::Gbc, vec![none("a"), none("b")]);
        assert_eq!(page.clock_words(Console::Gbc, real), "2 cartridges");
        page.found(Console::Gbc, vec![]);
        assert_eq!((page.clock_words(Console::Gbc, real).as_str(), page.clock_words(Console::Nes, real).as_str()), ("no clock", "no clock"));
        assert_eq!(sentence("the clock wasn't set"), "The clock wasn't set");
    }
}
