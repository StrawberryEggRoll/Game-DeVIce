//! The way between the two ends of the link cable. It finds the other player over the internet by the code of a room and passes on
//! what the two Game Boys tell each other: every message once and in order, also when the connection was gone for a while.
//!
//!   cable SOCKET
//!
//! The mod waits on that socket and says there what it wants. The code stands on no command line, where others could read it.
//! Both ways a frame is its size (two bytes, the low one first), a letter, and the rest:
//!
//!   to here    H flags        open a room; its code comes back
//!              J flags code   go into that one. Flags: 1 = nobody but the relay gets to see the address of this computer
//!              W bytes        a message for the other side
//!   from here  C code         the room is open under this code
//!              S words        how it stands, see `Stand`
//!              W bytes        a message from the other side
//!
//! When the socket closes, this ends. Two players who are both behind a router are let through to each other by a relay (public
//! ones of n0, who make iroh); where that doesn't work, or isn't wanted, the relay carries everything. It can't read any of it.
//!
//! Between the two players the frames are the same:
//!
//!   I word count   first of all: that this side knows the code, and how many messages it has got so far. Whoever comes to the
//!                  room says it, and only then hears it too
//!   M bytes        a message
//!   K count        so many have arrived
mod flow;
mod room;

use std::sync::Arc;
use std::time::Duration;

use flow::Flow;
use iroh::endpoint::{Connection, ConnectionError, Endpoint, RecvStream, SendStream, VarInt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::Semaphore;
use tokio::sync::mpsc::{Receiver, Sender, UnboundedReceiver, UnboundedSender, channel, unbounded_channel};
use tokio::time::{Instant, sleep, timeout};

/// The two sides only talk if they both have this.
const WAY: &[u8] = b"game-device/cable/1";
/// So long the other side may be gone before this one gives up.
const PATIENCE: Duration = Duration::from_secs(180);
/// What has arrived is confirmed after so many messages, or when so much time has passed.
const CONFIRM: u64 = 64;
const SOON: Duration = Duration::from_millis(200);
/// So many frames of the other side may wait here. After that it is held up until there is room again.
const WAITING: usize = 256;
/// No message is longer than this.
const LONGEST: usize = 256;
/// The other side takes nothing any more, although it is there.
const TAKES: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
/// So many at once may knock at the room's door, and so long they have to say the word.
const DOORS: usize = 8;
const KNOCKS: Duration = Duration::from_secs(20);

/// Why a connection was closed.
const LEFT: u32 = 1;
const FULL: u32 = 2;
const WRONG: u32 = 3;

enum Event {
    /// From the mod: the letter and the rest. None = the socket is closed.
    Mod(Option<(u8, Vec<u8>)>),
    /// This computer's end is there.
    Ready(Box<Room>),
    /// A connection stands. Someone who has come to the room has said the word, and how many messages have got there.
    Met(Connection, SendStream, RecvStream, Option<u64>),
    /// No connection so far, and how it stands.
    Waits(&'static str),
    Said(Said),
    /// It goes over a relay (or not), and takes so long there and back.
    Goes(u32, bool, Duration),
}

/// From the other side, over the connection of that number.
enum Said {
    Frame(u32, u8, Vec<u8>),
    /// The connection is gone, for this reason.
    Gone(u32, u32),
}

fn frame(kind: u8, rest: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(3 + rest.len());
    f.extend(u16::try_from(1 + rest.len()).expect("a small message").to_le_bytes());
    f.push(kind);
    f.extend(rest);
    f
}

/// None = that was all, or it makes no sense.
async fn read(from: &mut (impl AsyncRead + Unpin)) -> Option<(u8, Vec<u8>)> {
    let size = usize::from(from.read_u16_le().await.ok()?).checked_sub(1).filter(|n| *n <= LONGEST)?;
    let kind = from.read_u8().await.ok()?;
    let mut rest = vec![0; size];
    from.read_exact(&mut rest).await.ok()?;
    Some((kind, rest))
}

/// What both say first.
fn hello(word: &[u8], got: u64) -> Vec<u8> {
    frame(b'I', &[word, &got.to_le_bytes()].concat())
}

/// How many messages have got to someone who says this. None = it doesn't know the word.
fn knows(word: &[u8], said: &[u8]) -> Option<u64> {
    let (theirs, got) = said.split_at_checked(word.len())?;
    (theirs == word).then(|| got.try_into().ok().map(u64::from_le_bytes)).flatten()
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    #[cfg(feature = "log")]
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_writer(std::io::stderr).init();
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("cable SOCKET\n\nThe mod Game DeVIce starts this when a link cable is plugged in.");
        std::process::exit(2);
    };
    let socket = UnixStream::connect(&path).await.unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(1);
    });
    Cable::new(socket).run().await;
}

/// The connection of now.
struct Line {
    conn: Connection,
    send: SendStream,
    /// The other side has said how far it is: messages may go.
    ready: bool,
}

struct Room {
    host: bool,
    code: Vec<u8>,
    secret: room::Secret,
    endpoint: Endpoint,
    /// The one player who may come back.
    other: Option<iroh::EndpointId>,
    lost: Instant,
}

struct Cable {
    mouth: tokio::net::unix::OwnedWriteHalf,
    events: UnboundedSender<Event>,
    inbox: UnboundedReceiver<Event>,
    /// What the other side says has a way of its own, with an end.
    says: Sender<Said>,
    said: Receiver<Said>,
    flow: Flow,
    stand: String,
    number: u32,
    line: Option<Line>,
    /// The mod has said what it wants.
    asked: bool,
    room: Option<Room>,
}

impl Cable {
    fn new(socket: UnixStream) -> Self {
        let (mut ears, mouth) = socket.into_split();
        let (events, inbox) = unbounded_channel();
        let to = events.clone();
        tokio::spawn(async move {
            loop {
                let said = read(&mut ears).await;
                let over = said.is_none();
                if to.send(Event::Mod(said)).is_err() || over {
                    return;
                }
            }
        });
        let (says, said) = channel(WAITING);
        Self { mouth, events, inbox, says, said, flow: Flow::default(), stand: String::new(), number: 0, line: None, asked: false, room: None }
    }

    async fn tell(&mut self, kind: u8, rest: &[u8]) {
        let _ = self.mouth.write_all(&frame(kind, rest)).await;
    }

    /// How it stands, if that has changed:
    /// `offline` (not at a relay yet), `open` (the room can be found, nobody is here yet), `looking`, `nobody` (no such room, but it goes on
    /// looking), `met direct|relay MS`, `lost` (it tries to get it back), and at the end `left`, `full`, `wrong` (another version, or no such code), `away` (gone for too long).
    async fn stands(&mut self, how: String) {
        if self.stand != how {
            self.tell(b'S', how.as_bytes()).await;
            self.stand = how;
        }
    }

    async fn run(mut self) {
        let (mut confirm, mut patience) = (None::<Instant>, None::<Instant>);
        loop {
            let far = Instant::now() + Duration::from_secs(3600);
            let next = confirm.unwrap_or(far).min(patience.unwrap_or(far));
            let event = tokio::select! {
                e = self.inbox.recv() => e,
                s = self.said.recv() => s.map(Event::Said),
                () = tokio::time::sleep_until(next) => None,
            };
            let now = Instant::now();
            let over = match event {
                None if patience.is_some_and(|t| now >= t) => Some("away"),
                None => None,
                Some(Event::Mod(None)) => {
                    self.leave(LEFT).await;
                    return;
                }
                Some(Event::Mod(Some((kind, rest)))) => self.wanted(kind, &rest).await,
                Some(Event::Ready(room)) => {
                    self.ready(*room).await;
                    None
                }
                Some(Event::Met(conn, send, recv, got)) => {
                    self.met(conn, send, recv, got).await;
                    None
                }
                Some(Event::Waits(why)) => {
                    // Someone who has been here is looked for quietly.
                    if self.room.as_ref().is_none_or(|r| r.other.is_none() || !r.host && self.flow.is_new()) {
                        self.stands(why.into()).await;
                    }
                    None
                }
                Some(Event::Said(Said::Frame(number, kind, rest))) if number == self.number && self.line.is_some() => self.said(kind, rest).await,
                Some(Event::Goes(number, relay, trip)) if number == self.number && self.line.as_ref().is_some_and(|l| l.ready) => {
                    self.goes(relay, trip).await;
                    None
                }
                Some(Event::Said(Said::Gone(number, why))) if number == self.number && self.line.is_some() => self.gone(why).await,
                Some(_) => None,
            };
            if let Some(why) = over {
                self.stands(why.into()).await;
                self.leave(LEFT).await;
                // The mod closes the socket when it has read that.
                while !matches!(self.inbox.recv().await, None | Some(Event::Mod(None))) {}
                return;
            }
            let unconfirmed = self.flow.unconfirmed();
            if unconfirmed >= CONFIRM || confirm.is_some_and(|t| now >= t) {
                confirm = None;
                self.confirm().await;
            } else if unconfirmed > 0 && confirm.is_none() {
                confirm = Some(now + SOON);
            }
            // The other side was here and isn't now.
            let missed = self.line.is_none() && self.room.as_ref().is_some_and(|r| r.other.is_some() && !self.flow.is_new());
            patience = missed.then(|| self.room.as_ref().map_or(now, |r| r.lost) + PATIENCE);
        }
    }

    /// Some = that is the end, for this reason.
    async fn wanted(&mut self, kind: u8, rest: &[u8]) -> Option<&'static str> {
        match (kind, rest) {
            (b'W', _) => {
                // The other side should have confirmed the first of so many long ago.
                if !self.flow.say(rest.to_vec()) {
                    return Some("away");
                }
                self.send(&frame(b'M', rest)).await;
            }
            (b'H' | b'J', [flags, code @ ..]) if !self.asked => {
                let host = kind == b'H';
                let code = if host { Some(room::code()) } else { room::read(code) };
                let Some(code) = code else { return Some("wrong") };
                self.asked = true;
                tokio::spawn(begin(host, code, flags & 1 != 0, self.events.clone()));
            }
            _ => {}
        }
        None
    }

    async fn ready(&mut self, room: Room) {
        if room.host {
            self.tell(b'C', &room.code).await;
            self.stands("offline".into()).await;
            tokio::spawn(open(room.endpoint.clone(), room.secret.word, self.events.clone()));
        } else {
            tokio::spawn(dial(room.endpoint.clone(), room.secret.key.public(), Duration::ZERO, self.events.clone()));
            self.stands("looking".into()).await;
        }
        self.room = Some(room);
    }

    /// A connection stands, to the room (whoever answers there has its key) or to someone who has said the word.
    async fn met(&mut self, conn: Connection, mut send: SendStream, mut recv: RecvStream, got: Option<u64>) {
        let Some(room) = &self.room else { return };
        if room.host && room.other.is_some_and(|o| o != conn.remote_id()) {
            conn.close(VarInt::from_u32(FULL), b"full");
            return;
        }
        let _ = send.write_all(&hello(&room.secret.word, self.flow.got())).await;
        if let Some(old) = self.line.take() {
            old.conn.close(VarInt::from_u32(0), b"again");
        }
        self.number += 1;
        let (number, to, of) = (self.number, self.says.clone(), conn.clone());
        tokio::spawn(async move {
            while let Some((kind, rest)) = read(&mut recv).await {
                if to.send(Said::Frame(number, kind, rest)).await.is_err() {
                    return;
                }
            }
            let why = match timeout(Duration::from_secs(3), of.closed()).await {
                Ok(ConnectionError::ApplicationClosed(c)) => u32::try_from(c.error_code.into_inner()).unwrap_or(0),
                Ok(_) => 0,
                // It says nothing any more, or nothing that makes sense.
                Err(_) => {
                    of.close(VarInt::from_u32(0), b"again");
                    0
                }
            };
            let _ = to.send(Said::Gone(number, why)).await;
        });
        let (of, to) = (conn.clone(), self.events.clone());
        tokio::spawn(async move {
            while of.close_reason().is_none() {
                let now = of.paths().iter().find(iroh::endpoint::Path::is_selected).map(|p| (p.is_relay(), p.rtt()));
                if now.is_some_and(|(relay, trip)| to.send(Event::Goes(number, relay, trip)).is_err()) {
                    return;
                }
                sleep(Duration::from_secs(1)).await;
            }
        });
        self.line = Some(Line { conn, send, ready: false });
        if let Some(got) = got {
            self.goes_on(got).await;
        }
    }

    /// Both know that they are right here, and so much has got to the other side. False = that can't be.
    async fn goes_on(&mut self, got: u64) -> bool {
        let (Some(line), Some(room)) = (&mut self.line, &mut self.room) else { return false };
        let Some(rows) = self.flow.from(got) else {
            line.conn.close(VarInt::from_u32(WRONG), b"wrong");
            self.line = None;
            return false;
        };
        line.ready = true;
        room.other = Some(line.conn.remote_id());
        let path = line.conn.paths().iter().find(iroh::endpoint::Path::is_selected).map(|p| (p.is_relay(), p.rtt()));
        let (relay, trip) = path.unwrap_or((true, Duration::ZERO));
        let all: Vec<u8> = rows.flat_map(|m| frame(b'M', m)).collect();
        self.send(&all).await;
        self.goes(relay, trip).await;
        true
    }

    async fn said(&mut self, kind: u8, rest: Vec<u8>) -> Option<&'static str> {
        let (Some(line), Some(room)) = (&self.line, &self.room) else { return None };
        match kind {
            b'I' if !line.ready => {
                let got = knows(&room.secret.word, &rest);
                let right = match got {
                    Some(got) => self.goes_on(got).await,
                    None => {
                        line.conn.close(VarInt::from_u32(WRONG), b"wrong");
                        self.line = None;
                        false
                    }
                };
                return (!right).then_some("wrong");
            }
            b'M' if line.ready => {
                self.flow.heard();
                self.tell(b'W', &rest).await;
            }
            b'K' if line.ready => {
                if !rest.try_into().is_ok_and(|n| self.flow.confirmed(u64::from_le_bytes(n))) {
                    line.conn.close(VarInt::from_u32(WRONG), b"wrong");
                }
            }
            _ => {}
        }
        None
    }

    async fn goes(&mut self, relay: bool, trip: Duration) {
        // Small changes are of no interest.
        let ms = trip.as_millis().max(1);
        let old: Option<u128> = self.stand.strip_prefix(if relay { "met relay " } else { "met direct " }).and_then(|n| n.parse().ok());
        if old.is_none_or(|old| ms.abs_diff(old) * 4 > old.max(20)) {
            self.stands(format!("met {} {ms}", if relay { "relay" } else { "direct" })).await;
        }
    }

    async fn confirm(&mut self) {
        let got = self.flow.confirm();
        self.send(&frame(b'K', &got.to_le_bytes())).await;
    }

    /// To the other side, if both are ready.
    async fn send(&mut self, what: &[u8]) {
        if let Some(line) = self.line.as_mut().filter(|l| l.ready)
            && timeout(TAKES, line.send.write_all(what)).await.is_err()
        {
            line.conn.close(VarInt::from_u32(0), b"again");
        }
    }

    async fn gone(&mut self, why: u32) -> Option<&'static str> {
        self.line = None;
        let room = self.room.as_mut()?;
        room.lost = Instant::now();
        match why {
            LEFT => return Some("left"),
            FULL => return Some("full"),
            WRONG => return Some("wrong"),
            _ => {}
        }
        if !room.host {
            tokio::spawn(dial(room.endpoint.clone(), room.secret.key.public(), Duration::from_millis(500), self.events.clone()));
        }
        let known = room.other.is_some();
        self.stands(if known { "lost" } else if self.room.as_ref().is_some_and(|r| r.host) { "open" } else { "looking" }.into()).await;
        None
    }

    async fn leave(&mut self, why: u32) {
        if let Some(line) = self.line.take() {
            line.conn.close(VarInt::from_u32(why), b"left");
        }
        if let Some(room) = self.room.take() {
            // So that the other side hears of it.
            let _ = timeout(Duration::from_secs(2), room.endpoint.close()).await;
        }
    }
}

/// Makes this computer's end, however often it takes.
async fn begin(host: bool, code: Vec<u8>, hidden: bool, to: UnboundedSender<Event>) {
    let secret = room::Secret::of(&code);
    loop {
        if let Ok(endpoint) = room::endpoint(host.then(|| secret.key.clone()), hidden, WAY).await {
            let _ = to.send(Event::Ready(Box::new(Room { host, code, secret, endpoint, other: None, lost: Instant::now() })));
            return;
        }
        if to.send(Event::Waits("offline")).is_err() {
            return;
        }
        sleep(Duration::from_secs(3)).await;
    }
}

/// Lets in whoever comes to the room and knows the word.
async fn open(endpoint: Endpoint, word: [u8; 16], to: UnboundedSender<Event>) {
    let (at, tell) = (endpoint.clone(), to.clone());
    tokio::spawn(async move {
        at.online().await;
        let _ = tell.send(Event::Waits("open"));
    });
    let doors = Arc::new(Semaphore::new(DOORS));
    while let Some(incoming) = endpoint.accept().await {
        let Ok(door) = doors.clone().try_acquire_owned() else {
            incoming.refuse();
            continue;
        };
        let to = to.clone();
        tokio::spawn(async move {
            let _door = door;
            let come = async {
                let conn = incoming.await.ok()?;
                let (send, mut recv) = conn.accept_bi().await.ok()?;
                let got = read(&mut recv).await.filter(|(kind, _)| *kind == b'I').and_then(|(_, said)| knows(&word, &said));
                if got.is_none() {
                    conn.close(VarInt::from_u32(WRONG), b"wrong");
                }
                Some(Event::Met(conn, send, recv, Some(got?)))
            };
            if let Ok(Some(met)) = timeout(KNOCKS, come).await {
                let _ = to.send(met);
            }
        });
    }
}

/// Goes to the room, however often it takes.
async fn dial(endpoint: Endpoint, room: iroh::EndpointId, wait: Duration, to: UnboundedSender<Event>) {
    sleep(wait).await;
    while !endpoint.is_closed() {
        let go = async {
            let conn = endpoint.connect(room, WAY).await.map_err(|_| ())?;
            let (send, recv) = conn.open_bi().await.map_err(|_| ())?;
            Ok::<_, ()>((conn, send, recv))
        };
        if let Ok(Ok((conn, send, recv))) = timeout(Duration::from_secs(10), go).await {
            let _ = to.send(Event::Met(conn, send, recv, None));
            return;
        }
        let online = timeout(Duration::from_secs(5), endpoint.online()).await.is_ok();
        if to.send(Event::Waits(if online { "nobody" } else { "offline" })).is_err() {
            return;
        }
        sleep(Duration::from_millis(700)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::{EndpointAddr, SecretKey};
    use tokio::task::JoinHandle;

    /// An open room, with the test as the mod that has opened it. It is found without the internet.
    struct Host {
        socket: UnixStream,
        at: EndpointAddr,
        word: [u8; 16],
        runs: JoinHandle<()>,
    }

    impl Host {
        async fn new() -> Self {
            let (socket, theirs) = UnixStream::pair().unwrap();
            let secret = room::Secret { key: SecretKey::generate(), word: [7; 16] };
            let (word, endpoint) = (secret.word, room::endpoint(Some(secret.key.clone()), false, WAY).await.unwrap());
            let port = endpoint.bound_sockets().iter().find(|s| s.is_ipv4()).unwrap().port();
            let at = EndpointAddr::new(endpoint.id()).with_ip_addr(([127, 0, 0, 1], port).into());
            let cable = Cable::new(theirs);
            let room = Room { host: true, code: b"ABCDEFGH".to_vec(), secret, endpoint, other: None, lost: Instant::now() };
            assert!(cable.events.send(Event::Ready(Box::new(room))).is_ok());
            let mut host = Self { socket, at, word, runs: tokio::spawn(cable.run()) };
            assert_eq!(host.hears().await, (b'C', b"ABCDEFGH".to_vec()));
            host
        }

        /// The next thing that the mod gets to hear, but for how the connection stands.
        async fn hears(&mut self) -> (u8, Vec<u8>) {
            loop {
                let said = timeout(Duration::from_secs(20), read(&mut self.socket)).await.expect("it says something").unwrap();
                if said.0 != b'S' {
                    return said;
                }
            }
        }

        async fn says(&mut self, message: &[u8]) {
            self.socket.write_all(&frame(b'W', message)).await.unwrap();
        }

        /// With its socket the program ends, whatever goes on.
        async fn ends(self) {
            drop(self.socket);
            timeout(Duration::from_secs(6), self.runs).await.expect("it ends with its socket").unwrap();
        }
    }

    /// Someone who comes to the room.
    struct Guest {
        _me: Endpoint,
        conn: Connection,
        send: SendStream,
        recv: RecvStream,
    }

    impl Guest {
        async fn new(host: &Host, first: &[u8]) -> Self {
            let me = room::endpoint(None, false, WAY).await.unwrap();
            let conn = me.connect(host.at.clone(), WAY).await.unwrap();
            let (mut send, recv) = conn.open_bi().await.unwrap();
            send.write_all(first).await.unwrap();
            Self { _me: me, conn, send, recv }
        }

        async fn hears(&mut self) -> Option<(u8, Vec<u8>)> {
            timeout(Duration::from_secs(20), read(&mut self.recv)).await.expect("it says something, or goes")
        }

        /// Why the host has closed the connection.
        async fn closed(&self) -> u32 {
            match timeout(Duration::from_secs(20), self.conn.closed()).await.expect("the host closes it") {
                ConnectionError::ApplicationClosed(c) => u32::try_from(c.error_code.into_inner()).unwrap(),
                other => panic!("{other}"),
            }
        }
    }

    #[tokio::test]
    async fn a_stranger_hears_nothing_and_changes_nothing() {
        let mut host = Host::new().await;
        let nonsense = [&hello(&[0; 16], 0)[..], &hello(&host.word[..15], 0), &hello(b"", 0), &frame(b'M', b"hello"), &[0, 0, 0], &[255; 400]];
        for first in nonsense {
            let mut stranger = Guest::new(&host, first).await;
            assert_eq!((stranger.hears().await, stranger.closed().await), (None, WRONG), "{first:?}");
        }
        // The player gets in all the same.
        let word = host.word;
        let mut player = Guest::new(&host, &hello(&word, 0)).await;
        assert_eq!(player.hears().await, Some((b'I', hello(&word, 0)[3..].to_vec())));
        player.send.write_all(&frame(b'M', b"one")).await.unwrap();
        assert_eq!(host.hears().await, (b'W', b"one".to_vec()));
        // And stays, whoever else comes: with the word it is another player, and the room is full.
        assert_eq!(Guest::new(&host, &hello(&[0; 16], 0)).await.closed().await, WRONG);
        let mut third = Guest::new(&host, &hello(&word, 0)).await;
        assert_eq!((third.hears().await, third.closed().await), (None, FULL));
        host.says(b"two").await;
        let said = async {
            loop {
                match player.hears().await.unwrap() {
                    (b'M', m) => return m,
                    (kind, _) => assert_eq!(kind, b'K'),
                }
            }
        };
        assert_eq!(said.await, b"two");
        host.ends().await;
        assert_eq!(player.closed().await, LEFT);
    }

    /// The door is never blocked for long by those who come and say nothing.
    #[tokio::test]
    async fn those_who_stand_in_the_door_are_few() {
        let host = Host::new().await;
        let mut quiet = Vec::new();
        for _ in 0..DOORS {
            quiet.push(Guest::new(&host, b"").await);
        }
        let me = room::endpoint(None, false, WAY).await.unwrap();
        assert!(me.connect(host.at.clone(), WAY).await.is_err(), "no more than that at once");
        quiet.pop().unwrap().conn.close(VarInt::from_u32(0), b"");
        let word = host.word;
        let mut player = loop {
            sleep(Duration::from_millis(100)).await;
            if let Ok(conn) = me.connect(host.at.clone(), WAY).await {
                let (mut send, recv) = conn.open_bi().await.unwrap();
                send.write_all(&hello(&word, 0)).await.unwrap();
                break Guest { _me: me, conn, send, recv };
            }
        };
        assert_eq!(player.hears().await.unwrap().0, b'I');
        host.ends().await;
    }

    #[tokio::test]
    async fn a_flood_is_held_up_and_nothing_of_it_is_lost() {
        let mut host = Host::new().await;
        let word = host.word;
        let mut player = Guest::new(&host, &hello(&word, 0)).await;
        player.hears().await;
        // The mod takes nothing for now.
        let mut n = 0u32;
        while timeout(Duration::from_secs(2), player.send.write_all(&frame(b'M', &[&n.to_le_bytes()[..], &[0; 100]].concat()))).await.is_ok() {
            n += 1;
            assert!(n < 100_000, "it takes everything");
        }
        println!("{n} messages went");
        for i in 0..n {
            assert_eq!(host.hears().await.1[..4], i.to_le_bytes());
        }
        // One that is too long is none.
        let mut other = Guest::new(&host, &frame(b'I', &[7; LONGEST + 1])).await;
        assert_eq!((other.hears().await, other.closed().await), (None, WRONG));
        host.ends().await;
    }

    #[tokio::test]
    async fn whoever_takes_nothing_is_let_go() {
        let mut host = Host::new().await;
        let word = host.word;
        let player = Guest::new(&host, &hello(&word, 0)).await;
        for _ in 0..40_000 {
            host.says(&[1; 128]).await;
        }
        assert_eq!(player.closed().await, 0);
        host.ends().await;
    }
}
