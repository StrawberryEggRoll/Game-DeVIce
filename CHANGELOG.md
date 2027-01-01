# Changelog

## 0.6.4-test.1 (2027-01-01, test build)

- **Fixed: with a phone case on, the Game Boy stayed a phone.** It now works with a case too: the character takes the phone out without it, and the case is back when you use the phone as a phone. Opened from the phone's own tile, the character puts the phone away first and then takes the Game Boy out.
- The handheld that is drawn over the pause menu has zoom levels of its own: the zoom button takes the next step, the right stick zooms smoothly.

## 0.6.3 (2026-12-26)

- **Fixed: the Game Boy shook when you looked at it up close**, most of all far from the middle of the map, while driving and with frame generation on. It now stands still: on foot, in cars, on motorbikes and in boats.
- **Fixed: in a hard landing you saw the inside of your character's head** for a moment.

## 0.6.2 (2026-12-25)

- **Fixed: a black screen on the Game Boy** when PengVIn's console setting is on **Series S**. The phone's own dark screen also stuck out behind the shell there.
- **Fixed: only one hand held the Game Boy**, like a phone, with the **Kerosene** mod installed. Now both hands hold it.
- **The mod is switched off after you extract the zip by hand.** Switch it on in the PengVIn Launcher, under Mods. If it was on before, check that it still is.

## 0.6.1 (2026-12-24)

Everything new since 0.5.1:

- **Link cable.** Trade and battle with a friend over the internet, each of you in your own game: Pause → PengVIn → Mods → Game DeVIce → **Link cable**. One of you opens a room, the other one enters its code. Then both go to the link desk in the cartridge's game, as with two real Game Boys.
  - For Game Boy and Game Boy Color cartridges. You both need the same game in the same version; the official English Red, Blue, Yellow, Gold, Silver and Crystal can also be linked with each other.
  - Tested with Pokémon Polished Crystal 3.2.3: trades and whole battles.
- **The Game Boy comes back by itself** when the car game takes it out of your hands because the other main character wants to get past you.
- **Fixed: on older Linux systems the mod didn't load at all**, for example on Ubuntu 24.04, Linux Mint 22 and Debian 13. Now it needs glibc 2.35 or newer instead of 2.43.
- **Fixed: a drink in the other hand** was right in front of the Game Boy. Now you don't see it until you put the Game Boy away.
- **Fixed: "ERROR 011 SRAM/WRAM mismatch"** in Polished Crystal, after a crash with the Game Boy out or after loading an older save state. Nothing that was saved was lost, but the game didn't start until **Restart game**. Now the save and its state are always written together.
- **Fixed: the phone stayed up** when you put the Game Boy away right after taking it out.

*0.6.0, from earlier the same day, has the same changes, but its music kept breaking off while two games were linked. The two versions can be linked with each other.*

## 0.5.1 (2026-12-24)

- **Pokemon extras** are one switch in the mod's settings now, **off** at first:
  - **On:** Bill's PC on the phone, and a Pokémon Center at every ATM
  - **Off:** just the Game Boy
  - They only work with Pokémon Polished Crystal 3.2.3. More games may be added by request.
  - If you've used them, switch them on once. No restart needed.
- **PengVIn Launcher:** it now installs the finished release. Before, it built the mod on your computer.

## 0.5.0 (2026-12-24)

- **Set RTC.** One press in the mod's settings sets the clocks in all your cartridges to the real weekday and time, so that day and night in games like Pokémon Crystal are those outside your window. From there they keep running, also while the game is off.
- **Settings for each console.** Below the main settings there's now a page for the Game Boy, Game Boy Color, Game Boy Advance, NES, Super Nintendo and Genesis: every setting once more, only for that console's cartridges, and Set RTC for their clocks. With a controller, the keyboard or the mouse.
- **Fixed: saves from other emulators.** A Game Boy save with a clock at its end and most Game Boy Advance saves weren't taken ("Battery save size or format does not match"). Now they are, and the clock goes on from where it was.

## 0.4.0 (2026-12-23)

- **The Game Boy has your cartridge's buttons.** Super Nintendo: X and Y, and L and R on the back, left and right of the cartridge like on an Analogue Pocket. Game Boy Advance: L and R. Genesis: its six buttons, A, B, C and the smaller X, Y and Z above them. With a Game Boy, Game Boy Color or NES cartridge it stays a plain Game Boy Color. The buttons change with the cartridge, also while you hold it, and the ones on the front show in the pause menu too.
- **The fingers use them:** the thumb goes to every button on the front, and the index fingers press L and R behind the case.
- **For modders:** [how I swapped the phone for a Game Boy](SWAP-THE-PHONE.md), and how to put your own screen and your own model there.

## 0.3.1 (2026-12-23)

- **Fixed: A went back instead of picking** in the Game Boy's own menu and cartridge list while a Super Nintendo or Genesis cartridge was in (on a keyboard: Genesis only). They used that system's button layout. Now A picks and B goes back with every cartridge.
- **Fixed: "Finish the link first"** in Bill's PC and the Pokémon Centers, with no link anywhere. It came up when a save had never been played on this Game Boy, for example one copied over from another emulator.
- **Fixed: the cut-off title** on the ATM's Pokémon Center pages. The machine's frame hid its top edge.
- **Fixed: the thumbs stood still** for buttons that a Game Boy doesn't have: X and Y with a Super Nintendo cartridge, C, X, Y and Z with a Genesis one. Now they press A or B for those.

## 0.3.0 (2026-12-23)

First public release: Bentley734's Digamma, ported to PengVIn's native mod system (ABI 1.7).

- **A Game Boy Color in the character's hands:** it's an app on the phone, and the phone becomes the Game Boy while the app is open. F6 does both at once.
- **Both hands hold it,** and the thumbs go to the D-pad, A, B, Select and Start as you press them. Both characters, on foot, in cars and on motorbikes.
- **Six systems:** Game Boy, Game Boy Color, Game Boy Advance, NES, Super Nintendo and Genesis, with save states, Quick Resume, fast forward and cartridge clocks that keep real time.
- **Zoom:** left stick click for the next step, right stick for anything in between. How close it is when it opens is a setting.
- **View and Menu belong to the cartridge:** no button combination takes the Game Boy out. L2 + R2, held a moment, puts it away (or another pair, in the settings).
- **The screen shines as brightly as the light around you needs.**
- **20 shell colours and 10 display filters.**
- **In the pause menu too,** as the same model with its pressed buttons, shell colour and filter (needs VISE).
- **For Pokémon Polished Crystal:** Bill's PC, a save editor on the phone, and a Pokémon Center on every ATM, with healing, a trade board and Wonder Trades.
