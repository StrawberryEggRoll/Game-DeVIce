//! The test bench for the link cable: one handheld without the car game around it, but with all of the mod that has to do with the
//! cable, played by commands on its standard input. Two of these are two players.
//!
//!   DG_DATA=folder DG_ROM=GBC/name.gbc DG_CABLE=program [DG_SOUND=file]  cargo test --release side -- --ignored --nocapture
//!
//! Every line is "NUMBER WORD ARGUMENTS", and its answer "NUMBER ok ..." or "NUMBER no ...".

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::Duration;

use crate::app::{App, Screen};
use crate::cable::Cable;
use crate::emu::{FRAME, Machine};
use crate::pk::game::Game;
use crate::pk::rom::Rom;

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// The party of the running game, or the one on the cartridge.
fn party(machine: &mut Machine, rom: &Rom, live: bool) -> Result<String, String> {
    let g = Game::find(machine.memory().ok_or("no cartridge")?, live)?;
    let mon = |m: &crate::pk::mon::Mon| format!("{}({} L{} of {} {:04x} hp {})", m.name(), rom.name(m.kind()), m.level(), m.trainer_name(), u16::from_be_bytes([m.raw[6], m.raw[7]]), m.hp());
    Ok(format!("{} {:04x}: {}", g.player(), g.player_id(), g.team().iter().map(mon).collect::<Vec<_>>().join(", ")))
}

/// What is answered later: once so many frames have run, the keys are through, or a byte is (or isn't) that one.
enum Later {
    Frames(u64),
    Idle,
    Until { at: usize, mask: u8, value: u8, not: bool, last: u64 },
}

#[test]
#[ignore]
fn side() {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let data = PathBuf::from(env("DG_DATA"));
    std::fs::write(data.join("last"), env("DG_ROM")).unwrap();
    let rom = Rom::read(&data.join("roms").join(env("DG_ROM")));
    let program = env("DG_CABLE");
    // Without one, someone else has to start it.
    let start = move |socket: &Path| match program.split_whitespace().collect::<Vec<_>>()[..] {
        [] => Err(std::io::Error::from_raw_os_error(101)),
        [first, ref rest @ ..] => Command::new(first).args(rest).arg(socket).spawn().map(drop),
    };
    let sound = env("DG_SOUND");
    let machine = if sound.is_empty() { Machine::silent(data.clone()) } else { Machine::new(data.clone(), crate::speaker::new(Path::new(&sound)), 1.0) };
    let (mut machine, mut app, mut cable) = (machine, App::new(data.clone()), Cable::new(data, Box::new(start)));
    let (tell, commands) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok).chain(["0 quit".to_owned()]) {
            let _ = tell.send(line);
        }
    });
    let (mut keys, mut later) = (std::collections::VecDeque::<(u16, u64)>::new(), Vec::<(String, Later)>::new());
    let mut was_out = false;
    // What has run since the keys were given last: a frame that the other side waits for runs as soon as word of that comes.
    let (mut given, mut ran) = (false, 0);
    loop {
        cable.rest(&mut machine, Duration::from_millis(4));
        while let Ok(line) = commands.try_recv() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let num = |i: usize| w.get(i).map_or(0, |s| s.strip_prefix("0x").map_or_else(|| s.parse().unwrap(), |h| u64::from_str_radix(h, 16).unwrap()));
            // Bank 1 of the work RAM for D000 to DFFF.
            let at = |i: usize| (num(i) as usize).checked_sub(0xc000).filter(|a| *a < 0x2000);
            let (n, count) = (w[0].to_owned(), machine.count);
            let done = |r: Result<(), String>| r.map(|()| String::new());
            let answer = match w[1] {
                "keys" => {
                    keys.push_back((num(2) as u16, num(3)));
                    Ok(String::new())
                }
                "idle" => {
                    later.push((n, Later::Idle));
                    continue;
                }
                "wait" => {
                    later.push((n, Later::Frames(count + num(2))));
                    continue;
                }
                // ADDRESS MASK VALUE FRAMES [not]
                "until" => {
                    later.push((n, Later::Until { at: at(2).unwrap(), mask: num(3) as u8, value: num(4) as u8, last: count + num(5), not: w.len() > 6 }));
                    continue;
                }
                "mem" => at(2).and_then(|a| Some(hex(machine.memory()?.wram.get(a..a + num(3) as usize)?))).ok_or("not there".into()),
                "cart" => machine.memory().and_then(|m| Some(hex(m.sram.get(num(2) as usize..(num(2) + num(3)) as usize)?))).ok_or("not there".into()),
                "party" | "saved" => rom.as_ref().ok_or("not Polished Crystal".to_owned()).and_then(|r| party(&mut machine, r, w[1] == "party")),
                "shot" => std::fs::write(w[2], &FRAME.lock().unwrap().rgba).map(|()| String::new()).map_err(|e| e.to_string()),
                // What the player does with the handheld, and on the cable's page: HIDDEN [CODE]
                "out" => {
                    app.out = num(2) != 0;
                    Ok(String::new())
                }
                "menu" => {
                    app.open_menu();
                    Ok(format!("{:?}", app.menu()))
                }
                "press" => {
                    app.press(&mut machine, num(2) as u16);
                    Ok(String::new())
                }
                "save" => done(machine.save_state()),
                "load" => done(machine.load_state()),
                "open" => {
                    cable.open(&mut machine, num(2) != 0);
                    Ok(String::new())
                }
                "enter" => {
                    cable.enter(&mut machine, w[3], num(2) != 0);
                    Ok(String::new())
                }
                "leave" => {
                    cable.leave(&mut machine);
                    Ok(String::new())
                }
                "agree" => {
                    cable.agree(&mut machine);
                    Ok(String::new())
                }
                "view" => Ok(format!("{:?} {:?} {:?}", cable.view(), app.screen, app.line())),
                "stat" => Ok(format!("frames {count} linked {} session {:?} link {:?}", machine.is_linked(), machine.session(), machine.cable().map(|p| p.counts()))),
                "quit" => {
                    cable.leave(&mut machine);
                    app.rest(&mut machine);
                    println!("{n} ok");
                    return;
                }
                other => Err(format!("such command {other}")),
            };
            match answer {
                Ok(what) => println!("{n} ok {what}"),
                Err(why) => println!("{n} no {why}"),
            }
        }
        cable.turn(&mut machine, &mut app);
        for what in cable.log().into_iter().chain(cable.calls(false).into_iter().map(str::to_owned)) {
            println!("cable: {what}");
        }
        if app.out && !was_out {
            app.open(&mut machine);
        }
        was_out = app.out;
        if !app.out {
            app.rest(&mut machine);
        } else if app.screen == Screen::Playing {
            if let Some(k) = keys.front_mut().filter(|_| given) {
                k.1 = k.1.saturating_sub(machine.count - ran);
                if k.1 == 0 {
                    keys.pop_front();
                }
            }
            (given, ran) = (!keys.is_empty(), machine.count);
            machine.run(keys.front().map_or(0, |k| k.0), 1);
            cable.send(&mut machine);
        } else {
            machine.pause();
        }
        let memory = later.iter().any(|l| matches!(l.1, Later::Until { .. })).then(|| machine.memory()).flatten();
        later.retain(|(n, l)| {
            let (over, what) = match *l {
                Later::Frames(f) => (machine.count >= f, "ok"),
                Later::Idle => (keys.is_empty(), "ok"),
                Later::Until { at, mask, value, not, last } => {
                    let is = memory.as_ref().is_some_and(|m| (m.wram[at] & mask == value) != not);
                    (is || machine.count >= last, if is { "ok" } else { "no" })
                }
            };
            if over {
                println!("{n} {what} {}", machine.count);
            }
            !over
        });
    }
}
