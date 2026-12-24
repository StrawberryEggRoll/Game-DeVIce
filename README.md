# Game DeVIce

Your character takes out a **Game Boy Color**, and you play your own cartridges on it, live on its screen: on foot, in cars and on motorbikes. Both hands hold it, and the fingers press the buttons you press.

Based on [Digamma](https://github.com/Bentley734/Digamma-PC) by Bentley734. The whole manual, with pictures and videos, is on [the mod's own page](https://github.com/StrawberryEggRoll/Game-DeVIce).

**Requires** PengVIn unstable 66d550a or newer (mod ABI 1.7) and title build 1.0.2.1. VISE is optional.

## Start

1. Start the title once with the mod switched on, so that it makes its folders.
2. Copy your cartridge files, not zipped, into `~/.local/share/PengVIn/mods/.pengvin/data/game-device/roms/`. None are included.
3. Press **F6**, or open the phone and choose **Game Boy Color**.

| Console | Files |
|---|---|
| Game Boy, Game Boy Color | .gb, .gbc |
| Game Boy Advance | .gba |
| NES | .nes |
| Super Nintendo | .sfc, .smc |
| Genesis | .md, .gen, .bin |

## Controls

| | Controller | Keyboard |
|---|---|---|
| Take it out | the phone's **Game Boy Color** tile | F6, or the phone |
| Put it away | hold L2 + R2 a moment | F6 |
| D-pad | D-pad or left stick | Arrows |
| Start, Select | Menu, View | Enter, Backspace |
| Next zoom step | click the left stick | G |
| Zoom smoothly | right stick up / down | Page Up / Page Down |
| Handheld menu: save states, cartridges, restart, link cable | click the right stick | M or Esc |
| Fast forward | R2 | Tab |

The Game Boy has the buttons of the cartridge that's in:

| Cartridge | Buttons | Controller | Keyboard |
|---|---|---|---|
| Game Boy, Game Boy Color, NES | A, B | A, B | X, Z |
| Game Boy Advance | A, B, L, R | A, B, LB, RB | X, Z, A, S |
| Super Nintendo | A, B, X, Y, L, R | B, A, Y, X, LB, RB | X, Z, S, A, D, C |
| Genesis | A, B, C, X, Y, Z | X, A, B, LB, Y, RB | Z, X, C, A, S, D |

F6, zoom steps and the handheld menu can be rebound in Pause → PengVIn → Mods. F6 is also used by VI-Stance, Villain-FPV and Mimi's Police Overhaul: if you have one of them, give one of the two another key.

## Settings

Pause → PengVIn → Mods → Game DeVIce: shell colour, display filter, screen brightness, volume, zoom, what puts it away, **Set RTC** for the clocks in your cartridges, the link cable, and a page of its own for each console.

**Pokemon extras**, off at first, are for one cartridge only, Polished Crystal 3.2.3: a save editor on the phone, and healing and trades at every ATM.

## Link cable

Trade and battle with a friend over the internet, each of you in your own title. For Game Boy and Game Boy Color cartridges.

1. One of you opens Pause → PengVIn → Mods → Game DeVIce → **Link cable** and chooses **Open a room**. That gives you a code.
2. The other one chooses **Enter a code** there.
3. Both take out the Game Boy, start the game and go to its link desk.
4. When you're done, leave the room in the cartridge's game and choose **Pull the link cable** in the handheld menu.

You both need the same game in the same version. Tested with Polished Crystal 3.2.3. The official English games of the first two generations should work with each other too, but that's untested. Anything else can freeze the games or damage a save, so it asks both of you first. Your save is copied before the cable goes in.

**What it does on the network:** `cable`, a small program in the mod's folder, runs only while you have a room. It finds the other player and connects to them over the free public relays and the address lookup of [iroh](https://www.iroh.computer/) (n0). There's no account, and what goes over the cable is encrypted from end to end. **Hide my IP address** is on at first: everything goes over a relay, so only those servers see your address, not the other player. The mod does nothing else on the network.

## Good to know

- The Game Boy *is* the phone: while it's out, the phone's model is reshaped in memory, and put back afterwards. Another phone of the same model close by changes for that time too.
- Holding View and Menu together for two seconds quits the title. That's PengVIn's own shortcut.
- No files of the title are touched. Your cartridges, saves, settings and backups are in `.pengvin/data/game-device/` in the mods folder, and stay there when you update or remove the mod.
- With VISE installed there's also a **Game Boy Color** row in the pause menu.
- Something doesn't work? Please report it [here](https://github.com/StrawberryEggRoll/Game-DeVIce/issues), not to Digamma.

## Building

```sh
cargo build --release --locked   # target/release/libgame_device.so
cargo test --release --locked
cd crates/cable && cargo build --release --locked --target x86_64-unknown-linux-musl   # the link cable's program
```

Needs a C compiler for the emulator cores, and for `cable` Rust's target `x86_64-unknown-linux-musl`. **Build from source** in PengVIn builds the library and takes the finished `cable` from the release.

The release's two files can be made again byte for byte, in any folder:

```sh
docker run --rm -v "$PWD":/src -w /src rust:1-bookworm sh -c 'cargo build --release --locked &&
  cd crates/cable && rustup target add x86_64-unknown-linux-musl &&
  cargo build --release --locked --target x86_64-unknown-linux-musl'
```

This branch has the same source as the release with the same number on the main branch, without its pictures and guides, and with `cable` in `crates/`. The tests that need a Polished Crystal cartridge take its path from `DG_PK_ROM` and are skipped without it.

## Credits and licence

- [Digamma](https://github.com/Bentley734/Digamma-PC) by Bentley734 (GPL-3.0): the original mod, its idea and its emulator setup. Cores: binjgb, mGBA, FCEUmm, LakeSnes and ClownMDEmu.
- The model: ["Game Boy Color"](https://sketchfab.com/3d-models/game-boy-color-03c6fe28d45244d2acd55486e3cfee19) by [Wikiti](https://sketchfab.com/wikiti), CC BY 4.0, changed.
- The way over the internet: [iroh](https://github.com/n0-computer/iroh) by n0 (MIT or Apache 2.0). What else is in `cable`: `LICENSES-cable.txt`.
- How the characters' skeletons are laid out: KLVS (Villain Wear) and Z-ROX (Modmee).
- [Polished Crystal](https://github.com/Rangi42/polishedcrystal) by Rangi and contributors, and the symbol file that tells where its data is.
- Game Boy, Nintendo and Pokémon belong to their owners. Not affiliated with them, the title's makers or PengVIn.
- Code: GPL-3.0 (see `LICENSE`), like Digamma. `NOTICE.txt` lists every part with its origin and licence.
