//! The handheld in the character's hand: PengVIn's phone API (ABI 1.7) gives the mod an app on the in-game
//! phone. While that app is open the phone's model is the Game Boy (`phoneswap`) and its glass shows the
//! LCD (`glass`).
//!
//! Two ways in: the tile on the phone's home screen, or the hotkey, which takes the phone out the way the
//! player would (by its key), opens the app at once and puts the phone away again afterwards.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pengvin_mod::input as inp;
use pengvin_mod::phone::{App, CLOSED_AWAY, CLOSED_CALL, Listing, PhoneState};
use pengvin_mod::{Host, LogLevel};

/// The keys that take the phone out and put it away from its home screen, pressed for the player (the
/// phone is opened by the title's own script, which listens to the input only).
const TAKE_OUT: u8 = inp::VK_UP;
const PUT_AWAY: u8 = inp::VK_ESCAPE;
/// How long a key is down, and from one press to the next while nothing has come of it: taking the phone out, everything else.
const TAP: Duration = Duration::from_millis(90);
const SOON: Duration = Duration::from_millis(500);
const AGAIN: Duration = Duration::from_millis(1200);
const PATIENCE: Duration = Duration::from_millis(8000);
/// The phone listens well within this time after it came up or its app closed. One that doesn't is put away all the same.
const DEAF: Duration = Duration::from_millis(1200);
/// The home screen is up this soon after the key when the title takes it, and an ended idle scene is over after this long.
const TAKEN: Duration = Duration::from_millis(400);
const LEAVING: Duration = Duration::from_millis(900);
/// A phone that is taken out again right after it was put away is still the same one, with its case. Not after this long.
const ANOTHER: Duration = Duration::from_millis(1300);
/// After an idle scene the phone's app is open well before the phone is in the hand, but not longer than this.
const COMES: Duration = Duration::from_millis(3000);
/// The title puts the phone away when it moves the character itself: the other main character wants to get past, or comes over.
/// That takes two or three seconds. The handheld comes back as soon as the player has the character again, after this long at
/// the earliest and at the latest, and only so often a minute.
const GONE: Duration = Duration::from_millis(1000);
const OVER: Duration = Duration::from_millis(10_000);
const OFTEN: usize = 4;
const MINUTE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Away,
    /// The hotkey was pressed: the phone comes out, then the app opens.
    Raising,
    /// The app is open; `true` when the hotkey opened it.
    Out(bool),
    /// The app is closed, the phone goes away.
    Lowering,
}

pub struct Hand {
    host: Host,
    id: AtomicU32,
    /// The app has the phone's screen (set by the host's callbacks).
    open: AtomicBool,
    /// The hotkey asks for the handheld.
    asked: AtomicBool,
    /// The phone comes out for it.
    raising: AtomicBool,
    /// The player sees the phone turn into the handheld and back: it was opened from the home screen.
    seen: AtomicBool,
    /// A call took the phone's screen away from the handheld.
    rang: AtomicBool,
    /// What it does, and since when.
    step: Mutex<(Step, Instant)>,
    /// The key that is down for the player.
    down: Mutex<Option<u8>>,
    /// Since when the phone has been up without listening, though no idle scene is on.
    deaf: Mutex<Option<Instant>>,
    /// When an idle scene was ended last.
    ended: Mutex<Option<Instant>>,
    /// Since when the phone has been in the hand for the hotkey.
    came: Mutex<Option<Instant>>,
    /// When a phone with a case was last in the hand, though it should be the handheld, and how many of them there were.
    case: Mutex<Option<(Instant, u32)>>,
    /// Since when the title has had the phone away without the player's doing.
    taken: Mutex<Option<Instant>>,
    /// When the handheld came back from that by itself, in the last minute.
    back: Mutex<Vec<Instant>>,
    /// Called as the app opens and closes; `true` = the player had the handheld out until then.
    changed: Box<dyn Fn(bool) -> bool + Send + Sync>,
}

struct Tile(Arc<Hand>);

impl App for Tile {
    fn opened(&self) {
        self.0.rang.store(false, Ordering::Relaxed);
        self.0.seen.store(!self.0.raising.load(Ordering::Relaxed), Ordering::Relaxed);
        // In this order: an open app that isn't "out" is one the player put away.
        (self.0.changed)(true);
        self.0.open.store(true, Ordering::Relaxed);
    }
    /// The mod reads the pad and keys itself (it needs releases too); Back is the Game Boy's B.
    fn press(&self, _: u32, _: bool) -> bool {
        true
    }
    fn closed(&self, why: u32) {
        if why == CLOSED_CALL {
            self.0.rang.store(true, Ordering::Relaxed);
            self.0.seen.store(true, Ordering::Relaxed);
        }
        self.0.open.store(false, Ordering::Relaxed);
        if (self.0.changed)(false) && why == CLOSED_AWAY {
            *self.0.taken.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        self.0.host.log(LogLevel::Info, &format!("handheld: closed ({why})"));
    }
}

impl Hand {
    /// Adds the app; None when this PengVIn has no phone apps.
    pub fn new(host: Host, icon: (u32, u32, &[u8]), changed: Box<dyn Fn(bool) -> bool + Send + Sync>) -> Option<Arc<Self>> {
        let hand = Arc::new(Self {
            host,
            id: AtomicU32::new(0),
            open: AtomicBool::new(false),
            asked: AtomicBool::new(false),
            raising: AtomicBool::new(false),
            seen: AtomicBool::new(false),
            rang: AtomicBool::new(false),
            step: Mutex::new((Step::Away, Instant::now())),
            down: Mutex::new(None),
            deaf: Mutex::new(None),
            ended: Mutex::new(None),
            came: Mutex::new(None),
            case: Mutex::new(None),
            taken: Mutex::new(None),
            back: Mutex::new(Vec::new()),
            changed,
        });
        let listing = Listing { key: "handheld", name: "Game Boy Color", icon: Some(icon), ..Listing::default() };
        let id = host.phone().add(&listing, Arc::new(Tile(hand.clone())))?;
        hand.id.store(id, Ordering::Relaxed);
        Some(hand)
    }

    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }

    /// The player sees the phone turn into the handheld, or back into the phone.
    pub fn is_seen(&self) -> bool {
        self.seen.load(Ordering::Relaxed)
    }

    /// The phone is needed as one: its home screen is up, or a call came in.
    pub fn is_phone(&self) -> bool {
        self.is_home() || self.rang.load(Ordering::Relaxed)
    }

    /// The hotkey takes it out.
    pub fn ask(&self) {
        self.asked.store(true, Ordering::Relaxed);
    }

    pub fn close(&self) {
        self.host.phone().close(self.id.load(Ordering::Relaxed));
    }

    pub fn paint(&self, rgba: &[u8]) -> bool {
        self.is_open() && self.host.phone().paint(self.id.load(Ordering::Relaxed), rgba)
    }

    /// The phone is the Game Boy, is about to be, or is being put away as one.
    pub fn is_handheld(&self) -> bool {
        self.is_open()
            || matches!(self.step.lock().unwrap_or_else(|e| e.into_inner()).0, Step::Raising | Step::Lowering)
    }

    /// The handheld was put away and the phone goes with it.
    pub fn leaves(&self) -> bool {
        self.step.lock().unwrap_or_else(|e| e.into_inner()).0 == Step::Lowering
    }

    /// The phone's home screen is up.
    pub fn is_home(&self) -> bool {
        self.host.phone().state().flags & PhoneState::HOME != 0
    }

    /// Once per script tick. `able`: the character can take the phone out now. `in_hand`: a phone is in its hand. `in_case`: that one
    /// has a case on (see `bare`) and has to be put away first; the next one comes without. `scene`:
    /// it is in one of the title's idle scenes (arms crossed, looking at the phone, …), as often after loading a game. The
    /// title takes no phone key in one; `true` = end it. `well`: the player has the character, and nothing has hurt it.
    pub fn tick(&self, able: bool, in_hand: impl Fn() -> bool, in_case: impl Fn() -> bool, scene: impl Fn() -> bool, well: impl Fn() -> bool) -> bool {
        let phone = self.host.phone();
        let flags = phone.state().flags;
        let (home, free) = (flags & PhoneState::HOME != 0, flags & PhoneState::FREE != 0);
        let (asked, open) = (self.asked.swap(false, Ordering::Relaxed), self.is_open());
        let mut now = self.step.lock().unwrap_or_else(|e| e.into_inner());
        let (was, since) = *now;
        let mut taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        *taken = taken.filter(|t| !open && !asked && able && t.elapsed() < OVER);
        let asked = asked || was == Step::Away && taken.is_some_and(|t| t.elapsed() > GONE) && well() && {
            let mut back = self.back.lock().unwrap_or_else(|e| e.into_inner());
            back.retain(|b| b.elapsed() < MINUTE);
            let gone = taken.take().map_or(0.0, |t| t.elapsed().as_secs_f32());
            let again = back.len() < OFTEN;
            self.host.log(LogLevel::Info, &format!("handheld: the title took it away {gone:.1} s ago, comes back: {again}"));
            back.push(Instant::now());
            again
        };
        let busy = matches!(was, Step::Raising | Step::Lowering);
        let mut came = self.came.lock().unwrap_or_else(|e| e.into_inner());
        let in_hand = (busy || was == Step::Out(true) && came.is_none()) && in_hand();
        if in_hand {
            came.get_or_insert_with(Instant::now);
        }
        // The phone may get into the hand after its app opened. (One that the hotkey took out has no case.)
        let cased = (was == Step::Raising || open && was != Step::Out(true)) && in_case();
        if cased && open {
            self.close();
        }
        let mut case = self.case.lock().unwrap_or_else(|e| e.into_inner());
        if cased {
            let n = case.map_or(1, |(at, n)| if at.elapsed() > SOON { n + 1 } else { n });
            *case = Some((Instant::now(), n));
        } else if was != Step::Raising {
            *case = None;
        }
        let scene = busy && !free && scene();
        let mut deaf = self.deaf.lock().unwrap_or_else(|e| e.into_inner());
        *deaf = deaf.or_else(|| Some(Instant::now())).filter(|_| (home || in_hand) && !free && !open && !scene);
        let step = match was {
            Step::Away | Step::Out(false) if open && cased => Step::Raising,
            Step::Away if open => Step::Out(false),
            Step::Away if asked && able => Step::Raising,
            Step::Raising if open && !cased => Step::Out(true),
            Step::Raising if since.elapsed() > PATIENCE => {
                self.host.log(LogLevel::Warn, &format!("handheld: the phone did not come out (home {home}, free {free}, in hand {in_hand})"));
                self.host.toast("No hands free for the Game Boy right now", 3000);
                if in_hand { Step::Lowering } else { Step::Away }
            }
            Step::Out(true) if !open && home && !self.rang.load(Ordering::Relaxed) => Step::Lowering,
            Step::Out(_) if !open => Step::Away,
            // Its home screen can be taken for up when the phone is long gone. One that is put away at once may still be on its way.
            Step::Lowering if !home || since.elapsed() > PATIENCE => Step::Away,
            Step::Lowering if !in_hand && (came.is_some() || since.elapsed() > COMES) => Step::Away,
            _ => was,
        };
        if step != was {
            self.host.log(LogLevel::Info, &format!("handheld: {step:?} (after {:.1} s)", since.elapsed().as_secs_f32()));
            *now = (step, Instant::now());
            self.raising.store(step == Step::Raising, Ordering::Relaxed);
            if step == Step::Raising {
                *came = None;
            }
        }
        let since = now.1;
        if step == Step::Raising && free && !cased {
            phone.open(self.id.load(Ordering::Relaxed));
        }
        let mut ended = self.ended.lock().unwrap_or_else(|e| e.into_inner());
        let stuck = step == Step::Raising && since.elapsed() > TAKEN || step == Step::Lowering;
        let end = scene && stuck && ended.is_none_or(|t| t.elapsed() > AGAIN);
        if end {
            self.host.log(LogLevel::Info, "handheld: an idle scene ends for the Game Boy");
            *ended = Some(Instant::now());
        }
        // The key that this step needs, tapped again and again (from `at` on); never left down behind.
        let tap = |key: u8, at: Instant| {
            let gone = Instant::now().checked_duration_since(ended.map_or(at, |e| at.max(e + LEAVING)))?;
            let every = if key == TAKE_OUT { SOON } else { AGAIN };
            (gone.as_millis() % every.as_millis() < TAP.as_millis()).then_some(key)
        };
        // A phone that is up and doesn't listen, though it could by now: away with it. (Not in an idle scene, where the key
        // would open the pause menu.)
        let lost = deaf.map(|d| since.max(d + DEAF));
        let key = match step {
            Step::Raising if cased && free => tap(PUT_AWAY, since),
            Step::Raising if in_hand => lost.and_then(|at| tap(PUT_AWAY, at)),
            Step::Raising if home => lost.and_then(|at| tap(TAKE_OUT, at)),
            Step::Raising => tap(TAKE_OUT, case.map_or(since, |(at, n)| since.max(at + ANOTHER * n))),
            Step::Lowering if !in_hand => None,
            Step::Lowering if free => tap(PUT_AWAY, came.map_or(since, |c| since.max(c))),
            Step::Lowering => lost.and_then(|at| tap(PUT_AWAY, at)),
            _ => None,
        };
        let mut down = self.down.lock().unwrap_or_else(|e| e.into_inner());
        if key != *down {
            if let Some(old) = down.take() {
                self.host.input_ext().inject_key(old, false);
            }
            if let Some(new) = key {
                self.host.input_ext().inject_key(new, true);
            }
            *down = key;
        }
        end
    }
}
