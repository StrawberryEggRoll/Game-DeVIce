//! The link cable to another player's Game Boy: which cartridges are in here and there, whether they go together, and when the cable
//! goes into both ports. The way there over the internet is a program of its own (`cable/`), which this starts and talks to over a
//! socket: PengVIn cuts the title off from the internet and gives it only to programs of mods that ask for it.
//!
//! `link` is what then goes on between the two ports.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use crate::app::{self, App, Screen};
use crate::emu::Machine;
use crate::keeper;
use crate::link::Word;
use crate::pk::rom;

/// Both sides have to speak of the same things.
const VERSION: u8 = 1;
/// How much of a game's name the other side gets to see.
const NAME: usize = 24;
/// So many words may wait here for the cable to go in.
const EARLY: usize = 4096;
/// So much of what the program says may wait. After that it is held up.
const WAITING: usize = 4096;
/// Each time a game begins anew the cable goes in anew. Nobody does that so often.
const PLUGS: u32 = 1000;
/// A path to a socket can't be longer.
const PATH: usize = 107;
/// The program has to come within this.
const COMES: Duration = Duration::from_secs(15);
/// Writing to it never takes long.
const WRITES: Duration = Duration::from_millis(500);
/// After standing still for so long the player is told why.
const STANDS: Duration = Duration::from_millis(1200);

// ---- which cartridges ---------------------------------------------------------------------------

/// The official Pokémon games of the first two generations in English (the SHA-1 of the cartridges, as the pret projects list them).
/// They were made to be linked with each other, and tell the players themselves what doesn't go.
const POKEMON: [&str; 8] = [
    "ea9bcae617fdf159b045185467ae58b2e4a48b9a", // Red
    "d7037c83e1ae5b39bde3c30787637ba1d4c48ce2", // Blue
    "cc7d03262ebfaf2f06772c1a480c7d9d5f4a38e1", // Yellow
    "d8b8a3600a465308c9953dfa04f0081c05bdcb94", // Gold
    "49b163f7e57702bc939d642a18f591de55d92dae", // Silver
    "f4cd194bdee0d04ca4eac29e09b8e4e9d818c133", // Crystal
    "f2f52230b536214ef7c9924f483392993e226cfb", // Crystal, second edition
    "a0fc810f1d4e124434f7be2c989ab5b5892ddf36", // Crystal, Australia
];

/// The cartridge in one of the two Game Boys.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Cartridge {
    /// Another one for everything that is begun there (`Machine::session`).
    session: u32,
    hash: u64,
    /// Games of the same family go together although they aren't the same; 0 = it has none.
    family: u8,
    /// The player wants the cable although this cartridge is in the other Game Boy, which doesn't fit; 0 = none.
    accepts: u64,
    name: String,
}

impl Cartridge {
    fn fits(&self, other: &Self) -> bool {
        self.hash == other.hash || self.family != 0 && self.family == other.family
    }

    fn read(from: &[u8]) -> Option<Self> {
        let (numbers, name) = from.split_at_checked(21)?;
        let long = |at: usize| u64::from_le_bytes(numbers[at..at + 8].try_into().expect("8 bytes"));
        Some(Self {
            session: u32::from_le_bytes(numbers[..4].try_into().expect("4 bytes")),
            hash: long(4),
            family: numbers[12],
            accepts: long(13),
            name: plain(&String::from_utf8_lossy(name)),
        })
    }

    fn write(&self) -> Vec<u8> {
        let mut to = self.session.to_le_bytes().to_vec();
        to.extend(self.hash.to_le_bytes());
        to.push(self.family);
        to.extend(self.accepts.to_le_bytes());
        to.extend(self.name.as_bytes());
        to
    }
}

/// Text from elsewhere, as far as the handheld's letters go.
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(NAME).collect::<String>().trim().to_owned()
}

/// What the two sides tell each other about their cartridges, and what the games say then. Every message is one letter and the rest:
///
///   H version cartridge     what is in my Game Boy now (nothing after the version: none)
///   G session session       the cable is in here, between this game of mine and that one of yours; from now on my words are theirs
///   (any other)             a word of `link`
///
/// A game that begins anew on one side gets a new cable: what was on its way in the old one is void.
#[derive(Default)]
struct Talk {
    mine: Option<Cartridge>,
    theirs: Option<Cartridge>,
    /// The cartridges here and there that this player wants to link although they don't fit.
    agreed: Option<(u64, u64)>,
    /// The two games that the cable is in here: my session, and theirs.
    pair: Option<(u32, u32)>,
    /// Those that it is in over there, and what they have said since.
    said: Option<(u32, u32)>,
    came: VecDeque<Word>,
    goes: Vec<Vec<u8>>,
}

impl Talk {
    /// Another cartridge is in here now, or none.
    fn put_in(&mut self, mine: Option<Cartridge>) {
        self.mine = mine;
        self.tell();
    }

    /// The player wants the cable although the cartridges don't fit.
    fn agree(&mut self) {
        if let (Some(mine), Some(theirs)) = (&self.mine, &self.theirs) {
            self.agreed = Some((mine.hash, theirs.hash));
            self.tell();
        }
    }

    fn tell(&mut self) {
        let mut m = vec![b'H', VERSION];
        if let Some(mine) = &mut self.mine {
            mine.accepts = self.agreed.filter(|a| a.0 == mine.hash).map_or(0, |a| a.1);
            m.extend(mine.write());
        }
        self.goes.push(m);
    }

    /// False = the other side says what this one never would.
    fn heard(&mut self, message: &[u8]) -> bool {
        match message {
            [b'H', VERSION, rest @ ..] => {
                self.theirs = Cartridge::read(rest);
                self.theirs.is_some() || rest.is_empty()
            }
            [b'G', pair @ ..] if pair.len() == 8 => {
                let [theirs, mine] = [0, 4].map(|i| u32::from_le_bytes(pair[i..i + 4].try_into().expect("4 bytes")));
                self.said = Some((mine, theirs));
                self.came.clear();
                true
            }
            _ => {
                let word = Word::read(message).filter(|_| self.came.len() < EARLY);
                let sane = word.is_some();
                self.came.extend(word);
                sane
            }
        }
    }

    /// Who has to agree still because the cartridges don't fit: this player, the other one.
    fn waits(&self) -> (bool, bool) {
        match (&self.mine, &self.theirs) {
            (Some(mine), Some(theirs)) if !mine.fits(theirs) => (mine.accepts != theirs.hash, theirs.accepts != mine.hash),
            _ => (false, false),
        }
    }

    /// Between which two games the cable belongs now.
    fn wants(&self) -> Option<(u32, u32)> {
        let pair = (self.mine.as_ref()?.session, self.theirs.as_ref()?.session);
        (self.waits() == (false, false)).then_some(pair)
    }

    /// The cable is in here now, between these two.
    fn plugged(&mut self, pair: (u32, u32)) {
        self.pair = Some(pair);
        let mut m = vec![b'G'];
        m.extend(pair.0.to_le_bytes());
        m.extend(pair.1.to_le_bytes());
        self.goes.push(m);
    }

    /// The next word for the game that the cable is in here.
    fn word(&mut self) -> Option<Word> {
        self.pair.filter(|p| self.said == Some(*p)).and_then(|_| self.came.pop_front())
    }
}

// ---- the way there ------------------------------------------------------------------------------

/// How the cable stands, for the player to see.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Stand {
    /// There is none.
    #[default]
    Out,
    /// The program is on its way.
    Starts,
    /// It doesn't reach the internet (yet).
    Offline,
    /// The room can be found, and nobody is in it.
    Open,
    /// It looks for the room, and finds nobody there so far.
    Looks,
    Nobody,
    /// Both are there: over a relay, and how many thousandths of a second there and back.
    Met(bool, u32),
    /// The connection is gone, and it tries to get it back.
    Lost,
    /// It is over.
    Over(End),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// The other player has pulled the cable.
    Left,
    Full,
    /// There is no such room, or it has another version of this.
    Wrong,
    /// The connection didn't come back.
    Away,
    /// The program couldn't be started, or has ended by itself.
    Failed,
    /// PengVIn itself has no internet to give.
    Cut,
    /// The save couldn't be copied, and without that the cable doesn't go in.
    NoCopy,
}

impl Stand {
    /// Is there a cable, whether or not someone is at its other end?
    pub fn is_in(self) -> bool {
        !matches!(self, Self::Out | Self::Over(_))
    }

    /// As the program calls it.
    fn read(text: &str) -> Option<Self> {
        let mut w = text.split(' ');
        Some(match w.next()? {
            "offline" => Self::Offline,
            "open" => Self::Open,
            "looking" => Self::Looks,
            "nobody" => Self::Nobody,
            "met" => Self::Met(w.next()? == "relay", w.next()?.parse().ok()?),
            "lost" => Self::Lost,
            "left" => Self::Over(End::Left),
            "full" => Self::Over(End::Full),
            "wrong" => Self::Over(End::Wrong),
            "away" => Self::Over(End::Away),
            _ => return None,
        })
    }
}

enum Event {
    Here(UnixStream),
    /// From the program: a letter, and the rest.
    Said(u8, Vec<u8>),
    Gone,
}

/// What goes between this and the program: its size, a letter, the rest.
fn frame(kind: u8, rest: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(3 + rest.len());
    f.extend((1 + rest.len() as u16).to_le_bytes());
    f.push(kind);
    f.extend(rest);
    f
}

/// The program, and the socket to it.
struct Way {
    path: PathBuf,
    events: Receiver<Event>,
    mouth: Option<UnixStream>,
    since: Instant,
    /// What it is to do first.
    first: Vec<u8>,
    ends: Arc<AtomicBool>,
}

impl Way {
    fn new(path: PathBuf, first: Vec<u8>) -> std::io::Result<Self> {
        // One from before, when everything ended suddenly.
        let _ = std::fs::remove_file(&path);
        let door = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        door.set_nonblocking(true)?;
        let (tell, events) = sync_channel(WAITING);
        let ends = Arc::new(AtomicBool::new(false));
        let over = ends.clone();
        std::thread::Builder::new().name("game-device-cable".into()).spawn(move || listen(&door, &tell, &over))?;
        Ok(Self { path, events, mouth: None, since: Instant::now(), first, ends })
    }

    /// False = the program is gone.
    fn say(&mut self, kind: u8, rest: &[u8]) -> bool {
        self.mouth.as_mut().is_none_or(|m| m.write_all(&frame(kind, rest)).is_ok())
    }
}

impl Drop for Way {
    /// With its socket the program ends.
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Relaxed);
        if let Some(m) = &self.mouth {
            let _ = m.shutdown(std::net::Shutdown::Both);
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Waits for the program, then for everything it says.
fn listen(door: &UnixListener, tell: &SyncSender<Event>, over: &AtomicBool) {
    let mut ears = loop {
        match door.accept() {
            Ok((s, _)) => break s,
            Err(_) if over.load(Ordering::Relaxed) => return,
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let come = || -> std::io::Result<UnixStream> {
        ears.set_nonblocking(false)?;
        let mouth = ears.try_clone()?;
        mouth.set_write_timeout(Some(WRITES))?;
        Ok(mouth)
    };
    if let Ok(mouth) = come() {
        let _ = tell.send(Event::Here(mouth));
        let mut said = || -> std::io::Result<Event> {
            let mut size = [0; 2];
            ears.read_exact(&mut size)?;
            let mut all = vec![0; usize::from(u16::from_le_bytes(size)).max(1)];
            ears.read_exact(&mut all)?;
            let rest = all.split_off(1);
            Ok(Event::Said(all[0], rest))
        };
        while let Ok(event) = said() {
            if tell.send(event).is_err() {
                return;
            }
        }
    }
    let _ = tell.send(Event::Gone);
}

// ---- the cable ----------------------------------------------------------------------------------

/// How it is about the two cartridges.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Both {
    /// There aren't two yet.
    #[default]
    No,
    /// They don't match, and this player hasn't agreed, or the other one hasn't.
    Ask,
    Agree,
    /// The cable is in both.
    Linked,
}

/// What the player sees of the cable.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct View {
    pub stand: Stand,
    /// The room is this player's, and its code.
    pub host: bool,
    pub code: String,
    /// The games here and over there.
    pub mine: String,
    pub theirs: String,
    pub both: Both,
    /// The other one went while the games were linked: this one may go on waiting for it.
    pub stuck: bool,
}

/// What helps then (a real Game Boy would have to be switched off and on): on the page, and as a message.
pub const STUCK: &str = "If your game goes on waiting for the other player, choose Restart game in the handheld menu. What you have saved is safe.";
const HANGS: &str = "If your game hangs: Handheld menu > Restart game";
/// The handheld is put away while the cable is in, by the player or by the title.
pub const WAITS: &str = "The other player's game waits for your Game Boy.";
// PengVIn cuts a message off after about as many letters.
const _: () = assert!(HANGS.len() <= 55 && WAITS.len() <= 55);

/// Starts the program for this socket; or why not.
pub type Starter = Box<dyn Fn(&Path) -> std::io::Result<()> + Send>;

/// A cable that is in, whether or not someone is at its other end.
struct Line {
    way: Way,
    host: bool,
    /// The other player has been here.
    met: bool,
    talk: Talk,
    /// The game here that the other side knows of.
    session: Option<u32>,
    /// The cartridge whose save was copied before the cable went in.
    copied: Option<u64>,
    /// The cartridge over there that this player doesn't want to be linked with.
    refused: Option<u64>,
    /// How often the cable went in.
    plugs: u32,
}

pub struct Cable {
    data: PathBuf,
    start: Starter,
    line: Option<Line>,
    view: View,
    /// For the handheld's screen; for a player who has put it away (or true = in any case); and for the log.
    says: VecDeque<&'static str>,
    calls: Vec<(&'static str, bool)>,
    log: Vec<String>,
}

impl Cable {
    pub fn new(data: PathBuf, start: Starter) -> Self {
        Self { data, start, line: None, view: View::default(), says: VecDeque::new(), calls: Vec::new(), log: Vec::new() }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// What there is for the log.
    pub fn log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// What the player wants to know: one who `sees` neither the handheld nor the page, or everyone.
    pub fn calls(&mut self, sees: bool) -> Vec<&'static str> {
        self.calls.drain(..).filter(|(_, all)| *all || !sees).map(|(what, _)| what).collect()
    }

    /// Opens a room for another player. Hidden = that one doesn't get to see this computer's address.
    pub fn open(&mut self, machine: &mut Machine, hidden: bool) {
        self.begin(machine, true, frame(b'H', &[u8::from(hidden)]));
    }

    /// Goes to the other player's room.
    pub fn enter(&mut self, machine: &mut Machine, code: &str, hidden: bool) {
        let mut what = vec![u8::from(hidden)];
        what.extend(code.as_bytes());
        self.begin(machine, false, frame(b'J', &what));
        self.view.code = code.to_owned();
    }

    fn begin(&mut self, machine: &mut Machine, host: bool, first: Vec<u8>) {
        self.out(machine, Stand::Out);
        let way = self.way(first).and_then(|w| match (self.start)(&w.path) {
            // Someone else may start it: this PengVIn was begun without the internet.
            Err(e) if e.raw_os_error() == Some(NO_NETWORK) => {
                self.log.push(format!("this PengVIn has no internet to give; waiting for the program at {}", w.path.display()));
                Ok(w)
            }
            Err(e) => Err(e),
            Ok(()) => Ok(w),
        });
        match way {
            Ok(way) => {
                self.line = Some(Line { way, host, met: false, talk: Talk::default(), session: None, copied: None, refused: None, plugs: 0 });
                (self.view.stand, self.view.host) = (Stand::Starts, host);
            }
            Err(e) => {
                self.log.push(format!("the cable's program can't be started: {e}"));
                self.view.stand = Stand::Over(End::Failed);
            }
        }
    }

    /// The socket for the program: in the mod's data folder. If that is too far down, or its drive can't hold one, in the user's own.
    fn way(&self, first: Vec<u8>) -> std::io::Result<Way> {
        let own = format!("game-device-{}.sock", std::process::id());
        let run = std::env::var_os("XDG_RUNTIME_DIR").map(|d| Path::new(&d).join(&own));
        let places = [Some(self.data.join("cable.sock")), run, Some(std::env::temp_dir().join(&own))];
        let mut way = Err(std::io::ErrorKind::InvalidFilename.into());
        for path in places.into_iter().flatten().filter(|p| p.as_os_str().as_bytes().len() <= PATH) {
            way = Way::new(path, first.clone());
            if way.is_ok() {
                break;
            }
        }
        way
    }

    /// Pulls the cable.
    pub fn leave(&mut self, machine: &mut Machine) {
        self.out(machine, Stand::Out);
    }

    /// The cable is out: the player has pulled it, or it is over.
    fn out(&mut self, machine: &mut Machine, how: Stand) {
        self.line = None;
        let over = matches!(how, Stand::Over(_));
        self.view = View { stand: how, stuck: over && machine.is_linked(), ..View::default() };
        if over {
            let what = match how {
                Stand::Over(End::Left) => "The other player has pulled the link cable.",
                Stand::Over(End::Away) => "The link cable has lost its connection.",
                _ => "The link cable has failed.",
            };
            self.calls.push((what, false));
            self.calls.extend(self.view.stuck.then_some((HANGS, true)));
        }
        if machine.is_linked() {
            machine.unplug();
            self.says.push_back(match how {
                Stand::Over(End::Left) => "Other player has left",
                Stand::Over(End::Away) => "Connection lost",
                Stand::Over(_) => "The link cable failed",
                _ => "Link cable pulled",
            });
        }
    }

    /// Does something with the cable. If that shows that it is over, it comes out.
    fn with(&mut self, machine: &mut Machine, f: impl FnOnce(&mut Self, &mut Line, &mut Machine) -> Result<(), End>) {
        let Some(mut line) = self.line.take() else { return };
        match f(self, &mut line, machine) {
            Ok(()) => self.line = Some(line),
            Err(end) => {
                drop(line);
                self.out(machine, Stand::Over(end));
            }
        }
    }

    /// Lets so much time pass. What comes over the cable meanwhile is dealt with at once.
    pub fn rest(&mut self, machine: &mut Machine, time: Duration) {
        let end = Instant::now() + time;
        let left = || end.saturating_duration_since(Instant::now());
        while let Some(line) = &self.line {
            let first = match line.way.events.recv_timeout(left()) {
                Ok(e) => e,
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => Event::Gone,
            };
            self.with(machine, |me, line, machine| {
                me.take(line, first)?;
                for event in std::iter::from_fn(|| line.way.events.try_recv().ok()).take(64).collect::<Vec<_>>() {
                    me.take(line, event)?;
                }
                me.pass(line, machine)
            });
            if left().is_zero() {
                return;
            }
        }
        std::thread::sleep(left());
    }

    fn take(&mut self, line: &mut Line, event: Event) -> Result<(), End> {
        match event {
            Event::Here(mut mouth) => {
                mouth.write_all(&line.way.first).map_err(|_| End::Failed)?;
                line.way.mouth = Some(mouth);
            }
            Event::Said(b'C', code) => self.view.code = String::from_utf8_lossy(&code).into_owned(),
            Event::Said(b'S', how) => {
                let how = String::from_utf8_lossy(&how).into_owned();
                let Some(stand) = Stand::read(&how) else { return Ok(()) };
                // It often begins over the relay and goes on directly a moment later; how fast it is changes all the time.
                if match (stand, self.view.stand) {
                    (Stand::Met(now, _), Stand::Met(was, _)) => now != was,
                    (now, was) => std::mem::discriminant(&now) != std::mem::discriminant(&was),
                } {
                    self.log.push(how);
                }
                if let Stand::Over(end) = stand {
                    return Err(end);
                }
                self.view.stand = stand;
                if matches!(stand, Stand::Met(..)) && !std::mem::replace(&mut line.met, true) {
                    self.calls.push(("Link cable: the other player is here.", false));
                }
            }
            Event::Said(b'W', message) => {
                if !line.talk.heard(&message) {
                    self.log.push("the other side says what can't be".into());
                    return Err(End::Wrong);
                }
            }
            Event::Said(..) => {}
            Event::Gone => {
                self.log.push("the cable's program is gone".into());
                return Err(End::Failed);
            }
        }
        Ok(())
    }

    /// Between the program and the Game Boy: puts the cable in or takes it out, gives the game what has come, and sends what it says.
    fn pass(&mut self, line: &mut Line, machine: &mut Machine) -> Result<(), End> {
        // Nobody to tell until the program is there. After that it passes everything on as soon as there is someone.
        if line.way.mouth.is_none() {
            return Ok(());
        }
        self.look(line, machine)?;
        let mut any = false;
        if let Some(plug) = machine.cable() {
            while let Some(word) = line.talk.word() {
                plug.hear(word);
                any = true;
            }
        }
        if any {
            machine.serve();
        }
        self.tell(line, machine)
    }

    /// Sends what is to go, first what is said about the cartridges.
    fn tell(&mut self, line: &mut Line, machine: &mut Machine) -> Result<(), End> {
        let mut ok = true;
        for m in line.talk.goes.drain(..) {
            ok &= line.way.say(b'W', &m);
        }
        if let Some(plug) = machine.cable() {
            while let Some(word) = plug.says() {
                ok &= line.way.say(b'W', &word.write());
            }
            if plug.is_broken() {
                self.log.push("the two sides don't understand each other any more".into());
                return Err(End::Failed);
            }
        }
        if !ok {
            self.log.push("the cable's program doesn't listen".into());
            return Err(End::Failed);
        }
        Ok(())
    }

    /// The game has run on: what it says over the cable goes.
    pub fn send(&mut self, machine: &mut Machine) {
        self.with(machine, Self::tell);
    }

    /// Whether another game runs here than before, and between which two the cable belongs.
    fn look(&mut self, line: &mut Line, machine: &mut Machine) -> Result<(), End> {
        let session = machine.session();
        if session != line.session {
            line.session = session;
            let mine = session.and_then(|s| cartridge(machine, s));
            self.view.mine = mine.as_ref().map(|c| c.name.clone()).unwrap_or_default();
            line.talk.put_in(mine);
        }
        let talk = &mut line.talk;
        self.view.theirs = talk.theirs.as_ref().map(|c| c.name.clone()).unwrap_or_default();
        let wants = talk.wants();
        if wants != talk.pair {
            if machine.is_linked() {
                machine.unplug();
                self.says.push_back("Link cable disconnected");
            }
            talk.pair = None;
            if let Some(pair) = wants {
                line.plugs += 1;
                if line.plugs > PLUGS {
                    self.log.push("the other side begins anew all the time".into());
                    return Err(End::Wrong);
                }
                // Another player's game writes in the save from now on, in a way.
                let hash = talk.mine.as_ref().map(|m| m.hash);
                if line.copied != hash {
                    self.copy(machine).map_err(|e| {
                        self.log.push(format!("the save can't be copied: {e}"));
                        End::NoCopy
                    })?;
                    line.copied = hash;
                }
                machine.plug(line.host);
                line.talk.plugged(pair);
                self.says.push_back("Link cable connected");
                self.log.push(format!("linked: {} and {}", self.view.mine, self.view.theirs));
            }
        }
        self.view.both = match line.talk.waits() {
            _ if machine.is_linked() => Both::Linked,
            (true, _) => Both::Ask,
            (false, true) => Both::Agree,
            _ => Both::No,
        };
        Ok(())
    }

    fn copy(&self, machine: &mut Machine) -> Result<(), String> {
        machine.store()?;
        let name = machine.cartridge().ok_or("no cartridge")?.0.to_owned();
        keeper::copy(&self.data, &name, keeper::CABLE).map_err(|e| e.to_string())
    }

    /// Once in every turn of the emulator thread: what is new, and what the handheld's screen shows of it.
    pub fn turn(&mut self, machine: &mut Machine, app: &mut App) {
        if std::mem::take(&mut app.pulls) {
            self.leave(machine);
        }
        self.with(machine, |me, line, machine| {
            if line.way.mouth.is_none() && line.way.since.elapsed() > COMES {
                me.log.push("nobody has started the cable's program".into());
                return Err(End::Cut);
            }
            me.pass(line, machine)?;
            me.ask(line, app);
            Ok(())
        });
        if self.line.is_none() && app.screen == Screen::Ask {
            app.screen = Screen::Playing;
        }
        app.answer = None;
        app.cable = self.line.is_some();
        while let Some(what) = self.says.pop_front() {
            app.say(what);
        }
        app.waits = match self.view.stand {
            _ if machine.cable().is_none_or(|p| p.stands() < STANDS) => None,
            Stand::Lost => Some("Lost contact, trying again"),
            _ => Some("Waiting for other player"),
        };
    }

    /// Asks the player whether the cable is to go in although the cartridges don't match: once for each one over there.
    fn ask(&mut self, line: &mut Line, app: &mut App) {
        let theirs = line.talk.theirs.as_ref().map(|c| c.hash);
        match app.answer.take() {
            Some(true) => self.agree_on(line),
            Some(false) => line.refused = theirs,
            None => {}
        }
        if self.view.both == Both::Ask {
            if app.out && app.screen == Screen::Playing && line.refused != theirs {
                app.ask([self.view.mine.clone(), self.view.theirs.clone()]);
            }
        } else if app.screen == Screen::Ask {
            app.screen = Screen::Playing;
        }
    }

    fn agree_on(&mut self, line: &mut Line) {
        if self.view.both == Both::Ask {
            line.talk.agree();
            self.view.both = Both::Agree;
            self.says.push_back("Asking the other player");
        }
    }

    /// The player wants the cable although the cartridges don't match.
    pub fn agree(&mut self, machine: &mut Machine) {
        self.with(machine, |me, line, _| {
            me.agree_on(line);
            Ok(())
        });
    }
}

/// The one in the machine, for the other side.
fn cartridge(machine: &Machine, session: u32) -> Option<Cartridge> {
    let (name, file) = machine.cartridge()?;
    let file = std::fs::read(file).ok()?;
    // Some files have the header of an old copying device in front, which the core leaves out too.
    let rom = &file[if file.len() % 0x4000 == 0x200 { 0x200 } else { 0 }..];
    let family = u8::from(POKEMON.contains(&hex(&sha1(rom)).as_str()));
    Some(Cartridge { session, hash: rom::hash(rom), family, accepts: 0, name: plain(&app::pretty(name)) })
}

/// `ENETUNREACH`, PengVIn's word for that.
const NO_NETWORK: i32 = 101;

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-1, by which the official cartridges are known.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
    let mut end = data[data.len() / 64 * 64..].to_vec();
    end.push(0x80);
    end.resize((end.len() + 8).div_ceil(64) * 64 - 8, 0);
    end.extend((data.len() as u64 * 8).to_be_bytes());
    for block in data.chunks_exact(64).chain(end.chunks_exact(64)) {
        let mut w = [0u32; 80];
        for (w, b) in w.iter_mut().zip(block.chunks_exact(4)) {
            *w = u32::from_be_bytes(b.try_into().expect("4 bytes"));
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => (b & c | !b & d, 0x5a82_7999),
                1 => (b ^ c ^ d, 0x6ed9_eba1),
                2 => (b & c | b & d | c & d, 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *h = h.wrapping_add(v);
        }
    }
    let mut out = [0; 20];
    for (o, h) in out.chunks_exact_mut(4).zip(h) {
        o.copy_from_slice(&h.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu::tests::{alone, folder};

    fn one(session: u32, hash: u64, family: u8) -> Option<Cartridge> {
        Some(Cartridge { session, hash, family, accepts: 0, name: format!("Game {hash}") })
    }

    /// Two sides in which everything that is said arrives.
    #[derive(Default)]
    struct Two(Talk, Talk);

    impl Two {
        fn deliver(&mut self) {
            loop {
                let (a, b) = (std::mem::take(&mut self.0.goes), std::mem::take(&mut self.1.goes));
                if a.is_empty() && b.is_empty() {
                    return;
                }
                assert!(a.iter().all(|m| self.1.heard(m)) && b.iter().all(|m| self.0.heard(m)));
            }
        }
    }

    /// As `Cable::look` does it: whether the cable went in anew.
    fn plug(t: &mut Talk) -> bool {
        let wants = t.wants();
        if wants == t.pair {
            return false;
        }
        t.pair = None;
        wants.is_some_and(|pair| {
            t.plugged(pair);
            true
        })
    }

    fn word(byte: u8) -> Word {
        Word::Next(vec![byte])
    }

    #[test]
    fn words_go_only_between_the_two_games_that_the_cable_is_in() {
        let mut t = Two::default();
        t.0.put_in(one(1, 7, 0));
        t.1.put_in(None);
        t.deliver();
        assert_eq!((t.0.wants(), t.1.wants()), (None, None), "only one of them has a cartridge");
        t.1.put_in(one(5, 7, 0));
        t.deliver();
        assert_eq!((t.0.wants(), t.1.wants()), (Some((1, 5)), Some((5, 1))));
        // The first one to have it in may begin to talk.
        assert!(plug(&mut t.0) && !plug(&mut t.0));
        t.0.goes.push(word(1).write());
        t.deliver();
        assert_eq!(t.1.word(), None, "it isn't in there yet");
        assert!(plug(&mut t.1));
        assert_eq!((t.1.word(), t.1.word()), (Some(word(1)), None));
        t.1.goes.push(word(2).write());
        t.deliver();
        assert_eq!(t.0.word(), Some(word(2)));

        // A game begins anew over there while this side's words are on their way, and the other way round.
        t.0.goes.push(word(3).write());
        t.1.goes.push(word(4).write());
        t.1.put_in(one(6, 7, 0));
        assert!(!plug(&mut t.0), "nobody has told it yet");
        assert!(plug(&mut t.1));
        t.1.goes.push(word(5).write());
        t.deliver();
        assert_eq!(t.1.word(), None, "that was for the game before");
        assert!(plug(&mut t.0));
        assert_eq!((t.0.word(), t.0.word()), (Some(word(5)), None), "and so was that");
        t.0.goes.push(word(6).write());
        t.deliver();
        assert_eq!((t.1.word(), t.1.word()), (Some(word(6)), None));

        // Put away for good.
        t.1.put_in(None);
        t.deliver();
        assert!(!plug(&mut t.0) && !plug(&mut t.1));
        assert_eq!((t.0.pair, t.1.pair), (None, None));
    }

    #[test]
    fn cartridges_that_dont_match_need_both_players_to_agree() {
        let mut t = Two::default();
        t.0.put_in(one(1, 7, 0));
        t.1.put_in(one(1, 8, 0));
        assert_eq!(t.0.waits(), (false, false), "it doesn't know the other one yet");
        t.deliver();
        assert_eq!((t.0.waits(), t.1.waits(), t.0.wants()), ((true, true), (true, true), None));
        t.0.agree();
        t.deliver();
        assert_eq!((t.0.waits(), t.1.waits(), t.1.wants()), ((false, true), (true, false), None));
        t.1.agree();
        t.deliver();
        assert_eq!((t.0.wants(), t.1.wants()), (Some((1, 1)), Some((1, 1))));
        // The game begins anew: that's still agreed. Another cartridge: it isn't.
        t.0.put_in(one(2, 7, 0));
        t.deliver();
        assert_eq!(t.1.wants(), Some((1, 2)));
        t.0.put_in(one(3, 9, 0));
        t.deliver();
        assert_eq!((t.0.waits(), t.1.waits()), ((true, true), (true, true)));
        // The games of a family go together.
        t.0.put_in(one(4, 9, 1));
        t.1.put_in(one(2, 8, 1));
        t.deliver();
        assert_eq!(t.0.wants(), Some((4, 2)));
    }

    #[test]
    fn what_makes_no_sense_ends_it() {
        let mut t = Talk::default();
        for bad in [&b""[..], b"H", b"H\x02", b"H\x01short", b"G1234567", b"?", b"F"] {
            assert!(!t.heard(bad), "{bad:?}");
        }
        assert!(t.heard(b"H\x01") && t.theirs.is_none());
        let long = Cartridge { name: "\u{1b}[2J\nA game with quite a long name indeed".into(), ..one(3, 4, 0).unwrap() };
        assert!(t.heard(&[&b"H\x01"[..], &long.write()].concat()));
        assert_eq!(t.theirs.as_ref().unwrap().name, "[2JA game with quite a l");
        for _ in 0..EARLY {
            assert!(t.heard(&word(1).write()));
        }
        assert!(!t.heard(&word(1).write()), "nobody has so much to say before the cable is in");
    }

    /// Whatever the other side says: it makes sense or ends the link, and it never needs much room.
    #[test]
    fn noise_is_survived() {
        let mut dice = 5u64;
        let mut roll = move |n: u64| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) % n
        };
        let (mut heard, mut words, mut plugs) = (0, 0, 0);
        for _ in 0..20_000 {
            let mut t = Talk::default();
            t.put_in(one(1, 7, 0));
            for _ in 0..200 {
                let mut m: Vec<u8> = (0..roll(60)).map(|_| roll(256) as u8).collect();
                // Mostly it begins as it should, and is as long.
                if roll(8) > 0 {
                    let (kind, size) = [(b'H', 23 + roll(30)), (b'H', 2), (b'G', 9), (b'L', 18), (b'N', 18), (b'B', 19), (b'A', 10), (b'X', 10), (b'F', 1 + roll(140))][roll(9) as usize];
                    m = (0..size).map(|i| if i == 0 { kind } else { roll(256) as u8 }).collect();
                    match kind {
                        b'H' => {
                            m[1] = VERSION;
                            if m.len() > 14 && roll(2) == 0 {
                                m[6..14].copy_from_slice(&7u64.to_le_bytes());
                            }
                        }
                        b'G' => m[1..].copy_from_slice(&pair(t.theirs.as_ref().map_or(0, |c| c.session), 1)[1..]),
                        b'L' | b'N' | b'A' | b'X' | b'B' => m.iter_mut().skip(6).for_each(|b| *b = 0),
                        _ => {}
                    }
                }
                if !t.heard(&m) {
                    break;
                }
                heard += 1;
                assert!(t.theirs.as_ref().is_none_or(|c| c.name.len() <= NAME && c.name.chars().all(|c| c == ' ' || c.is_ascii_graphic())));
                assert!(t.came.len() <= EARLY && t.goes.len() < 3);
                plugs += u32::from(plug(&mut t));
                words += std::iter::from_fn(|| t.word()).count();
                t.goes.clear();
            }
        }
        println!("{heard} messages, {plugs} times plugged in, {words} words for the game");
        assert!(heard > 50_000 && plugs > 4_000 && words > 500, "it was hardly tried");
    }

    #[test]
    fn whoever_begins_anew_all_the_time_is_let_go() {
        let mut r = Rig::new("cable-flips");
        r.say(b'S', b"met direct 9");
        r.put_in(1, r.hash, 0);
        r.turn();
        assert!(r.machine.is_linked());
        r.cable.line.as_mut().unwrap().plugs = PLUGS - 1;
        r.put_in(2, r.hash, 0);
        r.turn();
        assert!(r.machine.is_linked());
        r.put_in(3, r.hash, 0);
        r.turn();
        assert_eq!((r.machine.is_linked(), r.cable.view().stand), (false, Stand::Over(End::Wrong)));
    }

    #[test]
    fn the_official_cartridges_are_known_by_their_sha1() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
        assert_eq!(hex(&sha1(&vec![b'a'; 1_000_000])), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }

    /// A handheld with the demo cartridge in it, its cable, and the program at the other end of the socket: this test.
    struct Rig {
        data: PathBuf,
        machine: Machine,
        cable: Cable,
        app: App,
        program: UnixStream,
        hash: u64,
        _one: std::sync::MutexGuard<'static, ()>,
    }

    impl Rig {
        fn new(name: &str) -> Self {
            let data = folder(name);
            let mut game = std::fs::read("tests/demo.gbc").unwrap();
            // With a battery.
            (game[0x147], game[0x149]) = (0x1b, 3);
            game[0x14d] = game[0x134..0x14d].iter().fold(0u8, |n, b| n.wrapping_sub(*b).wrapping_sub(1));
            for (folder, end, bytes) in [("roms", "", &game), ("saves", ".sav", &vec![7; 0x8000])] {
                std::fs::create_dir_all(data.join(folder).join("GBC")).unwrap();
                std::fs::write(data.join(folder).join(format!("GBC/demo.gbc{end}")), bytes).unwrap();
            }
            let one = alone();
            let mut machine = Machine::silent(data.clone());
            let mut app = App::new(data.clone());
            app.start(&mut machine, "GBC/demo.gbc", false);
            app.out = true;
            let (tell, program) = std::sync::mpsc::channel();
            let start = move |socket: &Path| {
                let _ = tell.send(UnixStream::connect(socket)?);
                Ok(())
            };
            let mut cable = Cable::new(data.clone(), Box::new(start));
            assert_eq!(cable.view().stand, Stand::Out);
            cable.open(&mut machine, true);
            assert_eq!((cable.view().stand, cable.view().host), (Stand::Starts, true));
            let program = program.recv().unwrap();
            program.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            Self { data, machine, cable, app, program, hash: rom::hash(&game), _one: one }
        }

        /// Some turns of the emulator thread.
        fn turn(&mut self) {
            for _ in 0..5 {
                self.cable.rest(&mut self.machine, Duration::from_millis(4));
                self.cable.turn(&mut self.machine, &mut self.app);
                self.machine.run(0, 1);
                self.cable.send(&mut self.machine);
            }
        }

        fn say(&mut self, kind: u8, rest: &[u8]) {
            self.program.write_all(&frame(kind, rest)).unwrap();
        }

        /// What the other side says about its cartridge.
        fn put_in(&mut self, session: u32, hash: u64, accepts: u64) {
            let c = Cartridge { session, hash, family: 0, accepts, name: "Other".into() };
            self.say(b'W', &[&[b'H', VERSION], &c.write()[..]].concat());
        }

        /// The next thing that the program gets to hear.
        fn hear(&mut self) -> (u8, Vec<u8>) {
            let mut size = [0; 2];
            self.program.read_exact(&mut size).unwrap();
            let mut all = vec![0; usize::from(u16::from_le_bytes(size))];
            self.program.read_exact(&mut all).unwrap();
            (all[0], all[1..].to_vec())
        }

        /// The next message that isn't about where a game is.
        fn message(&mut self) -> Vec<u8> {
            loop {
                let (kind, m) = self.hear();
                assert_eq!(kind, b'W');
                if !matches!(m[0], b'N' | b'L') {
                    return m;
                }
            }
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.cable.leave(&mut self.machine);
            self.machine.unload();
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    fn pair(a: u32, b: u32) -> Vec<u8> {
        [&b"G"[..], &a.to_le_bytes(), &b.to_le_bytes()].concat()
    }

    #[test]
    fn the_cable_goes_in_when_both_are_there_and_out_when_one_leaves() {
        let mut r = Rig::new("cable");
        r.turn();
        assert_eq!(r.hear(), (b'H', vec![1]), "first of all it is told what to do");
        r.say(b'C', b"ABCDEFGH");
        r.say(b'S', b"open");
        r.turn();
        assert_eq!((r.cable.view().stand, r.cable.view().code.as_str(), r.cable.view().mine.as_str()), (Stand::Open, "ABCDEFGH", "demo"));
        assert!(r.app.cable && r.app.menu().contains(&app::Item::PullCable));
        let mine = r.message();
        let mine = Cartridge::read(&mine[2..]).unwrap();
        assert_eq!((mine.session, mine.hash, mine.family), (r.machine.session().unwrap(), r.hash, 0));

        r.say(b'S', b"met relay 80");
        r.turn();
        assert_eq!((r.cable.view().stand, r.cable.view().both, r.machine.is_linked()), (Stand::Met(true, 80), Both::No, false));
        assert_eq!(r.cable.calls(false), ["Link cable: the other player is here."]);
        r.put_in(9, r.hash, 0);
        r.turn();
        assert_eq!((r.cable.view().both, r.machine.is_linked(), r.app.line()), (Both::Linked, true, Some("Link cable connected")));
        assert_eq!(r.message(), pair(mine.session, 9));
        // The save was copied first.
        let copies = |r: &Rig| std::fs::read_dir(r.data.join("backups")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_str().unwrap().contains(keeper::CABLE)).count();
        assert_eq!(copies(&r), 2, "the save, and where the game was");
        // The other game does nothing with its port: this one runs on.
        r.say(b'W', &pair(9, mine.session));
        r.say(b'W', &Word::At { turn: 0, now: 0, listens: false, since: 0 }.write());
        let seq = crate::emu::FRAME.lock().unwrap().seq;
        std::thread::sleep(Duration::from_millis(60));
        r.turn();
        assert!(crate::emu::FRAME.lock().unwrap().seq > seq && r.app.waits.is_none());

        // The connection comes and goes: that changes nothing here.
        r.say(b'S', b"lost");
        r.turn();
        assert_eq!((r.cable.view().stand, r.machine.is_linked()), (Stand::Lost, true));
        r.say(b'S', b"met direct 9");
        r.turn();
        assert_eq!((r.cable.view().stand, r.machine.is_linked(), r.cable.calls(false).len()), (Stand::Met(false, 9), true, 0));
        r.say(b'S', b"met direct 5");
        r.turn();
        r.say(b'S', b"met relay 90");
        r.turn();
        assert_eq!(r.cable.view().stand, Stand::Met(true, 90));
        assert_eq!(r.cable.log().into_iter().filter(|l| l.starts_with("met")).collect::<Vec<_>>(), ["met relay 80", "met direct 9", "met relay 90"]);

        // Another game over there: a new cable, and no new copy.
        r.put_in(10, r.hash, 0);
        r.turn();
        assert_eq!((r.message(), r.machine.is_linked(), copies(&r)), (pair(mine.session, 10), true, 2));
        r.say(b'S', b"left");
        r.turn();
        assert_eq!((r.cable.view().stand, r.machine.is_linked(), r.app.line()), (Stand::Over(End::Left), false, Some("Other player has left")));
        assert!(!r.app.cable && !r.data.join("cable.sock").exists());
        // Its game may hang now: that is said even to a player who sees the handheld.
        assert!(r.cable.view().stuck && r.cable.calls(true) == [HANGS] && r.cable.calls(false).is_empty());
    }

    #[test]
    fn a_game_that_begins_anew_gets_a_new_cable() {
        let mut r = Rig::new("cable-anew");
        r.say(b'S', b"met direct 9");
        r.put_in(9, r.hash, 0);
        r.turn();
        r.hear();
        r.message();
        let first = r.machine.session().unwrap();
        assert_eq!(r.message(), pair(first, 9));
        // The player saves the state: that changes nothing. They load it: that is another game.
        r.machine.save_state().unwrap();
        r.turn();
        assert!(r.machine.is_linked() && r.machine.session() == Some(first));
        r.machine.load_state().unwrap();
        assert!(!r.machine.is_linked());
        r.turn();
        let (hello, pairs) = (r.message(), r.message());
        assert_eq!((Cartridge::read(&hello[2..]).unwrap().session, pairs, r.machine.is_linked()), (first + 1, pair(first + 1, 9), true));
        // They take the cartridge out.
        r.machine.store().unwrap();
        r.app.rest(&mut r.machine);
        r.turn();
        assert_eq!((r.message(), r.machine.is_linked(), r.cable.view().both), (vec![b'H', VERSION], false, Both::No));
        assert!(r.cable.view().stand.is_in());
        // And the cable.
        r.app.pulls = true;
        r.turn();
        assert_eq!((r.cable.view().stand, r.app.pulls), (Stand::Out, false));
        assert_eq!(r.program.read(&mut [0]).unwrap(), 0, "with the socket the program ends");
    }

    #[test]
    fn the_player_is_asked_when_the_cartridges_dont_match() {
        let mut r = Rig::new("cable-other");
        r.say(b'S', b"met direct 9");
        r.put_in(9, 1, 0);
        r.turn();
        r.hear();
        r.message();
        assert_eq!((r.cable.view().both, r.app.screen, r.app.both[1].as_str()), (Both::Ask, Screen::Ask, "Other"));
        // What was held for the game is no answer.
        r.app.press(&mut r.machine, crate::emu::A);
        assert_eq!(r.app.screen, Screen::Ask);
        std::thread::sleep(Duration::from_millis(720));
        // No comes first. Then it isn't asked again.
        r.app.press(&mut r.machine, crate::emu::A);
        r.turn();
        r.turn();
        assert_eq!((r.cable.view().both, r.app.screen, r.machine.is_linked()), (Both::Ask, Screen::Playing, false));
        // On the page in the settings the player can still agree. The other one has to, too.
        r.cable.agree(&mut r.machine);
        r.turn();
        assert_eq!((r.cable.view().both, Cartridge::read(&r.message()[2..]).unwrap().accepts, r.machine.is_linked()), (Both::Agree, 1, false));
        r.put_in(9, 1, r.hash);
        r.turn();
        assert_eq!((r.cable.view().both, r.machine.is_linked()), (Both::Linked, true));
        // Another cartridge over there is another question. This time the answer is yes, and then that player leaves.
        r.put_in(10, 2, 0);
        r.turn();
        assert_eq!((r.app.screen, r.machine.is_linked()), (Screen::Ask, false));
        std::thread::sleep(Duration::from_millis(720));
        r.app.press(&mut r.machine, crate::emu::DOWN);
        r.app.press(&mut r.machine, crate::emu::A);
        r.turn();
        assert_eq!((r.cable.view().both, r.app.screen, r.app.line()), (Both::Agree, Screen::Playing, Some("Asking the other player")));
        r.put_in(11, 3, 0);
        r.turn();
        assert_eq!(r.app.screen, Screen::Ask);
        r.say(b'S', b"left");
        r.turn();
        assert_eq!((r.app.screen, r.cable.view().stand), (Screen::Playing, Stand::Over(End::Left)));
    }

    #[test]
    fn it_ends_when_the_program_does_or_never_comes() {
        let mut r = Rig::new("cable-gone");
        r.turn();
        r.program.shutdown(std::net::Shutdown::Both).unwrap();
        r.turn();
        assert_eq!(r.cable.view().stand, Stand::Over(End::Failed));
        // PengVIn has no internet to give: someone else may start the program, for a while.
        r.cable.start = Box::new(|_| Err(std::io::Error::from_raw_os_error(NO_NETWORK)));
        r.cable.enter(&mut r.machine, "ABCDEFGH", false);
        r.turn();
        assert_eq!((r.cable.view().stand, r.cable.view().code.as_str()), (Stand::Starts, "ABCDEFGH"));
        r.program = UnixStream::connect(r.data.join("cable.sock")).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        r.turn();
        assert_eq!(r.hear(), (b'J', b"\0ABCDEFGH".to_vec()));
        r.say(b'S', b"nobody");
        r.turn();
        assert_eq!(r.cable.view().stand, Stand::Nobody);
        r.cable.enter(&mut r.machine, "ABCDEFGH", false);
        r.cable.line.as_mut().unwrap().way.since -= COMES;
        r.turn();
        assert_eq!(r.cable.view().stand, Stand::Over(End::Cut));
        // It can't be started at all.
        r.cable.start = Box::new(|_| Err(std::io::ErrorKind::NotFound.into()));
        r.cable.open(&mut r.machine, false);
        assert_eq!(r.cable.view().stand, Stand::Over(End::Failed));
        assert!(!r.data.join("cable.sock").exists());
        assert_eq!((r.cable.calls(false).len(), r.cable.view().stuck), (2, false), "that was seen on the page at once");
    }

    #[test]
    fn a_folder_that_cant_hold_the_socket_is_not_taken() {
        let place = |data: &Path| Cable::new(data.into(), Box::new(|_| Ok(()))).way(Vec::new()).unwrap().path.clone();
        let data = folder("cable-place");
        assert_eq!(place(&data), data.join("cable.sock"));
        // Too far down for a socket, or none can be made there.
        let deep = data.join("a".repeat(120));
        std::fs::create_dir_all(&deep).unwrap();
        for no in [deep, data.join("nowhere")] {
            let path = place(&no);
            assert!(!path.starts_with(&data) && path.as_os_str().len() <= PATH, "{path:?}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }
}
