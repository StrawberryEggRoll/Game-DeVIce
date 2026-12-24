//! The link cable's page in the settings. One player opens a room and tells the other one its code, who enters it here. The rest of it
//! happens on the handheld, and here is how it goes.

use std::path::PathBuf;

use pengvin_mod::input::{MOUSE_LEFT, MOUSE_RIGHT};
use pengvin_mod::overlay::Overlay;
use pengvin_mod::phone::{PRESS_ACCEPT, PRESS_BACK, PRESS_DOWN, PRESS_FIRST, PRESS_LEFT, PRESS_RIGHT, PRESS_UP};

use crate::cable::{Both, End, STUCK, Stand, View};
use crate::card::{BACK, By, DARK, DIM, Feel, GREEN, GREY, HEAD, LIST, Mouse, ON, PITCH, Pen, RED, ROW, SIDE, TEXT, WHITE};
use crate::keys::{LETTERS, Raw};

/// Its name in the settings.
pub const NAME: &str = "Link cable";
/// How long a code is.
const CODE: usize = 8;
/// Where it is kept whether the other player may see this computer's address, and how that is written there.
const FILE: &str = "cable";
const DIRECT: &str = "direct";

/// What the player wants with the cable. Hidden = the other one doesn't get to see this computer's address.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ask {
    Open { hidden: bool },
    Enter { code: String, hidden: bool },
    Leave,
    /// It is to go in although the cartridges don't match.
    Agree,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    Open,
    Enter,
    Hide,
    Leave,
    Agree,
}

/// The letters to choose from: rows of eight, the last place takes one back, and under them all is the row that goes there.
const ACROSS: usize = 8;
const DOWN: usize = LETTERS.len().div_ceil(ACROSS);
const CELL: f32 = (LIST[1] - LIST[0]) / ACROSS as f32;
/// The first of these rows starts two rows down, under the code.
const CELLS: f32 = HEAD + 2.0 * ROW;

/// A code that is being entered.
#[derive(Default)]
struct Entry {
    code: String,
    /// The place in the letters: across and down.
    at: (usize, usize),
}

impl Entry {
    fn add(&mut self, i: usize) {
        if self.code.len() < CODE
            && let Some(c) = LETTERS.get(i)
        {
            self.code.push(char::from(*c));
        }
        // It is all there: next is the row that goes to the room.
        if self.code.len() == CODE {
            self.at.1 = DOWN;
        }
    }

    /// Chooses what the player is on. Some = the whole code.
    fn choose(&mut self) -> Option<String> {
        let i = self.at.1 * ACROSS + self.at.0;
        match self.at.1 {
            DOWN => return (self.code.len() == CODE).then(|| self.code.clone()),
            _ if i == LETTERS.len() => _ = self.code.pop(),
            _ => self.add(i),
        }
        None
    }

    fn step(&mut self, key: u32) {
        let (across, down) = &mut self.at;
        match key {
            PRESS_UP => *down = (*down + DOWN) % (DOWN + 1),
            PRESS_DOWN => *down = (*down + 1) % (DOWN + 1),
            PRESS_LEFT if *down < DOWN => *across = (*across + ACROSS - 1) % ACROSS,
            PRESS_RIGHT if *down < DOWN => *across = (*across + 1) % ACROSS,
            _ => {}
        }
    }
}

pub struct Page {
    file: PathBuf,
    hidden: bool,
    open: bool,
    /// It was opened in the pause menu, so it closes with it.
    paused: bool,
    row: usize,
    entry: Option<Entry>,
    /// The letters that are held.
    letters: u32,
    feel: Feel,
    /// The screen it was drawn on last.
    screen: (f32, f32),
    view: View,
}

impl Page {
    pub fn new(data: &std::path::Path) -> Self {
        let file = data.join(FILE);
        let hidden = std::fs::read_to_string(&file).map_or(true, |t| t.trim() != DIRECT);
        Self { file, hidden, open: false, paused: false, row: 0, entry: None, letters: 0, feel: Feel::default(), screen: (1920.0, 1080.0), view: View::default() }
    }

    pub fn open(&mut self, paused: bool) {
        (self.open, self.paused, self.row, self.entry, self.feel) = (true, paused, 0, None, self.feel.anew());
    }

    pub fn close(&mut self) {
        (self.open, self.entry) = (false, None);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Does the player enter a code, so that the letters' keys count?
    pub fn writes(&self) -> bool {
        self.entry.is_some()
    }

    /// Notes what the player uses before the page opens.
    pub fn used(&mut self, raw: &Raw) {
        self.feel.used(raw);
    }

    pub fn pointer(&mut self) -> Option<bool> {
        self.feel.pointer(self.open)
    }

    /// How the cable is.
    pub fn see(&mut self, view: &View) {
        if self.view != *view {
            let was = self.view.stand.is_in();
            self.view.clone_from(view);
            if self.view.stand.is_in() != was {
                self.row = 0;
            }
            self.row = self.row.min(self.rows().len() - 1);
        }
    }

    fn rows(&self) -> &'static [Row] {
        match self.view.stand.is_in() {
            false => &[Row::Open, Row::Enter, Row::Hide],
            true if self.view.both == Both::Ask => &[Row::Leave, Row::Agree],
            true => &[Row::Leave],
        }
    }

    /// One turn of the emulator thread: takes what is pressed (None = the window isn't in front) with the `keys::letters`, where the
    /// pointer is (`keys::pointer`) and how far the mouse was moved.
    pub fn turn(&mut self, raw: Option<&Raw>, letters: u32, pointer: Option<(f32, f32)>, moved: u32, paused: bool) -> Option<Ask> {
        if self.open && self.paused && !paused {
            self.close();
        }
        if !self.open {
            return None;
        }
        let writes = self.writes();
        let keys = raw.map_or(0, |r| if writes { r.writing() } else { r.page() });
        for press in self.feel.presses(keys, raw) {
            let ask = self.press(press);
            if ask.is_some() || !self.open || self.writes() != writes {
                return ask;
            }
        }
        let typed = letters & !std::mem::replace(&mut self.letters, letters);
        if let Some(entry) = self.entry.as_mut().filter(|_| typed != 0) {
            (0..LETTERS.len()).filter(|i| typed & 1 << i != 0).for_each(|i| entry.add(i));
            // Enter isn't to add the letter that the arrows were on last.
            entry.at.1 = DOWN;
            self.feel.typed();
        }
        let mouse = self.feel.mouse(raw.map_or(0, |r| r.mouse), pointer, moved, self.screen)?;
        self.point(&mouse)
    }

    fn press(&mut self, key: u32) -> Option<Ask> {
        let hidden = self.hidden;
        if let Some(entry) = &mut self.entry {
            match key {
                PRESS_ACCEPT => {
                    let code = entry.choose()?;
                    self.entry = None;
                    return Some(Ask::Enter { code, hidden });
                }
                PRESS_FIRST => _ = entry.code.pop(),
                PRESS_BACK => self.entry = None,
                _ => entry.step(key),
            }
            return None;
        }
        let rows = self.rows();
        match (key, rows[self.row]) {
            (PRESS_UP, _) => self.row = (self.row + rows.len() - 1) % rows.len(),
            (PRESS_DOWN, _) => self.row = (self.row + 1) % rows.len(),
            (PRESS_BACK, _) => self.close(),
            (PRESS_LEFT | PRESS_RIGHT | PRESS_ACCEPT, Row::Hide) => {
                self.hidden = !hidden;
                let _ = std::fs::write(&self.file, if self.hidden { "relay" } else { DIRECT });
            }
            (PRESS_ACCEPT, Row::Open) => return Some(Ask::Open { hidden }),
            (PRESS_ACCEPT, Row::Enter) => {
                // What is held now has opened it.
                (self.entry, self.letters) = (Some(Entry::default()), u32::MAX);
            }
            (PRESS_ACCEPT, Row::Leave) => return Some(Ask::Leave),
            (PRESS_ACCEPT, Row::Agree) => return Some(Ask::Agree),
            _ => {}
        }
        None
    }

    /// The mouse: what is under the pointer lights up, a click chooses it, the right button goes back.
    fn point(&mut self, mouse: &Mouse) -> Option<Ask> {
        if mouse.click & MOUSE_RIGHT != 0 {
            return self.press(PRESS_BACK);
        }
        let (px, py) = mouse.at;
        if !(LIST[0]..LIST[1]).contains(&px) {
            return None;
        }
        let row = |top: f32| usize::try_from(((py - top) / ROW).floor() as i32).ok();
        if let Some(entry) = &mut self.entry {
            entry.at = (((px - LIST[0]) / CELL) as usize, row(CELLS).filter(|r| *r <= DOWN)?);
        } else {
            self.row = row(HEAD).filter(|r| *r < self.rows().len())?;
        }
        if mouse.click & MOUSE_LEFT != 0 { self.press(PRESS_ACCEPT) } else { None }
    }

    pub fn draw(&mut self, o: &Overlay) {
        self.screen = (o.width, o.height);
        let pen = Pen::page(o, NAME, "Trade and battle over the internet");
        if let Some(entry) = &self.entry {
            entry.draw(&pen);
        } else {
            let rows = self.rows();
            for (i, row) in rows.iter().enumerate() {
                let (top, on) = (HEAD + i as f32 * ROW, i == self.row);
                pen.bar(top, on);
                let colour = if on { DARK } else { WHITE };
                pen.row(LIST[0] + 16.0, top, self.label(*row), colour, 0);
                if *row == Row::Hide {
                    pen.row(LIST[1] - BACK - 28.0, top, if self.hidden { "On" } else { "Off" }, colour, 2);
                    pen.row(LIST[1] - BACK, top, "<", colour, 1);
                    pen.row(LIST[1] - ON, top, ">", colour, 1);
                }
            }
            let (left, top) = ([LIST[0] + 16.0, LIST[1] - 16.0], HEAD + rows.len() as f32 * ROW + 24.0);
            match self.view.stand {
                Stand::Out => _ = pen.say(left, top, MATCH, GREY),
                Stand::Over(end) => {
                    pen.rect(LIST[0], top, 5.0, TEXT, RED);
                    let next = pen.say(left, top, over(end), WHITE);
                    pen.say(left, next, if self.view.stuck { STUCK } else { MATCH }, GREY);
                }
                _ => self.room(&pen, top),
            }
        }
        let (heading, texts) = self.about();
        let mut at = pen.heading(heading);
        for (i, text) in texts.iter().enumerate() {
            at = pen.say(SIDE, at, text, if i == 0 { WHITE } else { GREY });
        }
        pen.hints(&self.hints());
    }

    fn label(&self, row: Row) -> &'static str {
        match row {
            Row::Open => "Open a room",
            Row::Enter => "Enter a code",
            Row::Hide => "Hide my IP address",
            Row::Agree => "Link them anyway",
            Row::Leave => match self.view.stand {
                Stand::Met(..) | Stand::Lost => "Pull the cable",
                _ if self.view.host => "Close the room",
                _ => "Stop looking",
            },
        }
    }

    /// Under the rows: the room's code, the two cartridges and the connection.
    fn room(&self, pen: &Pen, top: f32) {
        let left = LIST[0] + 16.0;
        pen.text(left, top, "Code of the room", TEXT, GREY, 0);
        pen.text(left, top + PITCH, &spaced(&self.view.code), 84.0, WHITE, 0);
        let there = matches!(self.view.stand, Stand::Met(..) | Stand::Lost);
        let game = |name: &str| if name.is_empty() { ("no cartridge in the Game Boy".to_owned(), DIM) } else { (name.to_owned(), WHITE) };
        let way = match self.view.stand {
            Stand::Met(relay, ms) => (format!("{}, {ms} ms", if relay { "over a relay" } else { "direct" }), if self.view.both == Both::Linked { GREEN } else { WHITE }),
            Stand::Lost => ("lost, trying again".into(), RED),
            _ => return,
        };
        let lines = [("You", game(&self.view.mine)), ("Them", game(&self.view.theirs)), ("Cable", way)];
        for (i, (what, (text, colour))) in lines.iter().enumerate().filter(|_| there) {
            let at = top + 150.0 + i as f32 * PITCH;
            pen.text(left, at, what, TEXT, GREY, 0);
            pen.text(left + 110.0, at, &pen.cut(text, TEXT, LIST[1] - left - 126.0), TEXT, *colour, 0);
        }
    }

    /// The right side: what it says there first, and then.
    fn about(&self) -> (&'static str, Vec<&'static str>) {
        const NEXT: &str = "Then both of you take out the Game Boy, start your games and go to the link desk.";
        let v = &self.view;
        if self.entry.is_some() {
            return ("Enter a code", vec!["The other player sees the code on this page once they have opened a room."]);
        }
        match v.stand {
            Stand::Out | Stand::Over(_) => match self.rows()[self.row] {
                Row::Enter => ("Enter a code", vec!["The other player opens a room here in their game and tells you its code.", NEXT]),
                Row::Hide if self.hidden => {
                    ("Hide my IP address", vec!["On: the cable goes over a relay on the internet. The other player can't see your IP address, and the relay can't see what goes over the cable."])
                }
                Row::Hide => ("Hide my IP address", vec!["Off: the cable goes straight to the other player if it can, which is a little faster. They could find out your IP address."]),
                _ => ("Open a room", vec!["You get a code. Tell it to the other player, who enters it here in their game.", NEXT]),
            },
            Stand::Starts => ("One moment", vec![]),
            Stand::Offline => ("No internet", vec!["The internet can't be reached. It keeps trying."]),
            Stand::Open => (
                "The room is open",
                vec!["Tell the other player the code. They enter it here in their game.", "You can go on playing meanwhile. You get a message when they are there."],
            ),
            Stand::Looks => ("Looking for the room", vec![]),
            Stand::Nobody => ("Nobody is there", vec!["No open room has this code. Is it right? It keeps looking until you stop it."]),
            Stand::Lost => ("Connection lost", vec!["It tries to get the connection back for three minutes. Both games wait until then."]),
            Stand::Met(..) => match v.both {
                Both::Linked => (
                    "The cable is in",
                    vec!["Both of you go to the link desk in your game.", "When you put the Game Boy away, the other player's game waits for you."],
                ),
                Both::Ask => (
                    "They don't match",
                    vec!["These are different games, or different versions.", "Linking them can freeze the game or damage your save. It is copied first, but it's your own risk."],
                ),
                Both::Agree => ("They don't match", vec!["The other player has to agree too."]),
                Both::No if v.mine.is_empty() => ("The other player is here", vec!["Now take out your Game Boy and start your game."]),
                Both::No => ("The other player is here", vec!["They still have to take out their Game Boy and start their game."]),
            },
        }
    }

    fn hints(&self) -> String {
        let [accept, first, back] = match self.feel.by {
            By::Pad => ["A", "X", "B"],
            By::Keys => ["Enter", "Backspace", "Esc"],
            By::Mouse => ["Click", "Backspace", "Right click"],
        };
        let delete = if self.writes() { format!("{first}: delete        ") } else { String::new() };
        format!("{accept}: choose        {delete}{back}: back")
    }
}

/// Which cartridges go together.
const MATCH: &str = "Both of you need the same game in the same version. The official English Pokemon games Red, Blue, Yellow, Gold, Silver and Crystal can also be linked with each other. Anything else can freeze the games or damage a save.";

/// Why the cable isn't in any more.
fn over(end: End) -> &'static str {
    match end {
        End::Left => "The other player has left.",
        End::Full => "Two players are in that room already.",
        End::Wrong => "That room can't be entered. Both of you need the same version of this mod.",
        End::Away => "The connection was lost and didn't come back.",
        End::Failed => "The link cable has failed. Why is in the mod's log.",
        End::Cut => "This PengVIn has no internet to give, so there is no link cable.",
        End::NoCopy => "Your save couldn't be copied, so the cable didn't go in.",
    }
}

/// A code in two halves, which is easier to read.
fn spaced(code: &str) -> String {
    code.split_at_checked(CODE / 2).map_or_else(|| code.to_owned(), |(a, b)| format!("{a}-{b}"))
}

impl Entry {
    fn draw(&self, pen: &Pen) {
        const BOX: [f32; 2] = [72.0, 84.0];
        let top = HEAD + 14.0;
        // Two halves with a dash between them, as wide as the list.
        let at = |i: usize| LIST[0] + i as f32 * (BOX[0] + 12.0) + if i < CODE / 2 { 0.0 } else { 60.0 };
        for i in 0..CODE {
            pen.rect(at(i), top, BOX[0], BOX[1], [1.0, 1.0, 1.0, 0.08]);
            if i == self.code.len() {
                pen.rect(at(i), top + BOX[1] - 5.0, BOX[0], 5.0, RED);
            }
            if let Some(c) = self.code.get(i..i + 1) {
                pen.text(at(i) + BOX[0] / 2.0, top + 14.0, c, 60.0, WHITE, 1);
            }
        }
        pen.rect(at(CODE / 2) - 48.0, top + BOX[1] / 2.0 - 2.0, 24.0, 4.0, GREY);
        for i in 0..=LETTERS.len() {
            let (across, down) = (i % ACROSS, i / ACROSS);
            let (x, y, on) = (LIST[0] + across as f32 * CELL, CELLS + down as f32 * ROW, self.at == (across, down));
            if on {
                pen.rect(x, y, CELL, ROW, WHITE);
            }
            let letter = LETTERS.get(i).map_or("Del".into(), |c| char::from(*c).to_string());
            pen.row(x + CELL / 2.0, y, &letter, if on { DARK } else { WHITE }, 1);
        }
        let (top, on) = (CELLS + DOWN as f32 * ROW, self.at.1 == DOWN);
        pen.bar(top, on);
        let colour = if on { DARK } else if self.code.len() == CODE { WHITE } else { DIM };
        pen.row(LIST[0] + 16.0, top, "Go to the room", colour, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::place;
    use crate::keys::tests::{DELETE, ENTER, ESC, X, Z, key, pad};
    use pengvin_mod::input::{PAD_A, PAD_B, PAD_DPAD_DOWN, PAD_DPAD_LEFT, PAD_DPAD_RIGHT, PAD_DPAD_UP, PAD_X};

    struct Rig {
        page: Page,
        data: PathBuf,
        letters: u32,
        at: Option<(f32, f32)>,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    impl Rig {
        fn new(name: &str) -> Self {
            let data = crate::emu::tests::folder(name);
            let mut page = Page::new(&data);
            page.open(true);
            let mut rig = Self { page, data, letters: 0, at: None };
            // The press that opens it does nothing else.
            assert_eq!((rig.turn(&pad(0.0, 0.0, PAD_A)), rig.turn(&pad(0.0, 0.0, 0))), (None, None));
            assert!(rig.page.is_open() && !rig.page.writes());
            rig
        }

        fn turn(&mut self, raw: &Raw) -> Option<Ask> {
            self.page.turn(Some(raw), self.letters, self.at, 0, true)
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

        fn key(&mut self, k: usize) -> Option<Ask> {
            let ask = self.turn(&key(k));
            assert_eq!(self.turn(&pad(0.0, 0.0, 0)), None);
            ask
        }

        fn write(&mut self, text: &str) {
            for c in text.bytes() {
                self.letters = 1 << LETTERS.iter().position(|l| *l == c).unwrap();
                // These two are keys of the game as well.
                let raw = key(match c {
                    b'X' => X,
                    b'Z' => Z,
                    _ => usize::MAX,
                });
                assert_eq!(self.turn(&raw), None);
                self.letters = 0;
                assert_eq!(self.turn(&pad(0.0, 0.0, 0)), None);
            }
        }

        fn code(&self) -> &str {
            &self.page.entry.as_ref().unwrap().code
        }

        /// The mouse at a place on the card.
        fn mouse(&mut self, x: f32, y: f32, buttons: u32) -> Option<Ask> {
            let (wide, high) = self.page.screen;
            let (s, left, top) = place((wide, high));
            self.at = Some(((left + x * s) / wide, (top + y * s) / high));
            let mut raw = pad(0.0, 0.0, 0);
            raw.mouse = buttons;
            self.turn(&raw)
        }
    }

    #[test]
    fn a_room_is_opened_and_closed() {
        let mut r = Rig::new("rooms");
        assert_eq!(r.tap(&[PAD_A]), Some(Ask::Open { hidden: true }), "nobody gets to see the address unless the player says so");
        r.page.see(&View { stand: Stand::Starts, host: true, ..View::default() });
        assert_eq!((r.page.rows(), r.page.label(Row::Leave)), (&[Row::Leave][..], "Close the room"));
        assert_eq!(r.tap(&[PAD_DPAD_DOWN, PAD_DPAD_UP, PAD_DPAD_DOWN, PAD_A]), Some(Ask::Leave));
        // The cartridges don't match: only then there is something to agree to, and never where the player was.
        r.page.see(&View { stand: Stand::Met(true, 9), both: Both::Ask, host: true, ..View::default() });
        assert_eq!((r.page.row, r.page.label(Row::Leave)), (0, "Pull the cable"));
        assert_eq!(r.tap(&[PAD_DPAD_DOWN, PAD_A]), Some(Ask::Agree));
        r.page.see(&View { stand: Stand::Met(true, 9), both: Both::Agree, host: true, ..View::default() });
        assert_eq!((r.page.row, r.page.rows()), (0, &[Row::Leave][..]));
        r.page.see(&View { stand: Stand::Over(End::Left), ..View::default() });
        assert_eq!((r.page.row, r.page.rows().len()), (0, 3));
        // It closes with the pause menu.
        assert_eq!(r.page.turn(None, 0, None, 0, true), None);
        assert!(r.page.is_open());
        assert_eq!(r.page.turn(None, 0, None, 0, false), None);
        assert!(!r.page.is_open());
    }

    #[test]
    fn whether_the_address_is_hidden_is_kept() {
        let mut r = Rig::new("rooms-hide");
        r.tap(&[PAD_DPAD_UP, PAD_DPAD_RIGHT]);
        assert!(!r.page.hidden && !Page::new(&r.data).hidden);
        assert_eq!(r.tap(&[PAD_DPAD_DOWN, PAD_A]), Some(Ask::Open { hidden: false }));
        r.tap(&[PAD_DPAD_UP, PAD_A]);
        assert!(r.page.hidden && Page::new(&r.data).hidden);
        r.tap(&[PAD_DPAD_LEFT, PAD_DPAD_LEFT]);
        assert!(r.page.hidden);
    }

    #[test]
    fn a_code_is_entered_with_the_pad() {
        let mut r = Rig::new("rooms-pad");
        r.tap(&[PAD_DPAD_DOWN, PAD_A]);
        assert!(r.page.writes() && r.code().is_empty());
        // 2, then left over the edge to 9, down to H, S and the place that takes one back.
        r.tap(&[PAD_A, PAD_DPAD_LEFT, PAD_A, PAD_DPAD_DOWN, PAD_A, PAD_DPAD_DOWN, PAD_A]);
        assert_eq!(r.code(), "29HS");
        r.tap(&[PAD_DPAD_DOWN, PAD_A]);
        assert_eq!(r.code(), "29H");
        r.tap(&[PAD_X, PAD_DPAD_LEFT]);
        assert_eq!(r.code(), "29");
        // The row under them needs all of it.
        assert_eq!(r.tap(&[PAD_DPAD_DOWN, PAD_A]), None);
        r.tap(&[PAD_DPAD_UP, PAD_A, PAD_A, PAD_A, PAD_A, PAD_A]);
        assert_eq!(r.code(), "29ZZZZZ");
        r.tap(&[PAD_A]);
        assert_eq!((r.code(), r.page.entry.as_ref().unwrap().at.1), ("29ZZZZZZ", DOWN));
        assert_eq!(r.tap(&[PAD_A]), Some(Ask::Enter { code: "29ZZZZZZ".into(), hidden: true }));
        assert!(!r.page.writes() && r.page.is_open());
        // Back goes to the list, and from there out.
        r.tap(&[PAD_A, PAD_B]);
        assert!(!r.page.writes() && r.page.is_open());
        r.tap(&[PAD_B]);
        assert!(!r.page.is_open());
    }

    #[test]
    fn a_code_is_typed() {
        let mut r = Rig::new("rooms-keys");
        r.tap(&[PAD_DPAD_DOWN]);
        // Opened with X, which is a letter from then on, but not while it is still held.
        let held = 1 << LETTERS.iter().position(|l| *l == b'X').unwrap();
        r.turn(&key(X));
        r.letters = held;
        assert_eq!((r.turn(&key(X)), r.turn(&key(X))), (None, None));
        r.letters = 0;
        r.turn(&pad(0.0, 0.0, 0));
        assert_eq!(r.code(), "");
        r.write("XZ2");
        assert_eq!((r.key(ENTER), r.page.feel.by), (None, By::Keys));
        assert_eq!(r.code(), "XZ2", "Enter doesn't add one");
        r.key(DELETE);
        r.write("ABCDEFGH");
        assert_eq!(r.code(), "XZABCDEF");
        r.key(ESC);
        assert!(!r.page.writes() && r.page.is_open());
        r.key(ENTER);
        r.write("STUVWXYZ");
        assert_eq!(r.key(ENTER), Some(Ask::Enter { code: "STUVWXYZ".into(), hidden: true }));
    }

    #[test]
    fn a_code_is_clicked() {
        let mut r = Rig::new("rooms-mouse");
        r.page.screen = (1280.0, 800.0);
        let row = |i: usize| HEAD + (i as f32 + 0.5) * ROW;
        // The first click only lets the pointer out.
        r.mouse(100.0, row(2), MOUSE_LEFT);
        r.mouse(100.0, row(2), 0);
        assert_eq!((r.page.row, r.page.pointer()), (0, Some(true)));
        for (x, y) in [(100.0, HEAD - 5.0), (100.0, row(3)), (LIST[1] + 5.0, row(1))] {
            assert_eq!((r.mouse(x, y, MOUSE_LEFT), r.mouse(x, y, 0), r.page.row), (None, None, 0));
        }
        r.mouse(100.0, row(1), MOUSE_LEFT);
        r.mouse(100.0, row(1), 0);
        assert!(r.page.writes());
        let cell = |i: usize| (LIST[0] + ((i % ACROSS) as f32 + 0.5) * CELL, CELLS + ((i / ACROSS) as f32 + 0.5) * ROW);
        for i in [0, 7, 8, 31, 30, 29, 28, 27, 26, 25] {
            let (x, y) = cell(i);
            r.mouse(x, y, MOUSE_LEFT);
            r.mouse(x, y, 0);
        }
        assert_eq!(r.code(), "29ZYXWVU");
        r.mouse(100.0, HEAD + 40.0, MOUSE_LEFT);
        r.mouse(100.0, HEAD + 40.0, 0);
        let (x, y) = cell(32);
        assert_eq!(r.mouse(x, y, MOUSE_LEFT), Some(Ask::Enter { code: "29ZYXWVU".into(), hidden: true }));
        r.mouse(x, y, 0);
        r.mouse(x, y, MOUSE_RIGHT);
        assert!(!r.page.is_open());
    }

    #[test]
    fn everything_has_its_words() {
        let mut r = Rig::new("rooms-words");
        let ends = [End::Left, End::Full, End::Wrong, End::Away, End::Failed, End::Cut, End::NoCopy];
        let stands = [Stand::Out, Stand::Starts, Stand::Offline, Stand::Open, Stand::Looks, Stand::Nobody, Stand::Met(true, 5), Stand::Lost];
        for stand in stands.into_iter().chain(ends.map(Stand::Over)) {
            for both in [Both::No, Both::Ask, Both::Agree, Both::Linked] {
                r.page.see(&View { stand, both, ..View::default() });
                assert!(!r.page.about().0.is_empty() && r.page.about().0.len() < 26);
            }
        }
        assert!(ends.iter().all(|e| over(*e).ends_with('.')));
        assert_eq!((spaced("ABCDEFGH").as_str(), spaced("ABC").as_str(), spaced("").as_str()), ("ABCD-EFGH", "ABC", ""));
    }
}
