//! Native Windows player. Cores, files and rendering belong to one worker.
//! The VISE script thread only changes the session and consumes complete frames.
pub(crate) mod atlas;
pub mod audio;
mod extras;
mod input;
pub(crate) mod plate;
pub mod settings;
mod sony;
pub mod world;

use crate::{
    app::{App, Screen},
    body::Pad,
    consoles::*,
    emu::{self, Machine},
    glass, grip, icon,
    keeper::Keeper,
    keys, model,
};
use pengvin_mod::{input as pad, phone::*};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::{
    Mutex, MutexGuard,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*},
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const BYTES: usize = 512 * 1024 * 4;
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);
static EXTRAS: AtomicBool = AtomicBool::new(false);
static SONY_SESSION: AtomicU64 = AtomicU64::new(0);
static SHELL_ID: AtomicU32 = AtomicU32::new(0);
// A new session never receives a stale frame or a late close from a previous one.
static SESSION: AtomicU64 = AtomicU64::new(0);
struct Picture {
    session: u64,
    serial: u64,
    rgba: Vec<u8>,
}
static LAST: Mutex<Picture> = Mutex::new(Picture {
    session: 0,
    serial: 0,
    rgba: Vec::new(),
});
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn guard<T: Default>(f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_default()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gd_init(data: *const u16) -> i32 {
    guard(|| {
        let mut slot = lock(&THREAD);
        if slot.is_some() || data.is_null() {
            return 0;
        }
        let Some(n) = (0..32768).find(|i| unsafe { *data.add(*i) == 0 }) else {
            return 0;
        };
        let data = PathBuf::from(std::ffi::OsString::from_wide(unsafe {
            std::slice::from_raw_parts(data, n)
        }));
        if !data.is_absolute() || std::fs::create_dir_all(data.join("roms")).is_err() {
            return 0;
        }
        let prefs = settings::Settings::read(&data);
        let count = if prefs.extras { 2 } else { 1 };
        EXTRAS.store(prefs.extras, Release);
        SHELL_ID.store(prefs.values.main(SHELL) as u32, Release);
        world::SHELL.store(prefs.values.main(SHELL) as u32, Relaxed);
        world::ENABLED.store(prefs.world, Release);
        RUNNING.store(true, Release);
        let worker = std::thread::Builder::new()
            .name("Game DeVIce".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                guard(|| {
                    let mut machine = Machine::new(
                        data.clone(),
                        audio::Audio::default(),
                        prefs.values.main(VOLUME) as f32,
                    );
                    guard(|| run(data, prefs, &mut machine));
                    machine.unload();
                    machine.stop_audio();
                });
                RUNNING.store(false, Release);
                gd_close();
            });
        match worker {
            Ok(handle) => {
                *slot = Some(handle);
                count
            }
            Err(_) => {
                RUNNING.store(false, Release);
                0
            }
        }
    })
}
#[unsafe(no_mangle)]
extern "C" fn gd_shutdown() {
    guard(|| {
        gd_close();
        RUNNING.store(false, Release);
        if let Some(t) = lock(&THREAD).take() {
            t.thread().unpark();
            let _ = t.join();
        }
        lock(&LAST).rgba = Vec::new();
    });
}
#[unsafe(no_mangle)]
extern "C" fn gd_open(mode: i32) -> i32 {
    if !(1..=3).contains(&mode) || !RUNNING.load(Acquire) || (mode == 3 && !EXTRAS.load(Acquire)) {
        return 0;
    }
    let prev = SESSION.load(Acquire);
    if prev & 255 != 0
        || SESSION
            .compare_exchange(prev, prev.wrapping_add(256) | mode as u64, AcqRel, Acquire)
            .is_err()
    {
        return 0;
    }
    if let Some(t) = lock(&THREAD).as_ref() {
        t.thread().unpark();
    }
    1
}
#[unsafe(no_mangle)]
extern "C" fn gd_active() -> i32 {
    i32::from(RUNNING.load(Acquire) && SESSION.load(Acquire) & 255 != 0)
}
#[unsafe(no_mangle)]
extern "C" fn gd_sony_active() -> i32 {
    let session = SESSION.load(Acquire);
    i32::from(session & 255 != 0 && SONY_SESSION.load(Acquire) == session)
}
#[unsafe(no_mangle)]
extern "C" fn gd_close() {
    SESSION.fetch_and(!255, AcqRel);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn gd_frame(out: *mut u8, len: usize, last: u64) -> u64 {
    if out.is_null() || len < BYTES {
        return 0;
    }
    let frame = lock(&LAST);
    if frame.serial == last || frame.session != SESSION.load(Acquire) || frame.rgba.len() != BYTES {
        return 0;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(frame.rgba.as_ptr(), out, BYTES);
    }
    frame.serial
}
fn copy_icon(out: *mut u8, len: usize, pc: bool) -> i32 {
    guard(|| {
        if out.is_null() || len < (icon::SIDE * icon::SIDE * 4) as usize {
            return 0;
        }
        let icon = if pc {
            icon::pc()
        } else {
            icon::draw(SHELL_ID.load(Acquire))
        };
        unsafe {
            std::ptr::copy_nonoverlapping(icon.as_ptr(), out, icon.len());
        }
        1
    })
}
#[unsafe(no_mangle)]
extern "C" fn gd_icon(out: *mut u8, len: usize) -> i32 {
    copy_icon(out, len, false)
}
#[unsafe(no_mangle)]
extern "C" fn gd_pc_icon(out: *mut u8, len: usize) -> i32 {
    copy_icon(out, len, true)
}

fn run(data: PathBuf, mut prefs: settings::Settings, m: &mut Machine) {
    let mut app = App::new(data.clone());
    let mut keeper = Keeper::new(data.clone());
    let mut out = vec![0; BYTES];
    while RUNNING.load(Acquire) {
        let session = SESSION.load(Acquire);
        let mode = session & 255;
        if mode == 0 {
            std::thread::park_timeout(Duration::from_millis(250));
            continue;
        }
        let mut desk = None;
        let mut device = model::Handheld::default();
        let mut lens = glass::Glass::default();
        app.out = true;
        app.settings = None;
        app.notice = None;
        if mode == 3 {
            desk = Some(extras::Desk::open(&data, &mut keeper, m));
        } else {
            app.open(m);
        }
        prefs.values.console = app.console;
        let step = prefs.values.now(OPENS) as u32;
        let file = data.join("zoom");
        let mut zoom = if step == 0 {
            std::fs::read_to_string(&file)
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|z| z.is_finite())
                .unwrap_or(0.5)
                .clamp(0., 1.)
        } else {
            (step - 1) as f32 / 4.
        };
        let mut controls = Controls::default();
        // Drop the controller handle when leaving this session.
        let mut input = input::Input::default();
        let start = Instant::now();
        let mut draw_at = start;
        let mut tick = start;
        let mut first_frame = true;
        while app.out && RUNNING.load(Acquire) && SESSION.load(Acquire) == session {
            std::thread::sleep(Duration::from_millis(4));
            let now = Instant::now();
            let dt = now.duration_since(tick).as_secs_f32().min(0.1);
            tick = now;
            let focus = input::focused() && !cfg!(test);
            let raw = if focus {
                let raw = input.sample();
                if input.sony_connected() {
                    SONY_SESSION.store(session, Release);
                }
                raw
            } else {
                keys::Raw {
                    pad: Default::default(),
                    mouse: 0,
                    vk: [false; keys::VKS.len()],
                }
            };
            let pad = Pad::of(app.system);
            world::PAD.store(pad as usize, Relaxed);
            let mut keys = 0;
            if let Some(d) = desk.as_mut() {
                app.out = controls.desk(d, &raw, &mut keeper, m, focus);
            } else {
                prefs.values.console = app.console;
                keys = controls.play(
                    &raw,
                    &mut app,
                    m,
                    &mut prefs,
                    &mut keeper,
                    focus,
                    &mut zoom,
                    dt,
                );
                grip::press(pad, keys);
                world::KEYS.store(keys, Relaxed);
                world::ZOOM.store(zoom.to_bits(), Relaxed);
            }
            if now < draw_at || !app.out {
                continue;
            }
            draw_at = now + Duration::from_millis(15);
            if let Some(d) = desk.as_mut() {
                d.draw(&mut out, (start.elapsed().as_millis() / 500) as usize);
            } else {
                let v = &prefs.values;
                let (shell, filter, bright) = (
                    prefs.shell(&app),
                    v.now(FILTER) as u32,
                    v.now(BRIGHT) as f32,
                );
                world::SHELL.store(shell, Relaxed);
                // The bridge needs a first picture to bind the phone and start
                // the world tick. Never seed the new lens with a second device.
                let in_hand = mode == 1
                    && (world::LENS_ACTIVE.load(Acquire)
                        || (first_frame && world::ENABLED.load(Acquire)));
                let ready = if in_hand {
                    lens.set_model(world::FULL_MODEL.load(Acquire));
                    lens.set_shade(world::SHELL_SHADE.load(Acquire));
                    lens.render(&app, shell, filter, bright, keys, &mut out)
                } else {
                    device.render(
                        &app,
                        shell,
                        pad,
                        filter,
                        bright,
                        keys,
                        zoom,
                        mode == 2,
                        &mut out,
                    )
                };
                if !ready {
                    continue;
                }
            }
            let mut frame = lock(&LAST);
            if first_frame || frame.rgba != out {
                frame.rgba.clone_from(&out);
                frame.serial = frame.serial.wrapping_add(1).max(1);
                frame.session = session;
                first_frame = false;
            }
        }
        let _ = SESSION.compare_exchange(session, session & !255, AcqRel, Acquire);
        if let Some(d) = desk.as_mut() {
            d.store(&mut keeper, m);
        } else {
            grip::press(Pad::of(app.system), 0);
            app.close(m);
            let _ = std::fs::write(file, zoom.to_string());
        }
    }
}

#[derive(Default)]
struct Controls {
    prev: u16,
    swallow: u16,
    special: u16,
    again: keys::Again,
    close_since: Option<Instant>,
    started: bool,
    hotkey_g: bool,
}
impl Controls {
    fn desk(
        &mut self,
        d: &mut extras::Desk,
        raw: &keys::Raw,
        k: &mut Keeper,
        m: &mut Machine,
        focused: bool,
    ) -> bool {
        let mut bits = raw.page();
        if raw.pad.buttons & pad::PAD_X != 0 || (focused && input::key(32)) {
            bits |= PRESS_FIRST;
        }
        if raw.pad.buttons & pad::PAD_Y != 0 || (focused && input::key(9)) {
            bits |= PRESS_SECOND;
        }
        let bits = bits as u16;
        let old = std::mem::replace(&mut self.prev, bits);
        if !std::mem::replace(&mut self.started, true) || !focused {
            return true;
        }
        let repeated = self.again.press(bits & old & 15, Instant::now());
        let pressed = (bits & !old) | repeated;
        if pressed != 0 {
            let key = 1u16 << pressed.trailing_zeros();
            return d.press(key.into(), repeated & key != 0, k, m);
        }
        true
    }
    fn play(
        &mut self,
        raw: &keys::Raw,
        a: &mut App,
        m: &mut Machine,
        prefs: &mut settings::Settings,
        k: &mut Keeper,
        focused: bool,
        z: &mut f32,
        dt: f32,
    ) -> u16 {
        let now = Instant::now();
        if raw.away(prefs.values.now(AWAY) as u32) {
            if self.close_since.get_or_insert(now).elapsed() > Duration::from_millis(200) {
                a.out = false;
                return 0;
            }
        } else {
            self.close_since = None;
        }
        let hot = |vk| focused && !cfg!(test) && input::key(vk);
        let down = |bit| raw.pad.buttons & bit != 0;
        let menu = raw.menu() || hot(b'M') || down(pad::PAD_RIGHT_THUMB);
        let options = hot(0x71)
            || (down(pad::PAD_Y) && (a.screen != Screen::Playing || a.settings.is_some()));
        // Releasing Ctrl/Shift first after the HUD shortcut must not zoom.
        let g = hot(b'G');
        self.hotkey_g = g && (self.hotkey_g || hot(17) || hot(16));
        let zoom = down(pad::PAD_LEFT_THUMB) || (g && !self.hotkey_g);
        let buttons = u16::from(menu)
            | (u16::from(options) << 1)
            | (u16::from(zoom) << 2)
            | (u16::from(raw.restore()) << 3);
        let pressed = buttons & !std::mem::replace(&mut self.special, buttons);
        let layout = |a: &App| {
            if a.settings.is_some() {
                None
            } else {
                a.layout()
            }
        };
        let mut bits = raw.bits(layout(a));
        // X aliases B on a Game Boy, but is Reset while editing settings.
        if a.settings.is_some() && down(pad::PAD_X) {
            bits &= !emu::B;
        }
        if !std::mem::replace(&mut self.started, true) {
            self.swallow = bits;
        }
        self.swallow &= bits;
        bits &= !self.swallow;
        if pressed & 4 != 0 {
            *z = if *z >= 0.999 {
                0.
            } else {
                ((*z * 4.).floor() + 1.) / 4.
            };
        }
        *z = (*z + raw.zoom() * dt * 0.55).clamp(0., 1.);
        let before = (a.screen, a.settings.is_some());
        let runs = if a.settings.is_some() {
            15
        } else if a.screen == Screen::Library {
            emu::UP | emu::DOWN
        } else {
            0
        };
        let hits = bits & !self.prev | self.again.press(bits & self.prev & runs, now);
        if pressed & 2 != 0 {
            if a.settings.is_some() {
                a.settings = None;
            } else {
                prefs.open(a);
            }
        } else if a.settings.is_some() {
            if pressed & 1 != 0 {
                a.settings = None;
            } else {
                prefs.turn(a, m, k, hits, pressed & 8 != 0);
            }
        } else if pressed & 1 != 0 {
            match a.screen {
                Screen::Playing => a.open_menu(),
                Screen::Menu => a.screen = Screen::Playing,
                Screen::Library => a.out = false,
            }
        } else if hits != 0 && a.screen != Screen::Playing {
            a.press(m, 1 << hits.trailing_zeros());
        }
        if before != (a.screen, a.settings.is_some()) {
            self.swallow = raw.bits(layout(a));
            self.again = keys::Again::default();
            bits = 0;
        }
        self.prev = bits;
        if a.out && focused && a.screen == Screen::Playing && a.settings.is_none() {
            emu::set_volume(prefs.values.now(VOLUME) as f32);
            m.run(bits, if raw.fast() { 3 } else { 1 });
        } else {
            m.pause();
        }
        keys::on_handheld(bits, layout(a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::windows::ffi::OsStrExt};

    #[test]
    fn dualsense_bluetooth_library_to_game_and_back() {
        let _one = emu::tests::alone();
        let data = emu::tests::folder("dualsense-menu");
        let mut app = App::new(data.clone());
        let mut m = Machine::silent(data.clone());
        let mut k = Keeper::new(data.clone());
        let mut prefs = settings::Settings::read(&data);
        let mut controls = Controls::default();
        let mut zoom = 0.5;
        fs::create_dir_all(data.join("roms/GBC")).unwrap();
        for file in ["A.gbc", "B.gbc"] {
            fs::copy("tests/demo.gbc", data.join("roms/GBC").join(file)).unwrap();
        }
        app.out = true;
        app.open(&mut m);
        let mut report = |face, action| {
            let bytes = [0x31, 0, 128, 128, 128, 128, 0, 0, 0, face, action, 0];
            let raw = keys::Raw {
                pad: sony::decode(true, true, &bytes).unwrap(),
                mouse: 0,
                vk: [false; keys::VKS.len()],
            };
            controls.play(
                &raw, &mut app, &mut m, &mut prefs, &mut k, false, &mut zoom, 0.,
            );
            (app.screen, app.cursor, app.out)
        };
        assert_eq!(report(0x28, 0).0, Screen::Library); // opening Cross
        report(8, 0);
        assert_eq!(report(4, 0).1, 1); // down
        report(8, 0);
        assert_eq!(report(0x28, 0).0, Screen::Playing);
        assert_eq!(fs::read_to_string(data.join("last")).unwrap(), "GBC/B.gbc");
        report(8, 0);
        assert_eq!(report(8, 128).0, Screen::Menu); // R3
        for _ in 0..4 {
            report(8, 0);
            report(4, 0);
        }
        report(8, 0);
        assert_eq!(report(0x28, 0).0, Screen::Library);
        report(8, 0);
        assert!(!report(0x48, 0).2); // Circle
        app.close(&mut m);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn controller_can_configure_zoom_and_quit() {
        use crate::keys::tests::pad as sample;
        let data = emu::tests::folder("win-controls");
        let mut a = App::new(data.clone());
        let mut m = Machine::silent(data.clone());
        let mut k = Keeper::new(data.clone());
        let mut prefs = settings::Settings::read(&data);
        let mut controls = Controls::default();
        let mut z = 0.5;
        a.out = true;
        let mut press = |button| {
            for b in [0, button] {
                controls.play(
                    &sample(0., 0., b),
                    &mut a,
                    &mut m,
                    &mut prefs,
                    &mut k,
                    false,
                    &mut z,
                    0.,
                );
            }
            (a.out, a.settings.is_some(), prefs.values.main(SHELL), z)
        };
        assert_eq!(press(pad::PAD_A).0, true);
        assert!(press(pad::PAD_Y).1);
        press(pad::PAD_DPAD_DOWN);
        assert_eq!(press(pad::PAD_DPAD_RIGHT).2, 1.);
        assert_eq!(press(pad::PAD_X), (true, true, 0., 0.5));
        assert!(!press(pad::PAD_B).1);
        assert_eq!(press(pad::PAD_LEFT_THUMB).3, 0.75);
        assert!(!press(pad::PAD_B).0);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn live_gba_shell_changes_persist_with_the_same_cartridge() {
        use crate::keys::tests::pad as sample;
        let _one = emu::tests::alone();
        let data = emu::tests::folder("live-gba-shell");
        let mut a = App::new(data.clone());
        a.out = true;
        a.screen = Screen::Menu;
        a.console = Some(Console::Gba);
        a.system = Some(emu::System::Gba);
        fs::write(data.join("settings.ini"), "shell=Royal Blue\n").unwrap();
        fs::write(
            data.join("consoles"),
            concat!(
                "Game Boy Advance: Shell colour = Teal\n",
                "Game Boy Advance: Display filter = Pixel grid\n",
                "Game Boy Advance: Volume = 0.75\n",
                "NES: Shell colour = Grape\n"
            ),
        )
        .unwrap();
        let mut prefs = settings::Settings::read(&data);
        prefs.values.console = a.console;
        let mut m = Machine::silent(data.clone());
        let mut k = Keeper::new(data.clone());
        let mut controls = Controls::default();
        let mut z = 0.5;
        let mut lens = glass::Glass::default();
        lens.set_model(true);
        let mut rgba = vec![0; BYTES];
        let mut press = |a: &mut App, prefs: &mut settings::Settings, button| {
            for b in [0, button] {
                controls.play(
                    &sample(0., 0., b),
                    a,
                    &mut m,
                    prefs,
                    &mut k,
                    false,
                    &mut z,
                    0.,
                );
            }
            let shell = prefs.shell(a);
            assert!(lens.render(a, shell, 0, 1., 0, &mut rgba));
            // The actual material's edge pixels must follow the menu live.
            assert_eq!(rgba[..3], crate::art::colour(shell));
            SETTINGS[SHELL].text(shell as f64)
        };
        assert_eq!(press(&mut a, &mut prefs, pad::PAD_Y), "Teal");
        assert_eq!(
            a.settings.as_ref().unwrap().lines[0],
            "Profile  Game Boy Advance"
        );
        press(&mut a, &mut prefs, pad::PAD_DPAD_DOWN);
        assert_eq!(press(&mut a, &mut prefs, pad::PAD_DPAD_RIGHT), "Dandelion");
        assert_eq!(press(&mut a, &mut prefs, pad::PAD_DPAD_RIGHT), "Kiwi");
        assert_eq!(press(&mut a, &mut prefs, pad::PAD_B), "Kiwi");
        prefs = settings::Settings::read(&data);
        prefs.values.console = a.console;
        assert_eq!(press(&mut a, &mut prefs, pad::PAD_Y), "Kiwi");
        press(&mut a, &mut prefs, pad::PAD_DPAD_DOWN);
        assert_eq!(press(&mut a, &mut prefs, pad::PAD_X), "Royal Blue");
        assert_eq!(press(&mut a, &mut prefs, pad::PAD_B), "Royal Blue");
        prefs = settings::Settings::read(&data);
        assert!(prefs.values.own(Console::Gba, SHELL).is_none());
        assert_eq!(prefs.values.own(Console::Gba, VOLUME), Some(0.75));
        assert_eq!(prefs.values.own(Console::Nes, SHELL), Some(1.));
        assert_eq!(
            SETTINGS[FILTER].text(prefs.values.of(Console::Gba, FILTER)),
            "Pixel grid"
        );
        assert_eq!(press(&mut a, &mut prefs, pad::PAD_Y), "Royal Blue");
        assert_eq!(
            a.settings.as_ref().unwrap().lines[0],
            "Profile  All systems"
        );
        press(&mut a, &mut prefs, pad::PAD_DPAD_DOWN);
        for step in 1..=crate::art::SHELLS.len() {
            let name = press(&mut a, &mut prefs, pad::PAD_DPAD_RIGHT);
            assert_eq!(
                name,
                crate::art::SHELLS[(18 + step) % crate::art::SHELLS.len()].0
            );
            assert_eq!(
                settings::Settings::read(&data).values.main(SHELL),
                prefs.values.main(SHELL)
            );
        }
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn independent_library_and_quick_resume() {
        let _one = emu::tests::alone();
        let root = emu::tests::folder("isolated");
        let data = root.join("mods/GameDevice");
        let old = root.join("mods/Digamma/roms/GBC");
        fs::create_dir_all(&old).unwrap();
        fs::copy("tests/demo.gbc", old.join("other.gbc")).unwrap();
        let mut a = App::new(data.clone());
        let mut m = Machine::silent(data.clone());
        fs::write(data.join("last"), "../../Digamma/roms/GBC/other.gbc").unwrap();
        a.open(&mut m);
        assert!(a.roms.is_empty() && !m.is_loaded());
        assert!(m.load("../../Digamma/roms/GBC/other.gbc", false).is_err());
        fs::copy("tests/demo.gbc", data.join("roms/GBC/demo.gbc")).unwrap();
        a.open(&mut m);
        assert_eq!(a.roms, vec!["GBC/demo.gbc"]);
        a.press(&mut m, emu::A);
        assert_eq!(a.screen, Screen::Playing);
        m.frames(0, 60);
        a.close(&mut m);
        assert!(data.join("states/GBC/demo.gbc.state").is_file());
        assert!(!root.join("mods/Digamma/states").exists());
        a.open(&mut m);
        assert!(m.has_run());
        a.close(&mut m);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn worker_starts_publishes_and_stops() {
        let _one = emu::tests::alone();
        let data = emu::tests::folder("windows-worker");
        let wide: Vec<u16> = data.as_os_str().encode_wide().chain(Some(0)).collect();
        std::fs::write(data.join("settings.ini"), "extras=1\nmodel=0\n").unwrap();
        assert_eq!(unsafe { gd_init(wide.as_ptr()) }, 2);
        let mut pixels = vec![0u8; BYTES];
        let mut last = 0;
        for mode in [2, 1, 3, 2] {
            assert_eq!(gd_open(mode), 1);
            assert_eq!(gd_open(1), 0);
            assert_eq!(gd_active(), 1);
            let start = Instant::now();
            assert_eq!(unsafe { gd_frame(pixels.as_mut_ptr(), 1, last) }, 0);
            loop {
                let seq = unsafe { gd_frame(pixels.as_mut_ptr(), BYTES, last) };
                if seq != 0 {
                    assert!(seq > last);
                    assert!(pixels.iter().any(|v| *v > 0));
                    if mode == 2 {
                        assert_eq!(pixels[3], 0);
                    }
                    if mode == 1 {
                        assert_eq!(pixels[3], 255);
                    }
                    last = seq;
                    break;
                }
                assert!(start.elapsed().as_secs() < 10, "no frame for mode {mode}");
                std::thread::sleep(Duration::from_millis(10));
            }
            gd_close();
            assert_eq!(gd_active(), 0);
            assert_eq!(unsafe { gd_frame(pixels.as_mut_ptr(), BYTES, 0) }, 0);
        }
        gd_shutdown();
        assert_eq!(gd_open(1), 0);
        fs::remove_dir_all(data).unwrap();
    }
}
