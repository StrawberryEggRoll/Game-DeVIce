# How I swapped the phone for a Game Boy

And how you can swap it for something of your own.

**In short:**

1. **The screen:** the Game Boy is an app on the phone. PengVIn lets mods add those, and an open app paints the phone's screen. That's how the running game gets onto it.
2. **The model:** while the app is open, the mod writes the shape of a Game Boy over the phone's model in the game's memory, and new colours over the phone's. When you put it away, the phone's own come back. No game files change.
3. **The hands:** the mod gives the character's arms and fingers a pose of its own, so that both hands hold it.

The screen is easy and works without the rest. The model is harder and builds on this mod. For both you need a little Rust (this mod is built with 1.100.1), and for the model a C compiler too. Take any code from here that helps you; it's GPL-3.0, so your mod has to be too if you do.

| Part 1: your own screen | Part 2: your own model |
|---|---|
| ![A smiley and the words "my own screen" on the phone](docs/swap-screen.jpg) | ![A plain orange phone in the character's hands](docs/swap-model.jpg) |

Both pictures were made with exactly the code on this page.

## Part 1: your own screen

While your app is open, the whole screen is yours: you hand PengVIn a picture, the phone shows it.

This is a complete mod that shows one picture. Make a folder with these files, and copy the folder `crates/pengvin-mod` from this repository into it.

`Cargo.toml`

```toml
[package]
name = "my-screen"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
pengvin-mod = { path = "crates/pengvin-mod" }
```

`mod.toml`

```toml
name = "My screen"
version = "0.1.0"
author = "you"
description = "My own app on the phone."
library = "libmy_screen.so"
abi = "1.7"
enabled = true
```

`src/lib.rs`

```rust
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use pengvin_mod::phone::{App, Listing};
use pengvin_mod::{Host, NativeMod, declare_mod};

/// 512 x 1024 pixels, 4 bytes each (red, green, blue, 255), top row first.
static PICTURE: &[u8] = include_bytes!("screen.rgba");

struct Screen {
    host: Host,
    id: AtomicU32,
}

impl App for Screen {
    /// The player chose the tile. The screen stays dark until you paint it.
    fn opened(&self) {
        self.host.phone().paint(self.id.load(Ordering::Relaxed), PICTURE);
    }

    /// A button was pressed: PRESS_UP, PRESS_ACCEPT, PRESS_BACK and so on. Answer true if you used it.
    /// A Back that you don't use closes the app.
    fn press(&self, _press: u32, _again: bool) -> bool {
        false
    }
}

struct MyMod;

impl NativeMod for MyMod {
    fn init(host: Host) -> Result<Self, String> {
        let screen = Arc::new(Screen { host, id: AtomicU32::new(0) });
        let tile = Listing { key: "my-screen", name: "My screen", ..Listing::default() };
        let id = host.phone().add(&tile, screen.clone()).ok_or("this PengVIn has no phone apps")?;
        screen.id.store(id, Ordering::Relaxed);
        Ok(Self)
    }
}

declare_mod!(MyMod);
```

Turn any picture into `src/screen.rgba` and build:

```sh
ffmpeg -i picture.png -vf scale=512:1024 -pix_fmt rgba -f rawvideo src/screen.rgba
cargo build --release
```

Put `target/release/libmy_screen.so` and `mod.toml` into `~/.local/share/PengVIn/mods/my-screen/`, start the game, take out the phone and open **My screen**.

- **Something that moves:** call `paint` again whenever you have a new picture. You can do that from a thread of your own.
- **A picture for the tile:** give `Listing` an `icon`. Without one it's a gear.
- **A hotkey that takes the phone out and opens the app:** see `src/hand.rs`.
- **Everything else apps can do:** see `crates/pengvin-mod/src/phone.rs`.

## Part 2: your own model

No new model is loaded. The phone's own model is in the game's memory anyway, so the mod waits until the phone is in the character's hand, finds that model and writes other corners and triangles over it.

The easiest way is to **copy this whole repository and change four files**. Everything else can stay: finding the phone, checking that it's the right one, the short black moment that hides the change, and putting the phone back.

### 1. Make the model

In Blender, or anything else that saves `.obj` files:

- **Size:** real size in metres. Close to a Game Boy Color (0.079 wide, 0.134 tall, 0.022 deep) the hands fit as they are.
- **Place:** the front looks at you in Blender's front view (Numpad 1), and the middle of the front is at 0, 0, 0. The rest lies behind it.
- **One UV map and one picture** for the whole model.
- **Three versions,** because the game shows simpler ones from farther away. They have to fit where the phone's were:

| File | Seen | Triangles, at most | Vertices, at most |
|---|---|---|---|
| `src/near.obj` | close up | 1,026 | 934 |
| `src/middle.obj` | from a few steps away | 328 | 512 |
| `src/far.obj` | from far away | 64 | 74 |

A corner counts once for every different normal and UV spot it has, so hard edges and seams cost extra.

Export each one with File → Export → Wavefront (.obj): **Forward Axis Y**, **Up Axis Z**, and **UV Coordinates**, **Normals** and **Triangulated Mesh** switched on.

### 2. The shape: `src/body.rs`

Set `W`, `L` and `T` at the top to your model's width, height and depth. Then replace the function `build` with this:

```rust
/// Reads a model saved as .obj.
fn from_obj(text: &str) -> Mesh {
    let (mut m, mut seen) = (Mesh::default(), HashMap::new());
    let (mut places, mut spots, mut normals) = (Vec::new(), Vec::new(), Vec::new());
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |i: usize| words[i].parse::<f32>().unwrap();
        match words.first() {
            Some(&"v") => places.push([number(1), number(2), number(3)]),
            Some(&"vt") => spots.push([number(1), 1.0 - number(2)]),
            Some(&"vn") => normals.push([number(1), number(2), number(3)]),
            Some(&"f") => {
                let corners = [1, 2, 3].map(|i| {
                    *seen.entry(words[i]).or_insert_with(|| {
                        let at: Vec<usize> = words[i].split('/').map(|n| n.parse::<usize>().unwrap() - 1).collect();
                        m.add(places[at[0]], normals[at[2]], spots[at[1]])
                    })
                });
                m.t.push(corners);
            }
            _ => {}
        }
    }
    m.same = m.t.len();
    m.tangents();
    m
}

/// The model at level of detail 0 (close up), 1 or 2.
pub fn build(lod: usize, _pad: Pad) -> Mesh {
    from_obj([include_str!("near.obj"), include_str!("middle.obj"), include_str!("far.obj")][lod.min(2)])
}
```

`cargo test every_level_fits` tells you whether it fits. The compiler warns about Game Boy parts that nothing uses any more; that's fine.

### 3. The colours: `src/art.rs`

Replace `body`, `normal` and `shine`:

```rust
/// Your picture, 512 x 512.
pub fn body(_shell: u32) -> Art {
    Art { w: SIDE, h: SIDE, rgba: include_bytes!("colour.rgba").to_vec() }
}

/// The small bumps: none.
pub fn normal() -> Art {
    Art { w: 1, h: 1, rgba: vec![128, 128, 255, 255] }
}

/// How it shines: metal, roughness, 128, 0. This is matt plastic.
pub fn shine() -> Art {
    Art { w: 1, h: 1, rgba: vec![0, 140, 128, 0] }
}
```

```sh
ffmpeg -i colour.png -vf scale=512:512 -pix_fmt rgba -f rawvideo src/colour.rgba
```

### 4. Where the screen is: `src/phoneswap.rs`

The lit screen is a separate flat rectangle in front of the model. Four numbers say where, in metres:

```rust
pub const LENS_W: f32 = 0.046; // width
pub const LENS_H: f32 = 0.092; // height
pub const LENS_TOP: f32 = 0.008; // from the model's top edge
pub const LENS_X: f32 = 0.0; // to the right of the middle
```

The picture is always 512 × 1024 and gets stretched over the rectangle. If yours isn't twice as tall as it is wide, draw the picture squashed to match.

### 5. What's on it: `src/glass.rs`

`LCD` says which part of the screen your picture fills, and `compose` makes the picture. For one still picture (`src/screen.rgba`, as in part 1):

```rust
pub const LCD: [f32; 4] = [0.0, 0.0, LENS_W, LENS_H];
```

```rust
    /// The new picture, or None when nothing changed.
    pub fn compose(&mut self, _app: &App, _filter: u32) -> Option<&[u8]> {
        if !std::mem::take(&mut self.again) && !self.rgba.is_empty() {
            return None;
        }
        self.rgba = include_bytes!("screen.rgba").to_vec();
        // Keeps the screen as bright as the light around you needs.
        crate::glow::drawn(&self.rgba, W, (0, 0, W, H));
        Some(&self.rgba)
    }
```

Build and install it like this mod (see the [README](README.md)), but in a folder with a name of its own. Then press F6 in the game.

### Good to know

- **It only works with game version 1.0.2.1,** because the places in memory are different in every other one. The mod compares what it finds with what it knows before it writes anything, and otherwise leaves the phone alone.
- **The log says what happened:** look for `model swap` in `~/.local/share/PengVIn/mods/.pengvin/logs/`.
- **Its own name:** change `name` in `mod.toml`, and the tile's `name` and `key` in `src/hand.rs`. Switch this mod off while yours is on, or both want F6 and the same phone.
- **The hands** hold something the size of a Game Boy Color. For a very different size, change the poses in `src/holds.rs`. Or delete the line with `self.grip` in the function `phone` in `src/lib.rs`: then the character holds it in one hand, like the phone.
- **The pause menu** (with VISE) takes your shape and colours, but still shows the Game Boy's own screen. Without the line `vise::attach` in `src/lib.rs` the row is gone.
- **Another phone of the same kind close by** changes too, for as long as yours is out.
- **The emulators, the link cable and the Pokémon parts** are still in your copy. Take them out once yours works. Only the link cable needs `network = true` in `mod.toml`.

### Which file does what

| File | |
|---|---|
| `src/hand.rs` | The app on the phone, and the hotkey that takes it out |
| `src/glass.rs` | The picture on the screen |
| `src/glow.rs` | How bright the screen is |
| `src/body.rs` | The shape, and how triangles are packed for the game |
| `src/art.rs`, `src/skin.rs` | The colours, and how they get onto the phone |
| `src/phoneswap.rs` | Finds the phone's model, writes over it and puts it back |
| `src/grip.rs`, `src/holds.rs` | Both hands on it |
| `src/zoom.rs`, `src/steady.rs` | The view, and keeping it still |
| `src/icon.rs` | The tile's picture |
| `src/cover.rs` | The short black moment |
