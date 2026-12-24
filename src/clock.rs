//! The clocks in the cartridges: what time it is in their games, and "Set RTC" in the settings, which makes that the real time. A
//! game works its time out from the cartridge's clock, which goes on in real time. So only that clock is moved and the saved game
//! stays as it is, except in a Polished Crystal game that was started to count by itself.

use std::io::Read;
use std::path::Path;

use crate::app;
use crate::consoles::Console;
use crate::emu::{self, Machine, System};
use crate::keeper::{self, Keeper};
use crate::pk::game::{Game, WEEK};
use crate::pk::rom;

const DAY: i64 = 24 * 60 * 60;
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
/// What there is to say when there's no time to show.
const NOT_STARTED: &str = "start your game first";
const NOT_SAVED: &str = "save in your game first";
const NOT_SET: &str = "the clock wasn't set";
const IS_LINKED: &str = "pull the link cable first";

/// Pokémon Ruby, Sapphire and Emerald, by the start of their code in the cartridge's header.
const ADVANCE_CODE: usize = 0xac;
const ADVANCE: [&[u8]; 3] = [b"AXV", b"AXP", b"BPE"];

/// The time in a game.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Time {
    /// Seconds since Sunday, 0:00, and what they really were at that moment.
    at: i64,
    real: i64,
    /// The game has weekdays, shows 24 hours, and its time goes on while nobody plays.
    weekday: bool,
    hours_24: bool,
    runs: bool,
}

impl Time {
    fn now(&self, real: i64) -> i64 {
        (self.at + if self.runs { real - self.real } else { 0 }).rem_euclid(WEEK)
    }

    /// As the game shows it, when it really is `real` (`keeper::Now::week`).
    pub fn words(&self, real: i64) -> String {
        let t = self.now(real);
        let (day, hour, minute) = (t / DAY, t / 3600 % 24, t / 60 % 60);
        let time = if self.hours_24 { format!("{hour}:{minute:02}") } else { format!("{}:{minute:02} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" }) };
        if self.weekday { format!("{} {time}", DAYS[day as usize]) } else { time }
    }

    /// Is it the real time, but for a minute?
    pub fn is_real(&self, real: i64) -> bool {
        nearest(self.now(real) - real, if self.weekday { WEEK } else { DAY }).abs() < 60
    }
}

/// A cartridge with a clock: its name, and the time in its game or why there is none.
pub struct Found {
    pub name: String,
    pub time: Result<Time, String>,
}

/// So far, or the shorter way round to the same place.
fn nearest(by: i64, round: i64) -> i64 {
    (by + round / 2).rem_euclid(round) - round / 2
}

/// How a game makes its time from the cartridge's clock.
enum Way {
    /// Pokémon Polished Crystal.
    Polished(Game),
    /// The time is what the clock has counted and this together.
    After(i64),
    /// The clocks of Game Boy Advance cartridges know the date. In Pokémon Ruby, Sapphire and Emerald the player sets a clock at
    /// home, and their time of day stays this much behind the cartridge's.
    Behind(Option<i64>),
}

impl Way {
    /// For the cartridge in the machine, or why there is no time in its game.
    fn find(machine: &mut Machine, data: &Path, name: &str, start: &[u8]) -> Result<Self, &'static str> {
        if emu::system_of(name) == Some(System::Gba) {
            if !is_advance(start) {
                return Ok(Self::Behind(None));
            }
            let save = std::fs::read(data.join("saves").join(format!("{name}.sav"))).unwrap_or_default();
            return behind(&save).map(|n| Self::Behind(Some(n))).ok_or(NOT_SAVED);
        }
        let ran = machine.has_run();
        if machine.is(rom::HASH) {
            let game = machine.memory().and_then(|m| Game::any(m, ran));
            return game.map(Self::Polished).ok_or(NOT_STARTED);
        }
        // Where a game doesn't tell what it adds, the count itself is taken for the time since a Sunday.
        let Some(at) = start_time(start) else { return Ok(Self::After(0)) };
        let memory = machine.memory().filter(|_| ran).ok_or(NOT_STARTED)?;
        let set: [u8; 4] = memory.wram.get(at..at + 4).and_then(|s| s.try_into().ok()).ok_or(NOT_STARTED)?;
        let [day, hour, minute, second] = set.map(i64::from);
        // All zero until the player's game is loaded, as on the title screen.
        if set == [0; 4] || day >= 147 || hour >= 24 || minute >= 60 || second >= 60 {
            return Err(NOT_STARTED);
        }
        Ok(Self::After(((day * 24 + hour) * 60 + minute) * 60 + second))
    }

    fn time(&self, machine: &Machine, now: &keeper::Now) -> Option<Time> {
        let count = machine.clock(now.seconds)?;
        let time = Time { at: 0, real: now.week, weekday: true, hours_24: false, runs: true };
        Some(match self {
            Self::Polished(g) => Time { at: g.time(count), hours_24: g.shows_24_hours(), runs: g.by_clock(), ..time },
            Self::After(n) => Time { at: (count + n).rem_euclid(WEEK), ..time },
            Self::Behind(n) => Time { at: (now.week + count - now.seconds - n.unwrap_or(0)).rem_euclid(WEEK), weekday: n.is_none(), ..time },
        })
    }
}

/// Where a second-generation Pokémon game keeps the weekday, hour, minute and second that it adds to the cartridge's clock, in the
/// work RAM. It is read from the piece of the game that does so, at the start of the cartridge: that is the same in Gold, Silver,
/// Crystal and the games made from them, only the places in it are others.
fn start_time(rom: &[u8]) -> Option<usize> {
    // ld c,a; ld a,[start]; add/adc c; sub round; jr nc,+2; add round; ldh [time],a; ccf
    let part = |at: usize, add: u8, round: u8| {
        let c = rom.get(at..at + 14)?;
        let same = c[0] == 0x4f && c[1] == 0xfa && c[4..11] == [add, 0xd6, round, 0x30, 2, 0xc6, round] && c[11] == 0xe0 && c[13] == 0x3f;
        same.then(|| u16::from_le_bytes([c[2], c[3]]))
    };
    // Between two of them the next part of the clock's count is loaded.
    let next = |after: usize, round: u8| (after + 15..after + 18).find_map(|at| Some((part(at, 0x89, round)?, at)));
    let day = |after: usize| {
        (after + 15..after + 18).find_map(|at| {
            let c = rom.get(at..at + 9)?;
            (c[0] == 0x4f && c[1] == 0xfa && c[4] == 0x89 && c[5] == 0xea && c[8] == 0xc9).then(|| u16::from_le_bytes([c[2], c[3]]))
        })
    };
    (0..rom.len()).find_map(|at| {
        let second = part(at, 0x81, 60)?;
        let (minute, at) = next(at, 60)?;
        let (hour, at) = next(at, 24)?;
        let day = day(at)?;
        ((0xd000..0xdffd).contains(&day) && [hour, minute, second] == [day + 1, day + 2, day + 3]).then(|| usize::from(day) - 0xc000)
    })
}

fn is_advance(start: &[u8]) -> bool {
    start.get(ADVANCE_CODE..ADVANCE_CODE + 3).is_some_and(|code| ADVANCE.contains(&code))
}

/// How far the time in a saved game of Pokémon Ruby, Sapphire or Emerald is behind the cartridge's clock.
fn behind(save: &[u8]) -> Option<i64> {
    let word = |s: &[u8], at: usize| u32::from_le_bytes([s[at], s[at + 1], s[at + 2], s[at + 3]]);
    // Its part with the player's options, of the two saved games the one that was saved last.
    let part = save.chunks_exact(0x1000).filter(|s| word(s, 0xff8) == 0x0801_2025 && s[0xff4..0xff6] == [0, 0]).max_by_key(|s| word(s, 0xffc))?;
    let (days, time) = (i64::from(i16::from_le_bytes([part[0x98], part[0x99]])), &part[0x9a..0x9d]);
    let [hour, minute, second] = [time[0], time[1], time[2]].map(i64::from);
    (hour < 24 && minute < 60 && second < 60).then_some(((days * 24 + hour) * 60 + minute) * 60 + second)
}

/// The start of a cartridge, where its header is and what `start_time` looks for.
fn start_of(rom: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    let _ = std::fs::File::open(rom).and_then(|f| f.take(0x4000).read_to_end(&mut bytes));
    bytes
}

/// The time in the game on a cartridge, once its clock is set to the real time if `set`. None = it has no clock.
fn look(keeper: &mut Keeper, machine: &mut Machine, data: &Path, name: &str, set: bool) -> Option<Result<Time, String>> {
    let start = start_of(&data.join("roms").join(name));
    // Whether a Game Boy Advance cartridge has one only shows when it's in the machine; of these it is known.
    let sure = match emu::system_of(name)? {
        System::Gb if matches!(start.get(0x147), Some(0x0f | 0x10)) => true,
        System::Gba => is_advance(&start),
        _ => return None,
    };
    let kept = [("saves", "sav"), ("saves", "clock"), ("states", "state")];
    if !kept.iter().any(|(folder, end)| data.join(folder).join(format!("{name}.{end}")).is_file()) {
        return sure.then(|| Err(NOT_STARTED.to_owned()));
    }
    if machine.is_linked() {
        return sure.then(|| Err(IS_LINKED.to_owned()));
    }
    if let Err(why) = machine.load(name, true) {
        return sure.then_some(Err(why));
    }
    let mut time = read(machine, data, name, &start);
    if set && let Some(Ok((way, now))) = time {
        time = match put(way, &now, keeper, machine, name) {
            Ok(()) => read(machine, data, name, &start),
            Err(why) => Some(Err(why)),
        };
    }
    let result = time.map(|t| t.and_then(|(way, now)| way.time(machine, &now).filter(|t| !set || t.is_real(now.week)).ok_or_else(|| NOT_SET.to_owned())));
    machine.unload();
    result
}

fn read(machine: &mut Machine, data: &Path, name: &str, start: &[u8]) -> Option<Result<(Way, keeper::Now), String>> {
    let now = keeper::now();
    machine.clock(now.seconds)?;
    Some(Way::find(machine, data, name, start).map(|way| (way, now)).map_err(str::to_owned))
}

/// Makes the time in the game in the machine the real one.
fn put(way: Way, now: &keeper::Now, keeper: &mut Keeper, machine: &mut Machine, name: &str) -> Result<(), String> {
    let count = machine.clock(now.seconds).unwrap_or_default();
    let time = way.time(machine, now).map_or(now.week, |t| t.at);
    // The shorter way there: a game takes note of every day that passes.
    let by = nearest(now.week - time, WEEK);
    match way {
        Way::Polished(mut game) if !game.by_clock() => {
            let before = game.memory.clone();
            game.move_time(by);
            machine.unload();
            keeper.store(machine, &before, &game.memory, "Set the clock")?;
            machine.load(name, true)?;
        }
        Way::Polished(_) | Way::After(_) => machine.move_clock(by, now.seconds),
        // The cartridge's date stays the real one, give or take half a day.
        Way::Behind(n) => machine.move_clock(now.seconds + nearest(n.unwrap_or(0), DAY) - count, now.seconds),
    }
    Ok(())
}

/// The cartridges that have a clock, of one console or of all, and the time in their games; with `set` their clocks are set to
/// the real time first. No cartridge may be in the machine.
pub fn go(keeper: &mut Keeper, machine: &mut Machine, data: &Path, console: Option<Console>, set: bool) -> Vec<Found> {
    let mut names = app::scan(&data.join("roms"));
    names.retain(|n| console.is_none() || Console::of(n) == console);
    names.iter().filter_map(|n| Some(Found { name: app::pretty(n), time: look(keeper, machine, data, n, set)? })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu::tests::{advance_cartridge, alone, clock_cartridge, folder, shown};
    use crate::pk::game::tests::blank;
    use crate::pk::rom::tests::cartridge_file;

    /// As the second-generation games work out the time, with the start at these places in the work RAM (day, hour, minute,
    /// second).
    fn fix_time(places: [u16; 4]) -> Vec<u8> {
        let mut code = Vec::new();
        for (place, add, round) in [(places[3], 0x81, 60), (places[2], 0x89, 60), (places[1], 0x89, 24)] {
            let [low, high] = place.to_le_bytes();
            code.extend([0xf0, 0x90, 0x4f, 0xfa, low, high, add, 0xd6, round, 0x30, 2, 0xc6, round, 0xe0, 0x96, 0x3f]);
        }
        let [low, high] = places[0].to_le_bytes();
        code.extend([0xf0, 0x90, 0x4f, 0xfa, low, high, 0x89, 0xea, 0xcb, 0xd4, 0xc9]);
        code
    }

    #[test]
    fn the_start_of_a_games_time_is_found_in_the_cartridge() {
        let rom = |code: &[u8]| [&[0x4f; 0x500][..], code, &[0; 0x100]].concat();
        let code = fix_time([0xd4b6, 0xd4b7, 0xd4b8, 0xd4b9]);
        assert_eq!(start_time(&rom(&code)), Some(0x14b6));
        // Other games, and the same piece with something else in it.
        assert_eq!(start_time(&rom(&[])), None);
        assert_eq!(start_time(&code[..code.len() - 1]), None);
        assert_eq!(start_time(&rom(&fix_time([0xd4b6, 0xd4b7, 0xd4b9, 0xd4b8]))), None);
        assert_eq!(start_time(&rom(&fix_time([0x94b6, 0x94b7, 0x94b8, 0x94b9]))), None);
        for i in [2, 6, 8, 9, 22, 40, 43, 50, 54, 58] {
            let mut other = code.clone();
            other[i] ^= 0x10;
            assert_eq!(start_time(&rom(&other)), None, "{i}");
        }
        // The real one keeps it where `Game` reads it.
        if let Some(file) = cartridge_file() {
            assert_eq!(start_time(&start_of(&file)), Some(0x14a9));
        }
    }

    #[test]
    fn times_read_as_the_games_show_them() {
        let at = |day: i64, hour: i64, minute: i64| ((day * 24 + hour) * 60 + minute) * 60 + 30;
        let time = |at, hours_24| Time { at, real: at, weekday: true, hours_24, runs: true };
        for (t, short, long) in [
            (at(0, 0, 5), "Sun 12:05 AM", "Sun 0:05"),
            (at(1, 9, 59), "Mon 9:59 AM", "Mon 9:59"),
            (at(3, 12, 0), "Wed 12:00 PM", "Wed 12:00"),
            (at(6, 23, 7), "Sat 11:07 PM", "Sat 23:07"),
        ] {
            assert_eq!((time(t, false).words(t).as_str(), time(t, true).words(t).as_str()), (short, long));
        }
        // It goes on, over the end of the week too; one that only counts while it is played doesn't.
        let late = time(at(6, 23, 7), false);
        assert_eq!(late.words(at(0, 1, 7)), "Sun 1:07 AM");
        assert_eq!(Time { runs: false, ..late }.words(at(0, 1, 7)), "Sat 11:07 PM");
        assert_eq!(Time { weekday: false, ..late }.words(late.real), "11:07 PM");
        // The real time, but for a minute; where no weekday counts, of whatever day.
        let real = at(0, 0, 0);
        let off = |by: i64, weekday| Time { at: (real + by).rem_euclid(WEEK), real, weekday, hours_24: false, runs: true }.is_real(real + 600);
        assert_eq!([0, 59, -59, 60, -60, DAY].map(|by| off(by, true)), [true, true, true, false, false, false]);
        assert_eq!([0, -59, 60, DAY, 3 * DAY + 20, DAY / 2].map(|by| off(by, false)), [true, true, false, true, true, false]);
    }

    /// A saved game as Pokémon Ruby, Sapphire and Emerald keep it: the first of its parts twice, `newer` last.
    fn advance_save(older: [i64; 4], newer: [i64; 4]) -> Vec<u8> {
        let mut save = vec![0xff; 0x20000];
        for (part, count, [days, hour, minute, second]) in [(9, 41u32, older), (14 + 3, 42, newer)] {
            let s = &mut save[part * 0x1000..][..0x1000];
            s.fill(0);
            s[0x98..0x9a].copy_from_slice(&(days as i16).to_le_bytes());
            s[0x9a..0x9d].copy_from_slice(&[hour, minute, second].map(|n| n as u8));
            s[0xff8..0xffc].copy_from_slice(&0x0801_2025u32.to_le_bytes());
            s[0xffc..].copy_from_slice(&count.to_le_bytes());
            // Another part of the same game.
            let s = &mut save[(part + 1) * 0x1000..][..0x1000];
            s.fill(7);
            s[0xff4..0xff6].copy_from_slice(&[1, 0]);
            s[0xff8..0xffc].copy_from_slice(&0x0801_2025u32.to_le_bytes());
            s[0xffc..].copy_from_slice(&(count + 1).to_le_bytes());
        }
        save
    }

    #[test]
    fn the_newer_saved_game_counts() {
        let save = advance_save([1, 2, 3, 4], [9000, 20, 30, 40]);
        assert_eq!(behind(&save), Some(((9000 * 24 + 20) * 60 + 30) * 60 + 40));
        assert_eq!(behind(&advance_save([1, 2, 3, 4], [-1, 23, 0, 0])), Some(-3600));
        assert_eq!(behind(&advance_save([1, 2, 3, 4], [0, 24, 0, 0])), None);
        assert!(behind(&vec![0xff; 0x20000]).is_none() && behind(&[]).is_none());
    }

    /// What `go` found, as words.
    fn words(found: &[Found]) -> Vec<String> {
        let real = keeper::now().week;
        let say = |t: &Time| if t.is_real(real) { "real".to_owned() } else { t.words(real) };
        found.iter().map(|f| format!("{}: {}", f.name, f.time.as_ref().map_or_else(Clone::clone, say))).collect()
    }

    /// A second-generation game, a game with a clock that nothing is known about, one without a state, one without a clock, and
    /// a Game Boy Advance one: looked at, set, looked at again.
    #[test]
    fn all_clocks_are_set_at_once() {
        const START: usize = 0x1500;
        let data = folder("go");
        for d in ["GBC", "GBA"] {
            std::fs::create_dir_all(data.join("roms").join(d)).unwrap();
        }
        let roms = data.join("roms");
        let plain = clock_cartridge();
        let mut second = plain.clone();
        let code = fix_time([0xd500, 0xd501, 0xd502, 0xd503]);
        assert!(second[0x3000..0x3000 + code.len()].iter().all(|b| *b == second[0x3000]), "nothing of the demo's there");
        second[0x3000..0x3000 + code.len()].copy_from_slice(&code);
        for (name, rom) in [("GBC/Gold.gbc", &second), ("GBC/New.gbc", &second), ("GBC/Other.gbc", &plain), ("GBA/Emerald.gba", &advance_cartridge())] {
            std::fs::write(roms.join(name), rom).unwrap();
        }
        std::fs::copy("tests/demo.gbc", roms.join("GBC/Demo.gbc")).unwrap();

        let _one = alone();
        let mut m = Machine::silent(data.clone());
        let mut k = Keeper::new(data.clone());
        // Nothing has been played yet: no cartridge is touched.
        assert_eq!(words(&go(&mut k, &mut m, &data, None, true)), ["Emerald: start your game first", "Gold: start your game first", "New: start your game first", "Other: start your game first"]);
        assert!(["saves", "states"].iter().all(|d| std::fs::read_dir(data.join(d)).unwrap().next().is_none()));

        let now = keeper::now();
        // Gold: started on a Friday, and the clock has run for 9 days, 1 hour and 30 minutes since. New: still on its title screen.
        for (name, start) in [("GBC/Gold.gbc", [5, 18, 45, 10]), ("GBC/New.gbc", [0; 4]), ("GBC/Other.gbc", [0; 4])] {
            m.load(name, false).unwrap();
            m.move_clock(9 * DAY + 5400, now.seconds);
            m.frames(0, 5);
            let was = m.memory().unwrap();
            let mut to = was.clone();
            to.wram[START..START + 4].copy_from_slice(&start);
            assert!(m.change(&was, &to));
            m.store().unwrap();
            m.unload();
        }
        // Emerald: its player set the clock at home to 17 minutes and 3 hours behind the cartridge's.
        std::fs::create_dir_all(data.join("saves/GBA")).unwrap();
        std::fs::write(data.join("saves/GBA/Emerald.gba.sav"), advance_save([0; 4], [9000, 3, 17, 0])).unwrap();

        let looked = go(&mut k, &mut m, &data, Some(Console::Gbc), false);
        let gold = looked[0].time.as_ref().ok().unwrap();
        // Friday 18:45:10 and 9 days, 1:30 later: Sunday, 20:15:10.
        assert_eq!(gold.words(now.week), "Sun 8:15 PM");
        assert_eq!(looked[1].time, Err(NOT_STARTED.to_owned()));
        assert_eq!(looked[2].time.as_ref().unwrap().words(now.week), "Tue 1:30 AM");
        assert_eq!(looked.len(), 3);
        let advance = go(&mut k, &mut m, &data, Some(Console::Gba), false);
        let behind = (now.week - advance[0].time.as_ref().unwrap().at).rem_euclid(DAY);
        assert!((behind - (3 * 3600 + 17 * 60)).abs() < 3, "{behind}");

        let set = go(&mut k, &mut m, &data, None, true);
        assert_eq!(words(&set), ["Emerald: real", "Gold: real", "New: start your game first", "Other: real"]);
        assert!(!m.is_loaded());
        // It stays so, and the cartridges themselves say it.
        assert_eq!(words(&go(&mut k, &mut m, &data, None, false)), words(&set));
        m.load("GBC/Gold.gbc", true).unwrap();
        let read = {
            m.frames(0, 30);
            m.memory().unwrap().wram[..4].iter().map(|b| i64::from(*b)).collect::<Vec<_>>()
        };
        let clock = ((read[3] * 24 + read[2]) * 60 + read[1]) * 60 + read[0];
        let game = (clock + ((5 * 24 + 18) * 60 + 45) * 60 + 10).rem_euclid(WEEK);
        assert!(nearest(game - keeper::now().week, WEEK).abs() < 5, "{read:?}");
        m.unload();
        m.load("GBA/Emerald.gba", false).unwrap();
        let [.., hour, minute, second] = shown(&m.frames(0, 10));
        let game = (hour * 60 + minute) * 60 + second - (3 * 3600 + 17 * 60);
        assert!(nearest(game - keeper::now().week, DAY).abs() < 5, "{hour}:{minute}:{second}");
        m.unload();
        // The saved games are what they were.
        assert_eq!(std::fs::read(data.join("saves/GBA/Emerald.gba.sav")).unwrap()[..0x20000], advance_save([0; 4], [9000, 3, 17, 0])[..]);
        std::fs::remove_dir_all(data).unwrap();
    }

    /// The real Polished Crystal (DG_PK_ROM) with a made-up saved game: one that goes by the cartridge's clock, and one that
    /// counts the time itself.
    #[test]
    fn polished_crystal_is_set_either_way() {
        let Some(rom) = cartridge_file() else { return };
        let data = folder("polished");
        std::fs::copy(rom, data.join("roms/Polished.gbc")).unwrap();
        std::fs::write(data.join("last"), "Polished.gbc").unwrap();
        let _one = alone();
        let mut m = Machine::silent(data.clone());
        let save = data.join("saves/Polished.gbc.sav");
        m.load("Polished.gbc", false).unwrap();
        assert!(m.is(rom::HASH));
        m.unload();
        for by_clock in [true, false] {
            let mut k = Keeper::new(data.clone());
            let mut game = blank(false);
            game.set_time_for_test([4, 7, 20, 30], [0, 2, 3, 4, 5], by_clock);
            std::fs::write(&save, &game.memory.sram).unwrap();
            let _ = std::fs::remove_file(data.join("saves/Polished.gbc.clock"));
            let before = go(&mut k, &mut m, &data, None, false);
            let week = keeper::now().week;
            // Thursday, 7:20:30, and what the clock has counted: nothing yet; or 2 days, 3:04:05.
            assert_eq!(before[0].time.as_ref().unwrap().words(week), if by_clock { "Thu 7:20 AM" } else { "Sat 10:24 AM" });
            assert_eq!(words(&go(&mut k, &mut m, &data, None, true)), ["Polished: real"]);
            assert_eq!(words(&go(&mut k, &mut m, &data, Some(Console::Gbc), false)), ["Polished: real"]);
            // The saved game is only changed where the time stands in it, and that can be taken back.
            let same = std::fs::read(&save).unwrap()[..0x8000] == game.memory.sram[..];
            assert_eq!((same, k.last()), if by_clock { (true, None) } else { (false, Some("Set the clock")) });
            if !by_clock {
                k.undo(&mut m).unwrap();
                assert!(std::fs::read(&save).unwrap()[..0x8000] == game.memory.sram[..]);
                assert_eq!(std::fs::read_dir(data.join("backups")).unwrap().count(), 1);
            }
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    /// The clocks of the cartridges in DG_DATA (a copy of a data folder), set if DG_SET.
    #[test]
    #[ignore]
    fn all_of_a_folder() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let data = std::path::PathBuf::from(env("DG_DATA"));
        let _one = alone();
        let (mut m, mut k) = (Machine::silent(data.clone()), Keeper::new(data.clone()));
        let start = std::time::Instant::now();
        let real = keeper::now().week;
        for f in go(&mut k, &mut m, &data, None, !env("DG_SET").is_empty()) {
            println!("{}: {}", f.name, f.time.map_or_else(|e| e, |t| format!("{} (real: {})", t.words(real), t.is_real(real))));
        }
        println!("in {:?}", start.elapsed());
    }
}
