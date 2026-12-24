//! The pages of "Bill's PC", the phone app that changes a Polished Crystal game: what stands on them and what
//! the presses do. It works on a copy of the game; `bill` stores it.

use std::sync::Arc;

use pengvin_mod::phone::{PRESS_ACCEPT, PRESS_BACK, PRESS_DOWN, PRESS_FIRST, PRESS_LEFT, PRESS_RIGHT, PRESS_SECOND, PRESS_UP};

use crate::gfx::{Canvas, Colour, grouped, wrap};
use crate::pk::game::{Game, MAX_COINS, MAX_MONEY, MAX_POINTS, STACK, TEAM, holds_mail};
use crate::pk::mon::{Mon, Plan};
use crate::pk::rom::{FIRST_MAIL, Kind, NATURES, NUM_HMS, NUM_TMS, Pocket, Rom};
use crate::pk::trades::Luck;

/// The phone's screen in the Game Boy's dots, as wide as the Game Boy's own.
pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 320;
/// The text box at the bottom.
const FOOT: i32 = HEIGHT as i32 - 56;
/// Under the phone's rounded corners.
const HEAD: i32 = 30;

const PAPER: Colour = [250, 250, 242];
const INK: Colour = [26, 26, 40];
const SOFT: Colour = [126, 126, 142];
const WHITE: Colour = [255, 255, 255];
const RED: Colour = [206, 48, 52];
const GREEN: Colour = [38, 140, 84];

/// Key items that can be had without the story noticing.
const KEY_ITEMS: [u8; 17] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26,
];
const APRICORNS: [&str; 7] = ["Red Apricorn", "Blu Apricorn", "Ylw Apricorn", "Grn Apricorn", "Wht Apricorn", "Blk Apricorn", "Pnk Apricorn"];
const CANDIES: [&str; 5] = ["Exp.Candy XS", "Exp.Candy S", "Exp.Candy M", "Exp.Candy L", "Exp.Candy XL"];
const STATS: [&str; 6] = ["HP", "Atk", "Def", "Spe", "SpA", "SpD"];
const SHORT: [&str; 6] = ["HP", "At", "De", "Sp", "SA", "SD"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Home,
    Bag,
    Pocket(Pocket),
    Machines,
    KeyItems,
    Riches,
    Party,
    Member(usize),
    /// What a party member holds.
    Held(usize),
    Catalogue,
    /// A new Pokémon in the making.
    Fresh(Kind),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Go(Page),
    Item(u8),
    Machine(usize),
    KeyItem(u8),
    Money,
    Coins,
    Points,
    Apricorn(u16),
    Candy(u16),
    HealAll,
    Wild,
    Undo,
    Center,
    Level(usize),
    Nature(usize),
    Ability(usize),
    Shiny(usize),
    Friend(usize),
    Best(usize),
    Heal(usize),
    Hatch(usize),
    Hold(usize, u8),
    FreshLevel,
    FreshShiny,
    FreshBest,
    Take,
}

struct Row {
    label: String,
    value: String,
    act: Act,
}

fn row(label: impl Into<String>, value: impl Into<String>, act: Act) -> Row {
    Row { label: label.into(), value: value.into(), act }
}

/// What the app has to do besides drawing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Nothing,
    /// Store the changes (`changed`).
    Store,
    Undo,
    /// Mark the nearest Pokémon Center on the map.
    Center,
    Close,
}

pub struct Pc {
    pub rom: Arc<Rom>,
    game: Game,
    /// The game as it is stored.
    stored: Game,
    page: Page,
    cursor: usize,
    trail: Vec<(Page, usize)>,
    /// How often in a row a held arrow has come.
    held: u32,
    note: String,
    what: String,
    /// What can be taken back, and how far the nearest Pokémon Center is (metres).
    pub undo: Option<String>,
    pub near: Option<f32>,
    kinds: Vec<Kind>,
    fresh: (u8, bool, bool),
    luck: Luck,
}

/// Metres, as the game's own signs say it.
pub fn distance(m: f32) -> String {
    let miles = m / 1609.344;
    if miles < 0.19 { format!("{:.0} ft", (m * 3.280_84 / 10.0).round() * 10.0) } else { format!("{miles:.1} mi") }
}

fn plural(n: u32, what: &str) -> String {
    if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}

impl Pc {
    pub fn new(rom: Arc<Rom>, game: Game, seed: u64) -> Self {
        let kinds = rom.kinds();
        let level = game.team().iter().map(Mon::level).max().unwrap_or(5);
        Self {
            rom,
            stored: game.clone(),
            game,
            page: Page::Home,
            cursor: 0,
            trail: Vec::new(),
            held: 0,
            note: String::new(),
            what: String::new(),
            undo: None,
            near: None,
            kinds,
            fresh: (level, false, false),
            luck: Luck::new(seed, 0, 9),
        }
    }

    /// The game to store, if anything changed: before, after, and what was done.
    pub fn changed(&mut self) -> Option<(Game, Game, String)> {
        self.game.seal();
        (self.game != self.stored).then(|| (self.stored.clone(), self.game.clone(), self.what.clone()))
    }

    /// The changes are stored, or not and are dropped.
    pub fn settled(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.stored = self.game.clone();
                if self.note.is_empty() {
                    self.note = self.kept();
                }
            }
            Err(e) => {
                self.game = self.stored.clone();
                self.note = e;
            }
        }
    }

    fn kept(&self) -> String {
        if self.game.live { "Done. Save in the game to keep it for good." } else { "Done. It's in your saved game." }.into()
    }

    /// Another game than before (a change was taken back).
    pub fn renew(&mut self, game: Game, note: &str) {
        self.stored = game.clone();
        self.game = game;
        self.note = note.into();
    }

    pub fn say(&mut self, note: impl Into<String>) {
        self.note = note.into();
    }

    // ---- the rows

    fn all(&self, pocket: Pocket) -> Vec<u8> {
        let mut v: Vec<u8> = (1..FIRST_MAIL).filter(|&i| self.rom.pocket(i) == Some(pocket)).collect();
        v.sort_by(|&a, &b| self.rom.item_name(a).cmp(self.rom.item_name(b)));
        v
    }

    fn rows(&self) -> Vec<Row> {
        let (g, rom) = (&self.game, &*self.rom);
        let on = |b: bool| if b { "Yes" } else { "No" };
        match self.page {
            Page::Home => vec![
                row("Bag", "", Act::Go(Page::Bag)),
                row("TMs and HMs", "", Act::Go(Page::Machines)),
                row("Key items", "", Act::Go(Page::KeyItems)),
                row("Money and more", "", Act::Go(Page::Riches)),
                row("Party", format!("{}/{TEAM}", g.team().len()), Act::Go(Page::Party)),
                row("Get a Pokémon", "", Act::Go(Page::Catalogue)),
                row("Heal the party", "", Act::HealAll),
                row("Wild Pokémon", if g.no_wild() { "Off" } else { "On" }, Act::Wild),
                row("Take back", if self.undo.is_some() { "◀" } else { "-" }, Act::Undo),
                row("Poké Center", self.near.map_or(String::new(), distance), Act::Center),
            ],
            Page::Bag => [(Pocket::Items, "Items"), (Pocket::Medicine, "Medicine"), (Pocket::Balls, "Balls"), (Pocket::Berries, "Berries")]
                .into_iter()
                .map(|(p, name)| {
                    let n = self.all(p).iter().filter(|&&i| g.count(rom, i) > 0).count();
                    row(name, plural(n as u32, "kind"), Act::Go(Page::Pocket(p)))
                })
                .collect(),
            Page::Pocket(p) => self
                .all(p)
                .into_iter()
                .map(|i| {
                    let n = g.count(rom, i);
                    row(rom.item_name(i), if n > 0 { format!("×{n}") } else { "-".into() }, Act::Item(i))
                })
                .collect(),
            Page::Machines => (0..NUM_TMS + NUM_HMS)
                .map(|i| {
                    let name = rom.move_name(rom.machine(i));
                    let label = if i < NUM_TMS { format!("{:02} {name}", i + 1) } else { format!("H{} {name}", i - NUM_TMS + 1) };
                    row(label, if g.has_machine(i) { "★" } else { "-" }, Act::Machine(i))
                })
                .collect(),
            Page::KeyItems => KEY_ITEMS
                .iter()
                .map(|&k| row(rom.key_item_name(k), if g.has_key_item(k) { "★" } else { "-" }, Act::KeyItem(k)))
                .collect(),
            Page::Riches => {
                let mut v = vec![
                    row("Money", format!("${}", grouped(g.money())), Act::Money),
                    row("Coins", grouped(g.coins()), Act::Coins),
                    row("Battle Points", grouped(g.points()), Act::Points),
                ];
                v.extend(CANDIES.iter().zip(0..).map(|(n, i)| row(*n, format!("×{}", g.candies(i)), Act::Candy(i))));
                v.extend(APRICORNS.iter().zip(0..).map(|(n, i)| row(*n, format!("×{}", g.apricorns(i)), Act::Apricorn(i))));
                v
            }
            Page::Party => g
                .team()
                .iter()
                .enumerate()
                .map(|(i, m)| row(if m.is_egg() { "Egg".into() } else { m.name() }, "", Act::Go(Page::Member(i))))
                .collect(),
            Page::Member(i) => {
                let team = g.team();
                let Some(m) = team.get(i) else { return Vec::new() };
                if m.is_egg() {
                    return vec![row("Hatch it soon", "", Act::Hatch(i))];
                }
                let ability = rom.base(m.kind()).abilities[usize::from(m.ability()) - 1];
                vec![
                    row("Heal", if m.needs_healing(rom) { "" } else { "Fit" }, Act::Heal(i)),
                    row("Level", m.level().to_string(), Act::Level(i)),
                    row("Holds", if m.item() == 0 { "-" } else { rom.item_name(m.item()) }, Act::Go(Page::Held(i))),
                    row("Nature", rom.nature_name(m.nature()), Act::Nature(i)),
                    row("Ability", rom.ability_name(ability), Act::Ability(i)),
                    row("Shiny", on(m.is_shiny()), Act::Shiny(i)),
                    row("Friendship", m.happiness().to_string(), Act::Friend(i)),
                    row("Best genes", on(m.dvs() == [15; 6]), Act::Best(i)),
                ]
            }
            Page::Held(i) => std::iter::once(row("Nothing", "", Act::Hold(i, 0)))
                .chain(
                    [Pocket::Items, Pocket::Berries, Pocket::Medicine, Pocket::Balls]
                        .into_iter()
                        .flat_map(|p| self.all(p))
                        .map(|k| row(rom.item_name(k), "", Act::Hold(i, k))),
                )
                .collect(),
            Page::Catalogue => self
                .kinds
                .iter()
                .map(|&k| {
                    // Next to a name there is room for six letters.
                    let form: String = match rom.form_name(k) {
                        "Alolan" => "Alola".into(),
                        "Galarian" => "Galar".into(),
                        "Hisuian" => "Hisui".into(),
                        "Paldean" => "Paldea".into(),
                        "Bloodmoon" => "Blood".into(),
                        "3-Segment" => "3-Seg.".into(),
                        "Armored" => "Armor".into(),
                        other => other.chars().take(6).collect(),
                    };
                    row(rom.name(k), format!("{form}{}", if g.is_caught(rom, k) { "★" } else { "" }), Act::Go(Page::Fresh(k)))
                })
                .collect(),
            Page::Fresh(_) => vec![
                row("Level", self.fresh.0.to_string(), Act::FreshLevel),
                row("Shiny", on(self.fresh.1), Act::FreshShiny),
                row("Best genes", on(self.fresh.2), Act::FreshBest),
                row("Take it", "", Act::Take),
            ],
        }
    }

    fn help(&self, act: Option<Act>) -> String {
        const AMOUNT: &str = "◀▶ how many\nX  all of 99\nY  none";
        let Some(act) = act else { return "Nothing here.".into() };
        match act {
            Act::Go(Page::Bag) => "Any item, as many as you like.".into(),
            Act::Go(Page::Machines) => "Teach it all.".into(),
            Act::Go(Page::KeyItems) => "Bicycle, rods, charms and lures.".into(),
            Act::Go(Page::Riches) => "Money, coins, candies, apricorns.".into(),
            Act::Go(Page::Party) => "Levels, natures, held items and more.".into(),
            Act::Go(Page::Catalogue) => "Any Pokémon there is, for your party.".into(),
            Act::HealAll => "Full HP, full PP, wide awake.".into(),
            Act::Wild => "Off: none jumps out of the grass.".into(),
            Act::Undo => match &self.undo {
                Some(what) => format!("The last change: {what}"),
                None => "Nothing to take back yet.".into(),
            },
            #[cfg(windows)]
            Act::Center => "Open the Poke Center here.\nA  heal and trade".into(),
            #[cfg(not(windows))]
            Act::Center => "Heals and trades at every ATM.\nA  mark the nearest on the map".into(),
            Act::Go(Page::Pocket(_)) => "A opens this pocket.".into(),
            Act::Item(_) | Act::Apricorn(_) | Act::Candy(_) => AMOUNT.into(),
            Act::Money | Act::Coins | Act::Points => "◀▶ more or less\nX  the most\nY  none".into(),
            Act::Machine(i) if i >= NUM_TMS => "A  take it\nX  all of them\nIts badge is still needed.".into(),
            Act::Machine(_) => "A  take or drop it\nX  all of them".into(),
            Act::KeyItem(_) => "A  take or drop it\nX  all of them".into(),
            Act::Go(Page::Member(_)) => "A  have a look".into(),
            Act::Heal(_) => "A  full HP and PP, wide awake".into(),
            Act::Level(_) => "◀▶ level  X  100\nIt evolves when it next levels up.".into(),
            Act::Go(Page::Held(_)) => "A  give it something to hold".into(),
            Act::Nature(i) => self.game.team().get(i).map_or(String::new(), |m| flavour(m.nature())),
            Act::Ability(_) => "◀▶ one of three".into(),
            Act::Shiny(_) | Act::FreshShiny => "◀▶ other colours".into(),
            Act::Friend(_) => "◀▶ how fond it is of you\nX  the most".into(),
            Act::Best(_) => "A  perfect values, for good".into(),
            Act::Hatch(_) => "A  it hatches after a few steps".into(),
            Act::Hold(..) => "A  give it this".into(),
            Act::Go(Page::Fresh(_)) => "A  get one\n◀▶ ten at a time".into(),
            Act::FreshLevel => "◀▶ level\nX  100".into(),
            Act::FreshBest => "◀▶ perfect values, or by chance".into(),
            Act::Take => "A  it joins your party".into(),
            Act::Go(_) => String::new(),
        }
    }

    // ---- presses

    fn go(&mut self, page: Page) {
        self.trail.push((self.page, self.cursor));
        self.page = page;
        self.cursor = match page {
            Page::Held(i) => {
                let item = self.game.team().get(i).map_or(0, Mon::item);
                self.rows().iter().position(|r| r.act == Act::Hold(i, item)).unwrap_or(0)
            }
            _ => 0,
        };
    }

    /// How far a held arrow goes at once: `steps` = at first, after a while, after longer.
    fn pace(&self, steps: [i64; 3]) -> i64 {
        steps[match self.held {
            0..8 => 0,
            8..24 => 1,
            _ => 2,
        }]
    }

    pub fn press(&mut self, key: u32, again: bool) -> Ask {
        self.held = if again { self.held + 1 } else { 0 };
        let rows = self.rows();
        let n = rows.len();
        let act = rows.get(self.cursor).map(|r| r.act);
        match key {
            PRESS_UP | PRESS_DOWN if n > 0 => {
                self.note.clear();
                let by = if n > 40 { self.pace([1, 1, 3]) as usize } else { 1 };
                self.cursor = match (key == PRESS_UP, again) {
                    // A held arrow stops at the ends.
                    (true, true) => self.cursor.saturating_sub(by),
                    (false, true) => (self.cursor + by).min(n - 1),
                    (true, false) => (self.cursor + n - 1) % n,
                    (false, false) => (self.cursor + 1) % n,
                };
                Ask::Nothing
            }
            PRESS_LEFT | PRESS_RIGHT if self.page == Page::Catalogue => {
                self.cursor = if key == PRESS_LEFT { self.cursor.saturating_sub(10) } else { (self.cursor + 10).min(n - 1) };
                Ask::Nothing
            }
            PRESS_LEFT | PRESS_RIGHT => {
                if let Some(a) = act {
                    self.note.clear();
                    self.step(a, if key == PRESS_LEFT { -1 } else { 1 });
                }
                Ask::Nothing
            }
            PRESS_FIRST | PRESS_SECOND if !again => {
                if let Some(a) = act {
                    self.note.clear();
                    self.extreme(a, key == PRESS_FIRST);
                }
                Ask::Nothing
            }
            PRESS_ACCEPT if !again => {
                self.note.clear();
                act.map_or(Ask::Nothing, |a| self.accept(a))
            }
            PRESS_BACK if !again => {
                self.note.clear();
                self.back()
            }
            _ => Ask::Nothing,
        }
    }

    fn back(&mut self) -> Ask {
        let Some((page, cursor)) = self.trail.pop() else { return Ask::Close };
        (self.page, self.cursor) = (page, cursor);
        Ask::Store
    }

    /// Changes party member `i` in place.
    fn member(&mut self, i: usize, f: impl FnOnce(&Rom, &Game, &mut Mon)) {
        let mut team = self.game.team();
        if let Some(m) = team.get_mut(i) {
            f(&self.rom, &self.game, m);
            self.what = format!("{} was changed.", m.name());
            self.game.set_mon(i, m);
        }
    }

    fn step(&mut self, act: Act, by: i64) {
        let to = |now: u32, step: i64, most: u32| (i64::from(now) + by * step).clamp(0, i64::from(most)) as u32;
        let few = self.pace([1, 5, 10]);
        let many = self.pace([1, 10, 100]);
        match act {
            Act::Item(i) => {
                let n = to(self.game.count(&self.rom, i).into(), few, STACK.into()) as u8;
                self.item(i, n);
            }
            Act::Money => self.riches(Act::Money, to(self.game.money(), 1000 * many, MAX_MONEY)),
            Act::Coins => self.riches(Act::Coins, to(self.game.coins(), 100 * many, MAX_COINS)),
            Act::Points => self.riches(Act::Points, to(self.game.points(), 10 * many, MAX_POINTS)),
            Act::Apricorn(i) => self.riches(act, to(self.game.apricorns(i).into(), few, STACK.into())),
            Act::Candy(i) => self.riches(act, to(self.game.candies(i).into(), few, STACK.into())),
            Act::Machine(_) | Act::KeyItem(_) | Act::Wild | Act::Shiny(_) | Act::FreshShiny | Act::FreshBest if self.held == 0 => _ = self.accept(act),
            Act::Level(i) => self.member(i, |rom, g, m| {
                let l = (i64::from(m.level()) + by * few.min(5)).clamp(1, 100) as u8;
                m.set_level(rom, g.rules(), l);
            }),
            Act::Nature(i) => self.member(i, |rom, g, m| {
                let n = (i64::from(m.nature()) + by).rem_euclid(NATURES as i64) as u8;
                m.set_nature(rom, g.rules(), n);
            }),
            Act::Ability(i) if self.held == 0 => self.member(i, |_, _, m| m.set_ability(((i64::from(m.ability()) - 1 + by).rem_euclid(3) + 1) as u8)),
            Act::Friend(i) => self.member(i, |_, _, m| m.set_happiness((i64::from(m.happiness()) + by * 5).clamp(0, 255) as u8)),
            Act::FreshLevel => self.fresh.0 = (i64::from(self.fresh.0) + by * few.min(5)).clamp(1, 100) as u8,
            _ => {}
        }
    }

    /// X and Y: the most, or none.
    fn extreme(&mut self, act: Act, most: bool) {
        let n = |m: u32| if most { m } else { 0 };
        match act {
            Act::Item(i) => self.item(i, if most { STACK } else { 0 }),
            Act::Money => self.riches(act, n(MAX_MONEY)),
            Act::Coins => self.riches(act, n(MAX_COINS)),
            Act::Points => self.riches(act, n(MAX_POINTS)),
            Act::Apricorn(_) | Act::Candy(_) => self.riches(act, n(STACK.into())),
            Act::Machine(_) if most => {
                (0..NUM_TMS + NUM_HMS).for_each(|i| self.game.set_machine(i, true));
                self.what = "You got every TM and HM.".into();
                self.note = "All of them are yours.".into();
            }
            Act::KeyItem(_) if most => {
                KEY_ITEMS.iter().filter(|&&k| !self.game.has_key_item(k)).copied().collect::<Vec<_>>().into_iter().for_each(|k| self.game.set_key_item(k, true));
                self.what = "You got all these key items.".into();
                self.note = "All of them are yours.".into();
            }
            Act::Level(i) if most => self.member(i, |rom, g, m| m.set_level(rom, g.rules(), 100)),
            Act::Friend(i) => self.member(i, |_, _, m| m.set_happiness(if most { 255 } else { 0 })),
            Act::FreshLevel if most => self.fresh.0 = 100,
            _ => {}
        }
    }

    fn item(&mut self, i: u8, n: u8) {
        if self.game.set_count(&self.rom, i, n) {
            self.what = format!("{} ×{n}", self.rom.item_name(i));
        } else {
            self.note = "This pocket is full. Drop something first.".into();
        }
    }

    fn riches(&mut self, act: Act, v: u32) {
        let g = &mut self.game;
        self.what = match act {
            Act::Money => {
                g.set_money(v);
                format!("Money ${}", grouped(v))
            }
            Act::Coins => {
                g.set_coins(v);
                format!("{} coins", grouped(v))
            }
            Act::Points => {
                g.set_points(v);
                format!("{} Battle Points", grouped(v))
            }
            Act::Apricorn(i) => {
                g.set_apricorns(i, v as u8);
                format!("{} ×{v}", APRICORNS[usize::from(i)])
            }
            Act::Candy(i) => {
                g.set_candies(i, v as u8);
                format!("{} ×{v}", CANDIES[usize::from(i)])
            }
            _ => return,
        };
    }

    fn accept(&mut self, act: Act) -> Ask {
        match act {
            Act::Go(page) => {
                if let Page::Held(i) = page
                    && self.game.team().get(i).is_some_and(holds_mail)
                {
                    self.note = "It carries a letter. Take that off it in the game first.".into();
                    return Ask::Nothing;
                }
                self.go(page);
            }
            Act::Machine(i) => {
                let have = self.game.has_machine(i);
                if have && i >= NUM_TMS {
                    self.note = "An HM is too important to be tossed out!".into();
                } else {
                    self.game.set_machine(i, !have);
                    self.what = format!("{} {}", if i < NUM_TMS { "TM" } else { "HM" }, self.rom.move_name(self.rom.machine(i)));
                }
            }
            Act::KeyItem(k) => {
                let have = self.game.has_key_item(k);
                self.game.set_key_item(k, !have);
                self.what = self.rom.key_item_name(k).to_owned();
            }
            Act::Item(i) => {
                let n = self.game.count(&self.rom, i);
                self.item(i, (n + 1).min(STACK));
            }
            Act::HealAll => {
                self.game.heal(&self.rom);
                self.what = "The party was healed.".into();
                self.note = "Your Pokémon are fighting fit!".into();
                return Ask::Store;
            }
            Act::Wild => {
                let off = !self.game.no_wild();
                self.game.set_no_wild(off);
                self.what = if off { "Wild Pokémon off" } else { "Wild Pokémon on" }.into();
                self.note = if off { "The tall grass is quiet now." } else { "Watch the tall grass!" }.into();
                return Ask::Store;
            }
            Act::Undo => return Ask::Undo,
            Act::Center => return Ask::Center,
            Act::Heal(i) => {
                self.member(i, |rom, _, m| m.heal(rom));
                self.note = "It's fighting fit!".into();
            }
            Act::Shiny(i) => self.member(i, |_, _, m| m.set_shiny(!m.is_shiny())),
            Act::Best(i) => {
                self.member(i, |rom, g, m| m.set_perfect(rom, g.rules()));
                self.note = "It can't get any better.".into();
            }
            Act::Hatch(i) => {
                self.member(i, |_, _, m| m.set_happiness(1));
                self.note = "It's moving. It must be close to hatching!".into();
            }
            Act::Hold(i, item) => {
                self.member(i, |_, _, m| m.set_item(item));
                return self.back();
            }
            Act::FreshShiny => self.fresh.1 = !self.fresh.1,
            Act::FreshBest => self.fresh.2 = !self.fresh.2,
            Act::Take => return self.take(),
            Act::Money | Act::Coins | Act::Points | Act::Apricorn(_) | Act::Candy(_) | Act::Nature(_) | Act::Ability(_) => self.step(act, 1),
            Act::Level(_) | Act::Friend(_) | Act::FreshLevel => self.step(act, 1),
        }
        Ask::Nothing
    }

    /// The new Pokémon joins the party.
    fn take(&mut self) -> Ask {
        let Page::Fresh(kind) = self.page else { return Ask::Nothing };
        let bits = self.luck.next();
        let female = self.rom.base(kind).female;
        let plan = Plan {
            kind,
            level: self.fresh.0,
            item: 0,
            nickname: None,
            trainer: self.game.player(),
            id: self.game.player_id(),
            dvs: if self.fresh.2 { [0xff; 3] } else { [bits as u8, (bits >> 8) as u8, (bits >> 16) as u8] },
            nature: self.luck.below(NATURES) as u8,
            ability: 1 + self.luck.below(2) as u8,
            shiny: self.fresh.1,
            female: self.luck.below(8) < usize::from(female),
            ball: 1,
            happiness: 70,
        };
        let mon = Mon::new(&self.rom, self.game.rules(), &plan);
        let name = self.rom.name(kind);
        if !self.game.add_mon(&self.rom, &mon) {
            self.note = "Your party is full. Put one in a box in the game first.".into();
            return Ask::Nothing;
        }
        self.what = format!("{name} joined the party.");
        self.note = format!("{name} joined your party!");
        // On to the party, with the new one chosen.
        self.trail = vec![(Page::Home, 4)];
        self.page = Page::Party;
        self.cursor = self.game.team().len() - 1;
        Ask::Store
    }

    // ---- drawing

    fn colour(&self) -> Colour {
        match self.page {
            Page::Home => RED,
            Page::Bag | Page::Pocket(_) => [44, 104, 196],
            Page::Machines => [112, 70, 176],
            Page::KeyItems => [186, 116, 24],
            Page::Riches => GREEN,
            Page::Party | Page::Member(_) | Page::Held(_) => [208, 84, 40],
            Page::Catalogue | Page::Fresh(_) => [30, 128, 140],
        }
    }

    fn title(&self) -> String {
        match self.page {
            Page::Home => "Bill's PC".into(),
            Page::Bag => "Bag".into(),
            Page::Pocket(Pocket::Medicine) => "Medicine".into(),
            Page::Pocket(Pocket::Balls) => "Balls".into(),
            Page::Pocket(Pocket::Berries) => "Berries".into(),
            Page::Pocket(_) => "Items".into(),
            Page::Machines => "TMs and HMs".into(),
            Page::KeyItems => "Key items".into(),
            Page::Riches => "Money and more".into(),
            Page::Party => "Party".into(),
            Page::Member(i) => self.game.team().get(i).map_or(String::new(), |m| if m.is_egg() { "Egg".into() } else { m.name() }),
            Page::Held(_) => "To hold".into(),
            Page::Catalogue => "Pokémon".into(),
            Page::Fresh(k) => self.rom.name(k),
        }
    }

    /// `beat`: which of its two poses a small picture strikes.
    pub fn draw(&self, c: &mut Canvas, beat: usize) {
        let rom = &*self.rom;
        let rows = self.rows();
        let colour = self.colour();
        c.fill(0, 0, WIDTH as i32, HEIGHT as i32, PAPER);
        header(c, rom, colour, &self.title(), &if rows.len() > 16 { format!("{}/{}", self.cursor + 1, rows.len()) } else { String::new() });
        let top = match self.page {
            Page::Home => self.card(c, beat),
            Page::Member(i) => self.game.team().get(i).map_or(HEAD, |m| self.portrait(c, m)),
            Page::Fresh(k) => self.poster(c, k, self.fresh.1),
            Page::Catalogue => self.kinds.get(self.cursor).map_or(HEAD, |&k| self.poster(c, k, false)),
            _ => HEAD + 4,
        };
        if self.page == Page::Party {
            self.team(c, top, beat);
        } else {
            self.list(c, top, &rows, colour);
        }
        let text = if self.note.is_empty() { self.help(rows.get(self.cursor).map(|r| r.act)) } else { self.note.clone() };
        foot(c, rom, &text, if self.note.is_empty() { INK } else { RED });
    }

    fn list(&self, c: &mut Canvas, top: i32, rows: &[Row], colour: Colour) {
        let rom = &*self.rom;
        let step = if rows.len() <= 10 && FOOT - top >= rows.len() as i32 * 16 { 16 } else { 13 };
        let room = ((FOOT - 4 - top) / step).max(1) as usize;
        let first = self.cursor.saturating_sub(room / 2).min(rows.len().saturating_sub(room));
        for (line, (i, r)) in rows.iter().enumerate().skip(first).take(room).enumerate() {
            let y = top + line as i32 * step;
            let on = i == self.cursor;
            if on {
                c.fill(2, y - 1, WIDTH as i32 - 4, step - 1, tint(colour));
                c.text(rom, 3, y + (step - 10) / 2, "▶", colour);
            }
            let y = y + (step - 10) / 2;
            let right = if rows.len() > room { 153 } else { 156 };
            let gap = usize::from(!r.value.is_empty());
            let fits = ((right - 12) / 8) as usize - (r.value.chars().count() + gap).min(17);
            let label = if r.label.chars().count() <= fits { r.label.clone() } else { r.label.chars().take(fits.saturating_sub(1)).chain(['.']).collect() };
            c.text(rom, 12, y, &label, INK);
            c.text_right(rom, right, y, &r.value, if r.value == "-" { SOFT } else { colour });
        }
        if rows.len() > room {
            bar(c, top, FOOT - 6 - top, first, room, rows.len(), colour);
        }
    }

    /// The trainer's card; gives where the rows begin.
    fn card(&self, c: &mut Canvas, beat: usize) -> i32 {
        let (rom, g) = (&*self.rom, &self.game);
        c.frame(rom, 0, HEAD + 2, 20, 8, 0, INK, WHITE);
        let y = HEAD + 10;
        c.text(rom, 8, y, &g.player(), RED);
        c.text_right(rom, 152, y, &format!("${}", grouped(g.money())), INK);
        c.text(rom, 8, y + 11, &plural(g.badges(), "badge"), INK);
        c.text_right(rom, 152, y + 11, &format!("{} caught", g.dex_count()), INK);
        for (i, m) in g.team().iter().enumerate() {
            let x = 10 + i as i32 * 24;
            if m.is_egg() {
                c.fill(x + 4, y + 28, 8, 9, [236, 226, 190]);
            } else {
                let hop = i32::from(beat % 2 == 1 && m.hp() > 0);
                c.backed(x, y + 25 - hop, &rom.mini(m.kind(), m.is_shiny(), beat), false, WHITE);
            }
        }
        HEAD + 70
    }

    /// A party member with its numbers.
    fn portrait(&self, c: &mut Canvas, m: &Mon) -> i32 {
        let rom = &*self.rom;
        if m.is_egg() {
            c.wrapped(rom, 8, HEAD + 10, 18, 11, "An egg from the Day Care. It hatches as you walk.", INK);
            return HEAD + 60;
        }
        let p = rom.picture(m.kind(), m.is_shiny());
        let side = p.side as i32;
        c.fill(4, HEAD + 4, 64, 60, WHITE);
        c.backed(4 + (64 - side) / 2, HEAD + 4 + 58 - side, &p, false, WHITE);
        let y = HEAD + 6;
        let sex = if m.is_female() { "♀" } else if matches!(rom.base(m.kind()).female, 0..=7) { "♂" } else { "" };
        c.text(rom, 74, y, &format!("№{}{sex}{}", m.level(), if m.is_shiny() { "★" } else { "" }), RED);
        let status = m.status();
        c.text_right(rom, 156, y, status, RED);
        for (i, name) in STATS.iter().enumerate() {
            let at = y + 12 + i as i32 * 9;
            c.text(rom, 74, at, name, SOFT);
            c.text_right(rom, 156, at, &if i == 0 { format!("{}/{}", m.hp(), m.stat(0)) } else { m.stat(i).to_string() }, INK);
        }
        HEAD + 74
    }

    /// One of the catalogue.
    fn poster(&self, c: &mut Canvas, kind: Kind, shiny: bool) -> i32 {
        let rom = &*self.rom;
        let p = rom.picture(kind, shiny);
        let side = p.side as i32;
        c.fill(4, HEAD + 4, 64, 60, WHITE);
        c.backed(4 + (64 - side) / 2, HEAD + 4 + 58 - side, &p, false, WHITE);
        let y = HEAD + 6;
        c.text(rom, 74, y, &format!("No.{:03}", kind.number().min(999)), SOFT);
        c.text(rom, 74, y + 12, &rom.form_name(kind).chars().take(10).collect::<String>(), RED);
        let base = rom.base(kind).stats;
        for (i, name) in SHORT.iter().enumerate() {
            let (x, at) = (74 + i as i32 % 2 * 42, y + 26 + i as i32 / 2 * 10);
            // How strong it is by kind, as bars.
            c.text(rom, x, at, name, SOFT);
            c.fill(x + 17, at + 2, 23, 4, [224, 224, 216]);
            c.fill(x + 17, at + 2, (i32::from(base[i]) * 23 / 150).min(23), 4, GREEN);
        }
        HEAD + 72
    }

    fn team(&self, c: &mut Canvas, top: i32, beat: usize) {
        let rom = &*self.rom;
        for (i, m) in self.game.team().iter().enumerate() {
            let y = top + i as i32 * 36;
            let on = i == self.cursor;
            c.frame(rom, 0, y, 20, 4, 0, if on { self.colour() } else { SOFT }, if on { tint(self.colour()) } else { WHITE });
            if m.is_egg() {
                c.text(rom, 30, y + 12, "Egg", INK);
                c.fill(12, y + 11, 9, 10, [236, 226, 190]);
                continue;
            }
            let hop = i32::from(on && beat % 2 == 1);
            c.backed(8, y + 8 - hop, &rom.mini(m.kind(), m.is_shiny(), beat), false, WHITE);
            c.text(rom, 28, y + 7, &m.name(), INK);
            c.text_right(rom, 152, y + 7, &format!("№{}", m.level()), INK);
            let (hp, most) = (i32::from(m.hp()), i32::from(m.stat(0)).max(1));
            let full = (hp * 64 / most).max(i32::from(hp > 0));
            c.fill(28, y + 18, 66, 5, INK);
            c.fill(29, y + 19, 64, 3, WHITE);
            c.fill(29, y + 19, full, 3, if hp * 2 > most { GREEN } else if hp * 5 > most { [222, 160, 24] } else { RED });
            let status = m.status();
            c.text_right(rom, 152, y + 17, &if status.is_empty() { format!("{hp}/{most}") } else { status.into() }, INK);
        }
    }
}

/// What a nature does.
fn flavour(n: u8) -> String {
    let (up, down) = (usize::from(n / 5) + 1, usize::from(n % 5) + 1);
    if up == down { "◀▶ this one changes nothing".into() } else { format!("◀▶ this one:\nmore {}, less {}", STATS[up], STATS[down]) }
}

fn tint(c: Colour) -> Colour {
    c.map(|v| (255 - (255 - u32::from(v)) / 6) as u8)
}

pub fn header(c: &mut Canvas, rom: &Rom, colour: Colour, title: &str, right: &str) {
    c.fill(0, 0, WIDTH as i32, HEAD - 2, colour);
    c.fill(0, HEAD - 2, WIDTH as i32, 1, INK);
    c.text(rom, 8, 14, title, WHITE);
    c.text_right(rom, 152, 14, right, WHITE);
}

pub fn foot(c: &mut Canvas, rom: &Rom, text: &str, ink: Colour) {
    c.frame(rom, 0, FOOT, 20, 7, 0, INK, WHITE);
    for (i, line) in wrap(text, 18).iter().take(4).enumerate() {
        c.text(rom, 8, FOOT + 8 + i as i32 * 10, line, ink);
    }
}

/// A page without a game; without a cartridge to take letters from in the handheld's own.
pub fn sorry(c: &mut Canvas, rom: Option<&Rom>, why: &str) {
    c.fill(0, 0, WIDTH as i32, HEIGHT as i32, PAPER);
    if let Some(rom) = rom {
        header(c, rom, RED, "Bill's PC", "");
        c.wrapped(rom, 8, HEAD + 24, 18, 12, why, INK);
        foot(c, rom, "A: look again\nB: close", INK);
        return;
    }
    c.fill(0, 0, WIDTH as i32, HEAD - 2, RED);
    c.fill(0, HEAD - 2, WIDTH as i32, 1, INK);
    c.plain(8, 14, "Bill's PC", WHITE);
    for (i, line) in wrap(why, 24).iter().enumerate() {
        c.plain(8, HEAD + 40 + i as i32 * 12, line, INK);
    }
    c.plain(8, FOOT + 8, "A  look again", SOFT);
}

fn bar(c: &mut Canvas, y: i32, h: i32, first: usize, room: usize, of: usize, colour: Colour) {
    c.fill(156, y, 2, h, [226, 226, 216]);
    let size = (h * room as i32 / of as i32).max(6);
    let at = (h - size) * first as i32 / (of - room).max(1) as i32;
    c.fill(156, y + at, 2, size, colour);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pk::rom::tests::cartridge;

    /// A sheet of pictures: DG_PC = the file to write (RGBA, 480 wide), DG_KINDS = species numbers.
    #[test]
    fn a_sheet() {
        let (Some(rom), Ok(to)) = (cartridge(), std::env::var("DG_SHEET")) else { return };
        let mut c = Canvas::new(480, 480);
        c.fill(0, 0, 480, 480, PAPER);
        let from: usize = std::env::var("DG_FROM").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
        for (i, &k) in rom.kinds().iter().skip(from).take(56).enumerate() {
            let (x, y) = ((i % 8 * 60) as i32, (i / 8 * 68) as i32);
            c.backed(x + 2, y + 2, &rom.picture(k, false), false, WHITE);
            c.backed(x + 42, y + 50, &rom.mini(k, false, 0), false, WHITE);
        }
        std::fs::write(to, c.px).unwrap();
    }

    /// Every page as a picture, one under the other: DG_PC = the file to write (RGBA, 160 wide). Goes by the
    /// presses of DG_PRESSES, else looks at the main pages.
    #[test]
    fn pages_draw() {
        let (Some(rom), Ok(dump)) = (cartridge(), std::env::var("DG_PK_DUMP")) else { return };
        let read = |end: &str| std::fs::read(format!("{dump}.{end}")).unwrap();
        let game = Game::find(crate::pk::game::Memory { wram: read("wram"), sram: read("sram") }, true).unwrap();
        let mut pc = Pc::new(Arc::new(rom), game, 5);
        pc.near = Some(321.0);
        let mut out = Vec::new();
        let mut c = Canvas::new(WIDTH, HEIGHT);
        let mut shoot = |pc: &Pc, beat| {
            pc.draw(&mut c, beat);
            out.extend_from_slice(&c.px);
        };
        // d down, u up, l left, r right, a accept, b back, x, y; '.' = a picture
        let plan = std::env::var("DG_PRESSES").unwrap_or_else(|_| "dd.uuaaddrrrr.bb.dax.b.dax.b.daxdx.bda.a.dxddrrdddx.b.bbda.rrrrdddd.adrddda.a.".into());
        for ch in plan.chars() {
            let key = match ch {
                'u' => PRESS_UP,
                'd' => PRESS_DOWN,
                'l' => PRESS_LEFT,
                'r' => PRESS_RIGHT,
                'a' => PRESS_ACCEPT,
                'b' => PRESS_BACK,
                'x' => PRESS_FIRST,
                'y' => PRESS_SECOND,
                _ => {
                    shoot(&pc, 0);
                    continue;
                }
            };
            if pc.press(key, false) == Ask::Store && pc.changed().is_some() {
                pc.settled(Ok(()));
            }
        }
        if let Ok(to) = std::env::var("DG_PC") {
            std::fs::write(to, out).unwrap();
        }
    }
}
