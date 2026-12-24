//! The running game's memory, or its saved game: the player's things and the changes to them.

use super::mon::{Mon, NAME, Rules, SIZE};
use super::rom::{FIRST_MAIL, Kind, NUM_HMS, NUM_TMS, Pocket, Rom, decode};

// Work RAM.
const TIMER_RUNS: u16 = 0xce91;
const LINK_MODE: u16 = 0xcec1;
const OPTIONS: u16 = 0xcff1;
/// Where the words are that a beaten player hears.
const LOSS_TEXT: u16 = 0xd049;
const DEX_CACHE: u16 = 0xd170;
const BATTLE_MODE: u16 = 0xd233;
const MAP_STATUS: u16 = 0xd431;
const SCRIPT_RUNS: u16 = 0xd437;
/// The player's data: this much from here is what the game saves.
const DATA: u16 = 0xd478;
const DATA_SIZE: usize = 0xb7b;
const PLAYER_ID: u16 = 0xd478;
const PLAYER_NAME: u16 = 0xd47b;
/// What the game adds to the clock: the weekday (0 = Sunday), hour, minute and second that it was set to.
const START: u16 = 0xd4a9;
/// The clock as the game read it last: days (two bytes, the high one first), hours, minutes, seconds.
const CLOCK: u16 = 0xd4bd;
const STATUS_FLAGS: u16 = 0xd7e3;
const MONEY: u16 = 0xd7e5;
const COINS: u16 = 0xd7ec;
const BADGES: u16 = 0xd7ee;
const MACHINES: u16 = 0xd7f5;
const KEY_ITEMS: u16 = 0xd800;
const APRICORNS: u16 = 0xd9d1;
const CANDIES: u16 = 0xdbc8;
const BATTLE_POINTS: u16 = 0xdc88;
const PARTY: u16 = 0xdcce;
const MONS: u16 = 0xdcd6;
const TRAINERS: u16 = 0xddf6;
const NICKNAMES: u16 = 0xde38;
const CAUGHT: u16 = 0xde7b;
const SEEN: u16 = 0xdead;
/// No wild Pokémon, in `STATUS_FLAGS`.
const NO_WILD: u8 = 1 << 5;
/// In the sixth and seventh byte of `OPTIONS`: the time is shown with 24 hours; the game goes by the cartridge's clock.
const HOURS_24: u8 = 1 << 4;
const BY_CLOCK: u8 = 1 << 3;

// The saved game, in the cartridge's second bank.
const SAVED: usize = 0x2008;
const SAVED_OPTIONS: usize = 0x2000;
const SAVED_MARKS: [(usize, u8); 2] = [(0x2007, 97), (0x2d0f, 127)];
const SAVED_SUM: usize = 0x2d0d;

pub const MAX_MONEY: u32 = 9_999_999;
pub const MAX_COINS: u32 = 50_000;
pub const MAX_POINTS: u32 = 9_999;
pub const STACK: u8 = 99;
pub const TEAM: usize = 6;
const DAY: i64 = 24 * 60 * 60;
pub const WEEK: i64 = 7 * DAY;
/// `LINK_MODE` at the desk where two players battle.
const LINK_BATTLE: u8 = 3;

/// Work RAM (bank n at n * 0x1000) and cartridge RAM (bank n at n * 0x2000), 32 KB each.
#[derive(Clone, PartialEq, Eq)]
pub struct Memory {
    pub wram: Vec<u8>,
    pub sram: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Game {
    pub memory: Memory,
    /// The game is running (its memory is changed), else the saved one is.
    pub live: bool,
}

fn sum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |s, &b| s.wrapping_add(u16::from(b)))
}

/// The bag: where a pocket's list starts and how many kinds it takes.
fn bag(p: Pocket) -> (u16, usize) {
    match p {
        Pocket::Medicine => (0xd8bf, 37),
        Pocket::Balls => (0xd90b, 25),
        Pocket::Berries => (0xd93f, 31),
        Pocket::Items => (0xd827, 75),
    }
}

/// In a battle against another player: no words for the one who loses. The game forgets that there are none, and then shows what it
/// finds in the place of some trainer's from before.
pub fn no_last_words(work: &mut [u8]) {
    let at = |a: u16| usize::from(a) - 0xc000;
    if work[at(LINK_MODE)] == LINK_BATTLE && work[at(BATTLE_MODE)] != 0 {
        work[at(LOSS_TEXT)..][..2].fill(0);
    }
}

impl Game {
    /// The player's game, whatever it is doing. None = there is none yet. `ran`: the cartridge has run
    /// (`Machine::has_run`).
    pub fn any(memory: Memory, ran: bool) -> Option<Self> {
        if memory.wram.len() < 0x8000 || memory.sram.len() < 0x8000 {
            return None;
        }
        let saved = SAVED_MARKS.iter().all(|&(at, v)| memory.sram[at] == v)
            && sum(&memory.sram[SAVED..SAVED + DATA_SIZE]).to_le_bytes() == memory.sram[SAVED_SUM..SAVED_SUM + 2];
        let live = ran && memory.wram[usize::from(TIMER_RUNS) - 0xc000] != 0;
        (live || saved).then_some(Self { memory, live })
    }

    /// Finds the player's game, or says why it can't be changed now.
    pub fn find(memory: Memory, ran: bool) -> Result<Self, &'static str> {
        if memory.sram.len() < 0x8000 {
            return Err("This cartridge has no save to edit.");
        }
        let g = Self::any(memory, ran).ok_or("No game to edit yet. Start one on the Game Boy and save it.")?;
        if g.live {
            if g.get(LINK_MODE) != 0 {
                return Err("Finish the link first.");
            }
            if g.get(BATTLE_MODE) != 0 {
                return Err("You're in a battle. Finish it on the Game Boy first.");
            }
            if g.get(SCRIPT_RUNS) != 0 || g.get(MAP_STATUS) != 2 {
                return Err("The game is busy. Close its menus and texts on the Game Boy first.");
            }
        }
        let team = g.team();
        if team.len() != usize::from(g.get(PARTY)) || !team.iter().all(Mon::is_sane) {
            return Err("The party makes no sense, so nothing is changed.");
        }
        Ok(g)
    }

    fn at(&self, a: u16) -> (bool, usize) {
        let a = usize::from(a);
        let data = usize::from(DATA)..usize::from(DATA) + DATA_SIZE;
        if !self.live && data.contains(&a) {
            return (false, SAVED + a - data.start);
        }
        if !self.live && (usize::from(OPTIONS)..usize::from(OPTIONS) + 7).contains(&a) {
            return (false, SAVED_OPTIONS + a - usize::from(OPTIONS));
        }
        // Bank 0, or bank 1 right after it.
        (true, a - 0xc000)
    }

    fn get(&self, a: u16) -> u8 {
        let (work, i) = self.at(a);
        if work { self.memory.wram[i] } else { self.memory.sram[i] }
    }

    fn set(&mut self, a: u16, v: u8) {
        let (work, i) = self.at(a);
        *(if work { &mut self.memory.wram[i] } else { &mut self.memory.sram[i] }) = v;
    }

    fn take<const N: usize>(&self, a: u16) -> [u8; N] {
        std::array::from_fn(|i| self.get(a + i as u16))
    }

    fn put(&mut self, a: u16, bytes: &[u8]) {
        for (i, &b) in bytes.iter().enumerate() {
            self.set(a + i as u16, b);
        }
    }

    /// Call after changes: the saved game's check sum.
    pub fn seal(&mut self) {
        if !self.live {
            let s = sum(&self.memory.sram[SAVED..SAVED + DATA_SIZE]);
            self.memory.sram[SAVED_SUM..SAVED_SUM + 2].copy_from_slice(&s.to_le_bytes());
        }
    }

    pub fn rules(&self) -> Rules {
        let o: [u8; 2] = self.take(OPTIONS + 5);
        Rules { natures: o[0] & 1 != 0, perfect_dvs: o[0] & 8 != 0, evs: o[1] & 3 != 0 }
    }

    pub fn player(&self) -> String {
        decode(&self.take::<8>(PLAYER_NAME))
    }

    // ---- the time

    /// Does the game go by the cartridge's clock? Else it counts the time itself while it is played (a choice when a game
    /// is started).
    pub fn by_clock(&self) -> bool {
        self.get(OPTIONS + 6) & BY_CLOCK != 0
    }

    pub fn shows_24_hours(&self) -> bool {
        self.get(OPTIONS + 4) & HOURS_24 != 0
    }

    fn start(&self) -> i64 {
        let [day, hour, minute, second] = self.take(START).map(i64::from);
        ((day * 24 + hour) * 60 + minute) * 60 + second
    }

    /// The time in the game: seconds since Sunday, 0:00. `clock`: what the cartridge's clock has counted.
    pub fn time(&self, clock: i64) -> i64 {
        let [high, low, hour, minute, second] = self.take(CLOCK).map(i64::from);
        let own = ((((high & 1) * 256 + low) * 24 + hour) * 60 + minute) * 60 + second;
        (self.start() + if self.by_clock() { clock } else { own }).rem_euclid(WEEK)
    }

    /// Moves the time on by so many seconds, or back, in a game that counts it itself.
    pub fn move_time(&mut self, by: i64) {
        let t = (self.start() + by).rem_euclid(WEEK);
        self.put(START, &[t / DAY, t / 3600 % 24, t / 60 % 60, t % 60].map(|n| n as u8));
        self.seal();
    }

    pub fn player_id(&self) -> u16 {
        u16::from_be_bytes(self.take(PLAYER_ID))
    }

    pub fn badges(&self) -> u32 {
        self.take::<2>(BADGES).iter().map(|b| b.count_ones()).sum()
    }

    fn number<const N: usize>(&self, a: u16) -> u32 {
        self.take::<N>(a).iter().fold(0, |n, &b| n << 8 | u32::from(b))
    }

    fn set_number<const N: usize>(&mut self, a: u16, v: u32) {
        self.put(a, &v.to_be_bytes()[4 - N..]);
    }

    pub fn money(&self) -> u32 {
        self.number::<3>(MONEY)
    }

    pub fn set_money(&mut self, v: u32) {
        self.set_number::<3>(MONEY, v.min(MAX_MONEY));
    }

    pub fn coins(&self) -> u32 {
        self.number::<2>(COINS)
    }

    pub fn set_coins(&mut self, v: u32) {
        self.set_number::<2>(COINS, v.min(MAX_COINS));
    }

    pub fn points(&self) -> u32 {
        self.number::<2>(BATTLE_POINTS)
    }

    pub fn set_points(&mut self, v: u32) {
        self.set_number::<2>(BATTLE_POINTS, v.min(MAX_POINTS));
    }

    pub fn no_wild(&self) -> bool {
        self.get(STATUS_FLAGS) & NO_WILD != 0
    }

    pub fn set_no_wild(&mut self, on: bool) {
        let f = self.get(STATUS_FLAGS) & !NO_WILD;
        self.set(STATUS_FLAGS, f | if on { NO_WILD } else { 0 });
    }

    // ---- the bag

    fn slots(&self, p: Pocket) -> Vec<(u8, u8)> {
        let (at, most) = bag(p);
        let n = usize::from(self.get(at)).min(most) as u16;
        (0..n).map(|i| (self.get(at + 1 + i * 2), self.get(at + 2 + i * 2))).collect()
    }

    /// How many of an item are in the bag.
    pub fn count(&self, rom: &Rom, item: u8) -> u8 {
        let Some(p) = rom.pocket(item) else { return 0 };
        self.slots(p).iter().filter(|s| s.0 == item).fold(0u8, |n, s| n.saturating_add(s.1))
    }

    /// Makes it `n` of an item, 0 = none; false when the pocket is full.
    pub fn set_count(&mut self, rom: &Rom, item: u8, n: u8) -> bool {
        let Some(p) = rom.pocket(item) else { return false };
        let (at, most) = bag(p);
        let mut slots = self.slots(p);
        let place = slots.iter().position(|s| s.0 == item);
        let mut seen = false;
        slots.retain(|s| s.0 != item || !std::mem::replace(&mut seen, true));
        match (place, n.min(STACK)) {
            (Some(i), 0) => _ = slots.remove(i),
            (None, 0) => {}
            (Some(i), n) => slots[i].1 = n,
            (None, _) if slots.len() >= most => return false,
            (None, n) => slots.push((item, n)),
        }
        self.set(at, slots.len() as u8);
        for (i, s) in slots.iter().enumerate() {
            self.put(at + 1 + i as u16 * 2, &[s.0, s.1]);
        }
        self.set(at + 1 + slots.len() as u16 * 2, 0xff);
        true
    }

    pub fn has_machine(&self, i: usize) -> bool {
        self.get(MACHINES + i as u16 / 8) >> (i % 8) & 1 != 0
    }

    pub fn set_machine(&mut self, i: usize, on: bool) {
        assert!(i < NUM_TMS + NUM_HMS);
        let a = MACHINES + i as u16 / 8;
        let v = self.get(a) & !(1 << (i % 8));
        self.set(a, v | u8::from(on) << (i % 8));
    }

    fn key_items(&self) -> Vec<u8> {
        self.take::<39>(KEY_ITEMS).into_iter().take_while(|&k| k != 0).collect()
    }

    pub fn has_key_item(&self, k: u8) -> bool {
        self.key_items().contains(&k)
    }

    pub fn set_key_item(&mut self, k: u8, on: bool) {
        let mut list = self.key_items();
        list.retain(|&i| i != k);
        if on {
            list.push(k);
        }
        list.truncate(38);
        list.resize(39, 0);
        self.put(KEY_ITEMS, &list);
    }

    /// Red, blue, yellow, green, white, black, pink.
    pub fn apricorns(&self, i: u16) -> u8 {
        self.get(APRICORNS + i.min(6))
    }

    pub fn set_apricorns(&mut self, i: u16, n: u8) {
        self.set(APRICORNS + i.min(6), n.min(STACK));
    }

    /// Exp. Candy XS, S, M, L, XL.
    pub fn candies(&self, i: u16) -> u8 {
        self.get(CANDIES + i.min(4))
    }

    pub fn set_candies(&mut self, i: u16, n: u8) {
        self.set(CANDIES + i.min(4), n.min(STACK));
    }

    // ---- the party

    pub fn team(&self) -> Vec<Mon> {
        (0..u16::from(self.get(PARTY)).min(TEAM as u16))
            .map(|i| Mon {
                raw: self.take(MONS + i * SIZE as u16),
                trainer: self.take(TRAINERS + i * NAME as u16),
                nickname: self.take(NICKNAMES + i * NAME as u16),
            })
            .collect()
    }

    pub fn set_mon(&mut self, i: usize, mon: &Mon) {
        if i < TEAM && i < usize::from(self.get(PARTY)) {
            let i = i as u16;
            self.put(MONS + i * SIZE as u16, &mon.raw);
            self.put(TRAINERS + i * NAME as u16, &mon.trainer);
            self.put(NICKNAMES + i * NAME as u16, &mon.nickname);
        }
    }

    /// False when the party is full.
    pub fn add_mon(&mut self, rom: &Rom, mon: &Mon) -> bool {
        let n = usize::from(self.get(PARTY));
        if n >= TEAM {
            return false;
        }
        self.set(PARTY, n as u8 + 1);
        self.set_mon(n, mon);
        self.register(rom, mon.kind());
        true
    }

    pub fn heal(&mut self, rom: &Rom) {
        for (i, mut m) in self.team().into_iter().enumerate() {
            m.heal(rom);
            self.set_mon(i, &m);
        }
    }

    pub fn is_caught(&self, rom: &Rom, kind: Kind) -> bool {
        let i = rom.dex(kind);
        self.get(CAUGHT + i as u16 / 8) >> (i % 8) & 1 != 0
    }

    /// Seen and caught, in the Pokédex.
    pub fn register(&mut self, rom: &Rom, kind: Kind) {
        let i = rom.dex(kind);
        for list in [CAUGHT, SEEN] {
            let a = list + i as u16 / 8;
            let v = self.get(a) | 1 << (i % 8);
            self.set(a, v);
        }
        if self.live {
            self.set(DEX_CACHE, 0);
        }
    }

    pub fn dex_count(&self) -> u32 {
        self.take::<50>(CAUGHT).iter().map(|b| b.count_ones()).sum()
    }
}

/// Letters in the mail bag stay with their Pokémon, so one that carries mail isn't traded.
pub fn holds_mail(mon: &Mon) -> bool {
    mon.item() >= FIRST_MAIL && mon.item() != 0xff
}

#[cfg(test)]
pub mod tests {
    use super::super::mon::Plan;
    use super::super::rom::tests::cartridge;
    use super::*;

    /// An empty game that runs, with nothing but the player's name.
    pub fn blank(live: bool) -> Game {
        let mut g = Game { memory: Memory { wram: vec![0; 0x8000], sram: vec![0; 0x8000] }, live };
        g.memory.wram[usize::from(TIMER_RUNS) - 0xc000] = u8::from(live);
        g.memory.wram[usize::from(MAP_STATUS) - 0xc000] = 2;
        for (at, v) in SAVED_MARKS {
            g.memory.sram[at] = v;
        }
        g.put(PLAYER_NAME, &super::super::rom::encode("Kris", 8));
        g.put(PLAYER_ID, &[0x12, 0x34]);
        for p in [Pocket::Items, Pocket::Medicine, Pocket::Balls, Pocket::Berries] {
            g.set(bag(p).0 + 1, 0xff);
        }
        g.seal();
        g
    }

    impl Game {
        /// Started at `start` (weekday, hour, minute, second), and the clock last read as `clock`.
        pub fn set_time_for_test(&mut self, start: [u8; 4], clock: [u8; 5], by_clock: bool) {
            self.put(START, &start);
            self.put(CLOCK, &clock);
            self.set(OPTIONS + 6, if by_clock { BY_CLOCK } else { 0 });
            self.seal();
        }
    }

    pub fn plan(kind: Kind, level: u8) -> Plan {
        Plan {
            kind,
            level,
            item: 0,
            nickname: None,
            trainer: "Kris".into(),
            id: 0x1234,
            dvs: [0xaa; 3],
            nature: 0,
            ability: 1,
            shiny: false,
            female: false,
            ball: 1,
            happiness: 70,
        }
    }

    #[test]
    fn a_saved_game_is_found_only_with_the_right_sum() {
        let g = blank(false);
        assert!(Game::find(g.memory.clone(), true).is_ok_and(|g| !g.live && g.player() == "Kris"));
        let mut broken = g.memory.clone();
        broken.sram[SAVED + 5] ^= 1;
        assert!(Game::find(broken, true).is_err());
        let mut h = Game::find(g.memory, true).unwrap();
        h.set_money(123_456);
        assert!(Game::find(h.memory.clone(), true).is_err(), "not sealed yet");
        h.seal();
        assert_eq!(Game::find(h.memory, true).unwrap().money(), 123_456);
    }

    #[test]
    fn a_save_that_never_ran_here_is_read_from_the_cartridge() {
        let mut g = blank(false);
        // The core fills the work RAM with noise before the first frame.
        g.memory.wram.fill(0x5a);
        assert!(Game::find(g.memory.clone(), true).is_err());
        assert!(Game::find(g.memory, false).is_ok_and(|g| !g.live && g.player() == "Kris"));
    }

    #[test]
    fn a_running_game_is_left_alone_while_it_is_busy() {
        let mut g = blank(true);
        assert!(Game::find(g.memory.clone(), true).is_ok_and(|g| g.live));
        g.set(BATTLE_MODE, 1);
        assert!(Game::find(g.memory, true).is_err());
    }

    #[test]
    fn a_game_that_counts_the_time_itself_can_be_set() {
        for live in [true, false] {
            let mut g = blank(live);
            // Started on a Tuesday at 21:30:15; since then the game has counted 257 days, 3 hours, 40 minutes and 50 seconds.
            g.put(START, &[2, 21, 30, 15]);
            g.put(CLOCK, &[1, 1, 3, 40, 50]);
            g.seal();
            assert!(!g.by_clock() && !g.shows_24_hours());
            // 257 days are 36 weeks and 5 days, and midnight has passed: Monday, 1:11:05.
            let monday = DAY + 3600 + 11 * 60 + 5;
            assert_eq!([g.time(0), g.time(12_345)], [monday; 2], "whatever the cartridge's clock says");
            g.move_time(-2 * 3600);
            assert_eq!((g.time(0), g.take::<4>(START)), (monday - 2 * 3600, [2, 19, 30, 15]));
            // Past the end of the week.
            g.move_time(-monday);
            assert_eq!(g.time(0), WEEK - 2 * 3600);
            assert!(Game::find(g.memory.clone(), live).is_ok_and(|n| n == g), "the sum is right again");
            // By the cartridge's clock it is that and the start, with what the game read from it last left aside.
            g.set(OPTIONS + 6, BY_CLOCK);
            g.set(OPTIONS + 4, HOURS_24);
            g.put(START, &[6, 23, 59, 59]);
            assert!(g.by_clock() && g.shows_24_hours());
            assert_eq!([g.time(0), g.time(1), g.time(140 * DAY + 61)], [WEEK - 1, 0, 60]);
        }
    }

    #[test]
    fn a_busy_game_still_tells_the_time() {
        let mut g = blank(true);
        g.set(BATTLE_MODE, 1);
        assert!(Game::any(g.memory.clone(), true).is_some_and(|g| g.live) && Game::find(g.memory, true).is_err());
        let empty = Memory { wram: vec![0; 0x8000], sram: vec![0; 0x8000] };
        assert!(Game::any(empty, true).is_none());
        let none = Memory { wram: vec![1; 0x8000], sram: Vec::new() };
        assert!(Game::any(none.clone(), true).is_none() && Game::find(none, true).is_err());
    }

    #[test]
    fn the_bag_takes_and_gives() {
        let Some(rom) = cartridge() else { return };
        for live in [true, false] {
            let mut g = blank(live);
            assert!(g.set_count(&rom, 0x30, 5) && g.set_count(&rom, 0x1a, 9) && g.set_count(&rom, 1, 200));
            assert_eq!((g.count(&rom, 0x30), g.count(&rom, 0x1a), g.count(&rom, 1)), (5, 9, 99));
            assert!(g.set_count(&rom, 0x30, 0));
            assert_eq!((g.count(&rom, 0x30), g.count(&rom, 0x1a)), (0, 9));
            let (at, _) = bag(Pocket::Medicine);
            assert_eq!(g.take::<4>(at), [1, 0x1a, 9, 0xff]);
            g.set_machine(80, true);
            assert!(g.has_machine(80) && !g.has_machine(79));
            g.set_key_item(1, true);
            g.set_key_item(4, true);
            g.set_key_item(1, false);
            assert!(g.has_key_item(4) && !g.has_key_item(1));
        }
    }

    /// Memory of a real game (DG_PK_DUMP + ".wram" and ".sram").
    pub fn real() -> Option<Memory> {
        let base = std::env::var("DG_PK_DUMP").ok()?;
        let read = |e: &str| std::fs::read(format!("{base}.{e}")).unwrap();
        Some(Memory { wram: read("wram"), sram: read("sram") })
    }

    #[test]
    fn a_real_game_reads_and_counts_right() {
        let (Some(rom), Some(memory)) = (cartridge(), real()) else { return };
        let running = Game::find(memory.clone(), true).map_err(str::to_owned).unwrap();
        assert!(running.live);
        let saved = Game::find(memory, false).map_err(str::to_owned).unwrap();
        assert!(!saved.live);
        for g in [&running, &saved] {
            println!(
                "{} id {} ${} coins {} bp {} badges {} dex {} rules {:?}",
                g.player(), g.player_id(), g.money(), g.coins(), g.points(), g.badges(), g.dex_count(), g.rules()
            );
            for m in g.team() {
                let stats: Vec<u16> = (0..6).map(|i| m.stat(i)).collect();
                println!(
                    "  {} ({}) of {} L{} hp {} {:?} dvs {:?} {} {} shiny {} item {} moves {:?} raw {:02x?}",
                    m.name(), rom.name(m.kind()), m.trainer_name(), m.level(), m.hp(), stats, m.dvs(), rom.nature_name(m.nature()),
                    rom.ability_name(rom.base(m.kind()).abilities[usize::from(m.ability()) - 1]), m.is_shiny(), rom.item_name(m.item()),
                    m.moves().map(|v| rom.move_name(v).to_owned()), m.raw
                );
                assert_eq!(stats, m.stats(&rom, g.rules()), "the stats as the game counts them");
                assert_eq!(rom.moves_at(m.kind(), m.level()), m.moves());
                let mut again = m.clone();
                again.set_level(&rom, g.rules(), m.level());
                again.heal(&rom);
                assert_eq!(again, m, "nothing changes when nothing is to be changed");
                assert!(g.is_caught(&rom, m.kind()));
            }
        }
    }

    #[test]
    fn a_new_one_joins_the_party() {
        let Some(rom) = cartridge() else { return };
        let mut g = blank(true);
        for n in 1..=6 {
            assert!(g.add_mon(&rom, &Mon::new(&rom, g.rules(), &plan(Kind::plain(n * 40), 20))));
        }
        assert!(!g.add_mon(&rom, &Mon::new(&rom, g.rules(), &plan(Kind::plain(3), 20))));
        let team = g.team();
        assert!(Game::find(g.memory.clone(), true).is_ok() && team.len() == 6 && g.is_caught(&rom, Kind::plain(240)));
        assert_eq!((team[0].name(), team[0].trainer_name(), team[0].level()), (rom.name(Kind::plain(40)), "Kris".into(), 20));
        assert!(!team[0].needs_healing(&rom) && team[0].hp() > 0);
    }
}
