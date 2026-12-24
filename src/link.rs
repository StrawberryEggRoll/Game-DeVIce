//! A link cable between two Game Boys that are far apart.
//!
//! On a real cable a byte is there within a thousandth of a second, and the games count on that. Here it takes as long as
//! the way to the other player and back. So the Game Boy that sends stands still until the answer has come: the game
//! never learns how long that took, and a connection that is gone for a while only holds both up.
//!
//! Standing still for every byte would make a trade take minutes. So the side that listens tells the other what it will answer
//! next: it lets its machine run ahead for a moment, looks what is in the port each time, and takes the machine back. The side
//! that sends goes on with those answers at once and keeps the machine as it was before each. When a true answer differs, it goes
//! back to that byte and on from there with the true one. Nothing that the two games do together ever rests on a guess.
//!
//! Each side counts the time its Game Boy has run since the cable went in and tells the other how far it is. One that
//! does nothing with its port can run as it likes. One that waits for a byte must not get far ahead of the other, or the
//! byte would reach it when its game has given up already.
use std::collections::VecDeque;

/// A Game Boy's second, in the machine's ticks. All times here are in ticks.
pub const SECOND: i64 = 4_194_304;
/// The least that a byte takes (at double speed).
const BYTE: i64 = 2048;
/// A game that waits for less than this only looks at the port in passing.
const GLANCE: i64 = 1024;
/// How far a Game Boy that has long been waiting for a byte may be ahead of the other at most.
const LEAD: i64 = SECOND / 4;
/// Bytes that follow each other within this belong together.
const TOGETHER: i64 = SECOND / 10;
/// A game that has listened within this (two and a half frames) will listen again: one that looks for another player does so for
/// an instant in every frame. A byte for it is kept until then.
const LATELY: i64 = 175_560;
/// So many answers are promised in advance at most,
const PROMISES: usize = 128;
/// and so many at first, and after a wrong one.
const FEW: usize = 32;
/// So far the machine runs ahead for them.
const SIGHT: i64 = SECOND / 2;

/// What a Game Boy's link port does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Doing {
    #[default]
    Nothing,
    /// It waits for a byte at the other one's clock.
    Listens,
    /// It sends a byte at its own clock.
    Sends,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Port {
    /// How long the machine has run.
    pub now: i64,
    /// How long a byte takes at the speed it runs at.
    pub byte: i64,
    /// What it would send.
    pub out: u8,
    pub doing: Doing,
    /// The game has set the port going, or stopped it, since it was last looked at.
    pub written: bool,
}

/// A Game Boy with a cable in its port.
pub trait Machine {
    /// All of it at some moment.
    type Shot;
    fn port(&mut self) -> Port;
    /// The byte in the port has been sent, or taken; `byte` came for it.
    fn end(&mut self, byte: u8);
    /// Goes on with the frame, or begins one with these keys: until it is over (true), until then, or until the game writes
    /// to the port's control.
    fn run(&mut self, keys: u8, begin: bool, until: i64) -> bool;
    /// This moment, to come `back` to. It may go into an old one that is of no use any more.
    fn shoot(&mut self, old: Option<Self::Shot>) -> Self::Shot;
    fn back(&mut self, to: &Self::Shot);
    /// Until this is off again nobody sees or hears what it does.
    fn rehearse(&mut self, on: bool);
}

/// The way to the other side. What is said arrives there, and in this order.
pub trait Wire {
    fn say(&mut self, word: Word);
    /// The next word that has arrived, if there is one.
    fn hear(&mut self) -> Option<Word>;
}

/// What the two sides tell each other. `turn` = how often the speaker has gone back so far: what it said before that is void.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Word {
    /// So far I am, and I have sent nothing before that. My port listens (or not) since then.
    At { turn: u8, now: i64, listens: bool, since: i64 },
    /// A byte, sent from `at` to `over`. I don't go on without its answer, or a promise for it.
    Byte { turn: u8, at: i64, over: i64, byte: u8 },
    /// The answer to the oldest byte that has none: what was in my port. None = nobody listened.
    Answer { now: i64, byte: Option<u8> },
    /// What I expect to answer to the next bytes, after those I have promised already.
    Next(Vec<u8>),
}

impl Word {
    /// As it goes over the wire: a letter, then its numbers.
    pub fn write(&self) -> Vec<u8> {
        let mut to = Vec::with_capacity(20);
        match self {
            Self::At { turn, now, listens, since } => {
                to.extend([if *listens { b'L' } else { b'N' }, *turn]);
                to.extend(now.to_le_bytes());
                to.extend(since.to_le_bytes());
            }
            Self::Byte { turn, at, over, byte } => {
                to.extend([b'B', *turn, *byte]);
                to.extend(at.to_le_bytes());
                to.extend(over.to_le_bytes());
            }
            Self::Answer { now, byte } => {
                to.extend([if byte.is_some() { b'A' } else { b'X' }, byte.unwrap_or(0)]);
                to.extend(now.to_le_bytes());
            }
            Self::Next(bytes) => {
                to.push(b'F');
                to.extend(bytes);
            }
        }
        to
    }

    /// None = that is no word (or one with a time that can't be).
    pub fn read(from: &[u8]) -> Option<Self> {
        let time = |at: usize| {
            let n = i64::from_le_bytes(from.get(at..at + 8)?.try_into().ok()?);
            (0..=i64::MAX / 4).contains(&n).then_some(n)
        };
        let (word, size) = match from.first()? {
            c @ (b'L' | b'N') => (Self::At { now: time(2)?, listens: *c == b'L', since: time(10)?, turn: from[1] }, 18),
            b'B' => {
                let (at, over) = (time(3)?, time(11)?);
                if !(at + BYTE..=at + SECOND).contains(&over) {
                    return None;
                }
                (Self::Byte { turn: from[1], at, over, byte: from[2] }, 19)
            }
            c @ (b'A' | b'X') => (Self::Answer { now: time(2)?, byte: (*c == b'A').then_some(from[1]) }, 10),
            b'F' if (2..=1 + PROMISES).contains(&from.len()) => (Self::Next(from[1..].to_vec()), from.len()),
            _ => return None,
        };
        (from.len() == size).then_some(word)
    }
}

/// My byte on its way.
#[derive(Clone, Copy, Debug)]
struct Mine {
    at: i64,
    over: i64,
    byte: u8,
    /// The other side was told of it and owes an answer. Else it is known to do nothing, and word of where it is will do.
    asked: bool,
    answer: Option<Option<u8>>,
    /// The game has written to the port since.
    stale: bool,
}

/// The other side's.
#[derive(Clone, Copy, Debug)]
struct Theirs {
    over: i64,
    byte: u8,
}

/// Where the machine is with the link. It goes back together with the machine.
#[derive(Clone, Copy, Debug)]
struct Moment {
    /// The link's time is the machine's and this.
    ahead: i64,
    port: Port,
    mine: Option<Mine>,
    listens: Option<i64>,
    /// When it listened last.
    stopped: i64,
    /// The last byte that was taken here: when it was over there, and when here; how long after the one before, and what it was.
    last: Option<(i64, i64)>,
    gap: Option<i64>,
    byte: u8,
    /// The last time anything went through.
    active: i64,
    /// In the middle of a frame.
    within: bool,
    counts: Counts,
}

/// A byte of mine that the game has gone on from with a promised answer: how all was just before that.
struct Open<S> {
    shot: S,
    moment: Moment,
    reply: u8,
}

pub struct Link<M: Machine> {
    /// Settles which of two bytes sent at the very same time comes first.
    host: bool,
    me: Moment,
    theirs: VecDeque<Theirs>,
    /// The other side: how far it is, whether it listens, and since when.
    they: (i64, bool, i64),
    told: (i64, bool),
    keys: u8,
    /// Mine that wait for their true answers, and the promised answers that are left.
    open: VecDeque<Open<M::Shot>>,
    known: VecDeque<u8>,
    turn: u8,
    /// What I have promised for the next bytes.
    promised: VecDeque<u8>,
    their_turn: u8,
    /// So many promises next time, but not while more than a few are left, or before so many bytes have come.
    many: usize,
    few: usize,
    rest: u32,
    pause: u32,
    spare: Vec<M::Shot>,
    /// The other side does what this one never would.
    broken: bool,
    pub went_back: u64,
}

/// For a look at how it goes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub sent: u64,
    pub taken: u64,
    /// Bytes for which nobody was there.
    pub lost: u64,
}

impl<M: Machine> Link<M> {
    /// The cable goes in.
    pub fn new(m: &mut M, host: bool) -> Self {
        let port = m.port();
        let me = Moment {
            ahead: -port.now,
            port,
            mine: None,
            listens: (port.doing == Doing::Listens).then_some(0),
            stopped: 0,
            last: None,
            gap: None,
            byte: 0xff,
            active: -SECOND,
            within: false,
            counts: Counts::default(),
        };
        Self {
            host,
            me,
            theirs: VecDeque::new(),
            they: (0, false, 0),
            told: (-1, false),
            keys: 0,
            open: VecDeque::new(),
            known: VecDeque::new(),
            turn: 0,
            promised: VecDeque::new(),
            their_turn: 0,
            many: FEW,
            few: 0,
            rest: 0,
            pause: 1,
            spare: Vec::new(),
            broken: false,
            went_back: 0,
        }
    }

    fn now(&self) -> i64 {
        self.me.port.now + self.me.ahead
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn counts(&self) -> Counts {
        self.me.counts
    }

    /// The other side can't go on until this one has got further.
    pub fn is_awaited(&self) -> bool {
        !self.theirs.is_empty()
    }

    /// Everything that the game has done is certain. Until then its save must not go to the disk.
    pub fn is_settled(&self) -> bool {
        self.open.is_empty()
    }

    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// The machine is in the middle of a frame.
    pub fn is_within(&self) -> bool {
        self.me.within
    }

    /// Nothing has gone through for a while.
    pub fn is_quiet(&self) -> bool {
        self.now() - self.me.active > SECOND / 4
    }

    /// The cable goes out: back to what is certain.
    pub fn pull(mut self, m: &mut M) {
        if let Some(open) = self.open.pop_front() {
            m.back(&open.shot);
        }
    }

    /// Goes on with the frame. True = it is over; false = it can only go on when something has arrived.
    pub fn frame(&mut self, m: &mut M, wire: &mut impl Wire, keys: u8) -> bool {
        self.keys = keys;
        loop {
            self.attend(m, wire);
            let until = self.until();
            if self.now() >= until {
                self.tell(wire);
                return false;
            }
            let over = m.run(keys, !self.me.within, until - self.me.ahead);
            self.me.within = !over;
            self.look(m, wire);
            if over {
                self.attend(m, wire);
                self.tell(wire);
                // An answer may have taken it back into the middle of a frame.
                if !self.me.within {
                    return true;
                }
            }
        }
    }

    /// Takes in what has arrived and answers what can be answered without going on.
    pub fn attend(&mut self, m: &mut M, wire: &mut impl Wire) {
        while let Some(word) = wire.hear() {
            self.heard(m, word);
        }
        while self.settle(m, wire) {}
        self.promise(m, wire);
    }

    fn heard(&mut self, m: &mut M, word: Word) {
        let there = match word {
            Word::At { turn, now, listens, since } if turn == self.their_turn => {
                self.they = (now, listens, since);
                now
            }
            Word::Byte { turn, at, over, byte } if turn == self.their_turn => {
                self.theirs.push_back(Theirs { over, byte });
                self.broken |= self.theirs.len() > 2 * PROMISES;
                self.they = (over, false, at);
                at
            }
            Word::At { .. } | Word::Byte { .. } => return,
            Word::Answer { now, byte } => {
                self.answered(m, byte);
                self.they.0 = self.they.0.max(now);
                if byte.is_some() {
                    (self.they.1, self.they.2) = (false, now);
                }
                now
            }
            Word::Next(replies) => {
                self.known.extend(replies);
                // Each that has been used waits here for its true answer, with the machine as it was.
                self.broken |= self.known.len() + self.open.len() > 2 * PROMISES;
                return;
            }
        };
        // As long as nothing goes through, the one that is behind (its game was paused, say) moves up at once: how long a
        // Game Boy has run while the other did nothing with the cable matters to no game.
        if there > self.now() && self.me.mine.is_none() && self.open.is_empty() && self.is_quiet() {
            let by = there - self.now();
            self.me.ahead += by;
            self.me.listens = self.me.listens.map(|since| since + by);
        }
    }

    /// The true answer to the oldest byte of mine.
    fn answered(&mut self, m: &mut M, byte: Option<u8>) {
        let promise = match self.open.pop_front() {
            // The game has gone on from there. If it was right to, that is all.
            Some(open) => {
                let (promise, right) = (Some(open.reply), Some(open.reply) == byte);
                if !right {
                    m.back(&open.shot);
                    self.me = open.moment;
                    self.told = (-1, false);
                    self.went_back += 1;
                    self.spare.extend(self.open.drain(..).map(|o| o.shot));
                }
                self.spare.push(open.shot);
                if right {
                    return;
                }
                promise
            }
            None => self.known.pop_front(),
        };
        let Some(mine) = self.me.mine.as_mut().filter(|m| m.asked && m.answer.is_none()) else {
            self.broken = true;
            return;
        };
        mine.answer = Some(byte);
        if promise.is_some() && promise != byte {
            self.known.clear();
            self.turn = self.turn.wrapping_add(1);
        }
    }

    /// When the other side's byte goes in here: not before it is over there, and not sooner after the last one than it was
    /// sent after that.
    fn due(&self, t: Theirs) -> i64 {
        match self.me.last {
            Some((there, here)) if t.over - there < TOGETHER => t.over.max(here + (t.over - there)),
            _ => t.over,
        }
    }

    /// When it is answered at the latest: a game that looks for the other one gets the byte when it listens next.
    fn answer_by(&self, t: Theirs) -> i64 {
        let due = self.due(t);
        if self.me.listens.is_none() && self.is_quiet() { due.max(self.me.stopped + LATELY) } else { due }
    }

    /// How far it may go now.
    fn until(&self) -> i64 {
        if let Some(mine) = self.me.mine {
            return mine.over;
        }
        if let Some(&theirs) = self.theirs.front() {
            return self.answer_by(theirs);
        }
        let Some(since) = self.me.listens else { return i64::MAX / 2 };
        // Before this the other side can't have a byte for me. The longer the game has been waiting already, the less it
        // matters if one comes a little late.
        let sure = self.they.0 + BYTE;
        let mut until = if sure >= since { (2 * sure - since).min(sure + LEAD) } else { sure };
        if let Some((there, here)) = self.me.last.filter(|l| self.they.0 - l.0 < TOGETHER) {
            until = until.max(sure + here - there);
        }
        until.max(since + GLANCE)
    }

    /// Something of what is due now. False = nothing is.
    fn settle(&mut self, m: &mut M, wire: &mut impl Wire) -> bool {
        let now = self.now();
        if let Some(mine) = &mut self.me.mine {
            if !mine.asked && mine.answer.is_none() {
                let (there, listens, since) = self.they;
                if !self.theirs.is_empty() {
                    mine.answer = Some(None);
                    return true;
                }
                if listens || since > mine.at || there - since < LATELY {
                    mine.asked = true;
                    wire.say(Word::Byte { turn: self.turn, at: mine.at, over: mine.over, byte: mine.byte });
                    return true;
                }
                // Whoever isn't there when a byte starts misses it.
                if there >= mine.at {
                    mine.answer = Some(None);
                    return true;
                }
            }
            if now >= mine.over {
                // In the middle of a row of bytes a promise will do for now.
                if mine.answer.is_none() && mine.asked && mine.at - self.me.active < TOGETHER {
                    if let Some(reply) = self.known.pop_front() {
                        let shot = m.shoot(self.spare.pop());
                        self.open.push_back(Open { shot, moment: self.me, reply });
                        return self.sent(m, wire, Some(reply));
                    }
                }
                if let Some(answer) = mine.answer {
                    return self.sent(m, wire, answer);
                }
            }
        }
        let Some(&theirs) = self.theirs.front() else { return false };
        // The oldest byte of mine that waits for its answer.
        let answer = match self.open.front().map_or(self.me.mine, |o| o.moment.mine) {
            // Both send, and each waits for the other's answer. The byte that is over first finds nobody listening; then that side
            // goes on and answers the other's.
            Some(mine) if mine.asked && (theirs.over < mine.over || (theirs.over == mine.over && !self.host)) => None,
            Some(_) => return false,
            None if now < self.answer_by(theirs) => return false,
            None => self.me.listens.map(|_| self.me.port.out),
        };
        self.theirs.pop_front();
        if answer.is_some() {
            let me = &mut self.me;
            me.gap = me.last.map(|l| theirs.over - l.0).filter(|gap| *gap < TOGETHER);
            me.last = Some((theirs.over, now));
            me.byte = theirs.byte;
            me.active = now;
            me.counts.taken += 1;
            me.listens = None;
            me.stopped = now;
            self.rest = self.rest.saturating_sub(1);
            m.end(theirs.byte);
        }
        if self.promised.pop_front().is_some_and(|promise| Some(promise) != answer) {
            // The other side has gone on with the wrong answer. It comes back to this byte, and all that it sent after it is void.
            self.promised.clear();
            self.theirs.clear();
            self.their_turn = self.their_turn.wrapping_add(1);
            self.they = (theirs.over, false, theirs.over);
            (self.many, self.rest) = (FEW, 0);
        }
        wire.say(Word::Answer { now, byte: answer });
        self.look(m, wire);
        true
    }

    /// My byte is through, or nobody took it.
    fn sent(&mut self, m: &mut M, wire: &mut impl Wire, answer: Option<u8>) -> bool {
        let stale = self.me.mine.take().is_some_and(|mine| mine.stale);
        if answer.is_some() {
            self.me.active = self.now();
            self.me.counts.sent += 1;
        } else {
            self.me.counts.lost += 1;
        }
        if stale {
            self.me.port.written = true;
            self.changed(wire);
        } else {
            m.end(answer.unwrap_or(0xff));
            self.look(m, wire);
        }
        true
    }

    fn look(&mut self, m: &mut M, wire: &mut impl Wire) {
        let written = self.me.port.written;
        self.me.port = m.port();
        self.me.port.written |= written;
        self.changed(wire);
    }

    /// The game has done something with the port.
    fn changed(&mut self, wire: &mut impl Wire) {
        if !std::mem::take(&mut self.me.port.written) {
            return;
        }
        let now = self.now();
        if let Some(mine) = self.me.mine.as_mut().filter(|m| m.asked) {
            mine.stale = true;
            return;
        }
        self.me.mine = None;
        if self.me.port.doing == Doing::Listens {
            self.me.listens.get_or_insert(now);
            return;
        }
        if self.me.listens.take().is_some() {
            self.me.stopped = now;
        }
        if self.me.port.doing == Doing::Sends {
            // While nothing goes on over there, word of that comes with every frame. That is sooner than an answer.
            let asked = self.they.1 || !self.is_quiet();
            let mine = Mine { at: now, over: now + self.me.port.byte.max(BYTE), byte: self.me.port.out, asked, answer: None, stale: false };
            if asked {
                wire.say(Word::Byte { turn: self.turn, at: mine.at, over: mine.over, byte: mine.byte });
            }
            self.me.mine = Some(mine);
        }
    }

    /// Tells the other side how far this one is.
    fn tell(&mut self, wire: &mut impl Wire) {
        let (now, listens) = (self.now(), self.me.listens.is_some());
        // It stands still: the other side knows that already.
        if self.me.mine.is_some_and(|m| m.asked) || self.told == (now, listens) {
            return;
        }
        self.told = (now, listens);
        wire.say(Word::At { turn: self.turn, now, listens, since: self.me.listens.unwrap_or(self.me.stopped) });
    }

    /// Bytes come in a row: tells the other side what this one will most likely answer to the next ones.
    fn promise(&mut self, m: &mut M, wire: &mut impl Wire) {
        let (Some(gap), Some((_, last))) = (self.me.gap, self.me.last) else { return };
        if self.rest > 0 || self.promised.len() > self.few || self.me.mine.is_some() || !self.open.is_empty() {
            return;
        }
        let shot = m.shoot(self.spare.pop());
        m.rehearse(true);
        let (mut port, mut within) = (self.me.port, self.me.within);
        let end = port.now + SIGHT;
        let mut due = last - self.me.ahead + gap;
        let mut next = Vec::new();
        'bytes: while next.len() < self.many {
            while port.doing != Doing::Listens || port.now < due {
                if port.doing == Doing::Sends || port.now >= end {
                    break 'bytes;
                }
                let until = if port.doing == Doing::Listens { due.min(end) } else { end };
                within = !m.run(self.keys, !within, until);
                port = m.port();
            }
            next.push(port.out);
            // What will come nobody knows. In many places it is the same again, in most it doesn't matter.
            m.end(self.me.byte);
            port = m.port();
            due = port.now + gap;
        }
        m.back(&shot);
        m.rehearse(false);
        self.spare.push(shot);
        // What has been promised already must come out again, or something is about to go wrong anyway.
        let old = self.promised.len();
        if next.len() > old && next.iter().zip(&self.promised).all(|(a, b)| a == b) {
            let more = next.split_off(old);
            self.promised.extend(&more);
            wire.say(Word::Next(more));
            (self.many, self.few, self.pause) = ((2 * self.many).min(PROMISES), 2 * self.promised.len() / 3, 1);
        } else {
            (self.rest, self.pause) = (self.pause, (2 * self.pause).min(64));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: i64 = 70_224;

    /// What a made-up game does next with its port.
    #[derive(Clone, Copy)]
    enum Do {
        Wait(i64),
        /// Puts a byte in and sends it.
        Send(u8),
        /// Puts a byte in and listens.
        Listen(u8),
        /// Stops whatever the port does.
        Stop,
        /// Until the byte is through.
        Through,
        /// The same, but for so long at most; then it goes on at that step.
        ThroughOr(i64, usize),
        /// Goes on at that step if one of the two connecting bytes has come. The game notes that when it comes, whatever it is doing.
        IfMet(usize),
        Goto(usize),
        /// Sends or listens with the next of its own bytes and keeps what comes, until all are through.
        All { sends: bool, gap: i64 },
        /// So many bytes, sent or listened for, each made up from the number of the row and what is in the log; `minds` = also from
        /// what came last.
        Row { sends: bool, n: usize, gap: i64, minds: bool, seed: u8 },
        /// Sends the same byte once a frame until something else than 0x60 comes back.
        Ask(u8),
        /// Listens with 0x60, and with 0x61 from that time on, until that has been taken.
        Tell(i64),
        End,
    }
    use Do::*;

    /// A Game Boy that plays a list of steps.
    #[derive(Clone)]
    struct Toy {
        now: i64,
        deadline: i64,
        steps: Vec<Do>,
        at: usize,
        until: i64,
        port: Port,
        byte: i64,
        came: Option<u8>,
        last: u8,
        met: u8,
        data: Vec<u8>,
        got: Vec<u8>,
        /// A byte came although the last one hadn't been dealt with.
        lost: bool,
        /// Everything that went through the port: whether it sent, what was in it, what came.
        log: Vec<(bool, u8, u8)>,
        /// Nobody is looking.
        rehearses: bool,
        /// How long it has run like that.
        unseen: i64,
    }

    impl Toy {
        fn new(steps: Vec<Do>, data: Vec<u8>) -> Self {
            let port = Port { byte: 4096, ..Port::default() };
            Self { now: 0, deadline: 0, steps, at: 0, until: -1, port, byte: 4096, came: None, last: 0xff, met: 0, data, got: Vec::new(), lost: false, log: Vec::new(), rehearses: false, unseen: 0 }
        }

        fn write(&mut self, doing: Doing, out: Option<u8>) {
            self.port.doing = doing;
            self.port.out = out.unwrap_or(self.port.out);
            self.port.written = true;
            self.came = None;
        }

        /// One step, if it takes no time; else how long it takes at most. True = the port was written to.
        fn step(&mut self) -> Result<bool, i64> {
            match self.steps[self.at] {
                Wait(t) => {
                    if self.until < 0 {
                        self.until = self.now + t;
                    }
                    if self.now < self.until {
                        return Err(self.until - self.now);
                    }
                    self.until = -1;
                    self.at += 1;
                }
                Send(b) => {
                    self.write(Doing::Sends, Some(b));
                    self.at += 1;
                    return Ok(true);
                }
                Listen(b) => {
                    self.write(Doing::Listens, Some(b));
                    self.at += 1;
                    return Ok(true);
                }
                Stop => {
                    self.write(Doing::Nothing, None);
                    self.at += 1;
                    return Ok(true);
                }
                Through => match self.came.take() {
                    Some(b) => {
                        self.last = b;
                        self.at += 1;
                    }
                    None => return Err(i64::MAX / 4),
                },
                ThroughOr(t, other) => {
                    if self.until < 0 {
                        self.until = self.now + t;
                    }
                    if let Some(b) = self.came.take() {
                        self.last = b;
                        self.at += 1;
                    } else if self.now >= self.until {
                        self.at = other;
                    } else {
                        return Err(self.until - self.now);
                    }
                    self.until = -1;
                }
                IfMet(to) => self.at = if self.met > 0 { to } else { self.at + 1 },
                Goto(to) => self.at = to,
                All { sends, gap } => {
                    if self.until >= 0 {
                        if self.now < self.until {
                            return Err(self.until - self.now);
                        }
                        self.until = -1;
                        let b = self.data[self.got.len()];
                        self.write(if sends { Doing::Sends } else { Doing::Listens }, Some(b));
                        return Ok(true);
                    }
                    if let Some(b) = self.came.take() {
                        self.got.push(b);
                    } else if self.port.doing != Doing::Nothing {
                        return Err(i64::MAX / 4);
                    }
                    if self.got.len() == self.data.len() {
                        self.at += 1;
                    } else {
                        self.until = self.now + gap;
                    }
                }
                Row { sends, n, gap, minds, seed } => {
                    if self.until >= 0 {
                        if self.now < self.until {
                            return Err(self.until - self.now);
                        }
                        self.until = -1;
                        let last = if minds { self.last } else { 0 };
                        let b = (last ^ seed).wrapping_mul(29).wrapping_add((self.got.len() as u8).wrapping_mul(7)) & 0x7f;
                        self.write(if sends { Doing::Sends } else { Doing::Listens }, Some(b));
                        return Ok(true);
                    }
                    if let Some(b) = self.came.take() {
                        self.last = b;
                        self.got.push(b);
                    } else if self.port.doing != Doing::Nothing {
                        return Err(i64::MAX / 4);
                    }
                    if self.got.len() == n {
                        self.got.clear();
                        self.at += 1;
                    } else {
                        self.until = self.now + gap;
                    }
                }
                Ask(b) => {
                    if self.until >= 0 && self.now < self.until {
                        return Err(self.until - self.now);
                    }
                    self.until = -1;
                    match self.came.take() {
                        Some(0x60) => self.until = self.now + FRAME,
                        Some(_) => self.at += 1,
                        None if self.port.doing == Doing::Nothing => {
                            self.write(Doing::Sends, Some(b));
                            return Ok(true);
                        }
                        None => return Err(i64::MAX / 4),
                    }
                }
                Tell(from) => {
                    let b = if self.now < from { 0x60 } else { 0x61 };
                    if self.came.take().is_some() && self.log.last().is_some_and(|l| l.1 == 0x61) {
                        self.at += 1;
                    } else if self.port.doing == Doing::Nothing {
                        self.write(Doing::Listens, Some(b));
                        return Ok(true);
                    } else if self.port.out != b {
                        self.port.out = b;
                    } else {
                        return Err(if self.now < from { from - self.now } else { i64::MAX / 4 });
                    }
                }
                End => return Err(i64::MAX / 4),
            }
            Ok(false)
        }
    }

    impl Machine for Toy {
        type Shot = Toy;
        fn shoot(&mut self, _: Option<Toy>) -> Toy {
            self.clone()
        }
        fn back(&mut self, to: &Toy) {
            let (rehearses, unseen) = (self.rehearses, self.unseen);
            *self = Self { rehearses, unseen, ..to.clone() };
        }
        fn rehearse(&mut self, on: bool) {
            assert_ne!(self.rehearses, on);
            self.rehearses = on;
        }
        fn port(&mut self) -> Port {
            let p = Port { now: self.now, byte: self.byte, ..self.port };
            self.port.written = false;
            p
        }
        fn end(&mut self, byte: u8) {
            assert_ne!(self.port.doing, Doing::Nothing, "a byte for a port that does nothing");
            self.lost |= self.came.is_some();
            self.log.push((self.port.doing == Doing::Sends, self.port.out, byte));
            self.came = Some(byte);
            if self.met == 0 && (1..=2).contains(&byte) {
                self.met = byte;
            }
            (self.port.doing, self.port.out) = (Doing::Nothing, byte);
        }
        fn run(&mut self, _: u8, begin: bool, until: i64) -> bool {
            assert!(until > self.now, "it has to get on");
            if begin {
                self.deadline += FRAME;
            }
            let (stop, was) = (until.min(self.deadline), self.now);
            while self.now < stop {
                match self.step() {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(t) => self.now = stop.min(self.now + t),
                }
            }
            if self.rehearses {
                self.unseen += self.now - was;
            }
            self.now >= self.deadline
        }
    }

    /// Two of them with a wire between them on which everything takes a while; time in microseconds.
    struct Table {
        toys: [Toy; 2],
        links: [Link<Toy>; 2],
        ends: [End2; 2],
        next: [i64; 2],
        clock: i64,
        delay: i64,
        jitter: i64,
        seed: u64,
        /// This side does nothing until then.
        paused: [i64; 2],
    }

    #[derive(Default)]
    struct End2 {
        inbox: VecDeque<(i64, Word)>,
        now: i64,
        said: Vec<Word>,
    }

    impl Wire for End2 {
        fn say(&mut self, word: Word) {
            self.said.push(Word::read(&word.write()).expect("it reads as it was written"));
        }
        fn hear(&mut self) -> Option<Word> {
            self.inbox.pop_front_if(|w| w.0 <= self.now).map(|w| w.1)
        }
    }

    impl Table {
        fn new(steps: [Vec<Do>; 2], data: [Vec<u8>; 2], delay: i64, jitter: i64) -> Self {
            let [a, b] = steps;
            let [da, db] = data;
            let mut toys = [Toy::new(a, da), Toy::new(b, db)];
            let links = [Link::new(&mut toys[0], true), Link::new(&mut toys[1], false)];
            Self { toys, links, ends: Default::default(), next: [0, 0], clock: 0, delay, jitter, seed: 7, paused: [0, 0] }
        }

        /// Goes on until `done`, or so many seconds; gives how long it took.
        fn play(&mut self, seconds: f64, done: impl Fn(&Self) -> bool) -> Option<f64> {
            let end = self.clock + (seconds * 1e6) as i64;
            while self.clock < end {
                for i in 0..2 {
                    if self.clock < self.paused[i] {
                        self.next[i] = self.clock;
                        continue;
                    }
                    self.ends[i].now = self.clock;
                    if self.clock - self.next[i] > 100_000 {
                        self.next[i] = self.clock;
                    }
                    self.links[i].attend(&mut self.toys[i], &mut self.ends[i]);
                    if self.clock >= self.next[i] || self.links[i].is_awaited() {
                        if self.links[i].frame(&mut self.toys[i], &mut self.ends[i], 0) {
                            self.next[i] += 16_743;
                        }
                    }
                    for word in std::mem::take(&mut self.ends[i].said) {
                        self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                        let late = if self.jitter > 0 { (self.seed >> 33) as i64 % self.jitter } else { 0 };
                        let inbox = &mut self.ends[1 - i].inbox;
                        let at = (self.clock + self.delay + late).max(inbox.back().map_or(0, |w| w.0));
                        inbox.push_back((at, word));
                    }
                }
                if done(self) {
                    return Some(self.clock as f64 / 1e6);
                }
                self.clock += 100;
            }
            None
        }
    }

    impl Table {
        /// What one of them has sent and the other has taken is the same, both ways.
        fn agrees(&self) -> bool {
            let sent = |t: &Toy| t.log.iter().filter(|l| l.0 && l.2 != 0xff).map(|l| (l.1, l.2)).collect::<Vec<_>>();
            let taken = |t: &Toy| t.log.iter().filter(|l| !l.0).map(|l| (l.2, l.1)).collect::<Vec<_>>();
            let [a, b] = &self.toys;
            sent(a) == taken(b) && sent(b) == taken(a)
        }
    }

    fn bytes(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(37).wrapping_add(seed) & 0x7f).collect()
    }

    const WAYS: [(i64, i64); 6] = [(0, 0), (300, 100), (10_000, 2_000), (40_000, 15_000), (75_000, 0), (150_000, 60_000)];

    /// What one game sends the other gets, however long the way is and whichever of them is ahead.
    #[test]
    fn every_byte_arrives_once_and_in_order() {
        for (delay, jitter) in WAYS {
            for lag in [0, 3 * FRAME, 40 * FRAME] {
                for first in [0, 1] {
                    let (a, b) = (bytes(300, 1), bytes(300, 99));
                    // The one that listens is ready first; 2 ms from byte to byte, 100 microseconds to get ready again.
                    let mut sends = vec![Wait(lag + 9 * FRAME), All { sends: true, gap: 8_400 }, End];
                    let mut listens = vec![Wait(lag), All { sends: false, gap: 420 }, End];
                    if first == 1 {
                        std::mem::swap(&mut sends, &mut listens);
                    }
                    let mut t = Table::new([sends, listens], [a.clone(), b.clone()], delay, jitter);
                    let took = t.play(200.0, |t| t.toys.iter().all(|t| t.got.len() == 300));
                    let took = took.unwrap_or_else(|| panic!("{delay} {jitter} {lag} {first}: {:?} {:?}", t.links[0].counts(), t.links[1].counts()));
                    assert!(t.toys[0].got == b && t.toys[1].got == a, "{delay} {jitter} {lag} {first}");
                    assert!(!t.toys[0].lost && !t.toys[1].lost && t.links.iter().all(|l| l.counts().lost == 0) && t.agrees());
                    // Three ways there and back at the start, one at the end, and the bytes at the pace of a real cable.
                    let way = (2 * delay + jitter) as f64 / 1e6;
                    assert!(took < lag as f64 / SECOND as f64 + 0.6 + 5.0 * way + 300.0 * 0.0035, "{delay} {jitter}: {took}");
                }
            }
        }
    }

    /// The desk in Gold, Silver and Crystal: whoever comes first tries once a frame; the second one listens for three frames
    /// and is found in that time, or not at all.
    #[test]
    fn the_first_at_the_desk_finds_the_second() {
        for (delay, jitter) in WAYS {
            for first in [0, 1] {
                for (n, comes) in [(0, 31 * FRAME), (1, 200 * FRAME + 12_345), (2, 100 * FRAME + 60_000)] {
                    let desk = |from: i64| {
                        vec![
                            Wait(from), Listen(2), ThroughOr(3 * FRAME, 4), IfMet(11),
                            // The loop: listens for an instant, then sends.
                            Listen(2), Wait(120), Stop, Send(1), Wait(FRAME - 3_000), IfMet(11), Goto(4),
                            End,
                        ]
                    };
                    let (mut one, mut two) = (desk(0), desk(comes));
                    // What came while it waited for the frame.
                    for s in [&mut one, &mut two] {
                        s[8] = ThroughOr(FRAME - 3_000, 4);
                    }
                    if first == 1 {
                        std::mem::swap(&mut one, &mut two);
                    }
                    let mut t = Table::new([one, two], [vec![], vec![]], delay, jitter);
                    t.play(15.0, |t| t.toys.iter().all(|t| t.at == 11));
                    let what = format!("{delay} {jitter} {first} {n}: {:?} {:?}", t.toys.each_ref().map(|t| (t.at, t.met)), t.links[0].counts());
                    assert!(t.toys.iter().all(|t| t.at == 11), "{what}");
                    let (host, guest) = (t.toys[first].met, t.toys[1 - first].met);
                    assert_eq!((host, guest), (2, 1), "the first one has the clock: {what}");
                }
            }
        }
    }

    /// Whoever comes first or if both come at once: they find each other, and only one of them has the clock.
    #[test]
    fn two_who_come_at_once_find_each_other() {
        for (delay, jitter) in WAYS {
            for by in [0, 50, 3_000, FRAME / 2, FRAME, 2 * FRAME + 100, 3 * FRAME, 3 * FRAME + 60_000, 4 * FRAME] {
                for first in [0, 1] {
                    let desk = |from: i64| {
                        vec![
                            Wait(from), Listen(2), ThroughOr(3 * FRAME, 4), IfMet(11),
                            Listen(2), Wait(120), Stop, Send(1), ThroughOr(FRAME - 3_000, 4), IfMet(11), Goto(4),
                            End,
                        ]
                    };
                    let (mut one, mut two) = (desk(20 * FRAME), desk(20 * FRAME + by));
                    if first == 1 {
                        std::mem::swap(&mut one, &mut two);
                    }
                    let mut t = Table::new([one, two], [vec![], vec![]], delay, jitter);
                    let took = t.play(8.5, |t| t.toys.iter().all(|t| t.at == 11));
                    let last = t.toys.each_ref().map(|t| t.met);
                    let what = format!("{delay} {jitter} {by} {first}: {:?} {last:?}", t.toys.each_ref().map(|t| t.at));
                    assert!(took.is_some_and(|t| t < 4.0), "{what} {took:?}");
                    assert!(last == [1, 2] || last == [2, 1], "{what}");
                }
            }
        }
    }

    /// Waiting for somebody who is elsewhere in the game costs hardly any speed.
    #[test]
    fn nobody_at_the_other_desk_holds_nothing_up() {
        for (delay, jitter) in WAYS {
            let tries = vec![Wait(5 * FRAME), Send(1), Through, Wait(FRAME - 5_000), Goto(1)];
            let mut t = Table::new([tries, vec![End]], [vec![], vec![]], delay, jitter);
            t.play(1.0, |_| false);
            let was = t.toys.each_ref().map(|t| t.now);
            t.play(4.0, |_| false);
            let ran = [0, 1].map(|i| (t.toys[i].now - was[i]) as f64 / (4 * SECOND) as f64);
            assert!(ran[0] > 0.8 && ran[1] > 0.98, "{delay} {jitter}: {ran:?}");
            assert_eq!(t.links[0].counts().sent, 0);
        }
    }

    /// Both listen (as at the start of many games) until one begins to send.
    #[test]
    fn two_that_listen_keep_running() {
        for (delay, jitter) in WAYS {
            let mut t = Table::new(
                [vec![Listen(0x55), Wait(5 * SECOND), Stop, Send(0x29), Through, End], vec![Listen(0x55), Through, End]],
                [vec![], vec![]], delay, jitter,
            );
            t.play(1.5, |_| false);
            let was = t.toys.each_ref().map(|t| t.now);
            t.play(2.0, |_| false);
            for i in 0..2 {
                let ran = (t.toys[i].now - was[i]) as f64 / (2 * SECOND) as f64;
                assert!(ran > 0.95, "{delay} {jitter}: {i} runs at {ran}");
            }
            assert!(t.play(5.0, |t| t.toys[0].at == 5 && t.toys[1].at == 2).is_some(), "{delay}");
            assert_eq!([t.toys[0].last, t.toys[1].last], [0x55, 0x29]);
        }
    }

    /// Both send at the same time: neither gets the other's byte, and neither waits for ever.
    #[test]
    fn two_that_send_at_once_both_get_nothing() {
        for (delay, jitter) in WAYS {
            for by in [-5000, -1000, 0, 1000, 5000] {
                // The first exchange makes them ask instead of waiting for word.
                let start = |listens: bool| if listens { vec![Listen(7), Through] } else { vec![Wait(FRAME), Send(8), Through] };
                let (mut a, mut b) = (start(true), start(false));
                a.extend([Wait(20_000), Send(1), Through, End]);
                b.extend([Wait(20_000 + by), Send(2), Through, End]);
                let mut t = Table::new([a, b], [vec![], vec![]], delay, jitter);
                assert!(t.play(10.0, |t| t.toys[0].at == 5 && t.toys[1].at == 6).is_some(), "{delay} {by}");
                assert_eq!([t.toys[0].last, t.toys[1].last], [0xff, 0xff], "{delay} {by}");
            }
        }
    }

    /// One player's game stands still for a while, in the middle of it all.
    #[test]
    fn a_pause_only_holds_both_up() {
        for who in [0, 1] {
            let (a, b) = (bytes(200, 3), bytes(200, 5));
            let mut t = Table::new(
                [vec![Wait(9 * FRAME), All { sends: true, gap: 8_400 }, End], vec![All { sends: false, gap: 420 }, End]],
                [a.clone(), b.clone()], 20_000, 5_000,
            );
            t.play(5.0, |t| t.toys[1].got.len() > 90);
            let so_far = t.toys[0].got.len();
            assert!(so_far > 80 && so_far < 180, "{so_far}");
            t.paused[who] = t.clock + 60_000_000;
            t.play(61.0, |_| false);
            assert!(t.play(20.0, |t| t.toys.iter().all(|t| t.got.len() == 200)).is_some());
            assert!(t.toys[0].got == b && t.toys[1].got == a && !t.toys[1].lost);
        }
    }

    #[test]
    fn words_that_make_no_sense_are_no_words() {
        let word = Word::Byte { turn: 3, at: 1000, over: 5096, byte: 7 };
        let good = word.write();
        assert_eq!(Word::read(&good), Some(word));
        assert!(Word::read(&good[..18]).is_none() && Word::read(b"F").is_none() && Word::read(&[b'F'; 200]).is_none() && Word::read(&[]).is_none() && Word::read(b"hello").is_none());
        for (at, over) in [(5, 5), (5, 4), (-1, 4096), (0, SECOND + 1), (i64::MAX - 1, i64::MAX)] {
            assert!(Word::read(&Word::Byte { turn: 0, at, over, byte: 0 }.write()).is_none(), "{at} {over}");
        }
    }

    /// The other side says whatever comes to its mind. The machine here is only ever used as it should be, nothing grows without end,
    /// and it always comes out of it.
    #[test]
    fn noise_is_survived() {
        struct Ears(VecDeque<Word>);
        impl Wire for Ears {
            fn say(&mut self, _: Word) {}
            fn hear(&mut self) -> Option<Word> {
                self.0.pop_front()
            }
        }
        let mut dice = 3u64;
        let mut roll = move |n: i64| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) as i64 % n
        };
        let (mut over, mut taken, mut sent, mut back, mut most) = (0, 0, 0, 0, 0);
        for round in 0..4000 {
            // A game that does with its port all that games do.
            let mut steps = Vec::new();
            for _ in 0..40 {
                let (gap, seed) = (100 + roll(20_000), roll(128) as u8);
                match roll(7) {
                    0 => steps.push(Wait(roll(4 * FRAME))),
                    1 => steps.extend([Send(seed), Through]),
                    2 => steps.extend([Listen(seed), Wait(roll(FRAME)), Stop]),
                    3 => steps.extend([Send(seed), Wait(roll(9_000)), Listen(seed), Wait(gap), Stop]),
                    // One that gives up after a while.
                    4 => steps.extend([Listen(seed), ThroughOr(2 * FRAME, steps.len() + 2), Stop]),
                    n => steps.push(Row { sends: n == 5, n: 1 + roll(60) as usize, gap, minds: roll(2) == 0, seed }),
                }
            }
            steps.push(End);
            let mut toy = Toy::new(steps, Vec::new());
            let mut link = Link::new(&mut toy, roll(2) == 0);
            let mut ears = Ears(VecDeque::new());
            // Some say much, some little, and some never answer, but promise a lot.
            let (much, kinds) = (1 + roll(12), 1 + roll(5));
            for _ in 0..600 {
                for _ in 0..roll(much) {
                    let now = link.now();
                    let mut time = || match roll(12) {
                        0 => 0,
                        1 => i64::MAX / 4 - roll(3),
                        _ => (now + roll(4 * FRAME) - 2 * FRAME).max(0),
                    };
                    let (a, b) = (time(), time());
                    let turn = if roll(8) == 0 { roll(256) as u8 } else { link.their_turn };
                    let byte = roll(256) as u8;
                    let word = match (roll(5) + kinds) % 5 {
                        0 => Word::At { turn, now: a, listens: byte > 99, since: b },
                        1 => Word::Byte { turn, at: a, over: a + BYTE + roll(SECOND), byte },
                        2 if kinds > 1 => Word::Answer { now: a, byte: (roll(3) > 0).then_some(byte) },
                        // Now and then the right one.
                        3 if kinds > 1 => Word::Answer { now: a, byte: link.open.front().map(|o| o.reply) },
                        _ => Word::Next((0..=roll(9)).map(|i| byte.wrapping_add(i as u8)).collect()),
                    };
                    // As it comes over the wire: some of that is no word.
                    ears.0.extend(Word::read(&word.write()));
                }
                link.frame(&mut toy, &mut ears, 0);
                if link.is_broken() {
                    over += 1;
                    break;
                }
                let sizes = [link.open.len() + link.known.len(), link.theirs.len(), link.promised.len(), link.spare.len()];
                assert!(sizes.iter().all(|n| *n <= 2 * PROMISES + 2), "{round}: {sizes:?}");
                assert!(!toy.rehearses && !toy.lost);
                most = most.max(sizes[0]);
            }
            (taken, sent, back) = (taken + link.counts().taken, sent + link.counts().sent, back + link.went_back);
            link.pull(&mut toy);
        }
        println!("ended {over} of 4000, taken {taken}, sent {sent}, went back {back} times, at most {most} promises");
        assert!(over < 4000 && taken > 500 && sent > 2000 && back > 200 && most > PROMISES, "it was hardly tried");
    }

    /// Games whose answers depend on what came before them, roles that change, players that take their time: what one side has
    /// done with the other never differs between the two, and it is what a real cable would have given.
    #[test]
    fn both_sides_always_agree() {
        let mut dice = 1u64;
        let mut roll = move |n: u64| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) % n
        };
        let (mut back, mut sent) = (0, 0);
        for round in 0..300 {
            let mut steps = [vec![], vec![]];
            for _ in 0..1 + roll(6) {
                let (a, minds, seed) = (roll(2) as usize, [roll(3) == 0, roll(3) == 0], roll(128) as u8);
                let (n, gap) = (1 + roll(80) as usize, 4_000 + roll(30_000) as i64);
                // The one that sends waits until the other one is ready for certain.
                steps[a].extend([Wait(4 * FRAME + roll(40_000) as i64), Row { sends: true, n, gap, minds: minds[0], seed }]);
                steps[1 - a].extend([Row { sends: false, n, gap: 100 + roll(3_000) as i64, minds: minds[1], seed: seed ^ 0x35 }]);
                if roll(3) == 0 {
                    let from = roll(5 * SECOND as u64) as i64;
                    steps[a].extend([Wait(4 * FRAME), Ask(0x20)]);
                    steps[1 - a].extend([Tell(from)]);
                }
            }
            for s in &mut steps {
                s.push(End);
            }
            let ends = steps.each_ref().map(|s| s.len() - 1);
            let rows = |t: &Toy| t.log.iter().copied().filter(|l| l.1 != 0x20 && l.2 != 0x20).collect::<Vec<_>>();
            let mut real: Option<[Vec<_>; 2]> = None;
            for (delay, jitter) in [(0, 0), (20_000, 5_000), (110_000, 40_000)] {
                let mut t = Table::new(steps.clone(), [vec![], vec![]], delay, jitter);
                let took = t.play(150.0, |t| (0..2).all(|i| t.toys[i].at == ends[i]) && t.links.iter().all(Link::is_settled));
                let what = format!("{round} {delay}: {took:?} at {:?} of {ends:?}, {:?}", t.toys.each_ref().map(|t| t.at), t.links.each_ref().map(Link::counts));
                assert!(took.is_some() && t.agrees() && t.links.iter().all(|l| !l.is_broken()), "{what}");
                assert!(t.toys.iter().all(|t| !t.lost && !t.rehearses), "{what}");
                let now = t.toys.each_ref().map(rows);
                assert!(real.get_or_insert_with(|| now.clone()) == &now, "{what}");
                back += t.links.iter().map(|l| l.went_back).sum::<u64>();
                sent += t.links.iter().map(|l| l.counts().sent).sum::<u64>();
            }
        }
        assert!(back > 1000 && sent > 50_000, "{back} {sent}");
    }

    /// A game that waits for the other player's choice sends or takes a byte in every frame, for minutes. Looking ahead must not
    /// cost many times what the game itself does.
    #[test]
    fn a_byte_in_every_frame_costs_little() {
        for (delay, jitter) in WAYS {
            let rows = [
                vec![Wait(4 * FRAME), Row { sends: true, n: 1200, gap: FRAME - 4_096, minds: false, seed: 1 }, End],
                vec![Row { sends: false, n: 1200, gap: 100, minds: false, seed: 2 }, End],
            ];
            let mut t = Table::new(rows, [vec![], vec![]], delay, jitter);
            let took = t.play(60.0, |t| t.toys[0].at == 2 && t.toys[1].at == 1 && t.links.iter().all(Link::is_settled));
            let unseen = t.toys[1].unseen as f64 / t.toys[1].now as f64;
            // Up to a fifth of a second there and back it goes on as if they sat next to each other.
            let most = if delay < 100_000 { 21.0 } else { 22.0 };
            assert!(took.is_some_and(|t| t < most) && unseen < 4.0, "{delay} {jitter}: {took:?}, {unseen}");
        }
    }

    /// The cable comes out while the game has gone on with promises: nothing of that counts.
    #[test]
    fn a_pulled_cable_leaves_what_is_certain() {
        let (a, b) = (bytes(300, 3), bytes(300, 5));
        let mut t = Table::new(
            [vec![Wait(9 * FRAME), All { sends: true, gap: 8_400 }, End], vec![All { sends: false, gap: 420 }, End]], [a, b], 50_000, 0,
        );
        assert!(t.play(20.0, |t| t.toys[0].got.len() > 150 && !t.links[0].is_settled()).is_some());
        // Whatever is still on its way is gone.
        let Table { toys: [mut one, mut two], links: [l, k], .. } = t;
        let before = one.log.len();
        l.pull(&mut one);
        k.pull(&mut two);
        assert!(one.log.len() < before && one.log.len() <= two.log.len(), "{} {} {before}", one.log.len(), two.log.len());
        assert!(one.log.iter().zip(&two.log).all(|(a, b)| (a.1, a.2) == (b.2, b.1)));
    }
}
