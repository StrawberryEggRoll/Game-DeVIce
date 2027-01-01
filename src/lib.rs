//! Game DeVIce for PengVIn: the character takes out a Game Boy Color and you play your own cartridges on it.
//!
//! Port of Bentley734/Digamma-PC (GPL-3.0-or-later): its emulator cores are compiled as they are; the
//! Windows/VODKA phone front end is replaced by this native PengVIn mod.
//!
//! The handheld is an app on the in-game phone (PengVIn's phone API, ABI 1.7). While it is open the phone in
//! the character's hand is a Game Boy Color (`phoneswap`, `skin`, `body`, `art`), the game runs on its glass
//! (`glass`, `screen`, `glow`), both hands hold it and press its buttons (`grip`) and the camera looks at it
//! (`zoom`). In the pause menu, where there is no phone, a painted one takes its place (`model`).
//!
//! It has the buttons of the console whose cartridge is in (`body::Pad`): X and Y, and L and R on the back, only
//! where that had them.
//!
//! The settings are in PengVIn's list of mods. Each console has a page of its own there (`page`), whose settings count only for
//! its cartridges (`consoles`). The clocks in cartridges go on in real time, and "Set RTC" sets them (`clock`).
//!
//! Over the internet a Game Boy can be linked with another player's: `cable` puts the link cable in when both are there, `link` is what
//! goes on between the two ports, and on `rooms`, its page in the settings, the two players find each other.
//!
//! For Pokémon Polished Crystal (`pk`) there are two extras: Bill's PC, a save editor on the phone (`bill`,
//! `pc`), and the Pokémon Center at every ATM (`atm`, `atms`, `center`). Both change the game through `keeper`,
//! and neither is there until "Pokemon extras" is switched on in the settings.
//!
//! Open: F6 or the phone's "Game Boy Color" tile. Put away: F6 or both triggers. In the game: right stick
//! click, M or Esc = handheld menu, left stick click or G = next zoom step, right stick up / down or Page Up /
//! Page Down = zoom, right trigger or Tab = fast forward.

mod app;
mod art;
mod atm;
mod atms;
#[cfg(test)]
mod bench;
#[cfg(test)]
mod speaker;
mod steady;
mod bare;
mod bill;
mod body;
mod brought;
mod cable;
mod card;
mod center;
mod clock;
mod consoles;
mod cover;
mod emu;
mod filter;
mod font;
mod gfx;
mod glass;
mod glow;
mod grip;
mod hand;
mod icon;
mod keeper;
mod keys;
mod link;
mod model;
mod moved;
mod page;
mod pc;
mod phoneswap;
mod pk;
mod port;
mod rooms;
mod screen;
mod skin;
mod vise;
mod zoom;

use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use pengvin_mod::actions::{ActionId, KeyChord, PadChord};
use pengvin_mod::config::ConfigId;
use pengvin_mod::input as inp;
use pengvin_mod::overlay::Overlay;
use pengvin_mod::{Host, LogLevel, NativeMod, declare_mod};

use app::{App, Screen};
use body::Pad;
use consoles::{Console, Kind, SETTINGS, Values};

// Title 1.0.2.1 natives (hashes from VISE's catalog).
const PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const IS_ENTITY_DEAD: u64 = 0x18AF_B445_82A4_E077;
const GET_ENTITY_MODEL: u64 = 0x6DEF_2C9A_2589_560C;
/// ENTITY::_GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND and _LEFT_HAND (where the phone is on a motorbike).
const IN_HAND: [u64; 2] = [0x562E_4C2A_72A2_0A2F, 0xECDA_45FE_2912_BC38];
const DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const IS_ENTITY_VISIBLE: u64 = 0x805B_FB35_0036_9134;
const SET_ENTITY_VISIBLE: u64 = 0x37B2_7ED0_E86B_4B03;
const IS_PED_RAGDOLL: u64 = 0xA7E3_A4AA_B81B_1688;
const IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
const PHONE_MODEL_FOR_PED: u64 = 0xC9C4_698B_3094_82AE; // MOBILE::_GET_MOBILE_PHONE_MODEL_FOR_PED
const PED_HAS_USE_SCENARIO_TASK: u64 = 0x3786_3328_D6A1_C331;
const GET_IS_TASK_ACTIVE: u64 = 0x3855_BEAA_4F89_FCCE;
const GET_ENTITY_HEALTH: u64 = 0x158C_3F08_7DC9_7878;
/// The task of a character on foot whom the player moves. It isn't there while the title moves it (build 1.0.2.1).
const ON_FOOT: u64 = 14;
const CLEAR_PED_TASKS: u64 = 0xE950_0D32_1E10_C3ED;
/// The title's pause byte (build 1.0.2.1): 0 running, else pause menu / phone / loading.
const GAME_PAUSED: usize = 0x0744_6278;
/// How many ticks after take-out the phone's model may take to turn up.
const SWAP_TICKS: u32 = 900;
/// How long the look at the handheld waits for the game's own camera to jump to it, or away from it.
const CUT: Duration = Duration::from_millis(600);
/// How long the buttons that put the handheld away are held.
const CLOSE_HOLD: Duration = Duration::from_millis(200);
/// How often the character's health is looked at.
const HEALTH: Duration = Duration::from_millis(1500);
/// How long its screen is dark before the phone gets its own back.
const DARK: Duration = Duration::from_millis(70);

struct Shared {
    host: Host,
    app: Mutex<App>,
    quit: AtomicBool,
    keys: AtomicU16,
    /// Which buttons the handheld has (place in `Pad::ALL`): those of the console whose cartridge is in.
    pad: AtomicUsize,
    /// The settings, and those of the console whose cartridge is in, ready to use (`apply`).
    values: Mutex<Values>,
    shell: AtomicU32,
    filter: AtomicU32,
    /// The screen's brightness (f32 bits), 1 = as it should be.
    bright: AtomicU32,
    volume: AtomicU32,
    /// The zoom it opens with (0 = the last one used), and which buttons put it away (`keys::AWAY`).
    opens: AtomicU32,
    away: AtomicU32,
    /// A console's page in the settings, how far the mouse was moved for it, and "Set RTC" in the main ones: wanted for all
    /// cartridges.
    page: Mutex<page::Page>,
    moved: AtomicU32,
    /// The link cable's page there.
    rooms: Mutex<rooms::Page>,
    set_clocks: AtomicBool,
    /// How close the view is (f32 bits).
    zoom: AtomicU32,
    /// Buttons for zoom and the handheld's menu; players can rebind them.
    chords: OnceLock<[ActionId; 2]>,
    /// The handheld is out in the pause menu, i.e. drawn flat over it.
    flat: AtomicBool,
    /// The app on the phone; None when this PengVIn has none.
    hand: OnceLock<Arc<hand::Hand>>,
    /// The handheld is switched on: it is out and not being put away.
    lit: AtomicBool,
    /// Hides the phone turning into the Game Boy and back.
    cover: cover::Cover,
    /// "Pokemon extras" in the settings: the save editor's app and the Pokémon Centers, with the way there.
    extras: AtomicBool,
    bill: Arc<bill::Bill>,
    map: atms::Map,
    /// Which of the game's controls are blocked (`inp::BLOCK_…`): while the handheld is out or the Pokémon
    /// Center open, and after that until all buttons are let go.
    block: AtomicU32,
}

/// `Shared::chords`.
const ZOOM_STEP: usize = 0;
const OPEN_MENU: usize = 1;
/// Where the last zoom is kept between sessions, and the consoles' own settings.
const ZOOM_FILE: &str = "zoom";
/// The same for the painted handheld over the pause menu.
const FLAT_ZOOM_FILE: &str = "zoom-pause";
const CONSOLES_FILE: &str = "consoles";
/// The link cable and "Set RTC" in the main settings.
const CABLE_ABOUT: &str = "Trade and battle with another player over the internet: a link cable between your Game Boy and theirs. One of you opens a room here, the other one enters its code.";
const SET_RTC_ABOUT: &str = "Sets the clocks in all your cartridges to the real weekday and time, for games like Pokemon Crystal that have day and night. They keep running, also while the game is off.";
/// The switch for what only one cartridge has.
const EXTRAS: &str = "Pokemon extras";
const EXTRAS_ABOUT: &str = "On:\n\u{b7} Bill's PC on the phone: edit your saved game\n\u{b7} A Pokemon Center at every ATM: heal and trade\n\nOff:\n\u{b7} Just the Game Boy\n\nOnly works with Pokemon Polished Crystal 3.2.3.";
/// Everything of the game's controls.
const ALL: u32 = inp::BLOCK_KEYBOARD | inp::BLOCK_ALL_PAD | inp::BLOCK_MOUSE;

impl Shared {
    /// Are the buttons (or key) of one of `chords` down, in whatever order they were pressed?
    fn chord(&self, which: usize, pad: &inp::Pad) -> bool {
        let Some((key, buttons)) = self.chords.get().and_then(|c| self.host.actions_ext().get_binding(c[which])) else { return false };
        let input = self.host.input();
        let modifiers = [(inp::MOD_CTRL, inp::VK_CONTROL), (inp::MOD_SHIFT, inp::VK_SHIFT), (inp::MOD_ALT, inp::VK_MENU)];
        (buttons.buttons != 0 && pad.buttons & buttons.buttons == buttons.buttons)
            || (key.vk != 0
                && input.is_key_down(key.vk)
                && modifiers.iter().all(|&(bit, vk)| key.modifiers & bit == 0 || input.is_key_down(vk)))
    }

    fn app(&self) -> MutexGuard<'_, App> {
        self.app.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn values(&self) -> MutexGuard<'_, Values> {
        self.values.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn page(&self) -> MutexGuard<'_, page::Page> {
        self.page.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn rooms(&self) -> MutexGuard<'_, rooms::Page> {
        self.rooms.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Is one of the mod's own pages in the settings open?
    fn paged(&self) -> bool {
        self.page().is_open() || self.rooms().is_open()
    }

    /// Puts the settings to work that count with the cartridge that is in.
    fn apply(&self) {
        let now: [f64; consoles::COUNT] = {
            let v = self.values();
            std::array::from_fn(|i| v.now(i))
        };
        for (place, i) in [(&self.shell, consoles::SHELL), (&self.filter, consoles::FILTER), (&self.opens, consoles::OPENS), (&self.away, consoles::AWAY)] {
            place.store(now[i] as u32, Ordering::Relaxed);
        }
        self.bright.store((now[consoles::BRIGHT] as f32).to_bits(), Ordering::Relaxed);
        let volume = now[consoles::VOLUME] as f32;
        if self.volume.swap(volume.to_bits(), Ordering::Relaxed) != volume.to_bits() {
            emu::set_volume(volume);
        }
    }

    /// The settings' turn on the emulator thread, which has the cartridges: a console's page gets what is pressed, and the clocks
    /// are set. The handheld is away. So far the mouse was `moved`.
    fn settings(&self, keeper: &mut keeper::Keeper, machine: &mut emu::Machine, raw: Option<&keys::Raw>, moved: u32) {
        let data = || self.app().data.clone();
        if self.set_clocks.swap(false, Ordering::Relaxed) {
            let found = clock::go(keeper, machine, &data(), None, true);
            self.note(&found);
            self.page().tell(found, self.paused());
        }
        let mut page = self.page();
        if !page.is_open() {
            if let Some(raw) = raw {
                page.used(raw);
            }
            return;
        }
        let ask = page.turn(raw, keys::pointer(&self.host), moved, self.paused(), &mut self.values());
        let (open, pointer) = (page.is_open(), page.pointer());
        drop(page);
        if let Some(shows) = pointer {
            self.host.input().set_cursor_visible(shows);
        }
        self.apply();
        if !open {
            self.values().keep();
        }
        let (console, set) = match ask {
            None => return,
            Some(page::Ask::Look(c)) => (c, false),
            Some(page::Ask::Set(c)) => (c, true),
        };
        let found = clock::go(keeper, machine, &data(), Some(console), set);
        if set {
            self.note(&found);
        }
        self.page().found(console, found);
    }

    /// The same for the link cable's page.
    fn cable(&self, cable: &mut cable::Cable, machine: &mut emu::Machine, raw: Option<&keys::Raw>, moved: u32) {
        let mut page = self.rooms();
        if !page.is_open() {
            if let Some(raw) = raw {
                page.used(raw);
            }
            return;
        }
        let letters = if page.writes() && raw.is_some() { keys::letters(&self.host) } else { 0 };
        let ask = page.turn(raw, letters, keys::pointer(&self.host), moved, self.paused());
        let pointer = page.pointer();
        drop(page);
        if let Some(shows) = pointer {
            self.host.input().set_cursor_visible(shows);
        }
        match ask {
            None => {}
            Some(rooms::Ask::Open { hidden }) => cable.open(machine, hidden),
            Some(rooms::Ask::Enter { code, hidden }) => cable.enter(machine, &code, hidden),
            Some(rooms::Ask::Leave) => cable.leave(machine),
            Some(rooms::Ask::Agree) => cable.agree(machine),
        }
    }

    /// Writes down what time it is now in the games whose clocks were set.
    fn note(&self, found: &[clock::Found]) {
        let real = keeper::now().week;
        for f in found {
            let said = f.time.as_ref().map_or_else(Clone::clone, |t| format!("now {}", t.words(real)));
            self.host.log(LogLevel::Info, &format!("clock of {}: {said}", f.name));
        }
    }

    fn hand(&self) -> Option<&hand::Hand> {
        self.hand.get().map(Arc::as_ref)
    }

    fn pad(&self) -> Pad {
        Pad::ALL[self.pad.load(Ordering::Relaxed)]
    }

    /// The phone app opened or closed (script thread).
    fn handheld(&self, out: bool) -> bool {
        let mut a = self.app();
        let was = a.out;
        if out {
            a.from_pause = false;
        }
        a.out = out;
        if self.hand().is_some_and(hand::Hand::is_seen) && (out || self.hand().is_some_and(hand::Hand::is_phone)) {
            self.cover.fall();
        }
        was
    }

    /// The pause menu or loading; also while the phone is up.
    fn paused(&self) -> bool {
        let base = self.host.title_base();
        let mut b = [0u8; 1];
        base != 0 && self.host.memory().read(base + GAME_PAUSED, &mut b) && b[0] != 0
    }

    fn block_game(&self) {
        let what = self.block.load(Ordering::Relaxed);
        if what != 0 {
            self.host.input().block_title(what);
        }
    }
}

/// Starts the link cable's program, which lies next to this library, with the internet that PengVIn gives it.
fn cable_program(host: Host) -> cable::Starter {
    Box::new(move |socket| {
        let program = Path::new(host.mod_dir()).join("cable");
        // Not everything that unpacks a zip keeps that it is one.
        let _ = std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755));
        let [program, socket] = [&program, socket].map(|p| p.to_str().unwrap_or_default());
        let run = host.programs().start(&[program, socket], None, 0, true)?;
        // It would end if nobody took what it says.
        for out in [run.output, run.errors] {
            std::thread::Builder::new().name("game-device-log".into()).spawn(move || {
                BufReader::new(out).lines().map_while(Result::ok).for_each(|l| host.log(LogLevel::Warn, &format!("link cable: {l}")));
            })?;
        }
        Ok(())
    })
}

fn emulate(shared: &Shared, mut machine: emu::Machine) {
    let mut was_out = false;
    let mut console = None;
    let mut prev = 0u16;
    let mut menu_was = false;
    let mut again = keys::Again::default();
    // Buttons held across a screen change stay ignored until released.
    let mut swallow = 0u16;
    let mut glass = glass::Glass::default();
    let mut closing: Option<Instant> = None;
    let mut alone = false;
    let mut leaving: Option<Instant> = None;
    let mut cable = cable::Cable::new(shared.app().data.clone(), cable_program(shared.host));
    let mut keeper = keeper::Keeper::new(shared.app().data.clone());
    let mut desk = bill::Desk::new(shared.bill.clone());
    let mut counter = atm::Counter::new(shared.host, shared.app().data.clone());
    let mut extras = shared.extras.load(Ordering::Relaxed);
    counter.show(extras);
    while !shared.quit.load(Ordering::Relaxed) {
        cable.rest(&mut machine, Duration::from_millis(4));
        let input = shared.host.input();
        let raw = keys::read(&shared.host);
        let focused = input.window_focused();
        // Before the handheld comes out: what was changed on the phone is stored first.
        if !was_out {
            desk.tick(&mut keeper, &mut machine, &shared.map);
            let wanted = shared.extras.load(Ordering::Relaxed);
            if wanted != std::mem::replace(&mut extras, wanted) {
                desk.leave(&mut keeper, &mut machine);
                shared.bill.show(extras);
                counter.show(extras);
            }
            counter.tick(&mut keeper, &mut machine, &raw, focused, f32::from_bits(shared.volume.load(Ordering::Relaxed)));
            let (raw, moved) = (focused.then_some(&raw), shared.moved.swap(0, Ordering::Relaxed));
            shared.settings(&mut keeper, &mut machine, raw, moved);
            shared.cable(&mut cable, &mut machine, raw, moved);
        }
        let paged = shared.paged();
        let mut app = shared.app();
        cable.turn(&mut machine, &mut app);
        cable.log().iter().for_each(|l| shared.host.log(LogLevel::Info, &format!("link cable: {l}")));
        cable.calls(app.out || paged).iter().for_each(|c| shared.host.toast(c, 8_000));
        shared.rooms().see(cable.view());
        if was_out && !app.out && machine.is_linked() {
            shared.host.toast(cable::WAITS, 8_000);
        }
        if app.out && !was_out {
            counter.close();
            glass.forget();
            app.open(&mut machine);
            swallow = u16::MAX;
        }
        was_out = app.out;
        let pad = Pad::of(app.system);
        shared.pad.store(pad as usize, Ordering::Relaxed);
        if app.console != console {
            console = app.console;
            shared.values().console = console;
            shared.apply();
        }
        shared.lit.store(app.out, Ordering::Relaxed);
        if app.out && focused && raw.away(shared.away.load(Ordering::Relaxed)) {
            if closing.get_or_insert_with(Instant::now).elapsed() >= CLOSE_HOLD {
                app.out = false;
            }
        } else {
            closing = None;
        }
        let block = match counter.block(&raw) {
            _ if app.out || paged => ALL,
            0 if raw.anything() => shared.block.load(Ordering::Relaxed),
            b => b,
        };
        let busy = block != 0;
        shared.block.store(block, Ordering::Relaxed);
        shared.flat.store(app.out && app.from_pause, Ordering::Relaxed);
        // Other mods' hotkeys and button chords stay quiet meanwhile.
        if busy || alone {
            input.focus(busy);
            alone = busy;
        }
        if !app.out {
            app.rest(&mut machine);
            shared.keys.store(0, Ordering::Relaxed);
            grip::press(pad, 0);
            drop(app);
            // "Put away" on the handheld itself.
            let Some(h) = shared.hand().filter(|h| h.is_open()) else {
                leaving = None;
                continue;
            };
            if leaving.is_none() && h.is_seen() {
                shared.cover.fall();
            }
            // Its screen goes dark first: the phone's home screen comes back on it.
            if leaving.get_or_insert_with(Instant::now).elapsed() >= DARK {
                h.close();
            }
            continue;
        }
        let mut bits = if focused { raw.bits(app.layout()) } else { 0 };
        swallow &= raw.bits(app.layout());
        bits &= !swallow;
        grip::press(pad, keys::on_handheld(bits, app.layout()));
        let menu = focused && (raw.menu() || shared.chord(OPEN_MENU, &raw.pad));
        let before = app.screen;
        if menu && !menu_was {
            if app.screen == Screen::Menu {
                app.screen = Screen::Playing;
            } else {
                app.open_menu();
            }
        }
        menu_was = menu;
        // Held down, the D-pad goes on through the cartridges.
        let runs = if app.screen == Screen::Library { bits & (emu::UP | emu::DOWN) } else { 0 };
        let pressed = bits & !prev | again.press(runs & prev, Instant::now());
        for i in 0..8 {
            let bit = 1 << i;
            if pressed & bit != 0 && app.screen == before {
                app.press(&mut machine, bit);
            }
        }
        if app.screen != before {
            // The buttons may mean something else now (`App::layout`): what is still down has done its work.
            swallow = raw.bits(app.layout());
            bits = 0;
        }
        prev = bits;
        let play = app.screen == Screen::Playing && focused;
        let system = app.layout();
        let shown = shared.hand().is_some_and(hand::Hand::is_open);
        let picture = if app.from_pause || !shown { None } else { glass.compose(&app, shared.filter.load(Ordering::Relaxed)) };
        drop(app);
        if let (Some(rgba), Some(h)) = (picture, shared.hand())
            && !h.paint(rgba)
        {
            glass.again();
        }
        let game = if play { bits & !swallow } else { 0 };
        shared.keys.store(keys::on_handheld(game, system), Ordering::Relaxed);
        if play {
            machine.run(game, if raw.fast() { 3 } else { 1 });
            cable.send(&mut machine);
        } else {
            machine.pause();
        }
    }
    cable.leave(&mut machine);
    shared.app().rest(&mut machine);
}

#[derive(Default)]
struct Flat {
    up: bool,
    step: bool,
    wanted: f32,
    shown: f32,
}

/// The look at the handheld, on the script thread.
struct Closer {
    zoom: zoom::Zoom,
    glow: glow::Glow,
    last: Instant,
    /// The handheld is out.
    out: bool,
    /// Whether it is held, and since when it is (or isn't).
    held: (bool, Instant),
    /// The zoom button is down.
    step: bool,
}

/// The buttons in the settings: two pages, and "Set RTC" for all cartridges.
#[derive(Clone, Copy)]
enum Button {
    Cable,
    SetClocks,
    Console(Console),
}

struct GameDevice {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
    handheld: Mutex<model::Handheld>,
    lift: Mutex<(f32, Instant)>,
    /// The phone in the hand reshaped into the Game Boy (script thread; restored on put-away).
    swap: Mutex<(phoneswap::Swap, Option<Instant>)>,
    closer: Mutex<Closer>,
    /// The same for the painted handheld over the pause menu.
    flat: Mutex<Flat>,
    grip: Mutex<grip::Grip>,
    /// What the other hand holds, while it can't be seen.
    hidden: Mutex<Option<[u64; 2]>>,
    /// The character's health while the handheld was out, a few seconds ago and now.
    health: Mutex<(Instant, [i32; 2])>,
    /// The settings' rows in PengVIn's list, and its buttons.
    rows: OnceLock<[Option<ConfigId>; consoles::COUNT]>,
    buttons: OnceLock<Vec<(ConfigId, Button)>>,
    /// The shell colour the body textures show now; None = they are the phone's own.
    dressed: Mutex<Option<u32>>,
}

impl GameDevice {
    fn call<const N: usize>(&self, hash: u64, args: &[u64]) -> Option<[u64; N]> {
        // SAFETY: called from `tick`, i.e. on the title's script thread; args are plain values.
        unsafe { self.shared.host.natives().call::<N>(hash, args) }
    }

    fn is(&self, hash: u64, args: &[u64]) -> bool {
        self.call::<1>(hash, args).is_some_and(|r| r[0] & 0xff != 0)
    }

    /// Paints the body textures in the chosen shell colour, or gives the phone its own back. `true` = they change now.
    fn dress(&self, on: bool) -> bool {
        let mut now = self.dressed.lock().unwrap_or_else(|e| e.into_inner());
        let want = on.then(|| self.shared.shell.load(Ordering::Relaxed));
        if *now == want {
            return false;
        }
        let turned = now.is_some() != on;
        let h = &self.shared.host;
        let mut ok = skin::set(h, skin::COLOUR, want.map(art::body));
        if turned {
            ok &= skin::set(h, skin::MASK, on.then(art::shine));
            ok &= skin::set(h, skin::NORMAL, on.then(art::normal));
        }
        if !ok {
            h.log(LogLevel::Warn, "the body textures didn't change");
        }
        *now = want;
        turned
    }

    /// While the handheld is out, the phone in the character's hand becomes the Game Boy (its model
    /// reshaped in memory); once it's put away and the phone has left the hand, the phone is restored.
    fn phone_swap(&self, glow: f32) {
        let Some(hand) = self.shared.hand() else { return };
        let wanted = hand.is_handheld();
        let mut g = self.swap.lock().unwrap_or_else(|e| e.into_inner());
        let (swap, put_away) = &mut *g;
        let Some(ped) = self.call::<2>(PLAYER_PED_ID, &[]) else { return };
        if wanted {
            *put_away = None;
            if self.dress(true) && hand.is_seen() {
                self.shared.cover.fall();
            }
            swap.keep(&self.shared.host, glow);
            if swap.active() {
                swap.fit(&self.shared.host, self.shared.pad());
                if let Some(phone) = swap.phone {
                    swap.light(&self.shared.host, phone);
                }
                return;
            }
            if swap.tries >= SWAP_TICKS {
                return;
            }
            // The phone is in the hand a moment before its model is attached, so keep trying for a while.
            swap.tries += 1;
            let last = swap.tries == SWAP_TICKS;
            if swap.tries % 2 != 0 && !last {
                return;
            }
            let Some((hd, _, key)) = self.phone_in_hand(ped) else { return };
            let h = &self.shared.host;
            let Some(e) = phoneswap::find_entity(h, (hd[0], hd[1]), key) else { return };
            let mut b = [0u8; 8];
            if !h.memory().read(e + 0x28, &mut b) {
                return;
            }
            match swap.apply(h, u64::from_le_bytes(b) as usize, self.shared.pad()) {
                Ok(()) => {
                    swap.phone = Some(e);
                    if hand.is_seen() {
                        self.shared.cover.fall();
                    }
                    h.log(LogLevel::Info, &format!("model swap: done at tick {}", swap.tries));
                }
                Err(why) if last => h.log(LogLevel::Warn, &format!("model swap: gave up, {why}")),
                Err(_) => {}
            }
        } else {
            swap.tries = 0;
            if !swap.active() {
                self.dress(false);
                return;
            }
            let since = put_away.get_or_insert_with(Instant::now).elapsed();
            // Back on the phone's home screen it is a phone again at once; else once it left the hand.
            let in_hand = self.phone_in_hand(ped).is_some();
            if hand.is_phone() || !in_hand || since >= Duration::from_secs(4) {
                if in_hand && hand.is_seen() {
                    self.shared.cover.fall();
                }
                swap.restore(&self.shared.host);
                self.dress(false);
                *put_away = None;
            }
        }
    }

    /// The phone in the character's hand, whether that is the left one, and the phone's model.
    fn phone_in_hand(&self, ped: [u64; 2]) -> Option<([u64; 2], bool, u64)> {
        let keys = self.phone_models(ped)?;
        let model = |e: &[u64; 2]| self.call::<1>(GET_ENTITY_MODEL, e).map(|r| r[0]);
        IN_HAND.iter().zip([false, true]).find_map(|(hand, left)| {
            let e = self.call::<2>(*hand, &ped).filter(|e| *e != [0, 0])?;
            let key = model(&e).filter(|m| *m != 0 && keys.contains(m))?;
            Some((e, left, key))
        })
    }

    /// The model of the character's phone in its case, and without one.
    fn phone_models(&self, ped: [u64; 2]) -> Option<[u64; 2]> {
        let [cased, bare] = bare::both(|| self.call::<1>(PHONE_MODEL_FOR_PED, &ped).map(|r| r[0]));
        Some([cased?, bare?])
    }

    /// The phone in the character's hand has a case on, so it can't be the Game Boy.
    fn case_in_hand(&self, ped: [u64; 2]) -> bool {
        self.phone_models(ped).is_some_and(|[_, bare]| self.phone_in_hand(ped).is_some_and(|(_, _, key)| key != bare))
    }

    /// The handheld itself while it is out and looks like one: then both hands hold it and the camera is on
    /// it. `true` = it is in the left hand.
    fn held(&self, ped: [u64; 2]) -> Option<([u64; 2], bool)> {
        let out = self.shared.hand().is_some_and(hand::Hand::is_open) && !self.shared.flat.load(Ordering::Relaxed);
        let ready = out && self.swap.lock().unwrap_or_else(|e| e.into_inner()).0.active();
        ready.then(|| self.phone_in_hand(ped)).flatten().map(|(e, left, _)| (e, left))
    }

    /// Both hands hold the Game Boy, so whatever the other one had, a drink for example, would be right in front of it. It
    /// can't be seen until the Game Boy is put away.
    fn other_hand(&self, ped: Option<[u64; 2]>, held: Option<([u64; 2], bool)>) {
        let mut hidden = self.hidden.lock().unwrap_or_else(|e| e.into_inner());
        let now = ped.zip(held).and_then(|(p, (phone, left))| {
            self.call::<2>(IN_HAND[usize::from(!left)], &p).filter(|e| *e != [0, 0] && *e != phone)
        });
        if *hidden == now {
            return;
        }
        let show = |[a, b]: [u64; 2], on: bool| self.call::<1>(SET_ENTITY_VISIBLE, &[a, b, u64::from(on), 0]);
        if let Some(e) = hidden.take().filter(|e| self.is(DOES_ENTITY_EXIST, e)) {
            show(e, true);
        }
        if let Some(e) = now.filter(|e| self.is(IS_ENTITY_VISIBLE, e)) {
            show(e, false);
            *hidden = Some(e);
        }
    }

    /// The zoom of the painted handheld over the pause menu, apart from the one in the hands: the zoom button takes the next
    /// step, the right stick (or Page Up / Down) zooms smoothly, and it comes up the way it was left. `up` = it is there (not
    /// on its way out), `dt` = seconds since the last picture.
    fn flat_zoom(&self, up: bool, dt: f32) -> f32 {
        let s = &self.shared;
        let mut g = self.flat.lock().unwrap_or_else(|e| e.into_inner());
        let g = &mut *g;
        if up != std::mem::replace(&mut g.up, up) {
            let file = s.app().data.join(FLAT_ZOOM_FILE);
            if !up {
                let _ = std::fs::write(file, format!("{:.2}", g.wanted));
            } else {
                let kept = std::fs::read_to_string(file).ok().and_then(|t| t.trim().parse::<f32>().ok());
                g.wanted = kept.filter(|z| z.is_finite()).unwrap_or(zoom::WHOLE).clamp(zoom::MIN, zoom::MAX);
                g.shown = g.wanted;
            }
        }
        if up {
            let raw = s.host.input().window_focused().then(|| keys::read(&s.host));
            let step = raw.as_ref().is_some_and(|r| s.chord(ZOOM_STEP, &r.pad));
            if step && !g.step {
                g.wanted = zoom::next_of(&zoom::FLAT_STEPS, g.wanted);
            } else {
                g.wanted *= (raw.as_ref().map_or(0.0, keys::Raw::zoom) * dt * 1.3).exp();
            }
            g.step = step;
            g.wanted = g.wanted.clamp(zoom::MIN, zoom::MAX);
        }
        g.shown += (g.wanted - g.shown) * (1.0 - (-dt / 0.09).exp());
        g.shown.clamp(zoom::MIN, zoom::MAX)
    }

    /// The right stick (or Page Up / Down) moves the view closer or farther and the zoom button takes the
    /// next step; it opens the way the setting says. Gives how strongly the LCD has to glow.
    fn closer(&self, ped: Option<[u64; 2]>, held: Option<[u64; 2]>) -> f32 {
        let s = &self.shared;
        let mut g = self.closer.lock().unwrap_or_else(|e| e.into_inner());
        let g = &mut *g;
        let dt = g.last.elapsed().as_secs_f32().min(0.1);
        g.last = Instant::now();
        let out = s.hand().is_some_and(hand::Hand::is_open) && !s.flat.load(Ordering::Relaxed);
        let mut now = f32::from_bits(s.zoom.load(Ordering::Relaxed));
        if out != std::mem::replace(&mut g.out, out) {
            let file = s.app().data.join(ZOOM_FILE);
            if !out {
                let _ = std::fs::write(file, format!("{now:.2}"));
            } else if let Some(step) = (s.opens.load(Ordering::Relaxed) as usize).checked_sub(1) {
                now = zoom::STEPS[step.min(zoom::STEPS.len() - 1)];
            }
        }
        let raw = (out && s.host.input().window_focused()).then(|| keys::read(&s.host));
        let step = raw.as_ref().is_some_and(|r| s.chord(ZOOM_STEP, &r.pad));
        if step && !std::mem::replace(&mut g.step, step) {
            now = zoom::next(now);
        } else {
            now *= (raw.as_ref().map_or(0.0, keys::Raw::zoom) * dt * 1.3).exp();
        }
        g.step = step;
        now = now.clamp(zoom::MIN, zoom::MAX);
        s.zoom.store(now.to_bits(), Ordering::Relaxed);
        // The game's camera jumps to the phone, and back behind the character, through a moment of black: there ours takes over,
        // and there it gives back.
        if held.is_some() != g.held.0 {
            g.held = (held.is_some(), Instant::now());
        }
        let there = || g.held.1.elapsed() < CUT && ped.is_some_and(|p| zoom::at_head(&s.host, p));
        let late = g.held.1.elapsed() >= CUT;
        let (look, take) = match held {
            Some(_) => (held, g.zoom.is_on() || late || there()),
            None => {
                let to_home = s.hand().is_some_and(|h| h.is_phone() && !h.leaves());
                let stays = g.zoom.is_on() && !to_home && there();
                (ped.filter(|_| stays).and_then(|p| self.phone_in_hand(p)).map(|p| p.0), true)
            }
        };
        g.zoom.tick(&s.host, look, now, take);
        g.glow.tick(&s.host, held.is_some(), g.zoom.shown(), f32::from_bits(s.bright.load(Ordering::Relaxed)))
    }

    fn toggle(&self) {
        if self.shared.paged() {
            return;
        }
        let mut a = self.shared.app();
        if a.out {
            a.out = false;
            return;
        }
        drop(a);
        if let Some(h) = self.shared.hand() {
            h.ask();
        }
    }

    /// The phone's part, once per tick.
    fn phone(&self) {
        let Some(hand) = self.shared.hand() else { return };
        let ped = self.call::<2>(PLAYER_PED_ID, &[]);
        let dead = ped.is_none_or(|[p0, p1]| self.is(IS_ENTITY_DEAD, &[p0, p1, 0, 0]));
        if dead && hand.is_open() {
            hand.close();
        }
        let in_scene = || ped.is_some_and(|p| self.is(PED_HAS_USE_SCENARIO_TASK, &p));
        let in_hand = || ped.is_some_and(|p| self.phone_in_hand(p).is_some());
        let health = || ped.and_then(|p| self.call::<1>(GET_ENTITY_HEALTH, &p)).map_or(0, |r| r[0] as i32);
        {
            let mut last = self.health.lock().unwrap_or_else(|e| e.into_inner());
            if hand.is_open() && last.0.elapsed() > HEALTH {
                *last = (Instant::now(), [last.1[1], health()]);
            }
        }
        let well = || {
            let before = self.health.lock().unwrap_or_else(|e| e.into_inner()).1[0];
            ped.is_some_and(|[p0, p1]| self.is(GET_IS_TASK_ACTIVE, &[p0, p1, ON_FOOT]) || self.is(PED_HAS_USE_SCENARIO_TASK, &[p0, p1])) && health() >= before
        };
        let in_case = || ped.is_some_and(|p| self.case_in_hand(p));
        if hand.tick(!dead, in_hand, in_case, in_scene, well) && let Some([p0, p1]) = ped {
            self.call::<1>(CLEAR_PED_TASKS, &[p0, p1, 1, 0]);
        }
        bare::want(&self.shared.host, ped.filter(|_| hand.is_handheld()));
        let held = ped.and_then(|p| self.held(p));
        self.other_hand(ped, held);
        let able = !dead && ped.is_some_and(|[p0, p1]| !self.is(IS_PED_RAGDOLL, &[p0, p1]));
        let looks = || self.closer.lock().unwrap_or_else(|e| e.into_inner()).zoom.is_on();
        let looked = looks();
        // In a vehicle the phone is held up and the Game Boy down in the lap, and between the two is the character's head. So
        // there the hands take their place at once, behind a moment of black, and stay as long as the camera does.
        let sits = ped.is_some_and(|[p0, p1]| self.is(IS_PED_IN_ANY_VEHICLE, &[p0, p1, 0]));
        let still = || ped.filter(|_| sits && looked).and_then(|p| self.phone_in_hand(p));
        let left = held.map(|h| h.1).or_else(|| still().map(|p| p.1));
        self.grip.lock().unwrap_or_else(|e| e.into_inner()).tick(&self.shared.host, ped.zip(left), able, sits);
        let glow = self.closer(ped, held.map(|h| h.0));
        if sits && !looked && looks() {
            self.shared.cover.fall();
        }
        // Its screen is off until it's out and once it's put away; the phone's home screen would show on it.
        self.phone_swap(if hand.is_open() && self.shared.lit.load(Ordering::Relaxed) { glow } else { 0.0 });
    }
}

fn open_from_pause(user: usize) -> bool {
    with(user, |m| {
        let mut a = m.shared.app();
        a.from_pause = true;
        a.out = true;
    })
    .is_some()
}

fn is_out(user: usize) -> bool {
    with(user, |m| m.shared.app().out).unwrap_or(false)
}

impl NativeMod for GameDevice {
    const HAS_OVERLAY: bool = true;
    const HAS_MOUSE_LISTENER: bool = true;

    fn init(host: Host) -> Result<Self, String> {
        let data = moved::bring(host.data_dir().into(), |said| host.log(LogLevel::Info, said));
        let last = std::fs::read_to_string(data.join(ZOOM_FILE)).ok().and_then(|t| t.trim().parse::<f32>().ok());
        let last = last.filter(|z| z.is_finite()).unwrap_or(zoom::STEPS[SETTINGS[consoles::OPENS].first as usize - 1]);
        let values = Values::read(data.join(CONSOLES_FILE));
        let rooms = Mutex::new(rooms::Page::new(&data));
        let shared = Arc::new(Shared {
            host,
            app: Mutex::new(App::new(data)),
            quit: AtomicBool::new(false),
            keys: AtomicU16::new(0),
            pad: AtomicUsize::new(0),
            values: Mutex::new(values),
            shell: AtomicU32::new(0),
            filter: AtomicU32::new(0),
            bright: AtomicU32::new(0),
            volume: AtomicU32::new(0),
            opens: AtomicU32::new(0),
            away: AtomicU32::new(0),
            page: Mutex::default(),
            moved: AtomicU32::new(0),
            rooms,
            set_clocks: AtomicBool::new(false),
            zoom: AtomicU32::new(last.clamp(zoom::MIN, zoom::MAX).to_bits()),
            chords: OnceLock::new(),
            flat: AtomicBool::new(false),
            hand: OnceLock::new(),
            extras: AtomicBool::new(false),
            bill: Arc::new(bill::Bill::new(host)),
            lit: AtomicBool::new(false),
            cover: cover::Cover::default(),
            map: atms::Map::default(),
            block: AtomicU32::new(0),
        });
        shared.apply();
        skin::register(&shared.host);
        let tell = Arc::downgrade(&shared);
        let changed = move |out| tell.upgrade().is_some_and(|s| s.handheld(out));
        let picture = icon::draw(0);
        match hand::Hand::new(host, (icon::SIDE, icon::SIDE, &picture), Box::new(changed)) {
            Some(h) => _ = shared.hand.set(h),
            None => host.log(LogLevel::Error, "this PengVIn takes no phone apps (it needs ABI 1.7, 22 Dec 2026 or newer)"),
        }
        host.log(LogLevel::Info, concat!("Game DeVIce ", env!("CARGO_PKG_VERSION"), " loaded"));
        Ok(Self {
            shared,
            thread: Mutex::new(None),
            handheld: Mutex::new(model::Handheld::default()),
            lift: Mutex::new((0.0, Instant::now())),
            swap: Mutex::new((phoneswap::Swap::default(), None)),
            closer: Mutex::new(Closer { zoom: zoom::Zoom::default(), glow: glow::Glow::default(), last: Instant::now(), out: false, held: (false, Instant::now()), step: false }),
            flat: Mutex::default(),
            grip: Mutex::new(grip::Grip::default()),
            hidden: Mutex::default(),
            health: Mutex::new((Instant::now(), [0; 2])),
            rows: OnceLock::new(),
            buttons: OnceLock::new(),
            dressed: Mutex::new(None),
        })
    }

    fn register(&self, host: Host) -> Result<(), String> {
        let user = std::ptr::from_ref(self) as usize;
        let s = &self.shared;
        let cfg = host.config();
        let _ = self.rows.set(std::array::from_fn(|i| {
            let set = &SETTINGS[i];
            let (id, value) = match &set.kind {
                Kind::Choice(names) => {
                    let id = cfg.register_choice(set.key, set.label, set.about, names, set.first as u32, Some(on_choice), user)?;
                    (id, f64::from(cfg.get_choice(id)))
                }
                Kind::Slider { from, to, step } => {
                    let id = cfg.register_float(set.key, set.label, set.about, set.first, *from, *to, *step, Some(on_slider), user)?;
                    (id, cfg.get_float(id))
                }
            };
            s.values().set_main(i, value);
            Some(id)
        }));
        s.apply();
        if let Some(id) = cfg.register_bool("extras", EXTRAS, EXTRAS_ABOUT, false, Some(on_extras), user) {
            s.extras.store(cfg.get_bool(id), Ordering::Relaxed);
        }
        // From the start its tile is next to the Game Boy's.
        s.bill.show(s.extras.load(Ordering::Relaxed));
        let button = |key: &str, label: &str, about: &str| cfg.register_button(key, label, about, on_button, user);
        let mut buttons = Vec::new();
        buttons.extend(button("cable", rooms::NAME, CABLE_ABOUT).map(|id| (id, Button::Cable)));
        buttons.extend(button("clocks", page::SET_RTC, SET_RTC_ABOUT).map(|id| (id, Button::SetClocks)));
        for c in Console::ALL {
            let clock = if c.has_clocks() { ", and Set RTC for their clocks" } else { "" };
            let about = format!("Opens the settings that only count for {} cartridges{clock}.", c.name());
            buttons.extend(button(&format!("{c:?}").to_lowercase(), c.name(), &about).map(|id| (id, Button::Console(c))));
        }
        let _ = self.buttons.set(buttons);
        if host
            .actions()
            .action("handheld", "Take out / put away the Game Boy Color")
            .description("Your character takes out the handheld.")
            .default_key(KeyChord::new(inp::VK_F6, 0))
            .consume(true)
            .on_trigger(on_toggle, user)
            .is_none()
        {
            return Err("couldn't register the hotkey".into());
        }
        // Read by `Shared::chord` while the handheld is out; the triggers themselves do nothing.
        let chord = |id: &str, label: &str, what: &str, key: u8, pad: u32| {
            host.actions()
                .action(id, label)
                .description(what)
                .default_key(KeyChord::key(key))
                .default_pad(PadChord::new(pad))
                .consume(false)
                .on_trigger(on_chord, user)
        };
        let zoom = chord("zoom-step", "Zoom in steps", "While the Game Boy Color is out. The right stick zooms smoothly.", b'G', inp::PAD_LEFT_THUMB);
        let menu = chord("menu", "Handheld menu", "While the Game Boy Color is out: save states, cartridges, put away. Esc works too.", b'M', inp::PAD_RIGHT_THUMB);
        if let (Some(zoom), Some(menu)) = (zoom, menu) {
            let _ = s.chords.set([zoom, menu]);
        } else {
            host.log(LogLevel::Warn, "couldn't register the handheld's buttons");
        }
        let data = s.app().data.clone();
        let volume = f32::from_bits(s.volume.load(Ordering::Relaxed));
        let audio = host.audio();
        let shared = Arc::clone(s);
        let thread = std::thread::Builder::new()
            .name("game-device-emu".into())
            .spawn(move || {
                let run = AssertUnwindSafe(|| emulate(&shared, emu::Machine::new(data, audio, volume)));
                if catch_unwind(run).is_err() {
                    shared.host.log(LogLevel::Error, "the emulator thread stopped unexpectedly");
                    shared.quit.store(true, Ordering::Relaxed);
                    shared.block.store(0, Ordering::Relaxed);
                    shared.flat.store(false, Ordering::Relaxed);
                    shared.host.input().focus(false);
                    shared.app().out = false;
                }
            })
            .map_err(|e| format!("can't start the emulator thread: {e}"))?;
        *self.thread.lock().unwrap() = Some(thread);
        vise::attach(host, vise::Callbacks { open: open_from_pause, is_open: is_out, user });
        // SAFETY: `user` is this mod, which lives until the host has stopped calling it.
        if unsafe { host.memory_ext().register_script_observer(on_script, user) }.is_none() {
            host.log(LogLevel::Warn, "can't watch the game's scripts, the light on the hands may flicker");
        }
        Ok(())
    }

    fn tick(&self, frame: u32, _dt: f64, player_ready: bool) {
        if player_ready {
            self.shared.block_game();
            self.phone();
            if frame % 16 == 0 && self.shared.extras.load(Ordering::Relaxed) && let Some(ped) = self.call::<2>(PLAYER_PED_ID, &[]) {
                self.shared.map.tick(&self.shared.host, ped);
            }
        } else {
            let mut closer = self.closer.lock().unwrap_or_else(|e| e.into_inner());
            closer.zoom.stop(&self.shared.host);
            closer.glow.stop(&self.shared.host);
            drop(closer);
            self.grip.lock().unwrap_or_else(|e| e.into_inner()).forget();
        }
    }

    /// Only listens: while the game has the pointer, its place doesn't tell whether the mouse is moved.
    fn on_mouse(&self, _buttons: u8, dx: i32, dy: i32, _wheel: i32) -> bool {
        self.shared.moved.fetch_add(dx.unsigned_abs().saturating_add(dy.unsigned_abs()), Ordering::Relaxed);
        false
    }

    fn overlay(&self, surface: &Overlay) {
        self.shared.block_game();
        glow::overlay(surface.width, surface.height);
        let black = self.shared.cover.next();
        if black > 0.0 {
            surface.rect(0.0, 0.0, surface.width, surface.height, [0.0, 0.0, 0.0, black], 0.0);
        }
        let mut page = self.shared.page();
        if page.shows() {
            page.draw(surface, &self.shared.values(), self.shared.paused());
        }
        drop(page);
        let mut rooms = self.shared.rooms();
        if rooms.is_open() {
            rooms.draw(surface);
        }
        drop(rooms);
        // In the pause menu there is no phone: the handheld is drawn over it.
        let up = self.shared.flat.load(Ordering::Relaxed);
        let mut lift = self.lift.lock().unwrap_or_else(|e| e.into_inner());
        let dt = lift.1.elapsed().as_secs_f32().min(0.1);
        lift.1 = Instant::now();
        lift.0 = (lift.0 + if up { dt / 0.35 } else { -dt / 0.25 }).clamp(0.0, 1.0);
        let zoom = self.flat_zoom(up && self.shared.paused(), dt);
        if lift.0 <= 0.0 || !self.shared.paused() {
            return;
        }
        let mut handheld = self.handheld.lock().unwrap_or_else(|e| e.into_inner());
        if !handheld.ready(surface, self.shared.shell.load(Ordering::Relaxed), self.shared.pad()) {
            // It comes up once its picture is painted.
            lift.0 = f32::MIN_POSITIVE;
            return;
        }
        let app = self.shared.app();
        handheld.draw(surface, &app, self.shared.filter.load(Ordering::Relaxed), lift.0, zoom, self.shared.keys.load(Ordering::Relaxed));
    }

    fn shutdown(&self) {
        bare::stop(&self.shared.host);
        steady::stop(&self.shared.host);
        grip::stop(&self.shared.host);
        self.swap.lock().unwrap_or_else(|e| e.into_inner()).0.restore(&self.shared.host);
        vise::detach();
        self.shared.values().keep();
        self.shared.quit.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.lock().unwrap().take() {
            let _ = t.join();
        }
    }
}

fn with<R>(user: usize, f: impl FnOnce(&GameDevice) -> R) -> Option<R> {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `user` is the live mod registered in `register`.
        (user != 0).then(|| f(unsafe { &*(user as *const GameDevice) }))
    }))
    .ok()
    .flatten()
}
unsafe extern "C" fn on_toggle(user: usize, _id: ActionId) {
    with(user, GameDevice::toggle);
}
/// A main setting was changed in PengVIn's list.
fn set_main(user: usize, id: ConfigId, v: f64) {
    with(user, |m| {
        if let Some(i) = m.rows.get().and_then(|r| r.iter().position(|r| *r == Some(id))) {
            m.shared.values().set_main(i, v);
            m.shared.apply();
        }
    });
}
unsafe extern "C" fn on_choice(user: usize, id: ConfigId, v: u32) {
    set_main(user, id, f64::from(v));
}
unsafe extern "C" fn on_slider(user: usize, id: ConfigId, v: f64) {
    set_main(user, id, v);
}
/// The emulator thread does the rest, which has the game that may have to be stored first.
unsafe extern "C" fn on_extras(user: usize, _: ConfigId, on: bool) {
    with(user, |m| m.shared.extras.store(on, Ordering::Relaxed));
}
unsafe extern "C" fn on_button(user: usize, id: ConfigId) {
    with(user, |m| {
        let s = &m.shared;
        // Nobody would take what is pressed on a page.
        if s.quit.load(Ordering::Relaxed) {
            return;
        }
        match m.buttons.get().and_then(|b| b.iter().find(|b| b.0 == id)).map(|b| b.1) {
            Some(Button::SetClocks) => return s.set_clocks.store(true, Ordering::Relaxed),
            Some(Button::Console(console)) => s.page().open(console, s.paused()),
            Some(Button::Cable) => s.rooms().open(s.paused()),
            None => return,
        }
        // Not even the rest of this press reaches the menu behind the page.
        s.block.store(ALL, Ordering::Relaxed);
        s.block_game();
    });
}
unsafe extern "C" fn on_script(user: usize, _thread: usize, frame: u32) -> bool {
    with(user, |m| zoom::watch(&m.shared.host, frame)).unwrap_or(false)
}
unsafe extern "C" fn on_chord(_: usize, _: ActionId) {}
unsafe extern "C" fn on_nothing(_: usize, _: ConfigId) {}

/// Three lines, because PengVIn cuts its messages off at the end of one.
const OLD_ONE: [&str; 3] = [
    "Game DeVIce: its old version is still installed.",
    "Delete the folder digamma-gbc in PengVIn's mods,",
    "then start the game again. Your saves come along.",
];

/// What PengVIn starts: the mod, or only a word to the player while the old version is there and runs too (`moved`). The phone
/// can't turn into two Game Boys.
enum Start {
    Mod(Box<GameDevice>),
    OldOne(Host, OnceLock<Instant>, AtomicU32),
}

impl NativeMod for Start {
    const HAS_OVERLAY: bool = GameDevice::HAS_OVERLAY;
    const HAS_MOUSE_LISTENER: bool = GameDevice::HAS_MOUSE_LISTENER;

    fn init(host: Host) -> Result<Self, String> {
        if moved::old_one_runs(host.data_dir().as_ref()) {
            host.log(LogLevel::Error, &OLD_ONE.join(" "));
            return Ok(Self::OldOne(host, OnceLock::new(), AtomicU32::new(0)));
        }
        GameDevice::init(host).map(|m| Self::Mod(Box::new(m)))
    }

    fn register(&self, host: Host) -> Result<(), String> {
        let Self::Mod(m) = self else {
            // Where its settings would be.
            host.config().register_button("waits", "Its old version is still installed", &OLD_ONE[1..].join(" "), on_nothing, 0);
            return Ok(());
        };
        m.register(host)
    }

    fn tick(&self, frame: u32, dt: f64, player_ready: bool) {
        match self {
            Self::Mod(m) => m.tick(frame, dt, player_ready),
            // The character is there long before the loading screen is gone, so this stays for two minutes.
            Self::OldOne(host, since, told) => {
                let times = told.load(Ordering::Relaxed);
                if player_ready && times < 4 && since.get_or_init(Instant::now).elapsed().as_secs() >= u64::from(times) * 30 {
                    told.store(times + 1, Ordering::Relaxed);
                    OLD_ONE.iter().for_each(|line| host.toast(line, 30_000));
                }
            }
        }
    }

    fn on_mouse(&self, buttons: u8, dx: i32, dy: i32, wheel: i32) -> bool {
        matches!(self, Self::Mod(m) if m.on_mouse(buttons, dx, dy, wheel))
    }

    fn overlay(&self, surface: &Overlay) {
        if let Self::Mod(m) = self {
            m.overlay(surface);
        }
    }

    fn shutdown(&self) {
        if let Self::Mod(m) = self {
            m.shutdown();
        }
    }
}

declare_mod!(Start);
