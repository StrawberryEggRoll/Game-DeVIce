//! The end of the link cable that is in the loaded Game Boy: `link` with the core as its machine. Only the emulator thread may
//! use any of this, with a Game Boy cartridge loaded.

use std::collections::VecDeque;
use std::ffi::c_int;
use std::time::{Duration, Instant};

use crate::link::{Doing, Link, Machine, Port, Wire, Word};

#[repr(C)]
struct RawPort {
    now: i64,
    byte: u32,
    out: u8,
    doing: u8,
    written: u8,
}

unsafe extern "C" {
    fn digamma_gb_port_plug(on: c_int);
    fn digamma_gb_port() -> RawPort;
    fn digamma_gb_port_end(byte: u8);
    fn digamma_gb_port_run(keys: u8, begin: c_int, until: i64) -> c_int;
    fn digamma_gb_shot_size() -> usize;
    fn digamma_gb_shoot(shot: *mut u64);
    fn digamma_gb_back(shot: *const u64);
    fn digamma_gb_rehearse(on: c_int);
}

/// The machine in the core.
struct Core;

// SAFETY, for all of it: emulator thread only, a cartridge is loaded, and a shot is as large as the core says.
impl Machine for Core {
    type Shot = Box<[u64]>;

    fn port(&mut self) -> Port {
        let p = unsafe { digamma_gb_port() };
        let doing = match p.doing {
            1 => Doing::Listens,
            2 => Doing::Sends,
            _ => Doing::Nothing,
        };
        Port { now: p.now, byte: i64::from(p.byte), out: p.out, doing, written: p.written != 0 }
    }

    fn end(&mut self, byte: u8) {
        unsafe { digamma_gb_port_end(byte) };
    }

    fn run(&mut self, keys: u8, begin: bool, until: i64) -> bool {
        unsafe { digamma_gb_port_run(keys, c_int::from(begin), until) != 0 }
    }

    fn shoot(&mut self, old: Option<Self::Shot>) -> Self::Shot {
        let mut shot = old.unwrap_or_else(|| vec![0; unsafe { digamma_gb_shot_size() }.div_ceil(8)].into_boxed_slice());
        unsafe { digamma_gb_shoot(shot.as_mut_ptr()) };
        shot
    }

    fn back(&mut self, to: &Self::Shot) {
        unsafe { digamma_gb_back(to.as_ptr()) };
    }

    fn rehearse(&mut self, on: bool) {
        unsafe { digamma_gb_rehearse(c_int::from(on)) };
    }
}

/// What has come over the cable, and what is to go.
#[derive(Default)]
struct Ends {
    came: VecDeque<Word>,
    goes: VecDeque<Word>,
}

impl Wire for Ends {
    fn say(&mut self, word: Word) {
        self.goes.push_back(word);
    }

    fn hear(&mut self) -> Option<Word> {
        self.came.pop_front()
    }
}

pub struct Plug {
    link: Link<Core>,
    ends: Ends,
    /// Since when the Game Boy waits for the other one and can't go on.
    stands: Option<Instant>,
}

impl Plug {
    /// Puts the cable in. One of the two sides is the host.
    pub fn new(host: bool) -> Self {
        // SAFETY: as above.
        unsafe { digamma_gb_port_plug(1) };
        Self { link: Link::new(&mut Core, host), ends: Ends::default(), stands: None }
    }

    /// Takes it out. The game goes on from the last moment that is certain.
    pub fn pull(self) {
        self.link.pull(&mut Core);
        // SAFETY: as above.
        unsafe { digamma_gb_port_plug(0) };
    }

    pub fn hear(&mut self, word: Word) {
        self.ends.came.push_back(word);
    }

    /// The next word for the other side.
    pub fn says(&mut self) -> Option<Word> {
        self.ends.goes.pop_front()
    }

    /// Deals with what has come, as far as that goes without running on.
    pub fn attend(&mut self) {
        self.link.attend(&mut Core, &mut self.ends);
    }

    /// Runs a frame, or the rest of the one that had to stop. False = it has to wait for the other side now.
    pub fn frame(&mut self, keys: u8) -> bool {
        let over = self.link.frame(&mut Core, &mut self.ends, keys);
        if over {
            self.stands = None;
        } else {
            self.stands.get_or_insert_with(Instant::now);
        }
        over
    }

    /// How long the Game Boy has been waiting for the other one.
    pub fn stands(&self) -> Duration {
        self.stands.map_or(Duration::ZERO, |since| since.elapsed())
    }

    /// The other side can't go on before this one does.
    pub fn is_awaited(&self) -> bool {
        self.link.is_awaited()
    }

    pub fn is_quiet(&self) -> bool {
        self.link.is_quiet()
    }

    pub fn is_settled(&self) -> bool {
        self.link.is_settled()
    }

    /// The bytes that were sent and taken here, and how often it had to go back.
    #[cfg(test)]
    pub fn counts(&self) -> (crate::link::Counts, u64) {
        (self.link.counts(), self.link.went_back)
    }

    pub fn is_broken(&self) -> bool {
        self.link.is_broken()
    }
}

/// Runs `f` with the port as it is without a cable, and puts everything back as it was: in a saved state the port must not wait for a
/// cable that isn't there any more.
pub fn without<R>(f: impl FnOnce() -> R) -> R {
    let shot = Core.shoot(None);
    // SAFETY: as above.
    unsafe { digamma_gb_port_plug(0) };
    let r = f();
    // SAFETY: as above.
    unsafe { digamma_gb_port_plug(1) };
    Core.back(&shot);
    r
}
