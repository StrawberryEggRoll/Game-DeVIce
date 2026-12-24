//! What the mod's own pages in the settings have in common. PengVIn shows the settings of a mod as one list without pages, so a
//! button there opens one of these, which is drawn over the pause menu in its look: how that is done, and what the player presses
//! on it with a controller, the keyboard or the mouse.

use std::time::Instant;

use pengvin_mod::input::MOUSE_LEFT;
use pengvin_mod::overlay::Overlay;
use pengvin_mod::phone::{PRESS_DOWN, PRESS_LEFT, PRESS_RIGHT, PRESS_UP};

use crate::keys::{Again, Raw};

// The card, on a screen 1080 high: how wide it is, how high its head, its rows and its foot, and where its two columns are (from,
// to).
pub const WIDE: f32 = 1240.0;
pub const HEAD: f32 = 118.0;
pub const ROW: f32 = 66.0;
pub const FOOT: f32 = 72.0;
/// With seven rows.
pub const HIGH: f32 = HEAD + 7.0 * ROW + FOOT;
pub const LIST: [f32; 2] = [32.0, 752.0];
pub const SIDE: [f32; 2] = [800.0, 1208.0];
/// The lines of text on the right.
pub const TEXT: f32 = 28.0;
pub const PITCH: f32 = 34.0;
/// In a row, from its right end: the two arrows of a choice.
pub const BACK: f32 = 76.0;
pub const ON: f32 = 40.0;

const CARD: [f32; 4] = [0.075, 0.06, 0.065, 0.98];
pub const WHITE: [f32; 4] = [0.98, 0.98, 0.98, 1.0];
pub const GREY: [f32; 4] = [0.7, 0.69, 0.7, 1.0];
pub const DIM: [f32; 4] = [0.45, 0.44, 0.45, 1.0];
pub const DARK: [f32; 4] = [0.1, 0.07, 0.08, 1.0];
pub const RED: [f32; 4] = [0.9, 0.2, 0.2, 1.0];
pub const GREEN: [f32; 4] = [0.45, 0.85, 0.5, 1.0];

/// How large the card is drawn on this screen, and where its corner is.
pub fn place((wide, high): (f32, f32)) -> (f32, f32, f32) {
    let s = (high / 1080.0).min(wide / (WIDE + 40.0));
    (s, ((wide - WIDE * s) / 2.0).round(), ((high - HIGH * s) / 2.0).round())
}

/// What the player uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By {
    Pad,
    Keys,
    Mouse,
}

const ARROWS: u32 = PRESS_UP | PRESS_DOWN | PRESS_LEFT | PRESS_RIGHT;
/// How far the mouse has to be moved until the pointer shows.
const MOVED: u32 = 12;

/// The mouse on the card: where it is there, and the buttons that were pressed just now.
pub struct Mouse {
    pub at: (f32, f32),
    pub click: u32,
}

pub struct Feel {
    /// The presses that are held.
    down: u32,
    again: Again,
    pub by: By,
    /// How far the mouse was moved while the pointer didn't show, and whether PengVIn shows it now.
    moved: u32,
    shown: bool,
    /// Where the pointer was when it counted last, and the mouse buttons that are held.
    pointer: Option<(f32, f32)>,
    buttons: u32,
}

impl Default for Feel {
    fn default() -> Self {
        Self { down: 0, again: Again::default(), by: By::Pad, moved: 0, shown: false, pointer: None, buttons: 0 }
    }
}

impl Feel {
    /// For a page that opens: what is held now has opened it.
    pub fn anew(&self) -> Self {
        Self { down: u32::MAX, buttons: u32::MAX, by: self.by, shown: self.shown, ..Self::default() }
    }

    /// Notes what the player uses, also before a page opens: its hints name those buttons.
    pub fn used(&mut self, raw: &Raw) {
        self.by = match () {
            () if raw.types() => By::Keys,
            () if raw.pad.buttons != 0 || raw.page() != 0 => By::Pad,
            () if raw.mouse != 0 => By::Mouse,
            () => return,
        };
    }

    /// Whether the mouse pointer has to show now, when that is something new. Until it does PengVIn holds it for the game.
    pub fn pointer(&mut self, open: bool) -> Option<bool> {
        let want = open && self.by == By::Mouse;
        (std::mem::replace(&mut self.shown, want) != want).then_some(want)
    }

    /// Of the keys that are down now those that press: the new ones, and arrows that are held.
    pub fn presses(&mut self, keys: u32, raw: Option<&Raw>) -> impl Iterator<Item = u32> + use<> {
        let fresh = keys & !self.down;
        let again = u32::from(self.again.press((keys & self.down & ARROWS) as u16, Instant::now()));
        self.down = keys;
        if let Some(raw) = raw.filter(|_| fresh != 0) {
            self.used(raw);
            self.moved = 0;
        }
        (0..32).map(|i| 1 << i).filter(move |p| (fresh | again) & p != 0)
    }

    /// The player has pressed something else than `presses` knows.
    pub fn typed(&mut self) {
        (self.by, self.moved) = (By::Keys, 0);
    }

    /// The mouse, when it does something: its buttons, where the pointer is (`keys::pointer`) and how far it was moved.
    pub fn mouse(&mut self, buttons: u32, pointer: Option<(f32, f32)>, moved: u32, screen: (f32, f32)) -> Option<Mouse> {
        let click = buttons & !std::mem::replace(&mut self.buttons, buttons);
        if self.by != By::Mouse {
            // The first click too only lets the pointer out: nobody saw where it was.
            self.moved = self.moved.saturating_add(moved);
            if self.moved >= MOVED || click != 0 {
                (self.by, self.pointer) = (By::Mouse, None);
            }
            return None;
        }
        let (px, py) = pointer.map(|(x, y)| (x * screen.0, y * screen.1))?;
        let from = *self.pointer.get_or_insert((px, py));
        if click == 0 && buttons & MOUSE_LEFT == 0 && (px - from.0).abs() + (py - from.1).abs() < 1.0 {
            return None;
        }
        self.pointer = Some((px, py));
        let (s, x, y) = place(screen);
        Some(Mouse { at: ((px - x) / s, (py - y) / s), click })
    }
}

/// Draws on a card; places and sizes are those on a screen 1080 high.
pub struct Pen<'a> {
    o: &'a Overlay,
    s: f32,
    x: f32,
    y: f32,
    /// How much of it shows.
    a: f32,
    /// A line of text at the overlay's scale 1.
    line: f32,
}

impl<'a> Pen<'a> {
    pub fn new(o: &'a Overlay, s: f32, x: f32, y: f32, a: f32) -> Self {
        Self { o, s, x, y, a, line: o.measure("Ag", 1.0).1.max(1.0) }
    }

    /// For a page: the menu behind it goes dark, and its card and head are there.
    pub fn page(o: &'a Overlay, title: &str, about: &str) -> Self {
        let (s, x, y) = place((o.width, o.height));
        let pen = Self::new(o, s, x, y, 1.0);
        o.rect(0.0, 0.0, o.width, o.height, [0.0, 0.0, 0.0, 0.62], 0.0);
        pen.card(WIDE, HIGH);
        pen.text(LIST[0] + 16.0, 32.0, title, 48.0, WHITE, 0);
        pen.text(SIDE[1], 46.0, about, TEXT, GREY, 2);
        pen
    }

    /// The row in the list that starts at `top`, lit up if the player is on it.
    pub fn bar(&self, top: f32, on: bool) {
        if on {
            let middle = (LIST[0] + LIST[1]) / 2.0;
            self.rect(LIST[0], top, middle - LIST[0], ROW, WHITE);
            self.fade(middle, top, LIST[1] - middle, ROW, WHITE, [0.98, 0.98, 0.98, 0.5]);
        } else {
            self.fade(LIST[0], top + ROW - 1.5, LIST[1] - LIST[0], 1.5, [1.0, 1.0, 1.0, 0.2], [1.0, 1.0, 1.0, 0.0]);
        }
    }

    /// On the right: what it is about there. Gives where the text under it starts.
    pub fn heading(&self, text: &str) -> f32 {
        self.text(SIDE[0], HEAD + 6.0, text, 32.0, WHITE, 0);
        self.fade(SIDE[0], HEAD + 50.0, SIDE[1] - SIDE[0], 2.0, RED, [0.9, 0.2, 0.2, 0.0]);
        HEAD + 68.0
    }

    /// A paragraph between `left` and `right`. Gives where the next one starts.
    pub fn say(&self, [left, right]: [f32; 2], mut at: f32, text: &str, colour: [f32; 4]) -> f32 {
        for l in self.wrap(text, TEXT, right - left) {
            self.text(left, at, &l, TEXT, colour, 0);
            at += PITCH;
        }
        at + 14.0
    }

    /// What the buttons do, at the foot of a page.
    pub fn hints(&self, hints: &str) {
        self.text(SIDE[1], HIGH - FOOT + 24.0, hints, 25.0, GREY, 2);
    }

    fn colour(&self, [r, g, b, a]: [f32; 4]) -> [f32; 4] {
        [r, g, b, a * self.a]
    }

    /// The card itself.
    pub fn card(&self, wide: f32, high: f32) {
        self.o.rect(self.x, self.y, wide * self.s, high * self.s, self.colour(CARD), 12.0 * self.s);
        self.rect(0.0, 0.0, wide, 6.0, RED);
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, colour: [f32; 4]) {
        self.o.rect(self.x + x * self.s, self.y + y * self.s, w * self.s, h * self.s, self.colour(colour), 0.0);
    }

    /// From one colour on the left to another on the right.
    pub fn fade(&self, x: f32, y: f32, w: f32, h: f32, from: [f32; 4], to: [f32; 4]) {
        let [from, to] = [from, to].map(|c| self.colour(c));
        self.o.rect_gradient(self.x + x * self.s, self.y + y * self.s, w * self.s, h * self.s, &[from, to, to, from]);
    }

    fn scale(&self, size: f32) -> f32 {
        size * self.s / self.line
    }

    /// Text whose lines are `size` high; `x` is its left end, middle or right end (`align` 0, 1, 2).
    pub fn text(&self, x: f32, y: f32, text: &str, size: f32, colour: [f32; 4], align: i32) {
        self.o.text(self.x + x * self.s, self.y + y * self.s, text, self.scale(size), self.colour(colour), align);
    }

    /// Text in the middle of a row that starts at `top`.
    pub fn row(&self, x: f32, top: f32, text: &str, colour: [f32; 4], align: i32) {
        const SIZE: f32 = 31.0;
        // Letters stand on the line, so there is more of it below them than above.
        self.text(x, top + (ROW - SIZE) / 2.0 + 3.0, text, SIZE, colour, align);
    }

    pub fn wide(&self, text: &str, size: f32) -> f32 {
        self.o.measure(text, self.scale(size)).0 / self.s
    }

    /// The text in lines that are no wider than `wide`.
    pub fn wrap(&self, text: &str, size: f32, wide: f32) -> Vec<String> {
        let mut lines = vec![String::new()];
        for word in text.split_whitespace() {
            let last = lines.last_mut().expect("there is one");
            let longer = if last.is_empty() { word.to_owned() } else { format!("{last} {word}") };
            if last.is_empty() || self.wide(&longer, size) <= wide {
                *last = longer;
            } else {
                lines.push(word.to_owned());
            }
        }
        lines
    }

    /// The text, shortened to fit.
    pub fn cut(&self, text: &str, size: f32, wide: f32) -> String {
        if self.wide(text, size) <= wide {
            return text.to_owned();
        }
        let mut short = text.to_owned();
        while short.pop().is_some() && self.wide(&format!("{short}..."), size) > wide {}
        format!("{}...", short.trim_end())
    }
}
