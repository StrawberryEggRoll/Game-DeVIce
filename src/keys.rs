//! Pad and keyboard to core key bits.

use std::time::{Duration, Instant};

use pengvin_mod::Host;
use pengvin_mod::input::{self as inp, Pad};
use pengvin_mod::phone::{PRESS_ACCEPT, PRESS_BACK, PRESS_DOWN, PRESS_FIRST, PRESS_LEFT, PRESS_RIGHT, PRESS_UP};

use crate::body;
use crate::emu::{self, System};

pub struct Raw {
    pub pad: Pad,
    /// The mouse buttons (`inp::MOUSE_…`).
    pub mouse: u32,
    vk: [bool; KEYS],
}

const KEYS: usize = 21;
/// The last one, E, only tells that the player types: it is what opens a cash machine.
const VKS: [u8; KEYS] = [0x26, 0x28, 0x25, 0x27, 0x58, 0x5A, 0x0D, 0x08, 0x41, 0x53, 0x44, 0x43, 0x1B, 0x09, 0xA1, 0x56, 0x21, 0x22, 0x20, 0x46, 0x45];
const K_UP: usize = 0;
const K_DOWN: usize = 1;
const K_LEFT: usize = 2;
const K_RIGHT: usize = 3;
const K_X: usize = 4;
const K_Z: usize = 5;
const K_ENTER: usize = 6;
const K_BACK: usize = 7;
const K_A: usize = 8;
const K_S: usize = 9;
const K_D: usize = 10;
const K_C: usize = 11;
const K_ESC: usize = 12;
const K_TAB: usize = 13;
const K_RSHIFT: usize = 14;
const K_V: usize = 15;
const K_CLOSER: usize = 16;
const K_FARTHER: usize = 17;
const K_SPACE: usize = 18;
const K_F: usize = 19;

/// Which buttons of the pad put the handheld away (the setting's choices). None is one the systems use
/// (the shoulder buttons: only on systems that have them), nor View + Menu: held, that ends PengVIn.
pub const AWAY: [&str; 3] = ["L2 + R2", "L1 + R1", "None"];
/// How far a trigger is pulled to count.
const PULLED: f32 = 0.5;

pub fn read(host: &Host) -> Raw {
    let (input, more) = (host.input(), &host.raw().input_more);
    // SAFETY: the host's own table, called with its context.
    let mouse = unsafe { (more.mouse_buttons)(more.ctx) };
    Raw { pad: input.pad_state(0).unwrap_or_default(), mouse, vk: std::array::from_fn(|i| input.is_key_down(VKS[i])) }
}

/// What the code of a room can be made of (`cable/` makes them): nothing that looks like something else.
pub const LETTERS: &[u8; 31] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";

/// Which of the `LETTERS` are down, a bit for each.
pub fn letters(host: &Host) -> u32 {
    let input = host.input();
    // A digit is also on the number pad.
    let down = |c: u8| input.is_key_down(c) || c.is_ascii_digit() && input.is_key_down(c - b'0' + 0x60);
    LETTERS.iter().enumerate().filter(|(_, c)| down(**c)).fold(0, |all, (i, _)| all | 1 << i)
}

/// Where the mouse pointer is, as parts of the window's width and height. The overlay is as large as the window.
pub fn pointer(host: &Host) -> Option<(f32, f32)> {
    let more = &host.raw().input_more;
    let mut at = inp::PointerView { size: inp::PointerView::SIZE_V1_6, ..Default::default() };
    // SAFETY: the host's own table, called with its context; `at` is as large as it says.
    let known = unsafe { (more.pointer_view)(more.ctx, &raw mut at) };
    (known && at.flags & inp::POINTER_IN_WINDOW != 0).then_some((at.x, at.y))
}

/// These keys as far as the handheld has them, for the fingers and the drawn buttons. Its own menu (no system) only
/// knows the Game Boy's.
pub fn on_handheld(bits: u16, system: Option<System>) -> u16 {
    bits & body::Pad::of(system).keys()
}

/// Keys that are held down press again: after a moment, then fast.
#[derive(Default)]
pub struct Again(Option<(u16, Instant)>);

const AGAIN_AFTER: Duration = Duration::from_millis(400);
const AGAIN_EVERY: Duration = Duration::from_millis(80);

impl Again {
    /// The keys that press again now, of those that have been held since the last time.
    pub fn press(&mut self, held: u16, now: Instant) -> u16 {
        match &mut self.0 {
            _ if held == 0 => self.0 = None,
            Some((keys, next)) if *keys == held => {
                if now >= *next {
                    *next = now + AGAIN_EVERY;
                    return held;
                }
            }
            other => *other = Some((held, now + AGAIN_AFTER)),
        }
        0
    }
}

impl Raw {
    fn b(&self, bit: u32) -> bool {
        self.pad.buttons & bit != 0
    }

    /// The handheld's menu key: Esc.
    pub fn menu(&self) -> bool {
        self.vk[K_ESC]
    }

    /// Closer (up to 1) or farther (down to -1).
    pub fn zoom(&self) -> f32 {
        let keys = f32::from(u8::from(self.vk[K_CLOSER])) - f32::from(u8::from(self.vk[K_FARTHER]));
        let y = self.pad.right_y;
        // Pushed mostly up or down, not a click that slipped.
        let stick = if y.abs() > 0.35 && y.abs() > self.pad.right_x.abs() { y } else { 0.0 };
        (keys + stick).clamp(-1.0, 1.0)
    }

    pub fn fast(&self) -> bool {
        self.pad.right_trigger > PULLED && self.pad.left_trigger < PULLED || self.vk[K_TAB]
    }

    /// The buttons that put the handheld away, by the setting.
    pub fn away(&self, which: u32) -> bool {
        match which {
            0 => self.pad.left_trigger > PULLED && self.pad.right_trigger > PULLED,
            1 => self.b(inp::PAD_LEFT_SHOULDER) && self.b(inp::PAD_RIGHT_SHOULDER),
            _ => false,
        }
    }

    /// The presses on a page of the cash machine, as the phone's apps get theirs.
    pub fn page(&self) -> u32 {
        self.presses([self.vk[K_X], self.vk[K_BACK] || self.vk[K_Z], false])
    }

    /// The presses while the player enters a code: the letters' keys are letters then. The first of the two other buttons takes one
    /// back.
    pub fn writing(&self) -> u32 {
        self.presses([false, false, self.b(inp::PAD_X) || self.vk[K_BACK]])
    }

    /// What also is accept, back and the first of the two other buttons.
    fn presses(&self, [accept, back, first]: [bool; 3]) -> u32 {
        let bits = self.bits(None);
        let all = [
            (bits & emu::UP != 0, PRESS_UP),
            (bits & emu::DOWN != 0, PRESS_DOWN),
            (bits & emu::LEFT != 0, PRESS_LEFT),
            (bits & emu::RIGHT != 0, PRESS_RIGHT),
            (self.b(inp::PAD_A) || self.vk[K_ENTER] || accept, PRESS_ACCEPT),
            (self.b(inp::PAD_B) || self.vk[K_ESC] || back, PRESS_BACK),
            (first, PRESS_FIRST),
        ];
        all.iter().filter(|(on, _)| *on).fold(0, |all, (_, press)| all | press)
    }

    /// The press that opens the Pokémon Center on the bank's page, where the title has no use for it.
    pub fn extra(&self) -> bool {
        self.b(inp::PAD_X) || self.vk[K_SPACE]
    }

    /// The press that makes a setting what it was, in the title's own menus too.
    pub fn restore(&self) -> bool {
        self.b(inp::PAD_X) || self.vk[K_F]
    }

    pub fn types(&self) -> bool {
        self.vk.iter().any(|&k| k)
    }

    /// Is a button, trigger or key still down that the game would act on?
    pub fn anything(&self) -> bool {
        self.mouse != 0 || self.pad.buttons != 0 || self.pad.left_trigger.max(self.pad.right_trigger) > 0.05 || self.vk.iter().any(|&k| k)
    }

    pub fn bits(&self, system: Option<System>) -> u16 {
        let mut out = 0;
        let mut set = |on: bool, bit: u16| {
            if on {
                out |= bit;
            }
        };
        set(self.b(inp::PAD_DPAD_UP) || self.pad.left_y > 0.5 || self.vk[K_UP], emu::UP);
        set(self.b(inp::PAD_DPAD_DOWN) || self.pad.left_y < -0.5 || self.vk[K_DOWN], emu::DOWN);
        set(self.b(inp::PAD_DPAD_LEFT) || self.pad.left_x < -0.5 || self.vk[K_LEFT], emu::LEFT);
        set(self.b(inp::PAD_DPAD_RIGHT) || self.pad.left_x > 0.5 || self.vk[K_RIGHT], emu::RIGHT);
        set(self.b(inp::PAD_MENU) || self.vk[K_ENTER], emu::START);
        set(self.b(inp::PAD_VIEW) || self.vk[K_BACK] || self.vk[K_RSHIFT], emu::SELECT);
        let (a, b, x, y) = (self.b(inp::PAD_A), self.b(inp::PAD_B), self.b(inp::PAD_X), self.b(inp::PAD_Y));
        let (lb, rb) = (self.b(inp::PAD_LEFT_SHOULDER), self.b(inp::PAD_RIGHT_SHOULDER));
        match system {
            // Positions match the real SNES pad.
            Some(System::Snes) => {
                set(b || self.vk[K_X], emu::A);
                set(a || self.vk[K_Z], emu::B);
                set(y || self.vk[K_S], emu::TRI); // X
                set(x || self.vk[K_A], emu::L3); // Y
                set(lb || self.vk[K_D], emu::L2);
                set(rb || self.vk[K_C], emu::R2);
            }
            // Six buttons: X A B on the bottom row, LB Y RB as X Y Z.
            Some(System::Genesis) => {
                set(x || self.vk[K_Z], emu::A);
                set(a || self.vk[K_X], emu::B);
                set(b || self.vk[K_C], emu::TRI); // C
                set(lb || self.vk[K_A], emu::L2); // X
                set(y || self.vk[K_S], emu::R2); // Y
                set(rb || self.vk[K_D], emu::L3); // Z
            }
            _ => {
                set(a || self.vk[K_X], emu::A);
                set(b || x || self.vk[K_Z] || self.vk[K_V], emu::B);
                set(lb || self.vk[K_A], emu::L2);
                set(rb || self.vk[K_S], emu::R2);
            }
        }
        out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::app::{App, Screen};

    pub const ESC: usize = K_ESC;
    pub const ENTER: usize = K_ENTER;
    pub const DELETE: usize = K_BACK;
    pub const X: usize = K_X;
    pub const Z: usize = K_Z;

    /// With one key down.
    pub fn key(k: usize) -> Raw {
        Raw { pad: Pad::default(), mouse: 0, vk: std::array::from_fn(|i| i == k) }
    }

    pub fn pad(left_trigger: f32, right_trigger: f32, buttons: u32) -> Raw {
        Raw { pad: Pad { buttons, left_trigger, right_trigger, ..Pad::default() }, mouse: 0, vk: [false; KEYS] }
    }

    #[test]
    fn both_triggers_put_it_away_and_the_right_one_alone_runs_faster() {
        assert!(pad(1.0, 1.0, 0).away(0) && !pad(1.0, 1.0, 0).fast());
        assert!(pad(0.0, 1.0, 0).fast() && !pad(0.0, 1.0, 0).away(0));
        assert!(!pad(1.0, 0.0, 0).away(0) && !pad(1.0, 0.0, 0).fast());
        let shoulders = inp::PAD_LEFT_SHOULDER | inp::PAD_RIGHT_SHOULDER;
        assert!(pad(0.0, 0.0, shoulders).away(1) && !pad(0.0, 0.0, shoulders).away(0));
        assert!(!pad(1.0, 1.0, shoulders).away(2));
    }

    #[test]
    fn letters_are_letters_while_the_player_writes() {
        for (k, page, writing) in [
            (ENTER, PRESS_ACCEPT, PRESS_ACCEPT),
            (ESC, PRESS_BACK, PRESS_BACK),
            (DELETE, PRESS_BACK, PRESS_FIRST),
            (X, PRESS_ACCEPT, 0),
            (Z, PRESS_BACK, 0),
            (K_UP, PRESS_UP, PRESS_UP),
        ] {
            assert_eq!((key(k).page(), key(k).writing()), (page, writing), "{k}");
        }
        for (b, page, writing) in [(inp::PAD_A, PRESS_ACCEPT, PRESS_ACCEPT), (inp::PAD_B, PRESS_BACK, PRESS_BACK), (inp::PAD_X, 0, PRESS_FIRST)] {
            assert_eq!((pad(0.0, 0.0, b).page(), pad(0.0, 0.0, b).writing()), (page, writing));
        }
        assert!(LETTERS.windows(2).all(|w| w[0] < w[1]) && !LETTERS.iter().any(|c| b"01IOL".contains(c)));
    }

    #[test]
    fn the_handhelds_own_menu_has_the_same_buttons_with_every_game() {
        let data = std::env::temp_dir().join(format!("game-device-layout-{}", std::process::id()));
        let mut app = App::new(data.clone());
        for system in [None, Some(System::Gb), Some(System::Gba), Some(System::Nes), Some(System::Snes), Some(System::Genesis)] {
            app.system = system;
            for screen in [Screen::Menu, Screen::Library] {
                app.screen = screen;
                assert_eq!(pad(0.0, 0.0, inp::PAD_A).bits(app.layout()), emu::A, "{system:?} {screen:?}");
                assert_eq!(pad(0.0, 0.0, inp::PAD_B).bits(app.layout()), emu::B, "{system:?} {screen:?}");
                assert_eq!(key(K_X).bits(app.layout()), emu::A, "{system:?} {screen:?}");
                assert_eq!(key(K_Z).bits(app.layout()), emu::B, "{system:?} {screen:?}");
            }
        }
        // In the game, the buttons stay where they were on the real pad.
        app.screen = Screen::Playing;
        assert_eq!(pad(0.0, 0.0, inp::PAD_B).bits(app.layout()), emu::TRI);
        app.system = Some(System::Snes);
        assert_eq!(pad(0.0, 0.0, inp::PAD_B).bits(app.layout()), emu::A);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn every_button_goes_down_where_the_console_had_it() {
        // Where on the handheld the button is that goes down: on the front, or L or R on the back.
        let at = |system, button| {
            let bits = pad(0.0, 0.0, button).bits(Some(system));
            assert_eq!(on_handheld(bits, Some(system)), bits, "{system:?} {button:#x}: not on the handheld");
            let pad = body::Pad::of(Some(system));
            pad.rounds().iter().find(|b| b.key == bits).map(|b| b.at)
        };
        // The Super Nintendo's two rows: the controller's A and B below, X and Y above them.
        let [a, b, x, y] = [inp::PAD_A, inp::PAD_B, inp::PAD_X, inp::PAD_Y].map(|k| at(System::Snes, k).unwrap());
        assert!(x[0] < b[0] && a[0] < b[0] && a[1] < y[1] && x[1] > a[1] && y[1] > b[1], "{a:?} {b:?} {x:?} {y:?}");
        assert_eq!([inp::PAD_LEFT_SHOULDER, inp::PAD_RIGHT_SHOULDER].map(|k| at(System::Snes, k)), [None; 2]);
        // The Genesis' lower row from the left, then the upper one.
        let six = [inp::PAD_X, inp::PAD_A, inp::PAD_B, inp::PAD_LEFT_SHOULDER, inp::PAD_Y, inp::PAD_RIGHT_SHOULDER].map(|k| at(System::Genesis, k).unwrap());
        for row in six.chunks(3) {
            assert!(row[0][0] < row[1][0] && row[1][0] < row[2][0], "{six:?}");
        }
        assert!((0..3).all(|i| six[i + 3][1] > six[i][1] + 0.01));
    }

    #[test]
    fn a_handheld_without_shoulder_buttons_shows_none_pressed() {
        let all = inp::PAD_A | inp::PAD_LEFT_SHOULDER | inp::PAD_RIGHT_SHOULDER;
        let on = |system: Option<System>| on_handheld(pad(0.0, 0.0, all).bits(system), system);
        for system in [None, Some(System::Gb), Some(System::Nes)] {
            assert_eq!(on(system), emu::A, "{system:?}");
        }
        assert_eq!(on(Some(System::Gba)), emu::A | emu::L2 | emu::R2);
    }

    #[test]
    fn a_key_held_down_presses_again_after_a_moment() {
        let (mut again, start) = (Again::default(), Instant::now());
        let mut at = |held: u16, ms: u64| again.press(held, start + Duration::from_millis(ms));
        assert_eq!([at(emu::UP, 0), at(emu::UP, 390), at(emu::UP, 400), at(emu::UP, 440), at(emu::UP, 480)], [0, 0, emu::UP, 0, emu::UP]);
        // Another key, or let go in between: from the start.
        assert_eq!([at(emu::DOWN, 500), at(emu::DOWN, 890), at(emu::DOWN, 900), at(0, 910), at(emu::DOWN, 1000)], [0, 0, emu::DOWN, 0, 0]);
    }

    #[test]
    fn a_trigger_let_go_halfway_still_counts_as_held() {
        assert!(pad(0.2, 0.0, 0).anything() && !pad(0.0, 0.0, 0).anything());
    }
}
