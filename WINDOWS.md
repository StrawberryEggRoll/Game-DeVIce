# Game DeVIce for Windows with VODKA and LMB

The Windows build runs as a VISE plugin on game 1.0.2.1. Supported hosts are VODKA 0.9.2 with VISE 0.9.8 and LMB 0.8.1 with VISE 0.9.9 (ABI 1.10). For PengVIn on Linux, see the [main guide](README.md).

## Install and play

You can [build from this checkout](#source-and-verification) or use the [Windows packages published separately by Bentley734](https://github.com/Bentley734/Game-DeVIce/releases/tag/v0.5.1-r11.1). The standalone installer is unsigned and runs offline on Windows x64 with .NET Framework 4.8. It uses your existing launcher and VISE installation.

1. Close the game and the standalone Digamma player. Run the EXE and select VODKA or LMB. For portable installations, browse to the directory containing the game launcher executable, `vise_core.dll` and `plugins`.
2. Setup prepares the [full 3D model](#full-3d-model) by default. Choose **Standard display** to skip this step. If detection fails, you can review a standard installation or go back and use **Game folder…** or **Screen file…**.
3. Check the display mode and proposed changes before selecting **Install**, **Update** or **Repair**. If present, the old `mods\Digamma\Player.dll` causes setup to offer to park its folder as `mods\Digamma-Desktop`. Go back or close setup to cancel. Shared phone plugins are left in place.
4. Use **Open ROM folders** to add cartridges. Install separately for each launcher you use. Leave LMB Clean Session off.

Setup checks the embedded plugin digest, backs up replaced files under `mods\GameDevice\Setup Backups` and rolls back failed installs. It preserves settings, cartridge files and saves. To update later, run the new installer with the game closed.

### Manual ZIP

Close the game. Extract [Game-DeVIce-0.5.1-r11.1-VODKA-LMB.zip](https://github.com/Bentley734/Game-DeVIce/releases/download/v0.5.1-r11.1/Game-DeVIce-0.5.1-r11.1-VODKA-LMB.zip) into the launcher folder that contains `plugins` and `mods`. Enable `GameDevice.asi` and VISE. Keep Clean Session off in LMB. Restart the launcher if its mod list is stale.

| Launcher | Installation root |
| --- | --- |
| VODKA | `%LOCALAPPDATA%\VODKA` |
| LMB | `%LOCALAPPDATA%\larp-more-better\bin` |

### Full 3D model

The **Shell** row in Settings offers 21 finishes. **Black** follows Chocolate, one step left from Atomic Purple. Charcoal remains a separate finish. Existing profiles retain their colour names. The palette uses deeper colours and less white sheen on the plastic.

The full model uses the phone display material for every surface. At night the mod dims the housing and printed details relative to the LCD, using the display gain as an estimate of exposure. The LCD and power LED stay lit. This approximation cannot measure shade or indoor lighting.

The full model needs VISE’s stream loader and a matching display mesh. Setup first reuses a verified mesh in the active stream folder. Otherwise it looks up the game folder saved by VODKA (`paths.gameDir` in `launcher-config.json`) or LMB (`game_dir` under `[meta]` in `lmb.toml`). It reads and verifies two small sections of your local 1.0.2.1 `levels.rpf` and builds the display in memory. It writes the override under the launcher, leaves game files untouched and bundles no game data.

- **Game folder…** lets you select the directory containing `levels.rpf` and `game_scarlett_master.exe`.
- **Screen file…** accepts the original uncompressed `le_screen_b_smartphone_01a.zdr` (3,328 bytes), its decoded 3,312-byte export or a verified 39,344-byte Game DeVIce mesh.
- **Standard display** skips building a new mesh and leaves existing overrides in place. Without a mesh, you can use the inset screen and HUD. Run setup again to add the full model later.

Setup preserves an active loader and its settings. When it finds a supported disabled `vise-vfs.asi` with no custom configuration, the review page lists its activation. That option scopes streaming to `mods\stream\GameDevice`. For a different loader or config, enable stream overrides in VISE yourself. Resolve conflicting overrides before proceeding.

For a manual install, enable the stream loader. The ZIP includes a standalone script for the original uncompressed ZDR. From the launcher directory with Python 3.8 or newer, run

```powershell
python -I .\mods\GameDevice\tools\screen_mesh.py "C:\path\to\le_screen_b_smartphone_01a.zdr" ".\mods\stream\GameDevice\le_screen_b_smartphone_01a.zdr"
```

The standard display gains space for the original mesh. It shows the normal phone when the app is closed. Leave the separate `_play` asset alone. Install only one override for the standard display. The game archive stays unchanged. To remove this override, close the game and move the generated file outside the stream folder.

### Cartridges and controls

Put your unzipped cartridges in **`mods\GameDevice\roms`** under the launcher you use. Each installation has its own library. It scans that folder and the six folders below. No games or BIOS files are installed.

| Subfolder | Cartridge extensions |
| --- | --- |
| GB | .gb |
| GBC | .gbc |
| GBA | .gba |
| NES | .nes |
| SNES | .sfc, .smc |
| Genesis | .md, .gen, .bin |

Open **Game Boy Color** on the phone for the in-hand view. For the standalone HUD, press **Ctrl+Shift+G** during gameplay. The VISE pause menu can also open the handheld when its overlay is running. Press A or X on the keyboard to rescan an empty list. Reopen the cartridge list to refresh a populated library.

On a **DualSense or DualShock 4**, use the D-pad or left stick, **Cross** to choose, **Circle** to go back, and **Triangle** for settings in the library. If your last cartridge resumes, press **R3** and select **Cartridges**. Click **L3** to change zoom. Hold **L2 + R2** to put the handheld away. The plugin reads a shared, read-only USB or Bluetooth handle during play. The launcher keeps control of haptics and adaptive triggers.

| Action | Controller | Keyboard |
| --- | --- | --- |
| Choose or go back | A or B | X or Z |
| Directions | D-pad or left stick | Arrows |
| Start or Select | Menu or View | Enter or Backspace |
| Handheld menu during play | Right stick click | M or Esc |
| Settings from menu or library | Y | F2 |
| Cycle zoom | Left stick click | G |
| Smooth zoom | Right stick | Page Up or Page Down |
| Fast forward at 3× | Hold RT | Hold Tab |
| Put away | Hold LT + RT | Ctrl+Shift+G |

GBA shoulders use LB and RB or A and S. On SNES, A/B/X/Y/L/R use B/A/Y/X/LB/RB on the controller and X/Z/S/A/D/C on the keyboard. Genesis A/B/C/X/Y/Z use X/A/B/LB/Y/RB or Z/X/C/A/S/D.

## Settings and saves

Use up and down to pick a setting, then left and right to change it. The first row selects **All systems** or a console. An asterisk marks a per-console override.

**Shell colour** changes live. Settings opens on the running console if it has its own colour. Otherwise it opens on **All systems**. To make a console follow the shared colour again, highlight its **\*Shell** row and press **Square** on PlayStation, **X** on Xbox or **F** on the keyboard. This leaves the other settings alone.

While Settings is open, the model previews the profile on the first row. When you leave Settings, the cartridge library uses the shared colour. A running game uses its console's own colour if one was saved. You can switch profiles to edit another system without loading a different game.

For **Set RTC**, open settings from the cartridge list and confirm twice. Changing **Pokemon extras** takes effect on the next launch. With a supported Polished Crystal 3.2.3 cartridge and a save, open Bill's PC on the phone. Its Poké Center row opens healing and trades directly. The Windows port does not replace ATM menus.

Battery saves, quick resume states, settings and backups live under `mods\GameDevice`. For example, `roms\GBC\demo.gbc` uses `saves\GBC\demo.gbc.sav`. Close the handheld before copying a save. Choose Restart game if an older state resumes. The port does not import Digamma data.

For a custom HUD shortcut, put a single Windows virtual key number in `mods\GameDevice\hotkey.txt` and restart. Use `0x75` for F6 if it is free, or `0` to disable the shortcut. The default avoids conflicts with F6 in both launchers.

## Compatibility and recovery

To remove this release, close the game and disable `plugins\GameDevice.asi`. Move only the Game DeVIce screen override outside the stream folder. To roll back an upgrade, restore the previous plugin and documentation from the dated backup, using the folder paths inside that backup. If setup parked your old player, you can now rename `mods\Digamma-Desktop` back to `mods\Digamma` if that name is free. If setup specifically enabled a previously disabled VFS loader for this mod, you can disable it again and archive its generated `vise-vfs.ini` if no other mods now use it. Keep `mods\GameDevice` to retain your data.

- The player runs inside `plugins\GameDevice.asi`. It has no Digamma runtime dependency. If replacing a multi-app Digamma installation, rename just the `mods\Digamma` folder to `mods\Digamma-Desktop` with the game closed. Preserve the shared `mods\Digamma.dll` and `plugins\BentleyPhone.asi` for the other phone apps.
- In-hand rendering is experimental. The phone tile never opens a second HUD. The plugin supports the six-part and eight-part handset layouts on game 1.0.2.1. It reshapes the matching phone mesh and restores it when you close the app. Other phones sharing that mesh may change while the handheld is open.
- With the expanded display, the plugin hides the handset geometry and uses the original high-detail Game DeVIce model, including the D-pad, A/B buttons, Start and Select. The full model uses one live texture with the original shell art, controls and LCD. VISE's display shader and the 512 × 1024 texture budget can affect lighting and fine detail. Without the display override the older inset face and separately tinted rim remain available.
- On split CPU and GPU buffers, the plugin uses a private renderer routine in the recognized VODKA 0.9.2 stock and Vicki builds and LMB 0.8.1 standard and znver5 builds. It checks the executable and routine hashes, live allocations, and model layout before writing. If validation fails, the handheld stays on the original phone screen. The grip and camera can still work. No launcher files need patching.
- Search `vise.log` for `[GameDevice]`. The full model logs `full Game Boy model active`. A `stock display fallback` message means the new display mesh did not load. Check VISE stream overrides and the file name. A deferred swap message identifies a failed layout or upload check. Closing the app restores the handset and camera.
- For an ordinary phone display without the model, grip or camera changes, close the game and set `model=0` in `mods\GameDevice\settings.ini` after first launch. The HUD also works independently of the prop. A frame-generation configuration can disable the pause overlay. The gameplay shortcut can use native HUD drawing in that case.
- Close the handheld before changing mods. Restart the game after installing or disabling the plugin. Check `vise.log` for `[GameDevice]`, especially registration of Game Boy Color and any display errors. To revert, disable `GameDevice.asi` and restore the earlier folder name. All libraries and saves can stay in place.

## Source and verification

The external release includes its own matching source ZIP. To test the current code, build the plugin and installer together from the same checkout. See [NOTICE.txt](NOTICE.txt), [LICENSE](LICENSE) and the [VISE SDK license](windows/sdk/LICENSE) for credits and terms. The handheld uses the existing Game Boy Color model by Wikiti (CC BY 4.0).

Build on Windows with Visual Studio C++ x64 build tools, Rust 1.98.1 for x86_64-pc-windows-msvc and LLVM-MinGW UCRT. Put Cargo on PATH, set `LLVM_MINGW` to the toolchain root, and fetch the locked dependencies once with `cargo +1.98.1 fetch --locked`. Run `windows\plugin.cmd test` from the source root. The output is `target\GameDevice.asi`. To include the six additional homebrew core checks, set `DG_CORE_TESTS` to the demo ROM directory generated by Digamma-PC's test build. The Windows build requests a static library for the VISE bridge. The default Cargo output for PengVIn remains a shared library.

After building the plugin, use Python 3.11 or newer for `python windows\package.py`. Then run `windows\installer\build.cmd`. The installer uses the built-in 64-bit .NET Framework compiler and embeds the release ZIP and cover image.

Run `windows\installer\test.cmd` for isolated install and rollback tests. Optional inputs include `GAME_DEVICE_TEST_GAME` for the local 1.0.2.1 game folder, `GAME_DEVICE_TEST_SCREEN` for the original ZDR and `GAME_DEVICE_TEST_VFS` for a supported stream loader. The tests leave live installations unchanged.

The offline tests cover the compiled ASI lifecycle, simulated VISE phone and HUD behavior, wired and wireless input reports, menu navigation, model changes, restoration after a failed upload, isolated cartridge storage, the software renderer, clocks, saves and core execution. Set `GD_TEST_SONY=1` to require a live PlayStation controller during tests. Pass launcher executable paths to `target\streamed_test.exe` to check supported builds on disk. Real gameplay, the physical hand pose, rendering on a live GPU and the optional cartridge-specific editor still need in-game verification.
