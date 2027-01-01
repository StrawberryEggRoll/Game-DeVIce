//! A phone with a case is another model altogether: other pieces, other textures, and each of the cases has its own. The
//! Game Boy is made from the phone without one. So while the handheld is out, the title is told that the player's
//! character has no case, and it hands out the plain phone. The case stays where it is, in the character's things: nothing
//! is taken off and nothing about it is saved. It is back as soon as the phone is taken out as a phone again.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use pengvin_mod::{Host, LogLevel};

use crate::{grip, steady};

/// (character, its phone, where the cased model goes) -> whether its phone has a case.
const CASED: usize = 0x024B_1A90;
const CASED_BYTES: [u8; 32] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0x48, 0x89, 0xcf, 0x48, 0x89, 0xd3, 0x48, 0x8b, 0x49, 0x20, 0x4c, 0x89, 0xc6,
    0x8b, 0x97, 0x9c, 0x00, 0x00, 0x00, 0xe8, 0xcf, 0xb1, 0xac,
];

static HOST: OnceLock<Host> = OnceLock::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HOOK: AtomicU64 = AtomicU64::new(0);
/// The character whose phone comes without its case; 0 = nobody's.
static WHOSE: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// What the mod itself wants to know right now: with the case or without.
    static ASKS: Cell<Option<bool>> = const { Cell::new(None) };
}

unsafe extern "win64" fn cased(ped: usize, phone: usize, out: usize) -> u64 {
    let bare = ASKS.try_with(Cell::get).ok().flatten().unwrap_or_else(|| ped != 0 && ped == WHOSE.load(Ordering::Acquire));
    if bare {
        return 0;
    }
    // SAFETY: the title's own routine (through any other mod's hook) and its own arguments.
    unsafe {
        let f: unsafe extern "win64" fn(usize, usize, usize) -> u64 = std::mem::transmute(ORIGINAL.load(Ordering::Acquire));
        f(ped, phone, out)
    }
}

/// Puts the hook in, once; `false` = it can't be done with this game, and a phone with a case stays one.
fn hook(h: &Host) -> bool {
    static TRIED: AtomicBool = AtomicBool::new(false);
    if HOOK.load(Ordering::Acquire) != 0 || TRIED.swap(true, Ordering::Relaxed) {
        return HOOK.load(Ordering::Acquire) != 0;
    }
    let _ = HOST.set(*h);
    let hook = if grip::known(h, CASED, &CASED_BYTES) && grip::known(h, steady::ENTITY, &steady::ENTITY_BYTES) {
        grip::detour(h, CASED, cased as *const () as usize, &ORIGINAL)
    } else {
        Err("not the game version it was made for".into())
    };
    match hook {
        Ok(hook) => HOOK.store(hook, Ordering::Release),
        Err(why) => h.log(LogLevel::Warn, &format!("phone case: {why}; the Game Boy only works without a phone case")),
    }
    HOOK.load(Ordering::Acquire) != 0
}

/// The player's character gets its phone without the case, or (None) every phone has the case it should have.
pub fn want(h: &Host, ped: Option<[u64; 2]>) {
    /// As the title has it, which reads it in one go.
    #[repr(C, align(16))]
    struct Handle([u64; 2]);
    let who = ped.filter(|_| hook(h)).map_or(0, |ped| {
        let ped = Handle(ped);
        // SAFETY: the title's own look-up of an entity by its handle; `hook` checked that it is that routine.
        unsafe { h.memory().call_win64(h.title_base() + steady::ENTITY, &[(&raw const ped) as u64]) }.unwrap_or(0) as usize
    });
    WHOSE.store(who, Ordering::Release);
}

/// What `ask` finds when phones have their cases, and when they have none. Both the same without the hook.
pub fn both<R>(ask: impl Fn() -> R) -> [R; 2] {
    [false, true].map(|bare| {
        ASKS.set(Some(bare));
        let r = ask();
        ASKS.set(None);
        r
    })
}

/// Takes the hook out.
pub fn stop(h: &Host) {
    WHOSE.store(0, Ordering::Release);
    grip::undo(h, &HOOK);
}
