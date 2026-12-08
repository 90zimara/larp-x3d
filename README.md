# larp-dilih

**Current version: 1.2.2** (2026-12-06). larp-dilih is CNF's larp with the DropItLikeItsHot (DILIH)
work and community fixes ported in; `ISSUES.md` lists known issues.

A compatibility layer that runs an Xbox Series title natively on Windows from
files the user supplies. CREDITS.md names the projects it builds on.

**This repository contains no game files, code or assets.** You need your own
copy of the game. It is not affiliated with or endorsed by the game's
developer or publisher.

## Credits

- **[XCL](https://github.com/ivall/xcl)** by ivall and its contributors
  (GPL-2.0-only) was used as a reference for how the same title behaves under
  another layer. Fixes inspired by it were written anew.
- **[Darner](https://git.gtahub.st/TrustNo1/Darner)** by TrustNo1 and its
  contributors (GPL-3.0) is the source of the mouse and keyboard support:
  the bindings, the 1:1 look hook and the map and menu hooks were ported
  from its v2026.12.04.01 release.

## Building

Requirements: Windows 10/11 x64, Rust (pinned in `rust-toolchain.toml`), a
C++17 compiler, and `dxc` (the one `DXC` names, else the newest of the Windows
Kits, else `dxc` on the path).

```powershell
cargo build --release -p larp
target\release\larp.exe run <game dir>\<the title's exe> --execute
```

`scripts\get-runtime.ps1` downloads the runtime `larp.exe` loads beside itself
into `target\release`: the Agility SDK's `D3D12\` (the version `agility.rs`
names; without it the system's runtime has no buffer views by byte offset)
and `SDL3.dll` (DualShock 4 and DualSense pads), which it finds there, and
FSR into `fsr\` and DLSS into `dlss\`, which it reads from the folders
`LARP_FSR_PATH` and `LARP_DLSS_PATH` name. FSR's and DLSS's files are pinned by SHA-256.

The replacement shaders' sources are not in the repository; the build compiles
them into `target\shader-replace` from the folder `LARP_SHADERS_DIR` names
(the one holding `replace\`):

```powershell
$env:LARP_SHADERS_DIR = '<folder holding replace\>'
cargo build --release -p larp
```

The build also draws the program's icon, the DILIH drop mark (`apps/larp/src/icon.rs`, the shape and colours in
`crates/larp-gpu/src/overlay/logo.rs`), into `target\icon\larp.ico` and links it into `larp.exe` (MSVC targets;
no resource compiler needed). There is no image file in the repository (docs/asset-policy.md).

## Launcher

`scripts\build-launcher.ps1` builds `target\launcher\larp-launcher.exe` (the
.NET Framework compiler every Windows 10/11 has), with `target\icon\larp.ico` as its icon: build larp first
(without it the launcher builds with no icon, and a warning). Put it beside `larp.exe`, or
in the folder above a `bin` folder holding it. It asks for the game's exe once,
and starts `larp.exe run "<exe>" --console <console> --execute -- -skipToIIS`
The main window has Play and what players change (resolution, display mode,
HDR, upscaler and its quality, frame generation, frame rate cap, console,
first person, the picture options and the game's screen effects); Advanced has
the rest (HUD placement and scale, the performance panel's position and size, intro, movies, button prompts,
frame generator, DLSS sharpener, priority, precompile, log, further switches,
the cache, data and Streamline folders, the mouse and keyboard bindings, the
precompile, shader heap and low-end buttons). A row is a list (its open list
tags the default and says a line about each value), segments or a slider; a
right click puts it back to its default. The settings the F10 menu also has
(upscaler, its quality, sharpening, exposure, frame generation and generator,
frame rate cap, texture detail, first person, HUD placement and scale, the performance panel's position and size)
and the Ray tracing row (Auto, Ultra, High, Medium, Low: the sun's and local
shadows, the structures' quality and the moving and distant-light shadows
together; sun and lamp shadows stay Medium at least; a mix made in F10 shows as
Custom and is left alone) are written to the game's `settings.ini` and read from it, so the launcher and
the F10 menu show and change the same values; the others are given as `LARP_*`
variables. It moves the game's window onto the chosen display and makes it
borderless there (Alt+Enter). `larp-launcher.exe --print-env > file` writes
what Play would start (arguments, variables, settings.ini values) and starts
nothing; `scripts\test-launcher.ps1` tests the rows against larp's source.
Settings: `%LOCALAPPDATA%\larp-launcher\launcher.ini`;
logs (larp's output): `%LOCALAPPDATA%\larp-launcher\logs`.

## Updating

Unzip the new version into a new folder beside the old one and start its launcher. When this folder has no saves
yet and an older larp-dilih folder beside it has some, it asks once a start: "Found larp-dilih <version> in
<folder>. Bring over your settings, saves and shaders?" (Yes, Not now, Don't ask again). Yes, or Folders →
**Bring over from an older version…** (a folder picker on the newest larp-dilih folder beside this one), opens a
dialog that shows that folder's version and what it holds:

- Settings and saves (`data\`): copied, so the old version keeps working; `configure.cmd`'s `game-dir.txt` too.
- Shaders (`cache\`): moved when both folders are on the same drive (instant, no extra space), else copied with a
  progress bar and Cancel. The first start then needs no long shader compile.
- Controls (`controls.ini`): offered only when the old one differs from the new version's default.

Launcher settings (`launcher.ini`) are shared by every version already. What the new folder had is renamed
`<name>.before-carry-over-<yyyyMMdd-HHmm>`, never deleted; nothing in the old folder is deleted (moved shaders
are made again if it is started). A game folder (`shaders.rpf` or the game's `.exe` in it) or the launcher's own
folder is refused. The rows then show the carried `settings.ini`: a row new in this version keeps its default,
a key this version no longer has is left out.

## Shaders are prepared before play

The game makes some 83,000 pipelines (its shaders put together with the
card's state). Made while it plays they stutter; made with the game closed
they take every core and nothing waits. So the launcher's Play first runs
`larp precompile --if-needed --progress` with the game's switches, shows
"Preparing shaders" with the step (translating the game's shaders, making
pipelines), the count, a bar and the time left, and starts the game when it
is done. Cancel starts the game at once: it makes what is missing itself, and
the next Play goes on where this one stopped.

larp keeps a stamp beside the pipeline list (`precompiled.txt` in the cache's
pipeline folder) and does the work only when it is stale:

- first install (no stamp yet);
- a larp update (its translation key, or larp.exe itself);
- a game update (the size or time of a shader file it reads: `shaders.rpf`,
  the exe and the two DLLs);
- a driver or card change (the blob folder is named by the adapter and the
  driver version);
- other `LARP_*` switches that change the translation key;
- new pipelines the last session created or drew with (only the list is
  gone through then; the game's files are not read again).

With nothing stale it answers in about 3 seconds (most of it making the
D3D12 device the translation key depends on) and no window shows. A first
install has no pipeline list yet, so only the translations are made; a
pipeline needs the state a run records, so the first session makes its
pipelines while it plays, and every Play after it makes them before the game
starts. (The game's own files hold 52 compute programs, none of them one of
the 2,682 the game creates, so none are made from the files.)

The setting is Advanced > Prepare shaders and the F10 menu's Display page
(`prepare_shaders` in settings.ini): auto (when needed, the default), on (a
full check at every Play) or off. Advanced's Prepare shaders button does a
full check now. Its output goes to `precompile.log` in the logs folder.

## The F10 menu and the performance panel (F1)

F10 opens the settings menu over the game; F1 (or F9, as before) shows the performance panel. Both are drawn in larp-dilih's own
look (graphite, cut corners, ember accent) with Chakra Petch, Inter and JetBrains Mono, which `bin\fonts` holds
(`scripts\get-runtime.ps1` puts them beside a checkout's `larp.exe`; `LARP_FONTS_DIR` names another folder;
without them Windows' Segoe UI and Consolas stand in). Text is rasterised at the output's size.
`LARP_OVERLAY=0` draws no panel at all: no menu (F10 does nothing), no performance panel, no pipelines' progress.

- Performance panel: frame rate and time, the frames' graph, lows, the card, **CPU** (the game's share of the whole
  processor, all its cores, and the whole system's, with a bar of both; read four times a second with
  `GetProcessTimes` / `GetSystemTimes`), memory and pipelines. Compact: frame rate, the game's CPU share and frame
  time. F1 and F9 are not passed to the game; with `LARP_FIRST_PERSON_KEY=F1`, F1 stays first person's.

- Pages: Display, Upscaling, Ray tracing, Detail (the game's own detail settings), Frame generation, Controller,
  Performance overlay, About. A row's RESTART mark: taken at the next start; UNTESTED: the game reads it, its
  effect here is not known; ENV: a `LARP_*` variable fixes it.
- Pad: up / down move, left / right step the value (A sets it, B cancels), Y back to default, LB / RB pages, B
  closes. Keyboard: arrows, Enter, Escape, Delete or Backspace, Page Up / Page Down or Tab. The game gets no input
  while the menu is open.
- Performance overlay (F1 or F9 shows the panel): `perf_position` (top left, top centre, top right, bottom left, bottom centre, bottom right),
  `perf_size` (75% to 200%), `perf_layout` (full, compact: frame rate and time alone), `perf_background`
  (see-through, solid); taken at once.
- Controller: `button_prompts` (auto, xbox, playstation, keys), `pad_rumble` (on, off), `ds_triggers` (on, off),
  `ds_trigger_strength` (100%, 75%, 50%, 25%), `ds_haptics` (off, on), `ds_lightbar` (magenta, red, amber, white,
  off); taken at the next start; their `LARP_*` variables win (see PlayStation controllers).
- About: the version (`LARP_VERSION`, which the launcher gives) and a row that opens the log folder
  (`LARP_LOG_DIR`, which the launcher gives, else the settings file's folder).

## PlayStation controllers (PlayStation 4 and 5)

A DualSense, DualSense Edge or DualShock 4 works over USB or Bluetooth, without Steam Input or DS4Windows. larp
reads every pad through SDL3 (`SDL3.dll` beside `larp.exe`: the tester package has it in `bin\`, a checkout gets it
from `scripts\get-runtime.ps1`; `LARP_SDL_PATH` names another folder). Without SDL3.dll, pads come from XInput and a
PlayStation pad from larp's own reader, only while no Xbox pad is connected; the log says so at the start, and the
launcher's Controls page too. The log names each pad at the start (`host pads: connected (SDL)`, with its type).

- Button prompts: `button_prompts = auto` (the default) shows PlayStation symbols when a PlayStation pad is connected
  at the start (README, HDR, exposure, button prompts).
- Rumble (`pad_rumble`, `LARP_RUMBLE=off`): on by default, for every pad; the PlayStation version's split of the
  game's single-strength rumble between a DualSense's two motors (`larp_loader::ps5_rumble`). An Xbox One or Series pad
  gets the game's trigger rumble on its trigger motors.
- Adaptive triggers (`ds_triggers`, `LARP_DS_TRIGGERS`): on by default when a DualSense is connected at the start.
  The game's PlayStation effects (weapons' resistance and break points, slopes, trigger vibration) on L2 and R2, the
  R2 notch at 70% of the pull in cars (`larp_loader::vehicle_notch`), and the light bar colours the game sets.
  `ds_trigger_strength` (`LARP_DS_TRIGGER_STRENGTH`): 100% (the game's), 75%, 50%, 25%. `LARP_PAD_EFFECTS_LOG=1` logs
  the R2 notch's decisions.
- Haptics (`ds_haptics = on`, `LARP_DS_HAPTICS=1`): off by default. The game's PadHaptics sounds play on a DualSense's
  actuators through its 4-channel USB audio device (none over Bluetooth); `LARP_HAPTICS_GAIN_DB` (default 8),
  `LARP_HAPTICS_LOG=1`.
- Light bar (`ds_lightbar`, `LARP_DS_LIGHTBAR`), a DualSense's and a DualShock 4's: by default the game's colours with
  a PlayStation pad connected at the start (the PlayStation version's magenta, police red and blue); `red`, `amber`,
  `white`, `magenta` or `#RRGGBB` fix a colour; `off` leaves the pad's own. A DualShock 4 gets the light bar and
  rumble only (no trigger effects, no haptics, no PS5 rumble split).
- Release: the triggers are let go and the motors stop while the game is not the window in front, and when it ends
  in any way (exit, a crash, Ctrl+C, the console closed).
- `larp pads` lists the connected pads and exits (no game, no GPU): a line for SDL3.dll, then
  `pad <type> <source> <name>` each (source `sdl-usb`, `sdl-bluetooth`, `hid-usb`, `hid-bluetooth`, `xinput`); the
  launcher runs it for its Controls page. `larp pads --test` also rumbles each pad (heavy, then light motor) and
  shows the game's light bar colours on a PlayStation pad, one step a line: a quick check for a player's report.

From larp-frontier RC1 (`gameinput/ps5_trigger.rs`, `haptics.rs`, `larp-loader` `vehicle_notch.rs`,
`ps5_rumble.rs`), which carries larp 1.2.0's PS5 controller work from lobomfz/VIctory-xmem#273; the SDL path, the
focus release, the strength and the launcher's line are ours.

## Keyboard and mouse without bindings.ini

From gamingwithhomie/larp (6ad6d8778). When no `bindings.ini` is set
(`LARP_MNK_BINDINGS`, the launcher's bindings), `LARP_CONTROLS=auto` (the
default) lets the keyboard press the pad until a pad presses something, and a
click in the window captures the mouse. Focus loss, Alt+Tab, F10, F2 or a
pad's press lets it go (a click captures it again; a key or a mouse button
after a pad's press gives control back to keyboard and mouse).
`LARP_CONTROLS=mnk` always uses keyboard and mouse; `pad` turns it off.

The mouse turns the camera 1:1, as in a PC game: its raw counts go straight
into the title's look (`crates/larp-hle/src/mouselook.rs`, Darner's look hook,
retail b99f876b only), on foot, aiming (a scope's zoom slows it as the title
does) and in vehicles. Raw input (`WM_INPUT`): no Windows pointer acceleration, no dead zone,
no smoothing; every count between two of the title's look updates is added up and given at
once, so a high-DPI mouse or an 8 kHz polling rate does not stutter. On the
title's menus, the map, the weapon wheel, while Alt is held (lock picking and
other mini-games that read the stick) and wherever the title is not running
its look, the mouse is the right stick as before.

| Setting (`controls.ini`) | Variable | Values |
|---|---|---|
| `mouse_mode` | `LARP_MOUSE_MODE` | `direct` (default): 1:1 camera; `stick`: the mouse is the right stick everywhere (before 1.2) |
| `sensitivity` | `LARP_MOUSE_SENS` | a multiplier, 1.0 default: 0.0015 radians (0.086 degrees) a mouse count directly; the stick's speed with `stick`. settings.ini / F10 / launcher: `mouse_sensitivity` (0.1 to 3) |
| `aim_sensitivity` | `LARP_MOUSE_SENS_AIM` | the look's sensitivity times this while aiming on foot (RMB held), 1.0 default; settings.ini / F10 / launcher: `aim_sensitivity` |
| `vehicle_sensitivity` | `LARP_MOUSE_SENS_VEHICLE` | times this in a car, on a motorbike, a boat or a bicycle; settings.ini / F10 / launcher: `vehicle_sensitivity` |
| `aircraft_sensitivity` | `LARP_MOUSE_SENS_AIRCRAFT` | times this in a plane, a helicopter or a blimp; settings.ini / F10: `aircraft_sensitivity` |
| `melee_on_mouse1` | `LARP_MELEE_ON_MOUSE1` | `separate` (default since 1.2.4: the left click shoots; melee is V, or F where controls.ini gives melee no other key) or `with_shoot` (the keymap as written: a left click on foot is shoot and melee together) |
| `invert_y` | `LARP_MOUSE_INVERT_Y` | `1`: mouse up looks down |
| `vehicle_auto_center` | `LARP_VEHICLE_AUTO_CENTER` | `auto` (default): the vehicle camera stays where the mouse turned it until the mouse is still 1.5 s, then centres behind the vehicle; `off`: it stays; `on`: the title's own (as with a pad) |

The four sensitivities are also F10 rows (Controller page) that take effect at once, and the launcher's
Controls page has the look, aiming and vehicle ones: their value in settings.ini wins over `controls.ini`,
whose own is used while they are left at default. The launcher's invert-Y row and its melee row at "Shoot and
melee" (the variables) win over `controls.ini`; for the other settings `controls.ini` wins. With `bindings.ini` the 1:1 look is
`NativeAim` there, as before, and the per-situation sensitivities do not apply.

**The mouse wheel** turns into one key press a notch (120 units; a high-resolution wheel's parts add up),
150 ms apart, at most three from one spin, so fast scrolling neither merges notches nor keeps pressing after.

**Set the game's control scheme to Classic** (in the game: Settings > Controls > Control scheme). The keys press
a pad laid out for the Classic scheme: Shift runs (A), Space jumps (X), Ctrl crouches (L3), reload is B. With
the game's Default scheme those keys do other things (Shift would jump, Space would punch, Ctrl would sprint). larp can neither
read nor set the scheme: the game keeps it with the player's profile, not in settings.ini or any setting larp
knows, and no fork has found it either; the launcher's Keyboard and mouse section, its key-bindings list and
the log say so too. The native keyboard and mouse below does not depend on the scheme for the actions it binds.

**Short taps** (with `bindings.ini`): a key or mouse button pressed and let go between two of the title's
frames stays pressed until the title reads the pad once (at most 100 ms), so a quick tap is no longer missed
(gamingwithhomie's larp 1.1.8 `taps.rs`, by way of cuddlyblanket/larp-frontier). `LARP_KEY_TAPS=0` turns it off.

The default layout is the owner's keymap (another larp build's key mapper, preset 6), whole: every
situation has its own keys, in a section of its own, and [general] works in all of them. The package
ships it as `controls.ini` (in the repository: `crates/larp-hle/src/modules/gameinput/keymap.txt`);
without a `controls.ini` larp uses the same layout. A `controls.ini` of yours wins line by line (an
update's zip carries the default `controls.ini`: unzip it into a new folder and bring yours over, see Updating).

| Section | Used when | How larp knows |
|---|---|---|
| [general] | everywhere, under the situation's own keys | |
| [foot] | on foot | not in a vehicle, no menu |
| [aim] (over [foot]) | aiming on foot | [foot]'s `aim` key (Mouse2) held |
| [vehicle] | driving or a passenger (car, motorbike, boat) | the player's vehicle (entity components, as the vehicle camera's auto-centre reads them) |
| [aircraft] | in a plane, helicopter or blimp | the vehicle's model type (larp-frontier's `is_aircraft`) |
| [bicycle] | on a bicycle | the vehicle's model type 8 (the type list of Darner's mousehook, by Elijah Rosen) |
| [tab_menu] | the weapon wheel | its HUD component visible |
| [menu] | pause, front end, shop, map and other menus | the title's pause flags and HUD |
| [minigame] | after `mini_game` (U), until U again | the key, a toggle |
| [phone], [swim], [parachute] | not told apart: [foot] | no signal for them in our code or the forks' (no HUD component or ped state known) |

The situations are read with the look hook (game build 1.0.2.1, `mouse_mode = direct`); without it larp
uses [foot], [general] and [menu] together. The log says which keys a situation uses the first time it
comes (`controls.ini: vehicle keys from [vehicle], [general]`).

Some defaults (the keymap's, in short; `keymap.txt` has them all):

| Keys | On foot | Driving | Flying | Menus |
|---|---|---|---|---|
| W A S D | move (left stick) | gas, brake (RT, LT), steer | throttle (RT, LT), yaw (X, B) | left stick |
| Mouse1 / Mouse2 | shoot (RT) / aim (LT) | fire (RB) | fire (RB) | select (A) / back (B) |
| Shift / Space | run (A) / jump (X) | / handbrake (A) | | L3 / select |
| Ctrl, C | crouch (tap) / rest (Ctrl, Z long) (L3) | duck | | |
| F | interact (Y) | enter/exit (Y) | exit (Y) | Y |
| R | reload (B) | radio menu (D-pad Left, [general]) | radio menu | |
| I K J L | | headlights (L) | pitch, roll (left stick) | |
| Tab | weapon wheel (LB held) | weapon wheel | | View |
| Esc / M / Y | pause / map / phone (held: waink) | | | back (B) / View / Y |

The pad inputs follow the game's own actions where they are known (`binds.rs` names them): holster LB
tapped, objective D-pad Down (held: partner menu), radio and the radio / vehicle menu D-pad Left, detonate
D-pad Right, horn L3, headlights B tapped and duck B held in a vehicle, switch shoulder D-pad Left, scope zoom
D-pad Up / Down, the weapon wheel's wheel LT / RT, the parachute's open A, brakes LT / RT and fire RB.
Still assumed: rest (L3 held), the aim section's target keys (a right-stick flick), `wear_other` (LT), the
bicycle's bunny hop (X). `quick_nav` presses nothing: no pad input is known for it.

**Native keyboard and mouse** (`LARP_NATIVE_INPUT=1`, the launcher's "Keys reach: The game"; experimental, off
by default): the game's own controls read the keys and mouse buttons, as on a PC, instead of a stand-in pad
(Night6767's native-truekeys, MIT; `crates/larp-hle/src/native_input.rs`, retail build 1.0.2.1). larp writes its
bindings from `controls.ini` (`larp-native-bindings.ini` in the temporary folder: movement, the mouse buttons,
jump, run, interact, reload, cover, melee, the phone, the map, the weapon wheel, look behind, detonate,
switch shoulder, driving, flying with the I/K/J/L pitch and roll, the parachute, diving, the bicycle); the
keys it binds leave the stand-in pad, and everything else (tap and long keys such as crouch and rest,
holster, the radio, menus, minigames) stays on it. `LARP_NATIVE_BINDINGS` names a native-truekeys bindings
file of your own instead. Not yet tried in play in this build: switch it off if a key stops working.

`controls.ini` (`LARP_CONTROLS_INI`, else the folder above `larp.exe`'s, else `larp.exe`'s own):
`action = keys | how` a line, under its `[section]`: keys with commas (`crouch = Ctrl, C`): a letter, a
digit, `F1`-`F24`, `Num0`-`Num9`, `Space Shift Ctrl Alt Tab Enter Esc Backspace CapsLock Up Down Left
Right Insert Delete Home End PgUp PgDn`, punctuation (`,` `-` `.` `/` `=` `[` `\` `]` `'`; by name
`Semicolon`, `Grave`), `Mouse1`-`Mouse5`, `WheelUp`, `WheelDown`, or a combination with Shift, Ctrl
or Alt (`Shift+WheelUp`: then the plain `WheelUp` binding waits); nothing unbinds. How: `held`
(default), `tap` (a short press; where the key also has a `long` action, at its release), `long` (once
held `long_press_ms`, 600) or `toggle`. [general] also takes `pad_a pad_b pad_x pad_y pad_lb pad_rb
pad_ls pad_rs pad_view pad_menu pad_lt pad_rt` for any pad input. Lines before any section (a
`controls.ini` from before 1.2.4) bind [general], [foot] and [menu]. A key bound in a section leaves the
defaults it had there; a trigger bound to keys only keeps its mouse button. [mouse]: `sensitivity`,
`invert_y`, `stick_speed` (the mouse as the right stick, times this), `long_press_ms`, and per section
`camera` (the mouse turns the camera) or `point` / `hold` (the mouse is the right stick: the weapon
wheel, minigames); `step_distance` and `turn_limit` are read by the other build's mapper, not here.
`mouse_mode`, `vehicle_auto_center` (above) and `wheel_invert` (also `LARP_WHEEL_SCROLL_INVERT`) as
before. Lines that do not read are said in the log.

## Ultrawide and other monitor shapes

From the community repository gamingwithhomie/larp (see CREDITS.md). Nothing
here changes a 16:9 output on a 16:9 monitor.

- A 16:9 output on a monitor of another shape (a borderless window over a 21:9,
  32:9 or 16:10 monitor) is drawn with black bars instead of stretched, and the
  F10 menu and corner panels keep their shape. `LARP_STRETCH=1` stretches as before.
- The output size is the `resolution` option: see "Resolutions" below. Any size
  but the game's own five 16:9 modes becomes the game's own display mode on the
  retail build (1.0.2.1): the world is rendered at that shape, the HUD and menus
  stay a centered 16:9. Use it with the window borderless on a monitor of that
  size (launcher: Window). On another build such a size is not made native (a
  warning in the log) and the game takes its nearest own mode.
- `hud_placement` (`centered` | `screen edges`, `LARP_HUD_PLACEMENT`) and
  `hud_scale` (`50%` to `150%`, `LARP_HUD_SCALE`), live in the F10 menu and in
  the launcher: with such an output, the radar goes to the screen's left edge
  and/or is made smaller or larger. Upstream's experimental virtual HUD
  (`LARP_EXPERIMENTAL_VIRTUAL_HUD`, the whole HUD on a wider stage) is not ported.
- `LARP_DISPLAY_MODE=borderless` starts the window borderless over its monitor,
  as Alt+Enter does (for scripts; the launcher's Window row does the same).
  `fullscreen` is taken as borderless (exclusive full screen shows nothing with
  this swap chain).
- The window's title bar follows Windows' dark or light app theme (`LARP_DARK_TITLE`: unset or `auto`; `1` always
  dark; `0` leaves it as Windows draws it). Darner's `theme.rs` by way of cuddlyblanket/larp-frontier.
- `monitor` (settings.ini, F10's Display page; `LARP_MONITOR`): the monitor the window opens on, in its middle:
  `primary` (the default, where Windows puts it) or its number in Windows' order (1 to 4); the variable also takes
  a device name such as `\\.\DISPLAY2`. Borderless (Alt+Enter, `LARP_DISPLAY_MODE`) then covers that monitor. Taken
  at the next start (cuddlyblanket/larp-frontier c1a7ca039).

## Resolutions

`resolution` (settings.ini, the F10 menu's Display page, the launcher's
Resolution; `LARP_RESOLUTION` wins over the file) takes:

- `auto`, the default for larp.exe on its own: the main display's desktop size.
  The launcher's default stays 2560x1440; it offers Auto, larp's sizes, the
  display's own modes and Custom (a WxH typed in).
- Any `WxH` from 1280x720 to 8K's pixels (7680x4320) and up to 16384 wide, or a
  shorthand: `720p`, `936p`, `1080p`, `1200p`, `1440p`, `1600p`, `4k`/`2160p`,
  `5k`, `8k`. Listed: 16:9 (1280x720 to 7680x4320), 16:10 (1920x1200,
  2560x1600, 3840x2400), 21:9 (2560x1080, 3440x1440, 3840x1600, 5120x2160) and
  32:9 (3840x1080, 5120x1440, 7680x2160), plus the display's modes.
- Each side is rounded down to a multiple of 8 (as all the game's own modes are):
  1366x768 runs as 1360x768, 1600x900 as 1600x896. The log says so.
- Narrower than 16:10 (4:3, 5:4): the 16:9 size of that width with black bars
  above and below (1600x1200 runs as 1600x896); the game is drawn for 16:9 and
  wider. 16:10 runs natively, its HUD a 16:9 fitted to the width.
- Above 4K's pixels (5K, 8K, 7680x2160, 3840x2400) the game renders at most 4K's
  pixels and DLSS or FSR upscales to the output: 5120x2880 at DLAA renders at 75%
  a side, 8K at 50%. The limit is the 32,767 16x16 tiles of render size that the
  game's indirect dispatches hold (`indirect::SPLIT`). Untested in game.
- A size the layer cannot use (`banana`, `800x600`) is reported in the log and
  auto is used: the resolution never stops the game from starting.
- It is read at the start: an F10 change takes effect at the next start.

The back-buffer pool (`apps/larp` hooks `backbuffer_pool`) is sized for the
run's output: 192 MiB up to 4K, 270 MiB at 5120x2880, 480 MiB at 8K.

## First person, intro and movies

- `first_person` (F10 menu, F7, `LARP_FIRST_PERSON=on`; game build 1.0.2.1,
  by Christopher Helmbold): the title's own first-person camera, on foot and
  driving. Off by default; F7 switches it and saves it, so a stuck first-person
  view after an update is F7 (or `first_person = off` in `settings.ini`).
  `LARP_FIRST_PERSON_KEY` moves it to another key (`F1`..`F12`, a letter or a
  digit) or `off`. The Kerosene mod menu also opens on F7 under larp builds: with
  it loaded, set e.g. `LARP_FIRST_PERSON_KEY=F8` (launcher: the extra box), or F7
  switches the view and opens the menu at once.
- The launcher's Intro row: Skip (default, `-skipToIIS`) or Play. Without the
  launcher, `LARP_SKIP_INTRO=1` skips only the intro movie (by niiniiniintje,
  from VIctory-xmem), and `LARP_SKIP_BINK=1` the movies that play once (logos,
  intros), `=all` every movie (menu backgrounds then stay dark).

## Quality of life (1.2.4)

Ported from other larp repositories (GPL-3.0-or-later), each credited in `CREDITS.md`.

- Photo mode's photos are saved (larpcity/larp #1010 by Geckomacabre): the game's screenshot call
  (`XAppCaptureTakeScreenshot`) saves the next picture shown, larp's panels left out, whole, as
  `photo_<date>_<time>_<ms>.png` in `larp photos` in the Pictures folder, or in `LARP_PHOTO_DIR`. 8-bit and 10-bit
  pictures; with HDR10 on, the photo holds the screen's PQ values (not tone mapped). The game's gallery does not
  list them.
- First-person field of view (larpcity/larp #1871 by reqlay): `first_person_fov` (F10 Display, live;
  `LARP_FIRST_PERSON_FOV`) `game` (default) or 70 to 120 in steps of 5, the horizontal field of view at 16:9 (Hor+).
  A hook on the first-person camera's finalize routine (title+0x420C260, its prologue checked) rewrites the vertical
  field of view the camera wrote, keeping the share aiming (down to 1/16) and sprinting (up to +35%) take of it. One
  value on foot and at the wheel (the PR's separate vehicle row is not ported). The hook is placed on build 1.0.2.1
  and does nothing at `game`.
- Exit Game in the pause menu (larpcity/larp #613 by muhammed-aksoy): `exit_game` (F10 Display, RESTART;
  `LARP_EXIT_GAME=1`), off by default. Slot 8 of `StateDispatchScriptEvent`'s vtable (its function and prologue
  checked) ends the title for `EXIT_GAME` as the close button does (`lifecycle::end_title`); every other event goes to
  the title. The item shows because DirectStorage reads of up to 64 KiB that hold its binding exactly
  (`pause_menu.DataProvider.ExitGameVisible`) get `SavingAvailable` in its place (15 bytes in memory; nothing on
  disk). With the option off neither is touched.
- Stuck mouse buttons (larpcity/larp #1889 by Anon0ne): with `controls.ini`'s keyboard and mouse, a button held by
  its window message for over 150 ms that the mouse itself has up (`GetAsyncKeyState`, swapped buttons respected) is
  let go: its up message went to another window.
- The captured cursor's clip put back (larpcity/larp #1890 by Anon0ne): Windows drops a clip when another window
  takes the front even for a moment, or the window moves or the display changes; on those messages and at most every
  50 ms of mouse input the clip is checked and, with the game's window in front, set again.
- Pad only (`LARP_CONTROLS=pad`; larpcity/larp #1538 by vanya890): the cursor is hidden over the game's client area
  while its window is in front (`WM_SETCURSOR`, `HTCLIENT` only); nothing is clipped or captured.
- Launcher: the game's .exe picked without `shaders.rpf` beside it is questioned (a wrong file or a half-copied
  game) before it is kept (the idea of hawttawtyprincess's launcher 1.0.6/1.0.7 setup checks; our code).
- Owned add-ons (DLC you own): the launcher's Owned add-ons row (Advanced page) gives `LARP_OWNED`; without the
  launcher, settings.ini's `owned_addons = 9PN4LLBR8RCH, ...` (read once at the start). The first set of
  `LARP_OWNED_DURABLES`, `LARP_OWNED`, `VICTORY_OWNED_DURABLES`, `owned_addons` wins (an empty one too); `none`
  turns it off. Store IDs are 12 letters and digits; other words are logged and skipped. Only the listed durables
  get a licence. Each add-on the game asks about is logged once with the answer, then one line with all asked so
  far and the granted ones, commas between, ready for the row; the F10 About page's Owned add-ons row shows them.
- The full default key layout: see Keyboard and mouse without bindings.ini (situations, how each is told,
  the keymap in `keymap.txt`).

## HDR, exposure, button prompts, mod-menu hold

From gamingwithhomie/larp dfb445b01 (HDR10 and exposure were already here; the
launcher now has rows for them).

- `LARP_HDR=1` (launcher: HDR): with Windows' HDR on for the display, the game
  renders HDR and larp presents HDR10 at the display's brightness
  (`LARP_HDR_MAX_NITS`, `LARP_HDR_PAPER_WHITE` 80 to 500 nits for the HUD, 150).
  With an interface plane of its own (a custom resolution) the game gives the HUD
  plane first and the HDR10 scene second: the scene is the base and the HUD is
  laid over it in PQ (before, HDR10 never turned on: black start screen, washed
  out picture). The display asked is the first one in HDR on any card; the swap
  chain carries HDR10 metadata at the display's peak; the F10/F3 panels show at
  paper white; DLSS-G, FSR FG and MVFG treat the HDR10 picture as PQ.
- `exposure` (F10 menu, live; `LARP_EXPOSURE` -2.0 to +2.0 EV).
- **HDR tone mapping before the HUD** (`hdr_tonemap` in settings.ini and on F10's Display page, `LARP_HDR_TONEMAP`;
  off by default): with HDR on, the game's final composite (its twelve `PS_Composite` variants) and its PQ output's
  highlight shoulder are replaced by hdr-larp's (sov87, GPL-3.0-or-later; RenoDRT and the grading after RenoDX by
  clshortfuse, MIT): `renodrt`, `aces`, `dice`, `reinhard` or `game` (the game's curve with the grading) to the display's
  peak, without the game's second highlight curve. It sits under the HDR10 output above: only the scene before the
  HUD changes; the HUD keeps its paper white. Live rows: `hdr_peak_nits` (`display` or nits), `hdr_game_nits` (the
  scene's white, 203), `hdr_black_floor`, `hdr_highlights`, `hdr_shadows`, `hdr_contrast`, `hdr_saturation`,
  `hdr_vignette`; by variable only: `LARP_HDR_EXPOSURE`, `_HIGHLIGHT_SATURATION`, `_BLOWOUT`, `_HUE_CORRECTION`,
  `_GRADE_STRENGTH` (`crates/larp-gpu/src/tonemap.rs`). The replacements are read only when a tone mapper is chosen at
  the start, from `<hash>.pixel.hdr.dxil`, built from the local shaders' `replace-hdr` folder (not `replace`: a build
  of another branch refuses names it does not know there). Their pipelines get a root parameter of 16 constants
  (`b13 space50`), filled at each draw. From cuddlyblanket/larp-frontier (a2dc2ee10, 4b46e2e40).
- `LARP_PROMPTS=auto|playstation|xbox|keys` (launcher: Button prompts): `auto`
  shows PlayStation symbols with a DualSense/DS4, else Xbox; `keys` shows keyboard
  key caps of what `controls.ini` binds (mouse buttons as LMB, RMB, MMB, M4, M5).
  With Darner's `bindings.ini` (`LARP_MNK_BINDINGS`) the key caps name its keys instead (the first key bound to
  each control, the sprint key for running), not the stand-in pad's (larp-frontier b99a4868a).
  `last` (settings.ini `button_prompts = last`, F10's Controller page) follows the input used last: key caps
  after a key, a mouse button or the mouse moving, the pad's pictures (PlayStation with a DualSense/DS4, else
  Xbox) after a pad's button, trigger or a stick pushed (a held or drifting stick does not count). The switch
  shows in each menu or HUD part the game loads after it (cuddlyblanket/larp-frontier 7cf416bd8; the stick rule
  after DelusionFix 1.6.0).
- `pad_hides_cursor = on` (settings.ini, F10 Controller page; `LARP_PAD_HIDES_CURSOR=1`), off by default: in
  fullscreen (the window covers its monitor) the mouse cursor hides while a pad plays; moving the mouse a few
  pixels, a mouse button or a key shows it again. From CNF's larp 2026-12-06e by way of larp-frontier.
- `LARP_TRAINER=1`: shares a page with a Z-ROX mod menu so the pad's D-pad, A, B,
  LB and RB move the menu, not the game, while it is open (needs a mod loader).

## Logs for a bug report

`larp zip-logs` puts the newest logs (`LARP_LOG_DIR`, the launcher's `%LOCALAPPDATA%\larp-launcher\logs`, the
program's own `logs`; eight from each), the game's `settings.ini` and `crashes.log` (under `LARP_DATA_DIR`), the
launcher's `launcher.ini` and the `.ini` files beside larp.exe into one `larp-logs-<time>.zip` in the first logs
folder, with the Windows user name taken out of every `C:\Users\<name>` path (any case, either slash). UTF-16 logs
are read too. From cuddlyblanket/larp-frontier (`apps/larp/src/ziplogs.rs`).

## Memory speed line

At the start larp reads the memory modules' rated and configured speeds (SMBIOS, read-only, no administrator
rights) and, where they run more than 200 MT/s below their rating, prints a line that XMP or EXPO may be off in the
firmware. `LARP_NO_ADVISOR=1` silences it. From cuddlyblanket/larp-frontier's `advisor.rs` (`apps/larp/src/advisor.rs`).

## NVIDIA CPU-visible VRAM

`LARP_CVV=1` (developers only, with `LARP_DEV=1`; by feng; measured slower than GPU upload heaps, so no longer a launcher or F10 option): where Windows offers no GPU upload
heaps (RTX 20; Windows 10 or before 24H2 on RTX 30/40/50), larp maps card memory
for the processor through NVAPI's CPU-visible video memory, on a discrete NVIDIA
card whose BAR1 is over 256 MB (Resizable BAR). Off by default; then `nvapi64.dll`
is not loaded and nothing changes.

## No vignette

Off by default. `LARP_NO_VIGNETTE=1` (or Vignette: Off in the launcher) leaves out the
title's vignette, the darkening toward the screen's edges: in the twelve builds of its
final composite pixel program (`PS_Composite` and its variants) the test of the
vignette's strength is made to skip the tint, the path the title takes with a strength
of 0 (`crates/larp-shader/src/emit/by_hash/no_vignette.rs`), and the guard of its radial
edge colour (the constants from 0x220, also in `PS_LateComposite`) always skips it
(`crates/larp-shader/src/emit/postfx.rs`, Darner's `DARNER_NO_VIGNETTE`). Nothing else in
the picture changes. Only those programs are translated anew; with the switch off no
translation or cache key changes.
`LARP_NO_VIGNETTE=tint` leaves out the darkening only and keeps the radial edge colour
(a player missed focus mode's waves toward its target with Vignette: Off in 1.2.3; that
block is the suspect, not yet confirmed). Set it in the launcher's Further switches.

## Screen gradient, screen overlay, lens flare, depth of field

All off by default (the launcher's Screen gradient, Screen overlay, Lens flare and Depth of
field rows, On = the game's look). Each patches the title's programs before translation, only where a
program has exactly the shape looked for (`crates/larp-shader/src/emit/postfx.rs`, ported
from Darner PR #483). Only the programs a switch changes are translated anew, once; with the
switches off no translation or cache key changes.

| Switch | What it removes |
| --- | --- |
| `LARP_NO_SCREEN_GRADIENT=1` | The dark screen edges: the composite multiplies the scene by colour gradients down and across the screen (the timecycle's `postfx_grad_*`, darkest at night); its six multiplies become multiplies by 1, in the composite and in the local-exposure grid's copy (`CS_ComputeLuminanceBilateralGrid`); the six displacement-map builds of the composite, which the ported finder does not match, by hash (`by_hash/no_screen_gradient_dm.rs`) |
| `LARP_NO_SCREEN_OVERLAY=1` | The full-screen texture the composite blends over the picture (constants from 0x480): the blend is always skipped, as with a weight of 0 |
| `LARP_NO_LENS_FLARE=1` | Lens flares: `PS_CalculateGhosts` (the ghosts and halos of bright light) loads its two element counts as 0, and the 16 star-streak passes (`PS_GlareBlurPass_0..7`, `PS_MaskedGlareBlurPass_0..7`) load their direction masks as 0: the game's own path with no elements, black. Ours, by hash (`by_hash/no_lens_flare.rs`), not Darner's |
| `LARP_NO_DOF=1` | Depth of field: each circle-of-confusion clamp (`v_med3_f32 coc, x, -23 or 0, 23`) becomes `coc = 0`, so everything is in focus |

Darner's two executable patches (no aim/speed vignette, no lens flare) are not ported: they
come from ZiZc3's VI-Patch, which carries no licence. `LARP_NO_LENS_FLARE` is our own, made
in the shaders instead; there is no aim/speed vignette switch.

## Sharpening and picture options

All off by default; with them off the picture is as before.

- `LARP_SHARPEN_MODE=nis|cas` (launcher: DLSS sharpener): which pass sharpens DLSS's picture
  at the `LARP_SHARPENING` strength. `nis` (default) is NVIDIA Image Scaling's sharpen-only
  pass; `cas` is AMD FidelityFX CAS's (`crates/larp-gpu/src/cas/`, MIT). Under FFX_HDR CAS
  sharpens a tone mapped proxy of each channel, `x / (1 + x)`, and undoes it after
  (`crates/larp-gpu/src/sharpen.rs`). FSR keeps its own RCAS.
- `LARP_LUMASHARPEN=<0..3>` (launcher: Luma sharpen), `LARP_LUMASHARPEN_CLAMP=<limit>`
  (default 0.035): an unsharp mask on luma (3x3 binomial blur), the change clamped to the
  limit and added to each channel alike.
- `LARP_VIBRANCE=<-1..1>` (launcher: Vibrance), `LARP_VIBRANCE_BALANCE=r,g,b` (default
  1,1,1): saturation raised more in dull colours than in vivid ones, the luma kept; greys
  stay grey; below 0 it takes colour away.

Luma sharpen and vibrance run in one pass of ours right after the title's final composite
(`PS_Composite` and its variants, the programs `LARP_NO_VIGNETTE` changes), on the tone
mapped picture and before the HUD is drawn (`crates/larp-gpu/src/postfx.rs`).

## Pictures-shown cap and frame pacing (larp-frontier)

Both off by default; settings.ini and F10's Display page, taken at the next start (`crates/larp-gpu/src/framecap.rs`).

- `frame_cap` (`LARP_FRAME_CAP`): a cap on the pictures the screen shows a second, frame generation's included. `auto`
  is just under the monitor's refresh (`refresh - refresh x refresh / 3600`: 144 Hz 138, 240 Hz 224), so a screen of
  variable refresh stays in its range; or a number (the variable takes 30 to 360). With frame generation the game's
  own frames are held to the cap over the pictures shown for each. The presents wait for their time (a sleep, then
  a short spin); Reflex's own limit is not used. The game's `frame_rate` above still caps the game's frames.
- `frame_pacing` (`LARP_FRAME_PACING`): `cap` (the default) or `smooth`: every 120 frames the time 90 of 100 of the
  last 120 took (and 3 %) becomes the least time between the game's frames: up at once when they are clearly slower,
  down 3 % every fourth look while they keep to it, never slower than 20 a second. Frames then come at one even rate
  rather than quick and slow by turns, which frame generation spreads over its pictures as judder; it costs average
  frame rate where the game's frames are uneven (larp-frontier measured 20-38 fps against 37-43 with the cap alone on
  a stuttering scene). It follows the presents the layer makes itself (no frame generation, Streamline's or Skodar's);
  with the layer's own frame generation (NGX, FSR, MVFG) only the cap holds.

Ported from cuddlyblanket/larp-frontier (70710131f, 9eda4bcbe, 3e28436d7, b5214a66d, c1a7ca039).

## Frame generation, DLAA, MFG Unlocker and mods

- **DLSS frame generation** (`LARP_FRAME_GENERATION=2x|3x|4x`, `LARP_FRAME_GENERATOR=dlss`) is larp's own through
  NGX by default: `nvngx_dlssg.dll` in the dlss folder, no Streamline folder needed; larp shows and paces the
  frames. RTX 40 gives 2x, RTX 50 up to 4x; a count the card does not give is held to what it gives, said once in the
  log. RTX 20/30 and GTX cards get FSR frame generation instead (below, "What the card does not have"). `LARP_FG_BACKEND=streamline` uses NVIDIA Streamline instead (its files in `LARP_STREAMLINE_DIR` or a
  `streamline` folder beside larp.exe).
- **The interface out of generated frames**: where the game draws its HUD into the presented picture, the picture
  just before that draw is copied and given to DLSS-G (`DLSSG.HUDLess`) and FSR (`hudless`), so the HUD is not
  interpolated; `LARP_FG_HUDLESS=0` turns the copy off.
- **MVFG** (`LARP_FRAME_GENERATOR=mvfg`, or 3; settings `frame_generator=mvfg`): larp's own frame generation from the
  game's motion vectors and depth, on any card, 2x to 4x; never the default.
- **DittoSR** (`LARP_UPSCALER=dittosr` or 4, `LARP_FRAME_GENERATOR=ditto` or 4): a second FidelityFX runtime, the
  player's `amd_fidelityfx_dx12.dll` of DittoSR in `dittosr\` beside larp.exe or `LARP_DITTOSR_PATH` (not shipped).
  Its frame generation (one frame, `frame_gen=1` in its `dittosr.ini`) is given the picture without the interface,
  and the interface is put back over its frames unmoved (MVFG's interface pass).
- **DLAA**: `LARP_UPSCALER_SCALE=1.0` (settings `upscaler_mode=dlaa`, the launcher's "DLAA (100%)"): DLSS at the
  output's size, preset K unless `LARP_DLSS_PRESET` names one.
  `LARP_UPSCALER_SCALE` also takes a mode's name: `dlaa`, `quality`, `balanced`, `performance`,
  `ultra_performance` (larp-frontier).
- **DLSS features kept across the game's context changes** (`LARP_DLSS_REUSE=1`, off by default): the game makes its
  upscaler context again at frame resets (scene changes, cut-scenes, settings), and making a DLSS feature holds the
  render thread 1.5 to 2 s. With the switch the last two features are kept and the next context asking for the same
  output, render size (or less), kind (DLSS or RR), exposure and flags takes one again, its history reset; a feature
  made anew lets them go. Costs the kept features' video memory meanwhile (cuddlyblanket/larp-frontier e3236731d).
- **MFG Unlocker** (`LARP_MFG_UNLOCKER=1`, or `LARP_MFG_UNLOCKER_DLL=<path>`; the launcher's MFG Unlocker row):
  loads the MFG Unlocker mod's `winmm.dll` (beside larp.exe, in `mfg\`, `%LOCALAPPDATA%\larp\mfg\`; or
  `bin\mfg\MFGUnlocker.dll`, GIMZZY's layout) before the D3D12
  device and NGX are made, for DLSS frame generation on cards NVIDIA does not offer it on. It is a third party's and
  not shipped with larp: the player supplies it, or the launcher's MFG Unlocker button (Frame generation page)
  downloads the latest release from github.com/dashdogy/MFG-Unlocker, checks it against the release's checksums and
  installs it as `bin\mfg\winmm.dll`. `LARP_MFG_UNLOCKER=0` leaves a `winmm.dll` beside larp.exe unloaded.
  The log line "DLSS: NGX's frame generation capability" says what NGX reports, and whether the unlocker was loaded.
- **RTX 40: DLSS 3x and 4x, built in** (`dlss_mfg_unlock = on` in settings.ini, F10's Frame generation page;
  `LARP_DLSSG_UNLOCK=1`; off by default): for DLSS frame generation through Streamline (`LARP_FG_BACKEND=streamline`)
  or Skodar, NVIDIA's model (`nvngx_dlssg.dll`) and Streamline's maximum (`sl.dlss_g.dll`) are changed in memory,
  never on disk, so RTX 40 cards are offered 3x and 4x. Each change is made only where its bytes are found exactly
  once; another version is left alone and 2x stays (the log and F10 say which). RTX 40 has no hardware frame pacing
  past 2x. Not done while the MFG Unlocker mod above is loaded. Taken at the next start. From CNF's larp (after
  dashdogy/MFG-Unlocker, MIT) by way of cuddlyblanket/larp-frontier (`crates/larp-gpu/src/mfg_unlock.rs`). Generated
  frames do not count toward frame rate goals.
- **Mods**: every `.dll`/`.asi` in `mods\` (beside larp.exe, the folder above, `%LOCALAPPDATA%\larp\mods`) is loaded at
  the start; `LARP_NO_MODS=1` turns that off. `LARP_HOST_NAME=<file name>` shows larp's main module under that name
  while the mods load, for mods that only start in a host program they know.
  Kerosene's larp zip (its `bin` and `mods` folders copied into larp's folder) works as it is: a folder with
  `ViceHook.dll` gets the hook alone (it loads the `.asi` plugins beside it). Kerosene's menu key is F7.

## DLSS Ray Reconstruction

Off by default. `LARP_UPSCALER=dlss-rr` (or Upscaler: dlss-rr in the F10
menu, or the launcher) makes DLSS Ray Reconstruction do the upscaling in
place of DLSS Super Resolution, through the driver's NGX like DLSS itself.
It needs `nvngx_dlssd.dll` in the DLSS model folder (`LARP_DLSS_PATH`; the
launcher's `dlss` folder) and the title's camera hook. Its guides come from
the title's G-buffer (diffuse albedo, normals with roughness, specular
albedo), decoded by a small compute pass of ours. Where they or the camera
are missing (menus, loading, the first frames) DLSS Super Resolution stands
in; the F10 menu's upscaler line says why. `LARP_DLSS_RR_PRESET`: `default`
(the default), `d`, `e` or `f`.

Ray reconstruction is given what the title hands its upscaler: the lit scene
after the title's own denoisers. Leaving those out is a separate opt-in, by
the shader hashes `LARP_SKIP_PIPELINES` takes (comma-separated; each skips
always, not only under ray reconstruction, and a skipped pass leaves its
output as it was, so a group may freeze or smear its effect):

| Group | Pass | Hash |
|---|---|---|
| reflections | `CS_SpatialFilterAlpha` | `0b922bb75dab88ed` |
| reflections | `CS_VarianceFilterAlpha` | `5964b734c70b91eb` |
| reflections | `CS_TemporalResolve2_Opaque` | `71883e40620a567a` |
| reflections | `CS_TemporalResolve1_Alpha` | `34992f2b65a789a5` |
| reflections | `CS_TemporalResolve2_Water` | `9a33a94e28209a2f` |
| shadows | `CS_DenoiseShadowMaskLDSPacked` | `0ea6fac38d096770` |
| diffuse | `CS_Primary_SpatialFilter` | `27eda70a9b51b1b7` |
| diffuse | `CS_IrradianceCache_SpatialFilter` | `24da8a76ee9d2bda` |
| diffuse | `CS_ScreenProbes_TemporalResolve` | `34fb51b8a0312e82` |
| diffuse | `CS_ScreenProbes_RadianceSpatialFilter` | `8cb27ccf2d50c606` |
| diffuse | `CS_ScreenProbes_ResponsivenessSpatialFilter` | `51b2cf55e244b3f5` |
| history | `CS_Disocclusion` | `488b12f581b37bfc` |
| history | `CS_UpdateHistory` | `6fad2980c2774c90` |

The hashes are DropItLikeItsHot's (its `rrdenoise` list), seen on its runs.

## Audio at low frame rates

The XMA decoder keeps the title's audio rings full when every core is busy
(DropItLikeItsHot's fix for the crackling at 15-30 fps, ported).
On by default; each switch's `0` turns it off:
`LARP_AUDIO_PRIORITY` (the decoding thread runs time critical in the
"Pro Audio" class), `LARP_AUDIO_BUFFER_MS` (60: PCM decoded ahead of each
ring, refilled at once when the title reads; up to 500), `LARP_XMA_HOLD_MS`
(50: a stream whose input ran dry waits this long for a refill before it
restarts cold; up to 1000) and `LARP_XMA_REFILL` (a voice whose input ran
out plays on when the title refills it), and `LARP_XMA_CARRY` (an XMA
frame that runs past the end of its input buffer is read on into the next
one instead of dropped: a 10 ms click at buffer edges). `LARP_XMA_KEEP_DRY=1`
(off) holds a voice that ran dry in the middle of a frame until it is
refilled. The log's "audio switches" line says what is in effect; "XMA
inputs since the start" counts frames read across and dry spells.
Once a minute the log's "audio, last minute" line says how many XMA voices
are enabled and how many are stuck (input used up, drained, still enabled),
how full the rings are, how many reads found a ring empty, and how long the
decoder's passes take, to show what grows in a long session.
`LARP_XMA_PAD_END=1` (off) keeps an ended voice that the title leaves
enabled going in silence, so the title can finish it.

Two audio options, off by default: `LARP_AUDIO_GAIN=<0.25..4>` (1:
unchanged) scales every voice the layer decodes, peaks above 3/4 of full
scale bent softly instead of clipped (the title mixes the voices itself, so
many loud voices boosted together can still reach full scale), and
`LARP_AUDIO_REVERB=0` takes the title's reverb out (its convolution reverb
puts out silence; the dry sound is unchanged).

## Textures and culling (DILIH ports)

Two of DropItLikeItsHot's picture fixes, for black textures and objects
flickering in and out. On by default; each switch's `0` turns it off:
`LARP_FILLED_LEVELS` (a placed texture whose read found pages of its finer
levels not there, which read as zeros and show black, is shown from the
first level whose bytes were all there; its slots are made again when that
level changes, and its memory is looked at every 8 frames and read again
once more levels are there) and `LARP_CULL_FIRST` (the title's culling chain
on the card, its depth pyramid, count resets and culls, known by program
name, always waits for its pipelines, also where the title's watchdog is not
fed, and `LARP_SKIP_PIPELINES` never skips it: a cull dropped leaves the
indirect draws with another frame's counts). The log says each switch's
state; "a read found levels without bytes" lines (at powers of two) count
what `LARP_FILLED_LEVELS` did. LOD cross-fades already go through larp's
quad sample mask variants (the title's method 0x470), with no switch.

## BCPack on AVX2 (DILIH port)

DirectStorage's BCPack textures are unpacked with the lanes on AVX2 where
the CPU has it (found at run time; the build still runs on CPUs without
AVX2, which take the scalar lanes). The output is the scalar lanes' byte for
byte (tests on every layout, valid and damaged streams). The log's
"dstorage: BCPack lanes AVX2" (or "scalar") line says which run;
`LARP_BCPACK_SCALAR=1` (read once) forces the scalar lanes, for an A/B. The
"unpack" ms on the "dstorage time per request" line is what it speeds up.

## DirectStorage order (DILIH port)

The title retires its DirectStorage batches in order, so within a priority
the workers start the oldest submitted batch first, and in a batch its
costliest reads first (`LARP_DSTORAGE_ORDER`, `oldest` by default; `fair`
shares the workers between the queues as before). `LARP_DSTORAGE_WAKE=one`
makes a submit wake one idle worker per read it adds instead of all of them
(`all` by default: one run with `one` sat at the loading screen). Both are read once; any other value warns once and takes the
default. The log's "dstorage: workers" line says which run.

## Ray-tracing build flags

Off by default (dev, for measuring). `LARP_RT_FAST_TRACE` builds the host's
acceleration structures with `PREFER_FAST_TRACE` in place of the title's
`PREFER_FAST_BUILD`; `ALLOW_UPDATE`, `ALLOW_COMPACTION` and `MINIMIZE_MEMORY`
stay as the title asked, and the prebuild sizes the title is told take the same flags.

| `LARP_RT_FAST_TRACE` | Builds that get `PREFER_FAST_TRACE` |
|---|---|
| `0` (default) | none: the title's flags |
| `1` | top levels, and bottom levels built without `ALLOW_UPDATE` (never refitted) |
| `2` | every build, updates included |

The mode is logged once; the RT report line of a diagnostics build
(`--features diagnostics`, `LARP_LOG=info,larp_gpu::rt=debug`)
counts the builds it changed a frame.

## Narrow ray-tracing barriers (A/B)

`LARP_RT_NARROW_BARRIERS=1` (off by default): the ray-tracing structure copies and the instance arrays wait on the
buffers they wrote alone (UAV barriers on those resources) instead of on every unordered-access write before them.
Less card idle inside the structure builds where other compute work is in flight. From CNF's larp 2026-12-07 by way
of cuddlyblanket/larp-frontier (bdbfdeb50; on by default there), `crates/larp-gpu/src/rt.rs` `uav_barrier_for`.
The instance-table pass keeps the full barrier either way: the title's own compute writes to the instance buffer it
reads must land first (funk-larp 13fdf3c31).

## GIMZZY ports (dev switches, 1.2.3)

From GIMZZY's larp fork v3.0.0 (GPL-3.0-or-later). All off by default; each is read once and logged when set.

| Switch | What it does |
|---|---|
| `LARP_RT_STRUCT_CACHE=report\|verify\|1` | Bottom-level ray-tracing structures the title rehydrates (loads prebuilt) are keyed by their inputs (build flags, geometry descriptions, transforms, sampled vertex and index bytes; addresses left out). `1`: a rehydrate whose inputs were built before maps the kept structure instead of building it again on the card. `report`: counts what `1` would reuse; `verify`: also hashes the buffers in full and counts keys that matched different inputs (must be 0). A line per frame line. `LARP_RT_STRUCT_CACHE_MB` (default 64) bounds what is kept, `LARP_RT_STRUCT_CACHE_SECS` (default 30) ages entries out; with no room left the whole cache is let go first. |
| `LARP_SLFG_CAMERA`, `LARP_SLFG_DILATED`, `LARP_SLFG_JITTERED` (`0`/`1`) | DLSS frame generation's "camera motion included", "motion vectors dilated" and "motion vectors jittered" set by hand, for both backends (NGX and Streamline); unset: 1, 0 and the upscaler's own jitter flag, as before. For trying ghosting, smearing or dark flicker in generated frames without a rebuild. |
| `LARP_CARD_WAIT=report\|1` | The release build's endless waits for the card are timed (a line a minute when any were over 100 ms). `1`: waited in 1 s slices; a removed device ends the wait, and past `LARP_CARD_WAIT_BOUND_S` (default 30, 0 = none) the run ends with an error instead of hanging. |
| `LARP_INTERP_HIGH_HALF=report\|1` | 16-bit pixel interpolation (`v_interp_p2_f16`) written into the register half its op_sel names, with its clamp and output modifier (Darner's fix, VIctory e29391f: a packed f16 interpolant's high half was never written, so smoke, fire and vortices could draw as solid rectangles). `report`: counts only, a line every 20 s. Part of the shader cache key: the first run with it set translates every shader again. |
| `LARP_F16_NATIVE=1` | 16-bit float results narrowed by a shorter instruction sequence that gives the same bits as today's emulation for every input (tests prove it over every half and a sample of floats). Fewer shader instructions; no picture change. Part of the shader cache key. |
| `LARP_CARD_RESERVE_MB=<1-4096>` | The texture heaps' free-space reserve near the card memory target in MB, in place of a sixteenth of the budget. |

## Safe settings

The game never runs on a setting known to break it, or on one that makes no sense (owner, 2026-12-07),
whatever `settings.ini`, the F10 menu, the launcher, the game's own graphics menu, a `LARP_*` variable or
a `larp run` option asks. The nearest safe or sensible value runs instead and the log says so once:
`settings: <key> <asked> is not allowed (breaks <what>); using <safe>` or
`settings: <key> <asked> makes no sense (<why>); using <value>`. A setting never stops the game from starting.

**Known to break the game** (held at every entry point):

| Setting or switch | Bad value | What it breaks | Evidence | Now |
|---|---|---|---|---|
| `rt_directional_shadows` (ray-traced sun shadows) | Low (the title's own value) | blocky shadow tiles | run N12-122-sunLow, 6a8d14ccd | Medium at least; not offered in F10 or the launcher |
| `LARP_NVIDIA_SHADOW_REPLACE` | `1` | 16 x 16 shadow blocks above Low soft and lamp shadows (#180); NVIDIA 616.x drivers run out of memory compiling it | 6049d96b2, gamingwithhomie/larp #249 | ignored unless `LARP_DEV=1` |
| `LARP_AMD_GLASS_PREPASS` | `1` | AMD cards: amdxc64 crashes compiling the breakable-glass prepass | c4d9f9c4f | ignored unless `LARP_DEV=1` |
| `LARP_NO_SCREEN_GRADIENT` (the launcher's Screen gradient Off) | `1` | the sky: blocks around the sun for some players | #203 | ignored unless `LARP_DEV=1`; the launcher row is held On |
| `LARP_SHIFT_CLAMP`, `LARP_CLAMP_RANGE` (perf/shader-overhead, not in 1.2.4) | on | the card: device removed at load | runs PERF-SO-arm1, PERF-SO-arm2 | ignored unless `LARP_DEV=1` |

**For developers:** `LARP_DEV=1` lets the switches above take effect (one warning each), for testing a fix.
They are taken out of the environment at the start otherwise, so nothing reads them.

Since 1.2.3's shadow fixes, soft shadows High and lamp shadows Low draw clean and are not limited. Left at
"default", soft shadows and the ray-tracing structures run at Low (the title's own: High) and lamp shadows at
the title's own Low: the fastest setup that still looked right in the tests (N12-sb-lo).

**Values that make no sense:**
- A `settings.ini` value that is not one of the option's (a typo, a number not listed, garbage) runs as default.
- `LARP_UPSCALER_SCALE` (0.33 to 1), `LARP_FRAME_RATE` (1 to 1000), `LARP_SHARPENING` (0 to 1) and
  `LARP_EXPOSURE` (-2 to 2) are held to their range; no number, or zero or less for a scale or a rate, is not used.
- `larp run --card-budget` / `--stream-budget`: 0 is none (the default), under 1536 MB is raised to 1536 MB
  (the least the title's streaming takes, larpcity/larp #2136); a card budget above what the system gives the game
  on the card is the system's; a stream budget above the card's own memory is the card's.

**Settings that contradict each other** (larp.exe and the launcher alike):
- Frame generation with the upscaler off: frame generation off (it needs DLSS or FSR); back as asked once the
  upscaler is on again.
- Ray Reconstruction with another upscaler than DLSS: off (the launcher's row).
- A frame generator chosen with frame generation off, an upscaler quality with the upscaler off: kept, said once
  (they change nothing).

**What the card does not have:**
- DLSS or DLSS Ray Reconstruction on a card without them (AMD, Intel, GeForce GTX): FSR.
- DLSS or Skodar frame generation on a card that is not NVIDIA's: the automatic generator (FSR, or MVFG as
  chosen).
- **Every NVIDIA card gets frame generation:** DLSS frame generation (larp's own or Skodar) needs an RTX 40/50 card.
  On an RTX 20/30 card DLSS (and Ray Reconstruction) still upscales and FSR generates the frames; DLSS or Skodar
  chosen there is FSR's, with one log line (`frame generation: DLSS frame generation needs an RTX 40/50 card; FSR
  frame generation is used with DLSS upscaling`). On a GeForce GTX card FSR upscales and generates. larp asks
  NVIDIA's NGX what the card runs; where NGX does not answer it goes by the card's PCI device id (RTX: Turing TU10x
  and later, without the GTX 16 / MX chips TU116 and TU117; RTX 40/50: 0x2680-0x2FFF). The launcher's lists say
  "RTX 40/50 only" or "RTX cards only" on such cards; `LARP_PRETEND_GPU=pascal` tries the GTX path on a newer card.
- Reflex on a card without it: off. HDR with Windows' display in SDR: SDR. `LARP_VRS=1` without variable rate
  shading tier 2: off. `LARP_RT_POSITION_FETCH=1` where the runtime, shader model or RT tier lacks it: off.
- The F10 menu does not offer what the card cannot run, nor frame generation with the upscaler off; the
  launcher puts such rows right before Play and says what it changed.

## Memory and the submit path (1.2)

- `LARP_PLACED_PADDING=0`: keep the unused padding words of the title's placed texture views (before 1.2).
  By default they are cleared, so views that differ only there share one shape; otherwise the 4M shape
  numbers ran out after 15-30 minutes and every later view became a table entry (memory grew, frames and
  audio stalled).
- `LARP_DRIVER_CACHE_TRIM=0`: leave NVIDIA's driver shader cache views in the working set (by default they
  are taken out at start and at each minute for the whole session). `LARP_DRIVER_CACHE_PRESSURE_MB=<MB>`
  (default `0`, off since 1.2.2; 1.2 used 3072): under that much available RAM the views are taken out again
  at each look.
- `LARP_KEPT_SWEEP=1` (off; 1.2.4): once a second, view-heap slots the title never wrote again after it released
  their buffer let go of it, so the card gets that memory back (larpcity/larp PR #905 by Lakanya, via
  TrinityForever15's larp-rdna2). Only constant and buffer slots; it cost about 3.5 fps on an RX 6650 XT there.
- `LARP_LIST_KEEP_KB=<KiB>` (default 64): what each host list's containers keep across a reset (256 before 1.2).
- `LARP_MEMORY_LINE=1`: the "memory, last minute" line (off by default since 1.2.2; on in 1.2) (process memory by kind, the layer's own heap and its
  blocks of 16 MB and more, the views' table and shapes).
- `LARP_SUBMIT_TIMES=1`: per-frame lines of where the title's submit thread spends its time (measuring only).
- `LARP_COPY_SCATTER=1|2` (off): the fed heap's small copies are sent as compute dispatches instead of
  thousands of `CopyBufferRegion` calls (`1` turns the copy queue into a compute queue, `2` adds its own compute
  queue); `LARP_COPY_SCATTER_MAX=<bytes>` keeps larger pieces on the copy engine. Measured: about half the
  copy CPU on the submit thread (3 -> 1.5 ms a frame), but the card waits about 1 ms longer, so frames are
  not faster yet.
- `LARP_SUBMIT_SPLIT=<N>` (off): the title's lists of one submission go to the card N at a time (measured:
  0.3-0.6 ms less card idle, a few more long frames).
- `LARP_SEND_AS_PREPARED=1|report` (off): as `LARP_SUBMIT_SPLIT`, but cut only where the earlier groups are
  closed against the later ones (no later step writes what an earlier list reads, or reads what it writes), in
  up to `LARP_SEND_AS_PREPARED_PARTS` groups (2-8, default 3) by weight; `report` plans and times the cuts
  without changing anything. A line every 5 s; its `must be zero` counters must stay 0. Takes the place of
  `LARP_SUBMIT_SPLIT` when on.
- `LARP_SCOPED_COPY_BARRIER=1` (off): the waits before and after buffer copies on the card name the buffer
  stages (shading, copy, index input, indirect arguments, UAV clears, ray tracing) instead of everything, so
  render target and depth work is not drained. Texture copies keep the full wait.
- `LARP_BARRIER_DEDUP=1` (off): repeated global barriers of one title barrier call recorded once.
- `LARP_DENORMALS=flush` (off): title threads and the XMA decoder run with denormal floats flushed to zero
  (MXCSR FTZ and DAZ), as on the console.
- `LARP_HEAPFEED_SHARDS=<n>` (off; 2-16; 1.2.4): the fed graphics heap's announcements (the title's cache
  write-backs and draw records) queue their copies under n locks, one per 64 KiB stripe of the heap (stripe number
  modulo n), instead of one lock every title thread waits for (about 10 ms of CPU a frame waiting in a 60 s sample at
  Jason's porch). The copies of any one byte keep their order, so the card buffer ends the same; a large announcement
  is cut at stripe edges into more copies. Not with `LARP_HEAP_CHECK=1`.
- `LARP_INFLATE=fast` (off; 1.2.4): DirectStorage's zlib streams inflated by libdeflate in one call into the
  destination, instead of zlib-rs (about 7 ms of CPU a frame on the dstorage threads at Jason's porch). Same bytes, and
  the same failure for a damaged, short or too large stream.
- `LARP_BIND_FAST=1` (off; 1.2.4): a bind that goes back to a pipeline its list already had skips telling the list the
  pipeline's name and keeping it and its root signature again (each was a lock and a search, at every change of
  pipeline). What the list ends up with is the same.

## Video memory limit (1.2.4)

`vram_limit` (settings.ini, F10, the launcher's Advanced page; `LARP_CARD_BUDGET_PERCENT=50..90`), off by default:
the budget of the card's memory the layer goes by (`crates/larp-gpu/src/cardmem.rs`) is held to that share of the
card's own memory, so its kept textures and pools stay under it and leave room for OBS, a browser or a second
program. Taken at once. The budget is the lowest of Windows' budget, `--card-budget`, the limit and the memory
watch's trim (below); each is kept apart, so the limit and the watch never overwrite each other, and the log says
which one bounds when that changes (`card memory: the budget is now bounded by ...`). The game's own streaming is
not changed. From cuddlyblanket/larp-frontier (327d704).

## Memory watch (1.2.4)

A failsafe for slow leaks, on by default. A thread wakes once a minute and reads the card's memory against the
system's budget (DXGI), the process's private bytes and working set, the PC's commit, and the layer's own counts by
pool. Nothing is added to the frame: the trim goes through the budget the layer already reads once a frame, and the
notice is an overlay panel behind the flag the present already reads.

- Every 10 minutes a "memory watch:" info line: the card's use and budget, RAM, the slope over the last 30 minutes in
  MB/min and the three categories that grew most. At exit, and in every crash report (`crashes.log`), one summary line.
- A warning when the card's use or the private bytes grow faster than the limit over a whole 30-minute window after
  the first 10 minutes, or when one category grows by more than 1 GB in 30 minutes.
- At or over the trim percentage of the card's budget, the layer holds its budget at the use until it is 5 points under:
  kept mip textures are dropped, empty texture heaps past two go back to the driver, no new heap or card copy is made
  past it. At most one trim per 30 s, logged.
- Still over 95% at the look after a trim, or the commit over 92% of its limit: "Memory running low - save and restart
  soon" at the top of the screen for 15 s, at most once per 10 minutes, logged.

| Switch | What it does |
|---|---|
| `LARP_MEM_WATCH=0` | Turns the memory watch off (lines, warnings, trim, notice). |
| `LARP_MEM_WATCH_WARN_MB_MIN=<MB>` | The warning's slope, MB a minute over 30 minutes (default 20: about 3x what 1.2.3 grows in an hour's bench on a 16 GB card). |
| `LARP_MEM_TRIM_PCT=<0-100>` | The trim's percentage of the card's budget (default 100 since 1.2.4.1, from DelusionFix: a full card is not trimmed; `90` the old point); `0`: never trim. The low-memory notice needs the use over the budget after a trim, or the commit over 92%, at 3 looks a minute apart. |

## Threads and memory (GIMZZY ports, 1.2.3)

From GIMZZY's larp fork v3.0.0 (GPL-3.0-or-later). The thread set (`LARP_RECORD_SIDE` with its `priority` part,
`LARP_PRIORITY_BOOST=keep`, `LARP_DENORMALS=flush`) is on by default since 1.2.3: in two 5-minute pans each
(PERF-GC-threads, -threads2 against PERF-GC-base, -base2) frames over 50 ms fell from 20.6 and 15.5 a minute to 0.4
and 2.6, the worst frame from 222 and 131 ms to 51 and 56 ms, at the same picture. `=0` turns each off. The rest is
off unless set.

- `LARP_RECORD_SIDE=report|verify|1` (default `1`, `0` off): the title's render, recording and submit threads sorted from its job pools
  (`report`/`verify` only count and say). `1` with `LARP_RECORD_SIDE_PARTS=priority,reserve` (default `priority` only):
  `priority` holds the render and recording threads at the job pools' priority (highest); `reserve` binds them to
  the top `LARP_RECORD_SIDE_RESERVE` (10-12, default 10) fast processors and the pools to the rest
  (`LARP_RECORD_SIDE_POOLS=wide`: pools 0 and 1 on the slow cores too). `reserve` needs a hybrid CPU (or one with
  cores under different caches) and `LARP_CORES=fast`; on a CPU whose cores are all alike it binds nothing.
  `LARP_RECORD_SIDE_CYCLE=<s>` (testing) cycles the arms; `LARP_RECORD_SIDE_BOOST=cycle` adds a wake-boost arm.
- `LARP_PRIORITY_BOOST=keep|report|0` (default `keep`): the title turns Windows' wake-up priority boost off for the
  whole process at its start; `keep` leaves it on.
- `LARP_DENORMALS=flush|keep` (default `flush`): title threads start with denormal floats flushed to zero (FTZ/DAZ), as the console runs
  them. GIMZZY found the title's audio otherwise decays into denormals and the mixer's CPU time grows over a long
  session until the sound crackles (after 20-30 minutes).
- `LARP_BULK_CORES=1|after_warm|report`: on a hybrid CPU, the pipeline makers, the blob writer and the
  DirectStorage workers run on the E-cores (`after_warm`: once the menu's pipeline warm is over). Nothing on CPUs
  without E-cores.
- `LARP_FIRST_DRAW=verify` (or `1`): a pipeline the game creates in play is made at once and kept, so its first
  draw finds it made instead of being skipped while it is made. Measured with a warm cache (PERF-GC-firstdraw): no
  draws were skipped either way, and the kept pipelines cost about 3.7 GB more process memory. For cold caches only.
- `LARP_WC_KEEP=1`: the title's write-combined heap keeps a freed allocation's pages committed (up to
  `LARP_WC_KEEP_MB`, 64) so the next allocation there needs no `VirtualAlloc`.
- `LARP_HEAPL_KEEP=1`: the title's small-block heap ("heap L") keeps its empty 64 KiB pages mapped instead of
  unmapping them every frame (about 1,800 maps and unmaps a second); the title's release runs only at
  `LARP_HEAPL_KEEP_REGIONS` (256) listed regions or `LARP_HEAPL_KEEP_MB` (64) of empty pages. Measured on
  larp-dilih (PERF-GC-memory): no effect yet. The title's free list of heap-L pages was empty at every frame, so the
  title's own fallback (a map that finds no free page runs the release) did the release instead of the once-a-frame
  call. Leave it off.
- `LARP_MEMORY_SAVER=on|auto`: idle copies in the PC's memory are let go after 5 s instead of 10 (`auto`: with
  32 GB of RAM or less).
- `LARP_AUDIO_DEVICE_MS=<ms>` (at most 200): a shared-mode WASAPI stream the game asks with a shorter buffer is
  asked this long (fewer crackles when a frame runs late; adds up to that much latency). In a test run the hook went
  in but the game's stream was never seen asking a shorter shared-mode buffer, so nothing changed.
- `LARP_NVPROFILE=report|0`: the NVIDIA driver profile step at start only reads and says what it would write
  (`report`), or is skipped (`0`). Unset or `1`: as before.

## DelusionFix 1.6.0 ports (1.2.4)

From DelusionFix v1.6.0 by DelusionalWizard (GPL-3.0), which carries them from CNF's larp source of 2026-12-07.
All off by default; each is read once.

| Switch | What it does |
|---|---|
| `LARP_BYPASS_GAME_TAA=1` | The title's TAA setting, left at "default", is written as off while DLSS or FSR answers in place of the title's own upscaler. A TAA value chosen in `settings.ini`, F10 or the launcher stays. For an A/B of the card's time; check the picture (edges, shimmer) too. |
| `LARP_EVEN_PACING=1` | The title's blocking wait for a frame to begin ends one frame interval (the title's own, e.g. 33.3 ms at a 30 fps cap) after the last frame began, instead of at once after a late frame (which caught up in a burst of short frames). A sleep that overshoots by under 2 ms keeps the cadence; a missed start begins a new one. Only matters where the frame rate reaches the title's cap. From VIda-LARP (Zelbrad), via larp-frontier. |
| `LARP_KEPT_MAX_MB=<MB>\|auto` | A cap on the bytes of the streamed mip textures the layer keeps after the title let them go (found again, they are not decoded again), checked once a frame with the trim to the card's budget; the oldest go first. `auto`: a 24th of the card's memory target, within 128 MB-1 GB (DelusionFix's 24th; 512 MB up to a 12 GB target). Unset: the same 24th on every card since 1.2.4.1 (before, only on cards of 12 GB or less; settings.ini `kept_auto_cap = off` or `LARP_KEPT_AUTO_CAP=0` turns it off). With no card budget reported only a number keeps anything (larpcity/larp #2544). settings.ini `kept_textures` (2 to 16 GB) sets a cap too. `LARP_KEPT_MIPS_MB` (CNF's name) is read when it is unset. |

## Profiling (DILIH port)

`LARP_CPU_SAMPLE=250` (looks a second; off by default) samples every thread
of the process for `LARP_CPU_SAMPLE_SECONDS` (60) from second
`LARP_CPU_SAMPLE_FROM` (120) on, and writes `cpu-sample\cpu-sample-<time>.txt`
in `LARP_CACHE_DIR` (or `LARP_CPU_SAMPLE_OUT=<file>`); the log's
"LARP_CPU_SAMPLE: written to" line names it. `cargo xtask cpu-report <file or
run folder>` makes it a report: functions of every thread together, then by
thread group (larp's threads by name, the title's by where they began), and
the time by larp subsystem (`larp_gpu::host` and so on). larp's functions
are named from its `.pdb` (`--exe` for a copy of the build); the title's code
is listed by image and offset only, and nothing of it is read. The doc of
`crates/larp-gpu/src/cpusample.rs` has the details and the file's format.

## Pipelines the host card refuses

A driver can refuse a translated program's pipeline (`E_INVALIDARG`) that
another card's takes: the log's "host pipeline: refused" line. Seen on a
player's NVIDIA laptop GPU for three 1024-thread compute programs
(`CS_CalcRasterClassificationListCounts` `eae3498e6553afa8`,
`CS_CalcRTClassificationListCounts` `67353810417f6c19`,
`CS_WriteRTClassificationResults` `4e9b58cc637d9272`), which an RTX 5080
takes; minutes later the laptop's device hung.

- At the start the log's "host GPU" line names the card, its driver
  version (NVIDIA's as its tools show it) and whether it has the device
  features the translations use; a card without one of them also gets an
  error line naming it.
- A refused compute pipeline is made once more from the program's
  conservative translation: the same code without its `WaveSize` pin where
  every wave of the card has that size anyway (NVIDIA: 32). The log says it
  loudly, with the program's name, whether that one is taken or not.
- A dispatch of a program still without a pipeline is dropped. From the
  first such drop on, every indirect draw and dispatch has its records
  bounded on the card before they are read (a pass of ours per execution),
  so arguments or counts that program would have written cannot run the card
  until the display driver resets.
- `LARP_D3D12_DRED` (device-removed data: breadcrumbs and page faults in the
  removal report, at some cost): `1` on, `0` off; unset, it is on for the one
  start after a run whose device was removed without it (the mark is
  `dred-next-start` in the pipeline cache folder).
- `LARP_REFUSE_PIPELINES=<hash>[:all],...` (a test switch): the listed
  compute programs' pipelines are taken as refused, without asking the
  driver; `:all` refuses the conservative retry too.
- `larp translate --conservative` translates as the retry does
  (`LARP_HOST_MIN_WAVE=32 LARP_HOST_MAX_WAVE=32` for an NVIDIA card).

## Shadow tile balance cap

`LARP_TILE_ALLOC_PATCH=1` (off; 32-lane cards): a console compute program's two tile-list allocations
(`buffer_atomic_add` at offsets 0 and 32 of one buffer) are rewritten so each lane takes its own slot, as
the 64-lane console wave did in one step.

`LARP_TILE_BALANCE_CAP=1` stops `CS_ShadowTileBalanceRTCost`'s loops after
1,024 rounds instead of 4,096 (Darner's default; cafe measured 0.88 ms less a
frame on an RTX 2080 Ti). Off by default: with it, run LA2 showed the sun
shadow in 16 x 16 tile staircases that grew over the run (shorts, railings).

## Older cards (GeForce GTX 10)

At the start the log's `host GPU` line has the card's features and a warning follows for each
one it lacks. A GTX 1080 Ti (Pascal) lacks mesh shaders
(every mesh draw is dropped: most of the world is not drawn yet), ray tracing tier 1.1 (ray
tracing is off), barycentrics and a pixel program's stencil reference output (programs that
need them are not run), GPU upload heaps and DLSS (FSR upscales instead, also where DLSS was
asked for). Not tested on such a card. `LARP_PRETEND_GPU=pascal` hides those features of a
newer card, and holds its memory budget to 10,496 MB, to try the same paths on it.

## Tester package

`scripts\package-testers.ps1` makes the package for testers in CNF's release
layout (`bin\larp.exe` and its runtime, `configure.cmd`, `series-x.cmd`,
`series-s.cmd`, `options.ini`), with the launcher, `README.txt`
(`package\README.txt`: what is new compared to CNF's larp, how to start;
keep its "What is new" list current), `BUILD.txt` (commit, date, what is in
it), `SOURCE-OFFER.txt` (GPL-3.0 section 6(b): the package holds no source),
`LICENSE`, `CREDITS.md` and `licenses\` (`package\licenses`: the runtime's
official licence texts; `SOURCES.txt` names where each came from). It writes
a folder and its `.zip` outside the repository (default
`%USERPROFILE%\larp-packages`) and uploads nothing.

```powershell
$env:LARP_SHADERS_DIR = 'C:/path/to/larp-shaders'
.\scripts\package-testers.ps1 -Branch larp-dilih [-Commit <rev>]
```

- The build is a clean checkout of that commit in `-BuildDir` (default
  `C:\build\larp-dilih`, outside the user profile), removed at the end
  (`-KeepBuild` leaves it). The script stops if `larp.exe` or the launcher
  holds a path of this PC's user. The package's own files come from the
  script's checkout, so any commit can be packaged.
- `-Shaders include` (default, the owner's decision of 2026-12-05) packs the
  compiled replacement shaders built from `LARP_SHADERS_DIR`; `exclude`
  leaves `bin\shader-replace` empty (larp stops at its start without the
  folder) and the translator's output runs for those programs.
- `-Runtime` (default `%USERPROFILE%\larp-play\bin`, read only) gives the
  Agility SDK runtime (`D3D12\`, the version `agility.rs` names), `dlss\`
  and `fsr\`; `-VcRedist` the Visual C++ runtime (default: the installed
  Visual Studio's newest x64 redistributable). When either changes version,
  fetch the matching licence into `package\licenses` and update `SOURCES.txt`.
- `SOURCE-OFFER.txt` names no person (the owner's decision): it asks for
  the source in the channel or server the package came from. `-Contact`
  replaces that sentence.

Position fetch stays off and its preview runtime (`D3D12-sm610`,
`shader-replace-610`) is never packaged; neither are game files, saves,
caches or logs. The script checks every file against an allowlist before it
zips.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
