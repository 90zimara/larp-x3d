# larp-dilih: settings, switches and technical reference

This is the full reference for larp-dilih: every `LARP_*` switch, how the launcher, the F10 menu and the shader
steps work inside, building from source and the tester package. It was the README up to 1.3; players should start
with the [README](../README.md). Switches go in the launcher's Advanced > Further switches box (one `NAME=value` a
line, the `LARP_` prefix optional) or in the environment of `larp.exe`. "The title" below is the game.

## Building

Requirements: Windows 10/11 x64, Rust (pinned in `rust-toolchain.toml`), a
C++17 compiler, and `dxc` (the one `DXC` names, else the newest of the Windows
Kits, else `dxc` on the path).

```powershell
cargo build --release -p larp
target\release\larp.exe run <game dir>\<the title's exe> --execute
```

Before a push, `scripts\check.ps1` runs clippy with warnings as errors (`-D warnings`) and the tests.

`scripts\get-runtime.ps1` downloads the runtime `larp.exe` loads beside itself
into `target\release`: the Agility SDK's `D3D12\` (the version `agility.rs`
names; without it the system's runtime has no buffer views by byte offset)
and `SDL3.dll` (DualShock 4 and DualSense pads), which it finds there, and
FSR into `fsr\` and DLSS into `dlss\`, which it reads from the folders
`LARP_FSR_PATH` and `LARP_DLSS_PATH` name. FSR's and DLSS's files are pinned by SHA-256.

The replacement shaders are not in the repository: they are translations of
the game's own shader programs, which [docs/asset-policy.md](asset-policy.md)
keeps out, and this repository does not distribute them or link to a copy. A build
without `LARP_SHADERS_DIR` still builds and the game still runs, but every program
a replacement would cover runs the translator's own output instead (the build
warns `no replacement shaders in ...`): the picture faults the replacements fix can
show, programs the translator refuses are not drawn, and the HDR tone-mapping
replacements are not there. With a copy of the shader folder, point the build at
the folder that holds `replace\`; the build compiles it into
`target\shader-replace`:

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
the rest (HUD placement and scale, the performance panel's position and size, intro, button prompts,
frame generator, DLSS sharpener, priority, precompile, log, further switches,
the cache, data and Streamline folders, the mouse and keyboard bindings, the
precompile, shader heap and low-end buttons). A row is a list (its open list
tags the default and says a line about each value), segments or a slider; a
right click puts it back to its default. The settings the F10 menu also has
(upscaler, its quality, sharpening, exposure, frame generation and generator,
frame rate cap, texture detail, first person, HUD placement and scale, the performance panel's position and size)
and the Ray tracing row (the sun's and local shadows, the structures' quality and the moving and distant-light
shadows together) are written to the game's `settings.ini` and read from it, so the launcher and
the F10 menu show and change the same values; the others are given as `LARP_*`
variables. It moves the game's window onto the chosen display and makes it
borderless there (Alt+Enter). `larp-launcher.exe --print-env > file` writes
what Play would start (arguments, variables, settings.ini values) and starts
nothing; `scripts\test-launcher.ps1` tests the rows against larp's source.
The Ray tracing row's Auto (the default) writes `default` for its five keys: larp's defaults or the game's own for the console
chosen (see Console defaults). Its other presets (Ultra, High, Medium, Low) keep sun and lamp shadows Low and set the
structures and the two switches (Ultra, High and Medium set values the consoles don't use by default and ask first);
a mix made in F10 shows as Custom and Play leaves it alone.
At the first start (no `tier_chosen` in `launcher.ini` and no sign of earlier use) the launcher asks for a
settings tier, Low end, Medium or High end, with the one for the card preselected (a laptop GPU or 8 GB: Low end;
10 to 12 GB: Medium; 16 GB and up: High end). A tier sets only texture detail, the upscaler (DLSS on RTX cards,
else FSR) and its quality, the Ray tracing preset (Auto in every tier) and frame generation; the Picture page's Settings tier button
opens the picker again. A player with settings from before is not asked (`tier_chosen=kept`).

`LARP_SMALL_CARD_PROMPT=1` (Further switches or the launcher's environment; off by default, 1.4): on a card with 8 GB
or less (under 9.5 GB as read, as the Low end tier), the launcher asks once at its start whether to set Texture detail
2 levels down and Frame generation Off (the advice that helped players on 6-8 GB cards past the card's memory on 1.3).
Only "Apply the suggestions" changes the two rows (written to `settings.ini` as a pick is); "Keep my settings" or
closing the window changes nothing. The answer is kept in `launcher.ini` (`small_card_prompt=applied` or `kept`) and the
question is not asked again; it is not asked when both rows are already at the suggestion.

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
- Controls (`controls.ini`): offered only when the old one differs from the new version's default; a 1.2 one is
  brought up to 1.3's keymap as it comes (see Merged keymap). The simple controller layout `bin\bindings.ini` is
  the new version's; the Folders choice stays (launcher.ini is shared).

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

## The cache cleans itself (1.3)

What grows in the cache folder (`cache\` beside the launcher, or `LARP_CACHE_DIR`):

- Translated shaders (`shaders\<key>`): one set per translator key, which is the translator's code, larp's
  version and every switch the translation reads. A larp update that changes the translator writes a whole new
  set (1.3: all ~5,400 shaders), and so does every combination of Further switches that changes a translation.
  Up to 1.2 the sets were mixed straight under `shaders\` and never deleted.
- Compiled pipelines (`pipelines\blobs-windows-v1-<card>-<driver>-<mode>-sdk<runtime>`): one folder per card,
  driver version and D3D12 runtime, so every driver update starts a new one (several GB). Inside a folder a
  pipeline is named by its shaders' code, so a translator change leaves the old pipelines behind.
- Capped already: DirectStorage's decoded store (`dstorage\`, `LARP_DSTORAGE_CACHE_GB`, 8 GB). Small and kept:
  the pipeline lists beside the blob folders, the patched program images (`images\`, one per game version).

At every start of the game, a few minutes in (at least 2, once the shader set and the pipeline folder are
open), a thread in Windows' background mode (lowest CPU and disk priority, never in the way of the menu or the
game) deletes everything this build cannot use, by one rule for shader sets and for pipeline folders:

- kept: the set this run uses (a kind the run has not opened by then: the one used last); every other set goes:
  other versions and switch combinations, the shaders of 1.2 and older, pipeline folders of other drivers, cards
  or runtimes. Going back to an older version or switch costs one translation and compile of what changed, as an
  update does;
- in the pipeline folder in use: pipelines no run read in the 60 days before the previous run (a run touches the
  week-old pipelines it reads; this starts once a folder has been watched for 60 days);
- temporary files a crash left, older than a day;
- over the cap (`LARP_CACHE_MAX_GB`, 24 GB by default for the whole cache folder; `0` no cap): the pipelines of
  the folder in use read least recently, but none read in the last 7 days (those would only be compiled again);
  the shader set in use is never trimmed.

"Used" is a marker file (`.larp-last-used`) a run writes into the set when it opens it. Only folders of larp's
own layout inside the cache folder are deleted (`shaders\<16 hex digits>`, the old `shaders\<2 hex digits>`
folders, `pipelines\blobs*`); links are not followed; the game's files, saves and settings are never touched.
The log has one line: `cache: freed 3.21 GB (2 old set(s): ...); 9.80 GB left (cap 24.00 GB ...)`.

| Switch | Default | What it does |
|---|---|---|
| `LARP_CACHE_PRUNE=0\|dry` | on | `0`: nothing is deleted at the start of a game; `dry`: the line says what would be deleted. |
| `LARP_CACHE_MAX_GB=<GB>` | 24 | The cache folder's cap; `0`: none. |

The launcher's Folders page shows the cache's size and has **Clean old cache**: `larp clean-cache` with the
game's switches, the same rule with the sets used last as the current ones (`larp clean-cache --dry` only says).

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
- A player's run shows only the rows F10 can change: a setting held to one value (lamp and soft shadows Low,
  the rest of ray tracing at Auto), one a `LARP_*` variable fixes for the run (a launch variable, the launcher's Further switches)
  and the experimental ones (the untested group, rows labelled "(untested)") are hidden, their values applied
  as before; a page with nothing left (Ray tracing) is skipped, and a page with hidden rows ends with "Some
  settings are hidden: DEV=1 in the launcher's Further switches shows all." Rows greyed out by another row stay.
  In a developer's run (`LARP_DEV=1`) every row shows, as before.
- Pad: up / down move, left / right step the value (A sets it, B cancels), Y back to default, LB / RB pages, B
  closes. Keyboard: arrows, Enter, Escape, Delete or Backspace, Page Up / Page Down or Tab. The game gets no input
  while the menu is open.
- Performance overlay (F1 or F9 shows the panel): `perf_position` (top left, top centre, top right, bottom left, bottom centre, bottom right),
  `perf_size` (75% to 200%), `perf_layout` (full, compact: frame rate and time alone), `perf_background`
  (see-through, solid); taken at once.
- Controller: `pad_first_person_hold` (off, on; at once, see First person), `button_prompts` (auto, xbox, playstation, keys), `pad_rumble` (on, off), `ds_triggers` (on, off),
  `ds_trigger_strength` (100%, 75%, 50%, 25%), `ds_haptics` (on, off), `ds_lightbar` (magenta, red, amber, white,
  off); taken at the next start; their `LARP_*` variables win (see PlayStation controllers).
- About: the version (`LARP_VERSION`, which the launcher gives) and a row that opens the log folder
  (`LARP_LOG_DIR`, which the launcher gives, else the settings file's folder).

**Input after F10 closes and after a focus loss** (from skuza-oss/vodka 0.7.1; credits in CREDITS.md). Each is read
once; `=0` gives the behaviour from before the port.

| Switch | What it does |
|---|---|
| `LARP_MENU_CLOSE_GRACE_MS` (2000; `0` as before) | After F10 closes the menu, the closing press (F10; Escape or B for Back) is kept from the game until it is let go, however long. Anything else still held (a drifting stick or a resting trigger past the pad's rest, a key held for something else) keeps the game waiting only this many milliseconds; then the game has its input again and the log says `settings menu: input still held after closing`. Before, the game got nothing until nothing at all was held, so stick drift left it with no input after F10 (oVolkra #1118, chooranBaba #1078). Reopening F10 ends the wait. |
| `LARP_MNK_FOCUS_RESET` (on; `=0` off) | With `bindings.ini`: a focus loss (`WM_KILLFOCUS`, `WM_ACTIVATE` inactive), even one back to the same window before the next poll, starts the mouse's look anew and drops the key and mouse taps not read yet (short taps, kept up to 500 ms), as do the polls while F10 has the input or the game's window is not in front, so a tap from before is not pressed after. A press at the poll after is a tap again. |
| `LARP_MNK_BUTTON_RECONCILE` (on; `=0` off) | With `bindings.ini`: each poll lets go of a mouse button held by its window message that the mouse itself has up (`GetAsyncKeyState`, the buttons as the window names them: a left-handed mouse's swapped buttons respected), so a button-up the window missed (the release outside the window) no longer holds the button until the next click (Kal0s-design #1125). A press the poll did not see held still counts at that one poll. |

## PlayStation controllers (PlayStation 4 and 5)

A DualSense, DualSense Edge or DualShock 4 works over USB or Bluetooth, without Steam Input or DS4Windows. larp
reads a DualSense or DualShock 4 with its own HID reader (since 1.3, `LARP_DS_HID` below) and every other pad through
SDL3 (`SDL3.dll` beside `larp.exe`: the tester package has it in `bin\`, a checkout gets it from
`scripts\get-runtime.ps1`; `LARP_SDL_PATH` names another folder). Without SDL3.dll, pads come from XInput and a
PlayStation pad from larp's own reader, only while no Xbox pad is connected; the log says so at the start, and the
launcher's Controls page too. The log names each pad at the start (`host pads: connected (SDL)`, with its type).

- Button prompts: `button_prompts = auto` (the default) follows the device you use: keyboard keys with mouse and
  keyboard, the pad's buttons with a controller (PlayStation symbols for a DualSense or DualShock 4, else Xbox's).
- Rumble (`pad_rumble`, `LARP_RUMBLE=off`): on by default, for every pad; the PlayStation version's split of the
  game's single-strength rumble between a DualSense's two motors (`larp_loader::ps5_rumble`). An Xbox One or Series pad
  gets the game's trigger rumble on its trigger motors. Rumble boost (`ds_rumble_boost`, `LARP_DS_RUMBLE_BOOST`, F10
  DualSense page): 100% (the default, the game's), 150%, 200% or 300% on a PlayStation pad's two motors, each at most
  its full speed.
- Adaptive triggers (`ds_triggers`, `LARP_DS_TRIGGERS`): on by default when a DualSense is connected at the start.
  The game's PlayStation effects (weapons' resistance and break points, slopes, trigger vibration) on L2 and R2, the
  R2 notch at 70% of the pull in cars (`larp_loader::vehicle_notch`), and the light bar colours the game sets. The
  game's trigger rumble (gunfire, the engine, the road) buzzes over a resistance the game holds on that trigger, and
  the resistance comes back when it stops (`ds_trigger_buzz = off` keeps the resistance alone).
  `ds_trigger_strength` (`LARP_DS_TRIGGER_STRENGTH`): 100% (the game's), 75%, 50%, 25%. `LARP_PAD_EFFECTS_LOG=1` logs
  the R2 notch's decisions. `LARP_DS_TRIGGER_RUMBLE=wall` (Darner's `DARNER_DS_TRIGGER_RUMBLE`): the trigger rumble as
  a rigid wall instead of a vibration.

Other forks' names for these switches (`DARNER_HDR`, `DARNER_CONTROLS`, `DARNER_MOUSE_SENS`, `VICTORY_OWNED_DURABLES`...)
are no longer read (14-dic-2026): the log warns at the start for each one set and names the `LARP_` switch to use
(`larp_core::sense::RENAMED`).
- `LARP_DS_HID` (on by default since 1.3; `LARP_DS_HID=0` gives these pads back to SDL as in 1.2.4): a DualSense or
  DualShock 4 is read and driven by larp's own HID reader even with SDL3.dll there; SDL keeps the other pads. The
  log says `host pads: left to larp's HID reader` for each. The reader's output report: the motors (legacy rumble emulation, full range), the trigger effects (every mode,
  vibration 0x26 too), the light bar and the first player's light, the Bluetooth CRC; pads connected later; the
  triggers let go on exit.
- Haptics (`ds_haptics`, `LARP_DS_HAPTICS`): on by default since 1.3 (`ds_haptics = off`, launcher Haptics Off or
  `LARP_DS_HAPTICS=0` turns them off). The game's PadHaptics sounds play on a DualSense's actuators through its
  4-channel USB audio device; without one larp looks for it every few seconds and plays nothing; `LARP_HAPTICS_GAIN_DB` (default 8), `LARP_HAPTICS_LOG=1`.
- Haptics over Bluetooth (test) (`ds_bt_haptics`, `LARP_DS_BT_HAPTICS`, F10 DualSense page, live): on by default
  since 1.3 (`ds_bt_haptics = off` or `LARP_DS_BT_HAPTICS=0` turns it off), and only with Haptics on. Without a
  DualSense on Bluetooth it only looks for one every few seconds. Bluetooth gives the pad no audio device, so the same haptics (after the volume,
  boost, softening, strength and comfort rows) go to it as a PS5 sends them: report 0x32, 32 stereo frames of 8-bit
  sound at 3000 Hz in each, 93.75 reports a second, from a thread of its own; the motors, triggers and light bar keep
  their own report. While the motors run the pad plays their rumble on the actuators instead, over USB too (Motor
  rumble 0% leaves them to the haptics). `LARP_DS_BT_HAPTICS_BUFFER` (16 to 255, default 48: the pad's buffer, lower plays sooner and
  drops out sooner), `LARP_DS_BT_HAPTICS_GAIN_DB` (default 0, over the USB volume). The log says `haptics over
  Bluetooth: started`; with `LARP_HAPTICS_LOG=1` or `ds_debug_log` a `haptics over Bluetooth: levels` line every 5 s.
  The report's format is egormanga's SAxense research (see CREDITS).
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
`ps5_rumble.rs`), which carries larp 1.2.0's PS5 controller work from a community fork's pull request #273 (CREDITS.md names it); the SDL path, the
focus release, the strength and the launcher's line are ours.

## Merged keymap and the simple controller layout (1.3)

**controls.ini is the default** (below: Keyboard and mouse without bindings.ini). Since 1.3 its keymap also has the
owner's simple controller layout's keys where they press the same pad input and take no situation's own key:
in [general] `pad_y = F`, `pad_rb = Q`, `pad_ls = Ctrl`, `map = M` and `dpad_up` / `dpad_down` / `dpad_left` /
`dpad_right` = the arrow keys. A situation's own section wins over [general] for a key both bind (`binds.rs`
`step`: the situation's section, then [general]), so Q stays refuel in a vehicle, Ctrl leans back on a bike, and so
on; `none = keys` in a section makes keys press nothing there (Q fires no gun on a bicycle or a plane). The look
keys stay unbound in controls.ini (the simple layout has them). 1.3 RC5 (owner): Shift and Ctrl lean forward and
back on motorbikes ([vehicle]) and bicycles, so the handbrake is Space alone, duck Z and a bicycle's sprint V; P
also pauses, CapsLock also focuses, Mouse4 also opens the weapon wheel and Mouse5 also takes cover.

A key held when the situation changes keeps what it presses until let go, while its section is still in play (the
weapon wheel's key once the wheel opens, #280); new presses take the new situation's keys. larp takes F1, F2, F7, F9
and F10 first, and Alt+Enter and Alt+Tab are Windows' (no pad_a, no mouse-as-stick).

A controls.ini of 1.2 (the keymap of then, as the package shipped it) has no lines for the new [general] inputs, so
larp takes them from the keymap (minus keys the file binds in [general]). Its `pause`, `focus`, `weapon_menu`,
`keep_open` and `cover` lines, when still exactly the earlier keymap's (`Esc | held`, `T | tap`, `Tab | held`,
`Tab | held`, `Q | held`), take 1.3 RC5's added keys once: by the launcher at the first Play
(launcher.ini `keymap_topup_13`), and when Folders > Bring over copies an older controls.ini. A line the player
changed, emptied or left out is never touched, nor one whose new key another line of its section binds; the file
is kept as `controls.ini.before-1.3`, and the run's log says what changed. `LARP_KEYMAP_TOPUP=0` (Further switches)
turns it off.

**The simple controller layout** is the owner's `bindings.ini`: the package ships it as `bin\bindings.ini` beside
`larp.exe` (in the repository: `crates/larp-hle/src/modules/gameinput/bindings.txt`; `.ini` is not an allowed type)
and the launcher gives it to larp (`LARP_MNK_BINDINGS`) when Folders > Mouse and keys > Change... > **Simple
controller layout (bindings.ini)** is chosen. Each line names a controller button, trigger or stick direction and
the keys or mouse buttons that press it, the same in every situation (`crates/larp-hle/src/modules/gameinput/mnk.rs`):

| Pad | Keys | Pad | Keys |
|---|---|---|---|
| left stick | W A S D | A (jump) | Space, Enter |
| RT / LT | Mouse1 / Mouse2 | B (crouch, back) | Ctrl, Backspace |
| LB / RB | Tab / Q | X (melee, reload) / Y | R / F |
| LS / RS (clicks) | H / Mouse3 | Menu / View | Esc / V |
| D-pad | the arrow keys | `Sensitivity` | 0.135 (the mouse as the stick) |
| right stick (look) | I K J L | `Sprint` (run) | Shift |

It is laid out for the game's default control scheme (1.3; up to 1.2.4.2 it was Classic's: A Shift, B R, X
Space, LS Ctrl): `Sprint = Shift` clicks the left stick, the default scheme's run, as you start moving with Shift
held (`SprintMode`: `click`, the default, `hold`, `tap` or `holda`). `control_scheme` (controls.ini) does not
change it: its lines are pad buttons.

The mouse turns the camera 1:1 (the title's look, 0.0015 radians a count; the file's `AimSensitivity`,
`InvertY`, `NativeAim` and `MenuMouse` lines change it), and it is captured whenever the game's window is in
front in the world; keys and a pad work side by side. Short taps are held for the title (see below).

**Launcher.** Folders > Mouse and keys says `(default: controls.ini) <path>`, `Simple controller layout
(bindings.ini) <path>` or a picked file; its Change... button offers the default, the simple controller layout
(the setting `bindings = simple`) or a bindings.ini of your own (Cancel changes nothing). A picked file that is
gone (another build's path) is cleared and the default used (#231). Show bindings shows the keymap or the
bindings.ini in use; Reset controls puts controls.ini back to the keymap, the row back to the default and a
changed `bin\bindings.ini` back (kept as `bindings.ini.bak`). An edited `bin\bindings.ini` is not brought over by
an update: keep your own elsewhere and pick it. `series-x.cmd` / `series-s.cmd` use controls.ini.

**Sensitivity.** The launcher's Look, Aiming and Vehicle sensitivity rows and the F10 menu's four mouse
sensitivity rows (settings.ini's `mouse_sensitivity`, `aim_sensitivity`, `vehicle_sensitivity`,
`aircraft_sensitivity`) scale the file's look: the 1:1 look turns `AimSensitivity` (or 0.0015) times the look
row, times the aiming row while the left trigger's keys are held on foot, the vehicle row in a car, on a
motorbike, a boat or a bicycle, and the aircraft row in the air; the mouse as a stick moves `Sensitivity` times
the same. At 1.0 (their default) it is the file's own exactly; controls.ini's sensitivities are not read.

**What does not apply with bindings.ini:** all of `controls.ini` (its situations, tap / long / toggle keys, wheel
binds, `[mouse]` settings, `mouse_mode`, `wheel_invert`, its sensitivities), and the
launcher's Mouse look and Invert mouse Y rows. Still applied: the sensitivity rows (above),
the Vehicle camera row (`vehicle_auto_center`), button prompts (the key caps name the file's keys), hide cursor
and short taps. Pads are read as before.

## Keyboard and mouse without bindings.ini

From gamingwithhomie/larp (6ad6d8778). When no `bindings.ini` is set
(`LARP_MNK_BINDINGS`; the launcher's Folders > Mouse and keys at controls.ini), `LARP_CONTROLS=auto` (the
default) lets the keyboard press the pad until a pad presses something, and a
click in the window captures the mouse. Focus loss, Alt+Tab, F10, F2 or a
pad's press lets it go (a click captures it again; a key or a mouse button
after a pad's press gives control back to keyboard and mouse).
`LARP_CONTROLS=mnk` always uses keyboard and mouse; `pad` turns it off.
The launcher's Controls > Play with (1.3.2) sets it: Keyboard & Mouse leaves it unset (`auto`), Controller
sets `pad` and gives no `LARP_MNK_BINDINGS` nor the keyboard and mouse rows' variables. Further switches still win.

The mouse turns the camera 1:1, as in a PC game: its raw counts go straight
into the title's look (`crates/larp-hle/src/mouselook.rs`, Darner's look hook,
retail b99f876b only), on foot, aiming (a scope's zoom slows it as the title
does) and in vehicles. Raw input (`WM_INPUT`): no Windows pointer acceleration, no dead zone,
no smoothing; every count between two of the title's look updates is added up and given at
once, so a high-DPI mouse or an 8 kHz polling rate does not stutter.
The mouse is read on a thread of its own as its packets come (`LARP_MOUSE_THREAD`, on): on the game's window they
waited for the title's message loop, which runs once a frame at another moment than the look, so at a steady hand
one frame turned by none and the next by two frames' worth (the camera in pieces, worse in a scope). On the
title's menus, the weapon wheel, while Alt is held (lock picking and
other mini-games that read the stick) and wherever the title is not running
its look, the mouse is the right stick as before.

**The world map takes the mouse** (`map_mouse`, on): while the map is open the mouse is let go and the
cursor shows; dragging with the left (or middle) button pans the map under the cursor, the wheel zooms
about it, a left click (no drag) is A (set the destination, a blip), a right click B, a middle click R3
([menu]'s `rs_click = Mouse3`: the 2D view), the side buttons LB and RB. The keys keep [menu]'s
bindings there. When the map closes the mouse moving in the window takes it back. The same hooks as
`bindings.ini`'s `MenuMouse` (Darner's map hooks), as larpcity's `LARP_MAP_MOUSE`; the other menus are
unchanged. `map_mouse = 0` (or `LARP_MAP_MOUSE=0`, which wins) gives the map the stick as before; with
`mouse_mode = stick` there is no map mouse.

**Puzzle drag and walking** (`controls.ini` bindings, unbound in the keymap; larpcity's Classic PC keys):
`left_stick_drag` / `right_stick_drag` ([general]) held, the mouse places that stick and it stays where the
mouse leaves it (slide, drag, turn and dial puzzles; a puzzle showing the R stick wants the right one), the
camera still meanwhile; let go, the stick centres. `walk` ([foot]) held shortens the move keys' left stick to
`walk_scale`. Keypad keys beyond the digits: `NumAdd`, `NumSubtract`, `NumMultiply`, `NumDivide`, `NumDecimal`.

| Setting (`controls.ini`) | Variable | Values |
|---|---|---|
| `mouse_mode` | `LARP_MOUSE_MODE` | `direct` (default): 1:1 camera; `stick`: the mouse is the right stick everywhere (before 1.2) |
| `sensitivity` | `LARP_MOUSE_SENS` | a multiplier, 1.0 default: 0.0015 radians (0.086 degrees) a mouse count directly; the stick's speed with `stick`. settings.ini / F10 / launcher: `mouse_sensitivity` (0.1 to 3) |
| `aim_sensitivity` | `LARP_MOUSE_SENS_AIM` | the look's sensitivity times this while aiming on foot (RMB held), 1.0 default; settings.ini / F10 / launcher: `aim_sensitivity` |
| `vehicle_sensitivity` | `LARP_MOUSE_SENS_VEHICLE` | times this in a car, on a motorbike, a boat or a bicycle; settings.ini / F10 / launcher: `vehicle_sensitivity` |
| `aircraft_sensitivity` | `LARP_MOUSE_SENS_AIRCRAFT` | times this in a plane, a helicopter or a blimp; settings.ini / F10: `aircraft_sensitivity` |
| `invert_y` | `LARP_MOUSE_INVERT_Y` | `1`: mouse up looks down |
| | `LARP_MOUSE_THREAD` | on (default): the raw mouse input on a thread of its own at high priority, each frame's look turning by that frame's motion; `0` / `off`: on the game's window, as before (the camera turns in pieces at 30-40 fps) |
| | `LARP_MOUSE_DIAG` | `1`: a "mouse diag" line every 5 s while the look runs: a 1000 Hz probe through the game window's message loop and the raw input thread (the share of the motion that would reach another frame's look than its own, looks with none, how long the messages waited), the look's thread and zoom, and with the mouse moving where its counts went (the look, or the stick and why). Off by default |
| `map_mouse` | `LARP_MAP_MOUSE` | on (default): the world map's cursor, drag to pan, wheel to zoom (above); `0` / `off`: the map takes the stick as before. The variable wins over the line |
| `stick_drag_range` | `LARP_STICK_DRAG_RANGE` | the puzzle drag's mouse counts from the centre to a full stick, 400 default (50 to 5000). The line wins over the variable |
| `walk_scale` | | the left stick's length while a `walk` key is held, 0.4 default (0.1 to 0.95) |
| | `LARP_CAMERA_DIRECTOR` | on by default (build 1.0.2.1; read only): which camera is in charge, the game's normal one, the cinematic camera in a vehicle or another (cut-scenes, scripted cameras); `0` turns the read off. `LARP_CAMERA_DIRECTOR_LOG=1` logs each change (after DelusionalWizard/Delusion, DelusionFix v1.7.2) |
| `vehicle_auto_center` | `LARP_VEHICLE_AUTO_CENTER` | `auto` (default): the vehicle camera stays where the mouse turned it until the mouse is still 1.5 s, then centres behind the vehicle; `off`: it stays; `on`: the title's own (as with a pad) |

The four sensitivities are also F10 rows (Controller page) that take effect at once, and the launcher's
Controls page has the look, aiming and vehicle ones: their value in settings.ini wins over `controls.ini`,
whose own is used while they are left at default. The launcher's invert-Y row (its variable) wins over
`controls.ini`; for the other settings `controls.ini` wins. With `bindings.ini` the 1:1 look is
`NativeAim` there, as before, and the rows scale its own look (see Merged keymap and the simple controller layout).

**The mouse wheel** turns into one key press a notch (120 units; a high-resolution wheel's parts add up),
150 ms apart, at most three from one spin, so fast scrolling neither merges notches nor keeps pressing after.

**Use the game's default control scheme** (in the game: Settings > Controls > Control scheme, as the game
starts; 1.3). The keys press a pad laid out for it: Shift runs (L3), Space jumps (A), Ctrl and C crouch (B
tapped), Ctrl and Z held rest (B held), X is melee and R reload (X), E and F interact (Y), Q cover (RB). In a car,
on a bicycle and swimming X is melee (X) too; on a bicycle Space bunnyhops (B). Up to 1.2.4.2 the pad was laid out for the
Classic scheme (Shift A, Space X, Ctrl L3, V and R B), so on the default scheme Shift jumped, Space punched and
Ctrl ran (a player's report, which with the game's own control data, ShirkNeko1/larp's `keymap_default.tsv`,
gives the table above; reload on X, a car's melee and a bicycle's bunnyhop are from the control data, not yet
seen in play). The keys keep their meaning: only the buttons they press changed. A player on Classic puts
`control_scheme = classic` in controls.ini (under `[mouse]`; `LARP_CONTROL_SCHEME=classic` does the same) for the
1.2.4.2 buttons. larp can neither read nor set the game's scheme: the game keeps it with the player's profile,
not in settings.ini or any setting larp knows, and no fork has found it either. A 1.2.4.2 controls.ini that moved
its keys between actions for the default scheme and says `control_scheme = classic` reads in 1.3 as it did there.
The native keyboard and mouse below does not depend on the scheme for the actions it binds.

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
| Shift / Space | run (A) / jump (X) | lean forward (bike) / handbrake (A) | | L3 / select |
| Ctrl, C | crouch (tap) / rest (Ctrl, Z long) (L3) | lean back (bike); Z: duck | | |
| F | interact (Y) | enter/exit (Y) | exit (Y) | Y |
| R | reload (B) | radio menu (D-pad Left, [general]) | radio menu | |
| I K J L | | headlights (L) | pitch, roll (left stick) | |
| Tab, Mouse4 | weapon wheel (LB held) | weapon wheel | | View |
| Esc, P / M / Y | pause / map / phone (held: waink) | | | back (B) / View / Y |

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
  Only the radar and what sits in its corner move; the crosshair stays centred (`LARP_HUD_GROUP=old`: the
  pre-1.3 rule; `LARP_HUD_LOG=1`: a `hud group:` log line for each draw the radar's group would move).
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
- Wider than 4K (3840) or above 4K's pixels (5120x2160, 5120x1440, 5K, 8K,
  7680x2160, 3840x2400) the game renders at most 3840 wide and 4K's pixels, and
  DLSS or FSR upscales to the output, DLAA included: 5120x2160, 5120x1440 and
  5120x2880 at DLAA render at 75% a side, 8K and 7680x2160 at 50%. Wider than
  3840 the game's lighting leaves a dark band at the right edge (issue 228); the
  pixel limit is the 32,767 16x16 tiles of render size that the game's indirect
  dispatches hold (`indirect::SPLIT`). The log's `resolution     render size at
  most 75% of 5120x2160 a side` line says when it applies.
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
- The game's View button (camera) cycles third-person views only: Close, Medium, Far, Close, on foot and in a
  vehicle (the hood view is passed over; game build 1.0.2.1). First person is F7, or holding View on a controller
  (a launcher option). `LARP_VIEW_FIRST_PERSON=1` puts First Person back in the cycle (in a vehicle in the hood
  view's place, the camera at the driver's head; after a community fork, see CREDITS.md). The game's hidden menus (`LARP_GRAPHICS_MENU=1`, off
  by default) never add it. The game's "first person off" flag is hidden only while larp's first person holds the
  view, so F7 works with the cycle's first person off.
- `pad_first_person_hold` (launcher Controls row, F10 Controller page, at once;
  `LARP_PAD_FIRST_PERSON_HOLD=1`), off by default: holding a controller's camera
  button (View; Create or the touchpad press on a PlayStation pad) half a second
  switches first person on and off as F7 does (the same switch, not the game's
  camera cycle), and the game gets no press from that hold: the controller's way
  into first person. A shorter press is held back until the button comes up,
  then given to the game as a short press (about two frames), so taps still cycle
  the third-person views. In the game's menus, the map, pause and the F10 menu
  the button goes through untouched. Every pad larp reads (SDL, XInput, the
  PlayStation reader) and either Keys reach; a key bound to View is not affected.
- The launcher's Intro row: Skip (default, `-skipToIIS`) or Play. Movie skipping
  (`LARP_SKIP_INTRO=1`, `LARP_SKIP_BINK=1` or `=all`) works only in a developer's
  run (`LARP_DEV=1`): it gave players green TV screens, so a player build always
  plays the game's movies.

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
  `LARP_EXIT_GAME=0|1`), on by default since 1.3 RC4.1 (`exit_game = off` or `LARP_EXIT_GAME=0` turns it off; on
  other game builds than 1.0.2.1 nothing is placed). Slot 8 of `StateDispatchScriptEvent`'s vtable (its function and prologue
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
  `LARP_OWNED_DURABLES`, `LARP_OWNED`, `owned_addons` wins (an empty one too); `none`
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
- `LARP_EXPOSURE_READ_SYNC=1|hold` (off; a test switch, 1.3): for auto-exposure hunting (the picture dims and
  brightens over and over, most at night). The game measures the scene's light on the card into small float
  targets and reads the measurement back on the CPU a frame later, alternating between two targets. Off, the read
  gets whichever copy of the target has arrived: the newest write's if the card has finished it, else one two frames
  older (zeros before the first), so the delay changes from frame to frame. `=1`: the read gets the newest write's
  copy, waiting up to 4 ms for it (said once if the wait runs out; then the newest copy that has arrived, never an
  older one than the last read got). `=hold`: never waits; until the newest write's copy has arrived the read gets
  the last value again (at most 2 reads in a row). Only the read-Mapped float targets of at most 16 texels are
  touched (the log names each one at its first read), not the water, the trail map or the 1k block. A line every 5 s
  (`exposure reads (LARP_EXPOSURE_READ_SYNC=...)`): reads that got the newest write, 1 write older, 2+ older, never
  written (zeros), holds, waits and their total ms, and frames from the copy's recording to the read.
  `LARP_EXPOSURE_READ_LOG=1` gives the same line with the switch off (nothing changed).
- **HDR tone mapping before the HUD** (`hdr_tonemap` in settings.ini, the launcher's and F10's Display page, `LARP_HDR_TONEMAP`;
  off by default): with HDR on, the game's final composite (its twelve `PS_Composite` variants) and its PQ output's
  highlight shoulder are replaced by hdr-larp's (sov87, GPL-3.0-or-later; RenoDRT and the grading after RenoDX by
  clshortfuse, MIT): `renodrt`, `aces`, `dice`, `reinhard` or `game` (the game's curve with the grading) to the display's
  peak, without the game's second highlight curve. It sits under the HDR10 output above: only the scene before the
  HUD changes; the HUD keeps its paper white. Live rows: `hdr_peak_nits` (`display` or nits), `hdr_game_nits` (the
  scene's white, 203), `hdr_black_floor`, `hdr_highlights`, `hdr_shadows`, `hdr_contrast`, `hdr_saturation`,
  `hdr_vignette`; by variable only: `LARP_HDR_EXPOSURE`, `_HIGHLIGHT_SATURATION`, `_BLOWOUT`, `_HUE_CORRECTION`,
  `_GRADE_STRENGTH` (`crates/larp-gpu/src/tonemap.rs`). The replacements are read only when a tone mapper is chosen at
  the start (one turned on in F10 from off is marked RESTART, its rows "restart to apply"), from `<hash>.pixel.hdr.dxil`, built from the local shaders' `replace-hdr` folder (not `replace`: a build
  of another branch refuses names it does not know there). Their pipelines get a root parameter of 16 constants
  (`b13 space50`), filled at each draw. From cuddlyblanket/larp-frontier (a2dc2ee10, 4b46e2e40).
- `LARP_PROMPTS=auto|playstation|xbox|keys` (launcher: Button prompts; settings.ini `button_prompts`, F10's
  Controller page): `auto` (the default since 1.3 RC4; `last` and `follow` say the same) follows the device used
  last: key caps after a key, a mouse button or the mouse moving at least 12 counts in one burst, the pad's pictures
  after a pad's button, a trigger past a quarter or a stick pushed past half way (it counts again once back inside
  the dead zone, so a drifting stick does not count; Windows' own gamepad keys from an Xbox pad are the pad's). The
  pad's pictures are those of the pad used last: PlayStation symbols for a DualSense or DualShock 4 (larp's own
  reader, or one SDL names so), else Xbox's; before any pad was used, PlayStation if one is connected at the start.
  It starts with the pad's pictures when a pad is connected at the start, else with the keys'. The switch is at once
  and shows in each menu or HUD part the game loads after it (cuddlyblanket/larp-frontier 7cf416bd8). With pads only
  (`LARP_CONTROLS=pad`) `auto` shows the pad's pictures. `playstation`, `xbox` and `keys` always show those; `keys`
  shows keyboard key caps of what `controls.ini` binds (mouse buttons as LMB, RMB, MMB, M4, M5). With Darner's
  `bindings.ini` (`LARP_MNK_BINDINGS`) the key caps name its keys instead (the first key bound to each control, the
  sprint key for running), not the stand-in pad's (larp-frontier b99a4868a).
- `LARP_PROMPTS_LIVE` (on by default since 1.3.1; `=0` for 1.3's behaviour): with `LARP_PROMPTS=auto`, prompts already on screen and the HUD's
  switch the moment the device changes, not only in parts loaded after it. The icon movie served carries every look
  (Xbox, our key caps of the keys bound in the situation it loaded in, PlayStation symbols) and a hook on the UI
  runtime's class lookup shows the look of the device used last (larpcity/larp #3135, callmejaf). `=0`: the hook is
  not placed and the prompts are 1.3's.
- `pad_hides_cursor` (settings.ini, F10 Controller page; `LARP_PAD_HIDES_CURSOR`), on by default: while a pad
  plays and the game's window has the focus (any window size), the mouse cursor hides; moving the mouse a few
  pixels, a mouse button or a key shows it again. `off` / `0` keeps the cursor. From CNF's larp 2026-12-06e by way
  of larp-frontier.
- `LARP_KBM_STAYS` (on; `0` as 1.2.4.2; 1.3): the mouse is taken back when it moves in the focused window after
  a focus loss or a controller let it go (F10 and F2 still need a click), the keys keep `controls.ini`'s binds while
  it is let go, a burst of mouse travel hands control back from a controller, raw mouse input is registered again on
  every focus gain and when the mouse moves over the window with no raw input for 5 s, and with
  `LARP_NATIVE_INPUT=1` the stand-in pad's sticks (the mouse as a stick, look keys) reach the game's camera. The log
  says focus, capture and keyboard/controller changes (`input: ...`) either way.
- `LARP_TRAINER=1`: shares a page with a Z-ROX mod menu so the pad's D-pad, A, B,
  LB and RB move the menu, not the game, while it is open (needs a mod loader).

## Logs for a bug report

The launcher's **Save a bug report** (under Play) makes one `larp-bug-report-<time>.zip` on the Desktop and shows it
in Explorer: the newest log (and the one before it if it is from the last 24 hours), the game's `settings.ini` and
`crashes.log`, `controls.ini`, the bindings file if one is set, `launcher.ini`, `BUILD.txt` and a `system.txt`
(Windows, processor, RAM, cards and drivers, displays and refresh, versions). No saves, no cache, nothing from the
game folder, no file over 50 MB (named in `system.txt`); the Windows user name in paths becomes `<user>`. Nothing is
uploaded. Every 5 minutes the log has a `heartbeat:` line (average fps, 1% low, frames over 50 ms, card memory and
private bytes, the settings fingerprint, which a `settings       fingerprint` line names when it changes), and
the window, display, sound device, controllers and the game menu's setting changes are logged as they happen.

`larp zip-logs` puts the newest logs (`LARP_LOG_DIR`, the launcher's `%LOCALAPPDATA%\larp-launcher\logs`, the
program's own `logs`; eight from each), the game's `settings.ini` and `crashes.log` (under `LARP_DATA_DIR`), the
launcher's `launcher.ini` and the `.ini` files beside larp.exe into one `larp-logs-<time>.zip` in the first logs
folder, with the Windows user name taken out of every `C:\Users\<name>` path (any case, either slash). UTF-16 logs
are read too. From cuddlyblanket/larp-frontier (`apps/larp/src/ziplogs.rs`).

The game itself is kept offline: it reaches nothing outside this PC, and its own crash reporter writes no dump and
uploads nothing (the log has `network: the title's request to <host> refused (offline)` once per host, and
`minidump not written (offline ...)` after a crash). Dumps from older versions (30 to 50 MB) can be deleted:
`<LARP_DATA_DIR>\7952987A\temp\00000000-0000-0000-0000-000000000000.dmp`, by default under `%LOCALAPPDATA%\larp\data`.
`LARP_TITLE_NETWORK=1` lets the game reach the network again, for testing only.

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
come from ZiZc3's patch (CREDITS.md), which carries no licence. `LARP_NO_LENS_FLARE` is our own, made
in the shaders instead; there is no aim/speed vignette switch.

## Sharpening and picture options

All off by default; with them off the picture is as before.

- `LARP_SHARPEN_MODE=nis|cas` (launcher: DLSS sharpener): which pass sharpens DLSS's picture, or with Upscaler off
  the game's own anti-aliasing's (1.3), at the `LARP_SHARPENING` strength. `nis` (default) is NVIDIA Image Scaling's sharpen-only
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
- `frame_pacing` (`LARP_FRAME_PACING`): `smooth` (the default since 1.3) or `cap`. `smooth` holds the game's quicker
  frames to about the time it lately takes: every 30 frames the time 60 of 100 of the last 120 took, never more than
  3 % over their median, and at every frame never more than 3 % over the median of the last 16 (a hitch or a burst
  of slow frames does not raise it; it falls with the frames at once). A line every 10 s says how many presents were
  held and for how long. It follows the presents the layer makes itself (no frame generation, Streamline's or
  Skodar's); with the layer's own frame generation (NGX, FSR, MVFG) only the cap holds, and smooth pacing starts
  again afterwards. `LARP_PACING_FIX=0` (only to compare) brings back the regulator up to 1.3: the 90th percentile
  of the last 120 (and 3 %, at most a fifth over the median), up at once, down a fifth a look, never slower than 20
  a second, and held at its last value under the layer's own frame generation; on a 1.3 playtest drive it held
  42 % of the 5 s windows above the game's own time and sat at 20 fps for 10 s after a change of the upscaler's mode.

Ported from cuddlyblanket/larp-frontier (70710131f, 9eda4bcbe, 3e28436d7, b5214a66d, c1a7ca039).

## Frame-rate cap above 60 (larp-frontier, 1.3)

`frame_rate` (settings.ini, F10, the launcher; `LARP_FRAME_RATE`, 30 to 300) takes 30, 40, 60, 72, 90, 100, 120, 144,
165, 180, 240 and 300. The title's own frame interval table stops at its display mode's refresh, so above 60 the
layer's frame clock runs at the cap itself (`crates/larp-gpu/src/frame.rs` `ask_frame_rate`; the log's
`frame interval: frame-rate cap changed` line). `frame_cap` above still holds the shown pictures under the refresh.
A `frame_rate` set in settings.ini (or by F10 or the launcher) wins over `LARP_FRAME_RATE`, which is used only while
the file says `default` (the start-up line `frame rate     the settings file's cap wins over ...` says so).

`sync_interval` left at `default` is 1, not the title's 2, where the screen has variable refresh (G-SYNC, FreeSync:
Windows offers presents with tearing allowed): the layer presents without waiting for the refresh there, so the
title's 2 only halved its own rate. A value chosen in settings.ini or F10 stays.

| Switch | What it does |
|---|---|
| `LARP_NO_TEARING=1` | Presents wait for the screen's refresh (no tearing, no variable refresh) and `sync_interval` at default stays the title's 2. Off by default. |
| `LARP_SWAP_BUFFERS=2..4` | At least this many swap-chain back buffers (a generator's own larger count stays), so a present of a generated picture need not wait for a free buffer. Unset by default; from larp-amd 4.6.1. A resize keeps the count the swap chain was made with. |

## Frame generation, DLAA, MFG Unlocker and mods

- **Native with the game's own anti-aliasing, frame generation and sharpening (1.3)**: Upscaler off is the game's
  own anti-aliasing (TAA, its temporal pass `CS_TAA2_Resolve`) at the **Render scale (upscaler off)** row's size
  (settings `scaling_mode`, F10 Upscaling page, the launcher's Upscaling page; `LARP_TAA_SCALE=1/1` or `1.0`): 100%
  (`1/1`) is native, the output's size anti-aliased by the game's TAA with no upscaling; the default is the game's
  own two thirds. Frame generation (DLSS's on RTX 40/50 or with the MFG Unlocker, FSR's elsewhere, MVFG) and Upscaler
  sharpening work with it: their inputs come from the game's TAA pass (its depth and motion vectors; its output is
  sharpened), as they come from DLSS's or FSR's dispatch otherwise (`crates/larp-gpu/src/gametaa.rs`). To play
  native + the game's TAA + frame generation: Upscaler **Off**, Render scale (upscaler off) **100% (native)**, Frame
  generation **2x** (or more), Sharpening as liked. Only the retail build's scene scale is known
  (`apps/larp/src/temporal_scale.rs`); a change in F10 is a frame reset. `LARP_GAME_TAA_VIEWS=output=<slot>/<entry>,
  vectors=<slot>/<entry>,depth=<slot>/<entry>` names the pass's views if the log's `game TAA:` line shows another
  pick is needed. Where the pass reads its output again in the next frame (its history), it is not sharpened (that
  would build up) and F10 says so.
- **DLSS frame generation** (`LARP_FRAME_GENERATION=2x|3x|4x`, `LARP_FRAME_GENERATOR=dlss`) is larp's own through
  NGX by default: `nvngx_dlssg.dll` in the dlss folder, no Streamline folder needed; larp shows and paces the
  frames. RTX 50 gives up to 4x; RTX 40 2x, up to 4x with the MFG Unlocker; RTX 20/30 2x with the MFG Unlocker
  (held to 2x whatever the unlocked model says); a count the card does not give is held to what it gives, said once
  in the log and on F10's line. Cards under 10 GB of their own memory are held to 2x by every generator (3x and 4x
  filled 8 GB cards until the driver reset them; `LARP_FG_SMALL_CARD_ANY=1` lifts it). RTX 20/30 cards without the
  unlocker and GTX cards get FSR frame generation instead (below, "What the card does not have"). `LARP_FG_BACKEND=streamline` uses NVIDIA Streamline instead (its files in `LARP_STREAMLINE_DIR` or a
  `streamline` folder beside larp.exe).
- **The interface out of generated frames**: where the game draws its HUD into the presented picture, the picture
  just before that draw is copied and given to DLSS-G (`DLSSG.HUDLess`) and FSR (`hudless`), so the HUD is not
  interpolated; `LARP_FG_HUDLESS=0` turns the copy off, and `LARP_FG_HUDLESS=auto` (for testing) leaves it off
  only while FSR frame generation runs.
- **MVFG** (`LARP_FRAME_GENERATOR=mvfg`, or 3; settings `frame_generator=mvfg`): larp's own frame generation from the
  game's motion vectors and depth, on any card, 2x to 4x; never the default.
- **DittoSR** (`LARP_UPSCALER=dittosr` or 4, `LARP_FRAME_GENERATOR=ditto` or 4): a second FidelityFX runtime, the
  player's `amd_fidelityfx_dx12.dll` of DittoSR in `dittosr\` beside larp.exe or `LARP_DITTOSR_PATH` (not shipped).
  Its frame generation (one frame, `frame_gen=1` in its `dittosr.ini`) is given the picture without the interface,
  and the interface is put back over its frames unmoved (MVFG's interface pass).
- **DLAA**: `LARP_UPSCALER_SCALE=1.0` (settings `upscaler_mode=dlaa`, the launcher's "DLAA (100%)"): DLSS at the
  output's size, preset K unless `LARP_DLSS_PRESET` names one (E on RTX 20/30 cards, below).
- **DLSS model by card**: RTX 40/50 cards run the transformer presets (M; K for DLAA). RTX 20 (Turing) and RTX 30
  (Ampere) cards, which have no FP8 paths for them, run the CNN preset E in every mode: NVIDIA's DLSS guide has it at
  0.98 ms against M's 5.05 ms on an RTX 3060 (performance mode, 2560x1440 output). The log says which and why.
  `LARP_DLSS_PRESET=M` (a letter or the number) picks one on any card. Ray Reconstruction keeps the driver's model
  (NVIDIA's guide has no lighter one for these cards).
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
  Kerosene's hook DLL gets the hook alone (it loads the `.asi` plugins beside it). Kerosene's menu key is F7.

## VISE: scripts, plugins and file mods

VISE (letilav0's script extender, MIT, github.com/letilav0/VISE) is a script extender and mod loader. It is
not part of larp and not in the package; larp starts it when it is installed:

- **Install / update:** the launcher's **VISE** button (Game page; it shows the installed version) downloads the
  newest release, checks it against the release's `SHA256SUMS.txt` and unpacks only VISE's own files into
  `bin\vise\` (`vise_core.dll`, `vise.ini`, `profiles\`, `plugins\`, `scripts\`, `mods\` notes, `licenses\`). It
  never runs anything from the download and leaves out VISE's `xinput1_4.dll`, installer and tools. On an update
  your `vise.ini`, scripts and `mods\` files are kept, and each plugin stays where you put it.
- **Folders** (all in `bin\vise\`): Luau scripts in `scripts\` (reloaded when you save them), C++ `.asi` plugins in
  `plugins\` (a plugin in `plugins\disabled\` is not loaded), loose-file and streaming overrides in `mods\` and
  `mods\stream\`, VISE's log in `vise.log`.
- **Menu:** F4 or Insert (with a pad: RB + D-pad Left) opens VISE's trainer menu in the game.
- **Keyboard and mouse:** VISE's own keyboard-and-mouse plugin (`vise-mnk.asi`) is put in `plugins\disabled\`, so
  larp's keyboard and mouse stay in charge. To use VISE's instead, move it up into `plugins\` (and turn larp's
  native keyboard and mouse off: the two would both drive the game).
- **On / off:** off by default (1.3). The launcher's **VISE mods** row (the VISE button turns it on), or
  `LARP_VISE=1`. The log says
  `VISE loaded (version …) from …`, or why not.
- larp starts VISE's core itself (its `vise_core_bootstrap`, as VISE's `xinput1_4.dll` proxy would). A proxy put
  beside larp.exe by hand still works and is left to start VISE from `bin\`; the launcher's Off also stops it
  (`VISE_DISABLE_BOOTSTRAP=1`).
- Without its proxy, VISE's menu cannot hold the pad's D-pad, A, B and X back from the game while it is open.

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

| Switch | What it does |
|---|---|
| `LARP_RR_HOLD=0` | On by default. Up to 30 frames in a row without guides or camera are evaluated by the running Ray Reconstruction feature on the last decoded guides and camera, so a one-frame gap makes no new feature (a 300 to 570 ms hitch and a history reset each time, #214); a longer gap switches to Super Resolution with a WARN line. The log says `runs on the last guides` (at most each 5 s). |
| `LARP_DLSS_KEEP=0` | On by default. Since 1.3.2 a kept feature is taken again only for exactly the render size it was made for (an upscaler mode changed in game makes a new one). The DLSS feature a context replaces (Super Resolution's or Ray Reconstruction's) is kept, one at most and none on cards under 10 GB, and taken again, its history reset, when the context asks for its kind and sizes again (`a feature kept from before taken again`). Costs that feature's video memory meanwhile; the kept one goes before any new feature is made. |
| `LARP_RR_GBUFFER_BY_SIZE=0` | On by default. The game binds, on some frames, a smaller set of render targets in its G-buffer's formats; the guides come from the newest G-buffer that covers the scene, not the last one bound (which put ray reconstruction off for that frame, #214). The first 8 other sizes are logged (`bound at another size`). |
| `LARP_RR_SPECULAR=0` | On by default (`0` or `off` turns it off). Hands ray reconstruction the reflections' specular hit distance (`DLSSD.SpecularHitDistance`), so it moves reflections by the reflected scene's motion and not the surface's (less smearing in reflections while the camera moves). Read from the texture the title's reflection trace (`RaytraceVBuffer_RayBinning_ShaderBinning_Mixed` `41d9434155880e8a`, `_WithFar` `6d7fe7745ab9c6d8`) writes at entry 18 of its view table (each traced pixel's hit t, -1 on a miss), converted by a small pass of ours to an R32F texture of the render size (misses: 65504, the sky value NGX asks for). Where the trace was not seen in the last frame, or its texture is not a float format, the parameter is null and ray reconstruction runs as without the switch; the log says which (`LARP_RR_SPECULAR:` lines). Specular motion vectors (`mvec`) are not made. |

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

Feeding ray reconstruction the reflections before the title's filters (the
raw signal routed into each skipped filter's output) is not done: which
table entry of each reflection filter above is its noisy input and which its
output is not known from what the layer sees (the title binds by view
table), and the trace before them runs binned (only some pixels traced per
frame), which ray reconstruction is not made for. What is known: the trace
(`41d9434155880e8a`, `6d7fe7745ab9c6d8`) writes three per-pixel textures at
entries 17, 18 and 19 of one table (a packed hit record, the hit t, packed
flags), the per-material shading reads its V-buffer, and the filters above
follow. A pass recording (`LARP_RECORD=<hash>` on a diagnostics build) of
each filter would show its inputs and outputs.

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
`LARP_AUDIO_REVERB_OVERLAP` (on; `=0` off) adds to each 1024-sample reverb
block the part of the block before's convolution that carries into it; off,
it is dropped as up to 1.2.4 (a jump at every block edge, heard as crackle).
The first DSP activation lines log where the response sits in each
partition's transform (`layout`, `late_share`).

Crackle when many sounds play at once (1.3; Dan's Nerr fork): the console
decodes Opus and computes the reverb on its audio hardware, beside the
title's processors; here they ran on the title's own audio thread (Dan
sampled it at 78 % of a processor, a third of it Opus and a seventh the
reverb, its passes late). Four switches, all off by default, for A/B (try
all four together first):
`LARP_APU_WORKERS=1` runs the audio decoder's commands (Opus decoding and
the sample-rate converter) on three threads of ours per connection, a
stream's in their order, the results in the order queued; a dequeue whose
command no thread has begun runs it itself, and one a thread is at waits
for it. `LARP_DSP_THREAD=1` computes the reverb's convolutions on a thread
of ours (the submission copies the input block; the ticket completes when
the output is written; a deactivation waits for the stream's blocks on
their way). `LARP_XMA_POOL=1` keeps XMA voices' sample buffers in a pool
made with the context array and decodes each frame into a buffer the voice
keeps, so the audio threads do not allocate (the samples are the same).
`LARP_XMA_RESCAN=1` takes a voice enabled during a decoding pass into that
pass instead of the next (a voice's first block sooner). With the first two
on, the minute line is followed by "audio decoder workers" (results there,
run by the dequeue, waited for) and "audio DSP thread" (submission to
completion, against a 21.3 ms block) lines; the minute line's Opus and DSP
times on the title's threads should drop.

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

From SomeRandomGame (1.3), on by default:
`LARP_LEVELS_AFTER_COPY` (`0` turns it off: textures flickered for a frame or two): the level a texture's read found
becomes its views' only when the drain sends the read's copy, a finer level only once that submission has finished on
the card (lists already sent read the heaps when they run); `LARP_SKIP_WATER_RESOLVE=1` (off by default since the 1.3 playtest's water reports): the water
reflections' temporal resolve `CS_TemporalResolve2_Water` (`9a33a94e28209a2f`) is skipped, whose translation drew
bright blue streaks along the shore lines. Off by default, an A/B: `LARP_DSTORAGE_PRIORITY=normal`: the DirectStorage
workers run at normal priority, not below the game's threads (distant textures may come in sooner; below normal, the
default, keeps the game's own threads ahead against stutter).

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

## Zoom/aim hitch (VODKA 0.6.2 ports, cand/vodka-f1)

From skuza-oss/vodka 0.6.2 (bc10254, GPL-3.0-or-later; credits in CREDITS.md), its fix for the hitch when zooming
in to aim (VODKA measured the median of the slowest frame per zoom from 62.8 to 45.1 ms; not measured here). None
changes the picture. Each is read once; `=0` gives the behaviour from before the port.

| Switch | What it does |
|---|---|
| `LARP_INFLATE_CACHE_MB` (on by RAM: 768 MB at 48 GB or more, 512 at 24, 192 at 15, off below; `=<MB>` sets it, at most 2048; `=0` off) | DirectStorage's plain zlib reads (from a file or memory, not BCPack: that has the store) of 4 KiB to 4 MiB keep their inflated bytes in memory, and the same read again (the same open file, offset and sizes, or memory whose bytes hash the same) is copied from there instead of being read and inflated: a zoom asks for the same pieces again and again. 16 shards, least lately used out first with a second chance for the ones asked again; no lock held while reading, inflating or copying. Same bytes in the destination as before (the pause menu fix applied to each copy); a source that does not read or inflate is run as before. Logged once: `dstorage: decoded zlib working set (LARP_INFLATE_CACHE_MB) mb=...`. `LARP_INFLATE_STATS=1` logs every 1,024 reads how many came from the set (`dstorage: zlib reuse`). |
| `LARP_MIP_VERSIONS` (on; `=0` as before) | A mip handle's texture exchanged (a zoom exchanges tens of thousands of them in a frame) is told to the staged views apart from the changes of buffer copies: its views of the handle are made again as before, but the buffer changes' count and log no longer move, so the draws keep their found buffer copies (before, every exchange dropped them and every recording thread bound its vertex and index buffers again) and the heap pass is not sent to look at every slot when the log of 4,096 changes overflows. A view of a handle being made while its handle is exchanged is caught by a per-handle version (16,384 stripes; two handles sharing one only make a view be made again). The drain also takes the registry's and the mips' locks once for all the handles it sent, not once each (larpcity #5698), and tells each changed handle once. The diagnostics line's changes count both. Logged once: `mip handles: exchanges kept out of the buffer changes' history (LARP_MIP_VERSIONS) on=...`. |

## Fixes from the earlier DILIH runtime (A/B, 1.3)

Ported from the runtime this project ran on before larp, each off by default behind its own switch (read once at
start); with a switch unset the old path runs as before. Turn one on for an A/B run, compare, then decide.

| Switch | What it does |
|---|---|
| `LARP_CRASH_GUARD=1` | Crash reports: a fault while a thread is already reporting one is said in one line (`while this thread reported a fault: not reported again`) and left to Windows; a first-chance report lists frame 0 and the stack words that point into a module (`?` lines) instead of unwinding (a fault inside ntdll's unwinder made the old report fault again, one report deeper each time, until the stack was gone); a first-chance report names the thread's exception before it. Unhandled-exception reports unwind as before. `crates/larp-loader/src/crash.rs` |
| `LARP_INPUT_HISTORY=<8..4096>` | Controller readings kept per device for the game's next/previous lookups (default 32: about 256 ms with sticks moving, 8 ms polls). A longer frame asks for readings already dropped (`REFERENCE_TOO_OLD` in the input stats) and loses presses; the earlier runtime kept 256. `modules/gameinput.rs` |
| `LARP_KEEP_AWAKE=1` | A power request (display and system) held for the whole run, so the screen does not dim or sleep during pad-only play (pad input is not user input to Windows). The log says `keep awake:`. `crates/larp-hle/src/keepawake.rs` |
| `LARP_HOST_LOAD_UNLOCKED=1` | A System32 library the game's imports need for the first time is loaded with the module cache's lock let go: loading takes Windows' loader lock, and a thread attach or TLS callback looking a function up under that lock deadlocked against it (a hang that cannot exit). `crates/larp-hle/src/host.rs` |
| `LARP_STAGE_PER_WRITER=1` | The prepared image is staged in `.<name>.<pid>.<n>.tmp`, not a shared `<name>.tmp`, so two starts preparing it at once cannot cut each other's bytes short; a failed rename removes the staging file (a start killed between write and rename leaves its own file). `crates/larp-loader/src/windows.rs` |
| `LARP_NET_CLEAR_RESULT=1` | A blocked address lookup (`getaddrinfo`, `GetAddrInfoW`, `GetAddrInfoExA/W`) writes null to the caller's result as Windows' failing lookups do, instead of leaving what the caller had there. `modules/net.rs` |
| `LARP_NAN_EXACT=1` | Translated `v_cmp_*_f32`/`_f16` leave no `fcmp` whose NaN case fast math could drop: ordered compares are the ordered `fcmp` and "no NaN" by the bits, unordered ones the ordered `fcmp` of their sense or "a NaN"; `o`/`u` are the bit tests. `emit/lower/nanexact.rs`; in the shader cache key |
| `LARP_CVT_SATURATE=1` | Translated `v_cvt_i32_f32`, `_u32_`, `_flr_i32_`, `_rpi_i32_` clamp into the integer range first (NaN 0, above the top the largest integer), so no conversion is out of range whatever the driver does. `emit/lower/nanexact.rs`; in the shader cache key |
| `LARP_RT_TMIN_BIAS=1` or `<relative>[,<metres>]` | Host ray queries' t min raised to at least `relative x max(abs(origin)) + metres` over the direction's length, never past t max (`1`: `1e-6,0.002`), after `LARP_RT_TMIN_CLAMP`; against acne on roofs and eaves. Unproven in a run. `emit/lower/tminbias.rs`; in the shader cache key |
| `LARP_AMBIENT_BAND=1` or `<least>,<most>` | The bounce light band (the earlier runtime's AO251 set, which the owner liked: `1` is `0.7,1.5`). Beside the title's traced diffuse light an estimate is made from the frame (the light visible surfaces send out, `CS_CacheScreenSpaceRadiance`, averaged in 64 x 36 cells and gathered at 160 x 90 points by depth); right after `CS_ScreenProbes_TemporalResolve` the traced light is held between `least` and `most` times it (blobs of shade lifted, leaked sparks cut, rooms not black). Sub-switches: `LARP_AMBIENT_SHARE` (the estimate's share, 0.8), `LARP_AMBIENT_CHROMA_SCRUB=1` (acid green, cyan and magenta of empty probes cleared first; on in the owner's set), `LARP_AMBIENT_BAND_VIEWS=light=1/22,depth=0/58,radiance=1/2` (where the images are in the programs' view tables, `slot/entry`; the defaults are the earlier runtime's places, confirmed by a larp log run on 2026-12-08: resolve `34fb51b8a0312e82` light 1/22 R32_UINT and depth 0/58, radiance program `e6d8226a6870f577` 1/2 R11G11B10 at half size). A view that is not what the band needs is said once in a WARN and that dispatch is left as the title wrote it. `crates/larp-gpu/src/ambient.rs` |
| `LARP_AMBIENT_BAND_LOG=1` | With or without the band: for the first three dispatches of each of the two programs, an `ambient band log:` line with the program's hash and every view its tables name (`slot/entry`, `uav` or `srv`, DXGI format number, size), to set `LARP_AMBIENT_BAND_VIEWS` from |
| `LARP_NAN_COUNT=1` | Translated programs count their colour exports and image stores of floats that hold a NaN, per program (two counters each in a buffer of ours at root UAV `u247 space1`, picked by two parts of the program's hash; a program's count is the smaller, so a shared counter does not blame the wrong program); every 5 s a `NaN count` line names the programs with the most NaN stores a frame (hash, stage and the name in its container) and the `LARP_NAN_SCRUB=` value for them. Slower while on (diagnostics). In the shader cache key. `emit/lower/nancount.rs`, `crates/larp-gpu/src/nancount.rs` |
| `LARP_NAN_SCRUB=<hash or name>[,...]` or `auto` | In the named programs (16 hex digits: a program's hash; else a part of its name; `auto`: `CS_ScreenSpaceBentConesCheckerboard` and `PS_Trail_Static_Geo`, the earlier runtime's two: about 16,800 NaNs a frame from the bent cones pass, dark smudges, and black specks from trail decals), a NaN is stopped where a float operation makes it: a multiply-add gives its addend, other NaN-making operations 0, an image store 0.5. Numbers and infinities are untouched. In the shader cache key. `emit/lower/nancount.rs` |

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
| `3` | as 1, and `PREFER_FAST_BUILD` on bottom levels built with `ALLOW_UPDATE` (PR #272; on the breaking list: ignored unless `LARP_DEV=1`) |
| `4` | `PREFER_FAST_BUILD` on every build (PR #272; on the breaking list: ignored unless `LARP_DEV=1`) |

The mode is logged once; the RT report line of a diagnostics build
(`--features diagnostics`, `LARP_LOG=info,larp_gpu::rt=debug`)
counts the builds it changed a frame.

## Ray-tracing tuning (PR #248 and #282, test switches, 1.3)

sov87's tuning of the game's reflection and global illumination (GI) settings, in PR #282's form (Ultra RT 2.0).
All off by default and not in the launcher; with none of them set larp places no hook and writes nothing. Each is
read at the start (the hooks are placed only then); `rt_clarity` can then be changed in F10. Every game address is
checked against the game's own value at its first reflection reset, and a group that differs is left alone with
a warning; F10's line says what is verified and how often the frame put clarity values back.

| Setting or switch | Default | What it does |
|---|---|---|
| `rt_clarity = crisp` (`LARP_RT_CLARITY=crisp`) | off | Reflection and GI denoisers: shorter history (min alpha 2x, blend alpha 0.15, ramp 3), a two-pass reflection filter, 1.5x reflection range, GI probe hysteresis 0.94, GI probe updates 1x12 (the game's 1x8). For DLSS and DLSS Ray Reconstruction alike. Put back at each frame where the game's time-of-day or weather put the game's own value back. |
| `rt_clarity = rr_passthrough` | off | As crisp but the game's reflection denoiser off (raw one-sample reflections into Ray Reconstruction). On the breaking list: off unless `LARP_DEV=1`. |
| `gi_high_plus = on` (`LARP_GI_HIGH_PLUS=1`) | off | GI High with two of Ultra's upgrades: screen-space reflection march 24 -> 32 steps, GI probe atlas 16 -> 32. High's roughness cutoff stays (PR #248's form raised it: bright 16 x 16 squares on glossy car paint). Only with GI at High. |
| `LARP_RT_Q3_NAN_GUARD=1` | off | For GI Ultra, which only a developer's run reaches (`LARP_DEV=1`): Ultra's five `[1, 1, 1, 1]` vectors made finite before the game divides by them (and their live copies); Ultra's reflections on the game's full-resolution path (upscale switch 0 while GI is Ultra, 1 below: no 8 x 8 dot grid); eight Ultra reflection and GI programs' indirect dispatches split (only while GI is Ultra); aliased reflection tile pointers cleared before the game frees them (no double free at a frame reset or exit). If that last hook cannot be placed the whole guard stays off. |
| `LARP_GI_ULTRA_PROBES=32\|16\|8` | off (Ultra's own 8 px) | GI Ultra's screen probe spacing apart from its full-resolution reflections: `32` High's GI cost, `16` four times High's probes, `8` Ultra's own (sixteen times; about 21 fps on an RTX 5090 at 4K). Turns on `LARP_RT_Q3_NAN_GUARD`. |

## Narrow ray-tracing barriers (A/B)

`LARP_RT_NARROW_BARRIERS=1` (off by default): the ray-tracing structure copies and the instance arrays wait on the
buffers they wrote alone (UAV barriers on those resources) instead of on every unordered-access write before them.
Less card idle inside the structure builds where other compute work is in flight. From CNF's larp 2026-12-07 by way
of cuddlyblanket/larp-frontier (bdbfdeb50; on by default there), `crates/larp-gpu/src/rt.rs` `uav_barrier_for`.
Since 1.3 (PR #272, sozialamt) the barrier after a call's builds is narrowed the same way: on what the builds wrote
alone (the scratch, the destinations, the positions pool, the post-build buffer).
The instance-table pass keeps the full barrier either way: the title's own compute writes to the instance buffer it
reads must land first (funk-larp 13fdf3c31).

## GIMZZY ports (dev switches, 1.2.3)

From GIMZZY's larp fork v3.0.0 (GPL-3.0-or-later). All off by default; each is read once and logged when set.

| Switch | What it does |
|---|---|
| `LARP_RT_STRUCT_CACHE=report\|verify\|1` | Bottom-level ray-tracing structures the title rehydrates (loads prebuilt) are keyed by their inputs (build flags, geometry descriptions, transforms, sampled vertex and index bytes; addresses left out). `1`: a rehydrate whose inputs were built before maps the kept structure instead of building it again on the card. `report`: counts what `1` would reuse; `verify`: also hashes the buffers in full and counts keys that matched different inputs (must be 0). A line per frame line. `LARP_RT_STRUCT_CACHE_MB` (default 64) bounds what is kept, `LARP_RT_STRUCT_CACHE_SECS` (default 30) ages entries out; with no room left the whole cache is let go first. |
| `LARP_SLFG_CAMERA`, `LARP_SLFG_DILATED`, `LARP_SLFG_JITTERED` (`0`/`1`) | DLSS frame generation's "camera motion included", "motion vectors dilated" and "motion vectors jittered" set by hand, for both backends (NGX and Streamline); unset: 1, 0 and the upscaler's own jitter flag, as before. For trying ghosting, smearing or dark flicker in generated frames without a rebuild. |
| `LARP_CARD_WAIT=report\|1` | The release build's endless waits for the card are timed (a line a minute when any were over 100 ms). `1`: waited in 1 s slices; a removed device ends the wait, and past `LARP_CARD_WAIT_BOUND_S` (default 30, 0 = none) the run ends with an error instead of hanging. |
| `LARP_INTERP_HIGH_HALF=0\|report\|1` | On (`1`) by default since 1.3; `0` for the old translation. 16-bit pixel interpolation (`v_interp_p2_f16`) written into the register half its op_sel names, with its clamp and output modifier (Darner's fix, see CREDITS.md: a packed f16 interpolant's high half was never written, so smoke, fire and vortices could draw as solid rectangles). `report`: counts only, a line every 20 s. Part of the shader cache key: the first run with it set translates every shader again. |
| `LARP_F16_NATIVE=1` | 16-bit float results narrowed by a shorter instruction sequence that gives the same bits as today's emulation for every input (tests prove it over every half and a sample of floats). Fewer shader instructions; no picture change. Part of the shader cache key. |
| `LARP_CARD_RESERVE_MB=<1-4096>` | The texture heaps' free-space reserve near the card memory target in MB, in place of a sixteenth of the budget. |

## Memory and stutter ports from GIMZZY V4.6 / V4.7 (cand/estabilidad)

From GIMZZY's larp fork V4.6 and V4.7 (git.gtahub.st/gimzzy/GimzzyLarp, GPL-3.0-or-later; credits in CREDITS.md).
None changes the picture. Each is read once; `=0` gives the behaviour from before the port.

| Switch | What it does |
|---|---|
| `LARP_PIPELINE_COMMIT_GUARD` (on; `=0` off) | While the title is held at its menu and the listed pipelines are made, pipeline workers past the first two wait before taking one while Windows has under 4 GiB of commit or under 2 GiB of physical memory free, until 6 and 3 GiB are free again or the hold ends (vodka #129 and #239, via GIMZZY). Against the memory peak of a first start after the translation changed. Logged when it first holds and when all workers go again (with the time held). |
| `LARP_MAKE_PANIC_GUARD` (on; `=0` off) | A panic while a pipeline worker makes a pipeline is caught: that pipeline is left out (as one the host refuses), whoever waits for it is woken and the worker goes on. Before, the worker's thread ended and a draw or the menu's hold waiting for that pipeline waited for good (GIMZZY V4.7, after Legend 9439cdb). |
| `LARP_DRIVER_CACHE_OPEN` (on; `=0` off) | Once, at the first graphics pipeline created from its blob before the world is in (the menu), the same pipeline is also compiled without its blob and dropped, so that NVIDIA's driver opens its own disk cache (`DXCache\*.nvph`) there and not at the first creation without a blob in play (GIMZZY measured a 2.2 s hold in play; 1.9 s at the menu instead). Never done in the world. Logged with its time. |
| `LARP_SMALL_BUFFERS_PLACED` (on; `=0` off) | Each command list's indirect-work budget on the card (256 bytes) is a piece of a heap that stays (`crate::heaps`) instead of a committed buffer of its own, whose creation now and then held the thread for tens of ms (GIMZZY V4.7, after Nerr 5.2 / koolaid). The words it reads are zeroed in the list before use, as before. |
| `LARP_DLSSG_VRAM_WARN_TAKEN` (on; `=0` off) | `slDLSSGSetOptions` returning `eWarnOutOfVRAM` (the card over its budget) is taken as done, as it is (a warning: the options were applied). Before, a full card had the options given again at every present (GIMZZY V4.6). |
| `LARP_GEOMETRY_CHUNK_MB=1\|2` (off: 4) | The geometry pool's large reserved buffers get their memory in chunks of 1 or 2 MiB instead of 4: less of the card's memory held beyond the pieces alive (Nerr: 537 MB held for 471 MB of pieces at 4 MiB), at the cost of more tile mappings on the graphics queue, which the copy queue waits for. GIMZZY V4.7 makes 1 MiB its default; here off until measured. |

## Pipeline and ray-tracing ports from larpcity v1.3.1 (cand/larpcity131)

From larpcity/larp `v1.3.1` and `v1.3.1-rc.4` (github.com/larpcity/larp, GPL-3.0-or-later; credits in CREDITS.md).
None changes the translation or the picture. Each is read once; `=0` gives the behaviour from before the port.

| Switch | What it does |
|---|---|
| `LARP_PIPELINE_SHADER_ONCE` (on; `=0` off) | The pipeline workers take the queued pipelines out of order, up to 256 places past the front, so that none starts a pipeline whose new shader another worker is compiling for the first time (the driver compiles a shader at the first pipeline it comes with; two at once compile it twice). With none to pass to, the front one as before. Only the order changes, never which pipelines are made (larpcity #4434: -14 % CPU in a cold world load). Totals in the line `queued ones taken out of order` when the workers run out. |
| `LARP_RT_COUNTS_VRAM` (on; `=0` off) | Outside diagnostics builds, the ray-tracing counts buffer (`u252`: the instance misses of our instance pass, and the counters of any replacement that still counts) is a buffer in the card's memory instead of a CPU-mapped one in system memory, where each atomic crosses PCIe (larpcity #2335: a counting RT replacement 4.15 ms to 0.19 ms). Nothing reads it there; diagnostics builds keep the mapped one they read. Logged once at ray tracing's set-up. |

## This fork's defaults for 1.4.1's translation (noche141, 13-dic-2026)

`larp` sets `LARP_VODKA_SHADERS`, `LARP_MESH_EXACT` and `LARP_VODKA_PASSES` to `0` where the environment leaves them
unset (`larp_core::sense::FORK_OFF`, at the start of every command, so a `precompile` and a run key the shader cache
alike), one log line each; a value set wins (`=1` runs it). Measured on an RTX 5080 at 4K DLSS Quality, two rounds
each: `LARP_VODKA_PASSES` alone +0.3 %; with `LARP_MESH_EXACT` the clean-up passes were +2.7 %; `LARP_VODKA_SHADERS`
-0.8 % (rounds disagree). With all three at `0` (and `LARP_FAST_FP=0 LARP_SHADER_D2=0`) every translation is the same,
byte for byte, as before the ports.

`LARP_FAST_FP` and `LARP_SHADER_D2` were on that list until 14-dic-2026 and are now on by default, as in 1.4.1
(`=0` turns each off): played with both on since x3d-8 and measured there, -1.8 ms and -0.7 ms a frame. `LARP_FAST_FP`
changes the picture's last bits by design (see below).

## VODKA's translation (dilih-stable 1.4.1 ports, cand/n141b)

From dilih-stable 1.4.1 (github.com/RicerBoy/DropItLikeItsHot, tag `v1.4.1`, e8a552a), which ported them from
skuza-oss/vodka 0.6.1 (a3afc7a, GPL-3.0-or-later). Each is on by default, as in 1.4.1, and `=0` (or `off`) turns it
off; with every one at `0` the translation is byte for byte this fork's of before (the book test,
`the_book_validates_with_the_levers` with `LARP_BOOK_DIGESTS=<file>`, writes each program's digest to compare). The translation switches are part of the
shader cache's key: turning one on or off translates every shader again.

- `LARP_VODKA_PASSES` (on; `=0` off): eleven more clean-up passes of the translator, ported from vodka by 1.4.1
  (`crates/larp-shader/src/emit/bitcode/opt/vodka.rs`, `vodka/lanes.rs`, `vodka/scan.rs`): a first-lane loop whose
  payload the loop does not make, reads of consecutive dwords as one, a lookup loop shared out over the lanes (compute
  programs of waves of 32), heap handles made once above the blocks that make them, first-lane reads of values every
  lane holds alike, raw reads of the dwords used only, branches and jumps through empty blocks, small two-armed
  branches as selects, blocks reached by one jump joined, selects of selects, barriers in a row. Each is exact (1.4.1
  checks each against an interpreter over random programs). Pass bits 8192 to 8388608 (`1 << 13` to `1 << 23`; in
  1.4.1 they are `1 << 12` to `1 << 22`, moved by one here because 2048 and 4096 are `LARP_TABLE_HOIST`'s); added to
  whatever `LARP_SHADER_OPT` gives.
- `LARP_MESH_EXACT` (on; `=0` off): mesh programs give the host their own vertex and primitive counts (the console's
  allocation request `s_sendmsg` 9, clamped to the declared maxima) instead of the declared maxima, where the counts
  are made in the block before the request's branch and every lane runs it once before any output; a lane at or past
  a count writes no vertex or primitive, and a primitive naming a vertex at or past the vertex count is culled
  (`crates/larp-shader/src/emit/meshexact.rs`). Other mesh programs keep the maxima. A mesh program that takes its own
  counts calls `setMeshOutputCounts` outside the entry block with counts that are no constants, so
  `LARP_MESH_FOLD`'s fold to one wave of 32 leaves it as it is.
- `LARP_FAST_FP` (on; `=0` off): vodka's fast float lowering (its `FAST_FP` and `FAST_MUL_LEGACY`;
  `crates/larp-shader/src/emit/bitcode/fastfp.rs`, the forms in `lower.rs`). LLVM `fast` on 32-bit float adds,
  subtractions, products and quotients, except in what position, depth, render-target or viewport index, clip and cull
  outputs are computed from, what a NaN or infinity test reads, quotients, and arithmetic on a value that may be an
  infinity; 16-bit narrowings as one `f32tof16` (rounded as the card likes: toward zero on NVIDIA); float `max`/`min`
  without the two-zeros test; `med3` as a clamp by two finite constants or a median without the NaN rule; sine and
  cosine of turns without the exact zero at a half or quarter turn; a legacy multiply as a plain product where the
  program tests no float class and neither factor comes from a quotient, `log2`, `exp2`, `rsqrt` or an infinite
  constant (vodka's water foam fix). Takes the place of `LARP_MINMAX_NONZERO`, `LARP_F16_NATIVE`,
  `LARP_LEGACY_NEUTRAL` and `LARP_LEGACY_MUL` at those sites. **Changes the picture** wherever a NaN, an infinity,
  the sign of a zero or a last bit matters: check water foam, skin, shadows and the sky against `=0`.
- `LARP_VODKA_SHADERS` (on; `=0` off): the replacement folder's `<hash>.compute.vodka.dxil` files are read: VODKA's
  own compute replacements as 1.4.1 ships them (nine: the screen-space GI probes `2dc364df5d3278b8` and their
  subsurface/translucent tiles `940c2635dc1312f4`, the temporal GI resolve `34fb51b8a0312e82`, the cloud density
  field `0908c3a85098c08c`, a fluid projection step `a25ed0e3d4d521ba`, the material masks `f0c91b4d2578f5bf`, the
  water's tile lists `1aa247ed3653b616`, a radix sort `b1317a69b11072be`, the raster classification counts
  `eae3498e6553afa8`). The files are not in the repository (`docs/asset-policy.md`): they come with 1.4.1's package.
  Unlike 1.4.1, a `.vodka` file only stands for a program the folder has no replacement of ours for: ours of
  `2dc364df` and `940c2635` are kept (the log says `VODKA's left out, ours for the program kept`). The material masks
  and the subsurface tiles leave out material branches their author found unused (material ids 11/24/25 and 21/22/29):
  **may change the picture**; check those surfaces against `=0`.

## Safe settings

The game never runs on a setting known to break it, or on one that makes no sense (owner, 2026-12-07),
whatever `settings.ini`, the F10 menu, the launcher, the game's own graphics menu, a `LARP_*` variable or
a `larp run` option asks. The nearest safe or sensible value runs instead and the log says so once:
`settings: <key> <asked> is not allowed (breaks <what>); using <safe>` or
`settings: <key> <asked> makes no sense (<why>); using <value>`. A setting never stops the game from starting.

**Known to break the game** (held at every entry point):

| Setting or switch | Bad value | What it breaks | Evidence | Now |
|---|---|---|---|---|
| `LARP_AMD_GLASS_PREPASS` | `1` | AMD cards: amdxc64 crashes compiling the breakable-glass prepass | c4d9f9c4f | ignored unless `LARP_DEV=1` |
| `LARP_NO_SCREEN_GRADIENT` (the launcher's Screen gradient Off) | `1` | the sky: blocks around the sun for some players | #203 | ignored unless `LARP_DEV=1`; the launcher row is held On |
| `LARP_RT_FAST_TRACE` | `3`, `4` | reflections: PREFER_FAST_BUILD on bottom levels gives possibly blocky reflections | BLAS FAST_BUILD, run AO177 | ignored unless `LARP_DEV=1` |
| `rt_clarity` (`LARP_RT_CLARITY`) | `rr_passthrough` | reflections: the game's reflection denoiser off feeds raw one-sample noise into Ray Reconstruction and frame generation (grain, smearing in motion) | PR #282 (sov87) | off unless `LARP_DEV=1` |

`LARP_NVIDIA_SHADOW_REPLACE=1` (off; the hand-written replacement of `CS_ShadowRenderTiledCascades`, 191ecaed66eea3b1,
in place of its translation) left this list on 14-dic-2026 and takes effect without `LARP_DEV=1`: about -2.7 % frame
time on an RTX 5080. With soft or lamp shadows above Low it can give 16 x 16 shadow blocks (#180), and NVIDIA 616.x
drivers ran out of memory compiling it (6049d96b2, gamingwithhomie/larp #249). The log says
`shader replaced hash="191ecaed66eea3b1"` when it is in.

**For developers:** `LARP_DEV=1` (the launcher: `DEV=1` in Advanced → Further switches) turns every guard off,
for testing a fix; not for normal play. The switches above take effect, and F10 shows every row, the experimental
ones too. The log says
`LARP_DEV=1: every settings guard is off (developer override)` at the start and
`LARP_DEV=1: <key>=<value> allowed (normally refused: breaks <what>)` once for each value or switch it let
through; F10's header shows `(dev mode: settings unlocked)` after the version, and F10 shows every row (a
player's run hides the ones it cannot change: see The F10 menu). Without `LARP_DEV=1` the switches above are taken out of the environment at the
start, so nothing reads them. (The "makes no sense" fixes, such as DLSS on a card without it or a value
that is not a choice, stay on.)

**Console defaults** (1.3): the ray-tracing and shadow settings once held here (`global_illumination_quality`,
`bvh_quality`, `rt_directional_shadows`, `rt_local_shadows`, `rt_lod_light_shadows`, `rt_dynamic_shadows`,
`shadow_soft_shadows`) take any value of the game's list, in `settings.ini`, F10 and the launcher. Left at `default`
the game's own for the console chosen runs (`--console series-s|series-x`), but for larp's own defaults: soft shadows
Low (the consoles' High shows the #180 blocks) and the ray-tracing structures Low (Series X's High costs card time;
every bench and the 1.3 numbers ran at Low). F10 marks a value that is neither larp's default nor Series S's or
Series X's beside it: `non-console`, or the known issue (`#244` lamp shadows above Low, `#180` soft shadows above
Low, `PR #248` global illumination Ultra, `known issue` sun shadows above Low: hair casts no shadow in the sun); the
row's description says it in words. Picking such a value asks first, in F10 (A applies, B keeps the old value; once
a setting a session, again for another known issue) and in the launcher (OK or Cancel, Cancel the default);
settings.ini asks nothing. At the start the log names larp's defaults put in and every marked value:
`settings       console defaults of Xbox Series X; larp's defaults: bvh_quality=low, shadow_soft_shadows=low; values
neither console runs: rt_local_shadows=medium (known issue #244: black 16 x 16 blocks in lamp shadows)` (or `none`).
The table is `larp_game::settings::CONSOLE_DEFAULTS` (the launcher's copy, `launcher/RenderMarks.cs`, is tested
against it); a run whose game gives another value than its console's warns once.

| Setting | Series S | Series X | larp default | Known issue |
|---|---|---|---|---|
| `global_illumination_quality` | Medium | Medium | the console's | Ultra: 8 x 8 grid on cars and glass (PR #248) |
| `bvh_quality` | Low | High | **Low** | |
| `rt_directional_shadows` | Low | Low | the console's | above Low: hair casts no shadow in the sun |
| `rt_local_shadows` | Low | Low | the console's | above Low: black 16 x 16 blocks in lamp shadows (#244) |
| `rt_lod_light_shadows` | off | off | the console's | |
| `rt_dynamic_shadows` | on | on | the console's | |
| `shadow_soft_shadows` | High | High | **Low** | above Low: 16 x 16 shadow blocks (#180) |

**Values that make no sense:**
- A `settings.ini` value that is not one of the option's (a typo, a number not listed, garbage) runs as default.
- `LARP_UPSCALER_SCALE` and `LARP_TAA_SCALE` (0.33 to 1), `LARP_FRAME_RATE` (30 to 300), `LARP_SHARPENING` (0 to 1) and
  `LARP_EXPOSURE` (-2 to 2) are held to their range; no number, or zero or less for a scale or a rate, is not used.
- `larp run --card-budget` / `--stream-budget`: 0 is none (the default), under 1536 MB is raised to 1536 MB
  (the least the title's streaming takes, larpcity/larp #2136); a card budget above what the system gives the game
  on the card is the system's; a stream budget above the card's own memory is the card's.

**Settings that contradict each other** (larp.exe and the launcher alike):
- Frame generation with the upscaler off runs (1.3): the game's own anti-aliasing gives it its inputs.
- Ray Reconstruction with another upscaler than DLSS: off (the launcher's row).
- A frame generator chosen with frame generation off, an upscaler quality with the upscaler off, a render scale
  (upscaler off) with DLSS or FSR: kept, said once or greyed out in F10 (they change nothing).

**What the card does not have:**
- DLSS or DLSS Ray Reconstruction on a card without them (AMD, Intel, GeForce GTX): FSR.
- DLSS or Skodar frame generation on a card that is not NVIDIA's: the automatic generator (FSR, or MVFG as
  chosen).
- **Every NVIDIA card gets frame generation:** DLSS frame generation (larp's own) runs where NGX says it is there:
  RTX 40/50 cards, and RTX 20/30 cards with the MFG Unlocker loaded (then at most 2x). Skodar runs where Streamline
  takes the card (RTX 40/50; it refuses RTX 20/30 with the unlocker too, #247). DLSS or Skodar chosen where it is not
  there gives the Automatic generator's (DLSS where NGX offers it, else FSR), with one log line (`frame generation:
  Skodar is not there on this card (...); DLSS generates in its place`). On an RTX 20/30 card without the unlocker
  DLSS (and Ray Reconstruction) still upscales and FSR generates the frames; on a GeForce GTX card FSR upscales and
  generates. Where NGX does not answer larp goes by the card's PCI device id (RTX: Turing TU10x and later, without
  the GTX 16 / MX chips TU116 and TU117; RTX 40/50: 0x2680-0x2FFF). F10 offers DLSS where NGX says it is there,
  Skodar where Streamline took the card or it is an RTX 40/50 one, and RTX 40: DLSS 3x and 4x on RTX 40 cards alone.
  The launcher keeps the generator chosen on any RTX card and says in the list, by the card's name and the MFG
  Unlocker's DLL, what it gives there ("needs the MFG Unlocker on this card"); `LARP_PRETEND_GPU=pascal` tries the
  GTX path on a newer card.
- Reflex on a card without it: off. HDR with Windows' display in SDR: SDR. `LARP_VRS=1` without variable rate
  shading tier 2: off. `LARP_RT_POSITION_FETCH=1` where the runtime, shader model or RT tier lacks it: off.
- The F10 menu does not offer what the card cannot run; the launcher puts such rows right before Play and says what
  it changed.

## Memory and the submit path (1.2)

- `LARP_PLACED_PADDING=0`: keep the unused padding words of the title's placed texture views (before 1.2).
  By default they are cleared, so views that differ only there share one shape; otherwise the 4M shape
  numbers ran out after 15-30 minutes and every later view became a table entry (memory grew, frames and
  audio stalled).
- `LARP_PLACED_REMAKE=0`: make a placed texture view's slot only when its record changed (before 1.3). By
  default the game's create always makes it, so a texture placed where one of the same shape was shows itself,
  not the old one or black squares.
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
- `LARP_OPEN_SEND_ONCE=1` (off): a buffer object that lists used while the game still held it open for writing
  goes up once per submission instead of once per list, and not at all when the game closed it since (its close
  sent it already). The "whole-buffer uploads a frame" line (every 5 s) shows the bytes saved. Not measured yet.
- `LARP_SUBMIT_SPLIT=<N>` (off): the title's lists of one submission go to the card N at a time (measured:
  0.3-0.6 ms less card idle, a few more long frames).
- `LARP_SEND_AS_PREPARED=1|report` (off): as `LARP_SUBMIT_SPLIT`, but cut only where the earlier groups are
  closed against the later ones (no later step writes what an earlier list reads, or reads what it writes), in
  up to `LARP_SEND_AS_PREPARED_PARTS` groups (2-8, default 3) by weight; `report` plans and times the cuts
  without changing anything. A line every 5 s; its `must be zero` counters must stay 0. Takes the place of
  `LARP_SUBMIT_SPLIT` when on.
- `LARP_UPSCALER_RESET_MS=<ms>` (off by default; at least 100): the upscaler's history (DLSS and FSR) is reset every
  `<ms>` milliseconds, a player's water fix: artifacts building up over water clear at each reset, but the whole world
  flickers at each one. `LARP_WATER_MASK` takes its place.
- `LARP_WATER_MASK=0` (on by default): DLSS no longer gets the game's reactive mask. On, DLSS (and Ray Reconstruction) is
  handed the mask the game makes for its upscaler, where the picture must not lean on its history (water and other
  transparent or moving surfaces), as `DLSS.Input.Bias.Current.Color.Mask`: per pixel, against the blue outline that
  built up along everything in front of water (#270). FSR always got it. The masks the game names are logged once
  (`upscaler: the masks the title's first dispatch names`).
- `upscaler_auto_exposure = off|on` (settings.ini, F10's Upscaling page, the launcher's Upscaling page: Upscaler auto
  exposure; `LARP_UPSCALER_AUTO_EXPOSURE=1|0`, which wins over the file; off by default since 1.3, a setting since
  RC4.1): on, DLSS, Ray Reconstruction and FSR find the exposure themselves where the title asks, as before 1.3. Off,
  they use the title's exposure (texture, or its pre-exposure): the upscaler's own auto exposure made the picture dim
  and brighten at night. Read once, at the upscaler's first frame: a change is taken at the next start
  (`crates/larp-gpu/src/dlss.rs` `upscaler_auto_exposure`). `LARP_FSR_AUTO_EXPOSURE=0/1` still decides FSR on its own.
- `LARP_SUBMIT_AHEAD=0` (on by default since the 1.3 playtest; `=0` turns it off): the title's queue calls (`ExecuteCommandLists`, and a queue's `Signal`
  and `Wait` made while calls are still to run) run in their order on a thread of the layer's own
  (`larp-submit-ahead`); the title's `ExecuteCommandLists` returns once its lists' host sides are taken (about 8-9 ms
  a frame of preparing submissions leaves the title's thread). The title's thread waits for the calls made so far at
  its present, a queue's last release or suspend, and a blocking fence wait with no event. Not with
  `LARP_GPU_TIMING=1` or `LARP_SEND_AS_PREPARED=1`. A line every 5 s (`submit ahead (LARP_SUBMIT_AHEAD) ...`): the
  title's time taking the lists, its waits by place, the thread's time and how long a call waited for it. Watch for
  flicker or stale objects (what a submission reads of the game's memory is read a little after its call).
  `LARP_SUBMIT_AHEAD_MERGE=1` (with it): calls on one queue still waiting for the thread, one right behind the
  other with nothing between and no list cut at a wait, go to the card as one submission (at most 64 lists).
  With `LARP_CARD_TIMES=1` a line every 5 s says the card's idle between lists by part (`card idle between lists
  ...`): before the title's call, while the layer prepares it, inside a submission, sent and not begun.
- `LARP_SCOPED_COPY_BARRIER=1` (off): the waits before and after buffer copies on the card name the buffer
  stages (shading, copy, index input, indirect arguments, UAV clears, ray tracing) instead of everything, so
  render target and depth work is not drained. Texture copies keep the full wait.
- `LARP_BARRIER_DEDUP=1` (off): repeated global barriers of one title barrier call recorded once.
- `LARP_DENORMALS=flush` (off): title threads and the XMA decoder run with denormal floats flushed to zero
  (MXCSR FTZ and DAZ), as on the console.
- `LARP_HEAPFEED_SHARDS=<n>` (off; 2-16; 1.2.4): the fed graphics heap's announcements (the title's cache
  write-backs and draw records) queue their copies under n locks, one per 64 KiB stripe of the heap (stripe number
  modulo n), instead of one lock every title thread waits for (about 10 ms of CPU a frame waiting in a 60 s sample at
  the bench spot). The copies of any one byte keep their order, so the card buffer ends the same; a large announcement
  is cut at stripe edges into more copies. Not with `LARP_HEAP_CHECK=1`.
- `LARP_INFLATE=fast` (off; 1.2.4): DirectStorage's zlib streams inflated by libdeflate in one call into the
  destination, instead of zlib-rs (about 7 ms of CPU a frame on the dstorage threads at the bench spot). Same bytes, and
  the same failure for a damaged, short or too large stream.
- `LARP_BIND_FAST=1` (off; 1.2.4): a bind that goes back to a pipeline its list already had skips telling the list the
  pipeline's name and keeping it and its root signature again (each was a lock and a search, at every change of
  pipeline). What the list ends up with is the same.
- `LARP_OWNED_LOCKFREE=1` (off; 1.3): the checks whether title memory is the card's (alias pools, taken buffers),
  asked on draws, copies and reads, answer the common cases from a seqlock'd count and bounding box with no lock
  (DelusionFix 470320b4d, DelusionalWizard).
- `LARP_HEAP_RANGES_LOCKFREE=1` (off; 1.3): the write-combined, GPU-coherent and committed heap range checks read
  their ranges with no lock (DelusionFix 72d090b27).
- `LARP_KEPT_LIST_SWEEP=1` (off; 1.3): the descriptor stage's kept-view sweep walks a list of the entries that hold a
  view instead of every entry of every page (GIMZZY).
- `LARP_FILES_BUFFERED=1` (off; 1.3): the title's opens for reading (`CreateFileW`, `CreateFileA`, `CreateFile2`;
  read access, no write access) lose `FILE_FLAG_NO_BUFFERING` and gain `FILE_FLAG_SEQUENTIAL_SCAN` (unless
  `FILE_FLAG_RANDOM_ACCESS`), so their reads go through the file cache. DirectStorage's opens keep their flags. The
  first uncached read open is logged either way (`files: the title opens files for reading with
  FILE_FLAG_NO_BUFFERING`); no such line means the switch changes nothing (larp-frontier RC6, from GIMZZY larp V4).
- `LARP_CLIP_ONCE` (on by default; `0` as 1.2.4; 1.3): mouse look's cursor clip, set at every input poll, is compared with Windows' clip
  first and set only when it differs (larp-frontier RC6). Saves a win32k call per poll; too small to show in fps.
- `LARP_HITCH_MS=<ms>` (default 50, a long frame; `0` off; 1.3): a gap of that long with no picture shown is said in
  the log (`hitch: no present for this long ...`, with `ms`, `frame`, `hitch`) with what the layer noted meanwhile:
  pipeline waits of 20 ms or more, DLSS / Ray Reconstruction / frame generation features made, a DLSS feature reused,
  the title's upscaler context remade (larp-frontier RC1). With no hitch a present costs one compare. At most 5
  such lines a second; the rest of that second are one line when it ends (`hitch: ... and N more over 50 ms in the
  last 1 s, longest M ms`, with `folded`, `longest_ms`).
- `LARP_COPY_MEMO=1` (off; from gamingwithhomie/larp v1.2.0, #1291): each command list remembers its last 64
  shadow-copy lookups while it binds, cleared at list close or reset, a new stage sequence or a new frame. It is
  a descriptor-path lookup cache and does not touch `LARP_COPY_SCATTER`'s copies; the two can be on together.
  Not measured here.
- `LARP_FED_LEAD=0` (on by default; 1.3): the fed graphics heap's copy lies 15 lines of 64 KiB into its host heap, so
- `LARP_PLANE_FILTER=0` (on by default; 1.3): a present plane larger than the window's picture (the 4K interface
  plane at 1440p, 1.5 texels a pixel) is averaged over each pixel's footprint with four bilinear taps, not sampled
  with one (`planes` `fetch`). 2:1 (1080p) and 1:1 draw as before. `0`: one tap, as in 1.2.4.
- `LARP_FED_LEAD=0` (on by default; 1.3): the fed graphics heap's copy lies 15 lines of 64 KiB into its host heap, so
  a typed buffer view in its first lines that is not on an element is made on a buffer placed before the copy instead
  of being left null (`crate::fedlead`; NoneNameDev/SomeRandomGame). `0`: the copy at the heap's start, as before.
- `LARP_SUBMIT_LEAN=1` (off; 1.3): `card_before` finds each copy's declared ranges by a map instead of a search of
  those gathered so far (one per range). Same ranges, same order (SomeRandomGame).
- `LARP_HEAPFEED_COALESCE=1` (off; 1.3): a fed heap upload that follows the last one queued in both the card buffer
  and its upload arena grows that copy instead of cutting a piece and queuing a copy of its own, and an announcement
  that meets none of the card's own ranges takes no vector (fewer `CopyBufferRegion` calls; SomeRandomGame). Not with
  `LARP_HEAPFEED_SHARDS`, whose lanes queue their own.
- `LARP_PICKS_SAME=1` (off; 1.3): the pass over buffer views picked by index leaves a slot whose entry, watched range
  and copy span came out as before in place instead of taking it out of its maps and putting it back (SomeRandomGame).
- `LARP_WATCH_INDEX=1` (off; 1.3): the same pass finds the slots whose watched range of title memory a copy change
  since the last pass meets in an index of the ranges kept in order by where they begin (the few over 1 MiB are still
  asked each), instead of asking all of them (some 70,000 to 85,000 ranges for about twenty changes a pass). The same
  slots are looked at again; only the finding is faster. The pass's first look, and one after more changes or releases
  than their logs keep, still takes every slot. Works with `LARP_VIEW_PASS_AHEAD` (the pass ahead is the same pass)
  and `LARP_PICKS_SAME`. Log at start: `perf: watched ranges of the heap buffer pass looked up in an index`. CPU only:
  the pass's thread (Dan measured the pass 12.0 to 7.6 ms a frame in a drive benchmark).
- `LARP_DXIL_OPT=1` (off; 1.3): two more clean-up passes of the translator, pass bits 256 (arithmetic made only of
  values from outside a loop moved to the block that enters it; no memory read and no division moves) and 512 (`x-x`,
  `x^x`, constants of the same operation in a row, a select tested again). Part of the shader cache's key: turning it
  on translates every shader again (SomeRandomGame f15bdec).
- `LARP_TABLE_HOIST` (on; this fork's own, 11-dec-2026; `=0` off, `=2` the cautious form): a clean-up pass of the
  translator (pass bit 2048): the reads of the host's own tables (a view table's list of slots `t252`, the views'
  shifts `t253` and strides `t255`) at the same place, made the same way in sibling blocks (each guarded access of the
  console code has its own block, so the same descriptor's list word was read again in each), are made once at the
  end of the lowest block above them all, with the arithmetic that makes their place; the others take that one.
  Exact: the host does not change those tables while a program runs and the place is the same value on every path.
  A read so moved may run on a path where it did not (the list's view bounds it, the shifts and strides are read at a
  slot clamped below their length). In the 14 measured programs (the atlas's 7 most expensive translated ones and the
  8 pixel programs of the driver harness) the table reads go from 1,036 to 497 (none read twice) and the driver's code (RTX 5080,
  `GetCachedBlob`) from 1,812,944 to 1,794,944 bytes (-1.0 %; one program +2.7 %). `=2` (pass bit 4096 as well) moves
  a read only where every path on meets one of them (no path runs a read it did not): 1,036 to 984. Part of the
  shader cache's key: changing it translates every shader again.
- `LARP_SHADER_D2` (on; from dilih-stable 1.4.1, the Atlas package's C47/C64/C65B after VIKit; `=0` off): five more
  clean-up passes over the translated DXIL (`crates/larp-shader/src/emit/bitcode/d2.rs`), after this fork's own
  (`LARP_TABLE_HOIST`, loop hoisting) and before dead code goes: group barriers a compute or mesh program does not need
  left out or narrowed (a single-wave group's sync kept as a fence of group shared memory, which DXIL needs), LDS
  bounds checks a proven index range makes true left out, wave operations on wave-uniform values folded (a first-lane
  read a heap handle's index is made of is kept: it tells the driver the index is uniform), descriptor and address work
  hoisted out of loops (capped for occupancy) and adjacent scalar SRV loads merged, adjacent memory fences coalesced.
  Meant exact. Part of the shader cache's key: turning it on or off translates every shader again. With `=0` the
  translation is the one before it, byte for byte. Its `pass_guard_in_heap_shifts` is not wired (as in 1.4.1).
  `LARP_SHADER_D2_PASSES=<names>` (this fork's; unset: all five) runs only the passes named, comma-separated:
  `barrier`, `ldsrange`, `wavesplit`, `deschoist`, `memfence` (to tell which one a wrong picture comes from); also
  part of the key.
- `LARP_CONSTANTS_CACHED` (on; this fork's own, 11-dec-2026, after larpcity #3458 by egemego; `=0` off): a table's
  constant view that a program reads only at offsets fixed in its code (below 64 KiB less 256 bytes), from one fixed
  place in its table, is read through a root constant buffer view of its own (`b128` to `b143`, space 1;
  `cbufferLoadLegacy`, the card's constant path) instead of raw bytes through the lists (the list's word `t252`, the
  view's descriptor from the heap, then the bytes: two dependent reads in front of each, and no constant cache). The
  host binds the view at the constants' address taken down to 256 bytes (a constant buffer view's alignment) and
  gives the shader their skew in rows of 16 bytes in a user-data dword (8 views a dword). Bounded: the host makes the
  bytes up to the end the shader reads read as through the raw view the lists name: in place where that view shows
  them all (the heap view, a buffer on 256 bytes with room), else a copy with zeros after what that view shows (#3458
  as opened read neighbours or garbage there; this reads nothing a view of today's does not). A null view, an entry
  with no constant view and a table outside the bound heap read a buffer of zeros (the null slot the lists name);
  a table nothing described drops the draw, as the lists do. Reads at offsets the code computes, by lane or through a
  chosen descriptor stay on the lists, which the host still writes for every entry. Each stage keeps within its share
  of the root signature's 64 dwords (32 a graphics stage, 64 compute; each view takes 2 and its skew's share); a
  pipeline whose stages still pass 64 is made with every stage read through the lists, and so are a replacement's
  bindings and the quad mask variant. In the 21 measured pixel and compute programs (the atlas's most expensive and
  the 8 pixel programs of the driver harness) 1,552 of 6,227 raw reads go (1,379 to the constant path) and the
  driver's code (RTX 5080, `GetCachedBlob`) is 5.6 % smaller, 8.8 % weighted by the programs' ms (`8bbcbda6` -16 %,
  `be6ce5d8` -9 %). Part of the shader cache's key: changing it translates every shader again.
- `LARP_SWEEP_BEHIND=1` (off; 1.3): with the present sent ahead, the sweep of idle host copies runs with flights in
  the air instead of settling every flight every 5 s for it (a long frame each time). What it lets go of is named by
  no list or slot and is retired behind the running submissions (SomeRandomGame 8dbf8b5).
- `LARP_RELAY_PRIORITY=1` (off; 1.3): the thread that lands flights and frame generation's pacer run above normal
  priority (SomeRandomGame).
- `LARP_PRECISE_WAIT=1` (off; 1.3): the title's frame waits and frame generation's pacer sleep to 1.5 ms before
  their time, then yield and spin (the pacer with its lock let go). Costs a core for up to 1.5 ms a wait
  (SomeRandomGame).
- `LARP_FG_PACE_SMOOTH=1` (off; 1.3): frame generation's step is 3/4 the last one and 1/4 the newest frame, each held
  to 8-67 ms (default: half and half, 4-100 ms), and the frame time given to FSR held to 4-100 ms (SomeRandomGame).
- `LARP_FUSED_COMPOSITE=1` (off; 1.3): where the base plane is stretched (not copied whole: not at 1440p native) and
  one interface plane goes over it, both in one draw, with no HDR output, no letterbox and no 16:9 place of the
  interface's own (`planes::fused`; SomeRandomGame). Saves a full-screen pass on the card.
- `LARP_STAGED_FENCE=1` (off; 1.3): an ended staged view's slot (and a set's slots) go back, and their resources go,
  only once the submissions running then have finished, on top of the order of lists, which already waits for every
  list that may name them to have run. For a test where textures go missing (SomeRandomGame).
- `LARP_PAGE_SENDS=1` (off; 1.3): a buffer object's close after the one that sent it whole sends only its 4 KiB pages
  whose 256-bit fingerprint changed, one copy per run of them, into their place in the card's copy; the pages are read
  and compared under the copy's own lock, not the lock every upload takes. Only objects still of the CPU-written class
  (a shader write or a title copy into one sends it whole from then on); whole at the first close, when three quarters
  or more changed, and in diagnostics builds. The 5 s line `LARP_PAGE_SENDS a frame` counts it (luannzin's
  port-gellhorn 0.8.4; molodayamama, larpcity #3900).
- `LARP_CELL_CACHE=1` (off; 1.3): the added recording threads find a texture record's queue-slot cells and a shadow
  map's view in a per-thread cache (2048 and 512 slots), then in 64 locked maps, instead of one lock for all
  (`apps/larp/src/subrender.rs`; DriifterSelf, larpcity #2697).
- `LARP_LAZY_TOUCH=1` (off; 1.3): a submission sent ahead works out what its lists touch, for the other host queue's
  order, only if that queue has flights in the air or when it first asks; the shaders' declared ranges are gathered
  once, by a map (ExzoTikStyle, larpcity #1447). The same waits either way.
- `LARP_PLAY_COMPILERS=<n>` (off; 1.3; `2` in the A/B): once the world is in (a frame of 500 draws or more, after the
  menu's hold), at most `n` pipeline workers compile at once, a third tier after the menu's and the loading's.
  `LARP_PRELOAD_THREADS` still sets those two (larping-clanker, larpcity #3740).
- `LARP_OVERLAY_THREAD=1` (off; 1.3): the performance panel and the top panels (the pipelines' progress, notices) are
  rasterized on a thread of the overlay's own; the present draws the last finished picture of the panel shown now
  (a panel shown or changed appears a present or so later). The F10 menu is still drawn on the present (ninjsi,
  larpcity #2505).
- `LARP_REGION_KEEP=1` (off; 1.3): a writable memory region the console instruction layer remembered stays remembered
  until another takes its slot instead of expiring after 4096 answers, so the zeroing loop no longer waits for a
  `VirtualQuery` (milliseconds in the game's large heaps) now and then; on Intel and pre-Zen CPUs. The answer only
  decides how many lines one exception zeroes, never whether a line is written (JiaTonyL33t, larpcity #4396).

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
| `LARP_HEAPS_GIVE_BACK=0` | Card memory near its budget (on by default since 1.3; `0` as before): while the card's use is at 90% of its budget or more (or past the target; the memory watch's trim counts too), larp's 128 MiB card heaps for streamed geometry and ray tracing keep no empty heap (one while one was made in the last 10 s), none is made ahead, and the empty ones are released by the worker `larp-heap-ahead` within 100 ms (by the memory watch's trim at once). Pieces are cut from the fullest heap's shortest free piece that fits, so heaps empty out. Free space inside a heap that still holds a piece is not given back (nothing is moved). A heap a draw needs is still made, counted and warned about at most once a minute (`card memory near its budget: ...`). The 5 s `heap ahead` line ends with `give-back (LARP_HEAPS_GIVE_BACK=1): the card near its budget now yes/no ..., card heaps released empty N (X MB), made on demand near the budget N ...; free in the layer's heaps X MB on the card ...`; the memory watch's lines add `geometry heaps released N (X MB)`. |

## Card memory on small cards (1.4, off by default, being tested)

For cards with 6-12 GB, where 1.3 players went past the card's budget and the card paged to the PC's memory at
1-5 fps (#302, #311, #313, #318, #320). Each switch is off by default and has its own A/B; each adds its counts to
a periodic info line. On a 16 GB card the bench meets the small-card rules with `LARP_VRAM_BUDGET_MB=7000` (about an
8 GB card's budget): the trims and give-backs then run as on an 8 GB card, but a 16 GB card does not page past that
budget, so its frame rate past it is not an 8 GB card's.

| Switch | What it does |
|---|---|
| `LARP_MEM_GUARD` (on; `=0` as before) | The give-backs below on every card, not only small ones: `LARP_HEAPS_BUDGET`, `LARP_HEAPS_FREE_RANGES`, `LARP_SPIKE_GIVE_BACK` and `LARP_KEPT_AGAIN` are on where their own variable is unset (each `=0` turns its piece off, `=1` turns it on with the guard off). For a 16 GB card whose budget a second screen and other programs hold at 13-14 GB: at 4K with DLSS, frame generation and ray tracing the title sits at 92-97% of it, a burst of geometry made four 128 MiB card heaps at 96%, and the card stayed past its budget with 1.75 GB free inside the layer's heaps (15-20 fps until the game was closed). The memory watch's trim stays at 100% (`LARP_MEM_TRIM_PCT`). Logged once: `card memory guard (LARP_MEM_GUARD ...) on=...`. |
| `LARP_FG_RELEASE_FIRST` (on; `=0` as before) | Frame generation's feature made for another render size (an upscaler mode changed in play, at the title's frame reset) is released once our lists have run, before the new one is made, instead of after it: the two are not on the card at once (about 0.3 GB at 4K). Logged once with its state, and at each release `frame generation: the feature of the last render size released before the new one is made`. |
| `LARP_RESET_TRIM` (on; `=0` as before) | Room first at the title's frame reset for a new upscaler mode (F10 in play): its render-size targets are remade, and the old ones stay until no list in flight names them, while DLSS and frame generation are made again (a 16 GB card at 4K went from 12.7 to 15.3 GB with a budget of 14.1). At that reset the empty card heaps are released at once, and for 20 s the layer works as after a burst (`LARP_SPIKE_GIVE_BACK`'s settling: spare heaps at the minimum, no card heap made ahead, idle chunks short-held). Logged at each such reset: `card memory: the title's frame reset for a new upscaler mode`. `LARP_RESET_TRIM_KEPT=1` (off; A/B) drops the kept textures too, none protected by `LARP_KEPT_AGAIN` for those 20 s: in play that freed nothing at once (they share their heaps with the textures in use) and 3,494 were asked for again in the next 30 s, with the card waited on at 4-8 ms for minutes instead of 0-3. |
| `LARP_VRAM_BUDGET_MB=<MB>` | Test aid: the layer's card budget is treated as this many MB (at least 1536), the same as `larp run --card-budget <MB>` (the lower holds), for runs that set switches as environment variables. The card counts as a card of that size for the small-card rules below. The log's `card memory: budget N MB (--card-budget, LARP_VRAM_BUDGET_MB)` line says it took. |
| `LARP_HEAPS_FREE_RANGES=1` | Free space inside partly used card heaps (geometry, ray tracing). `LARP_HEAPS_GIVE_BACK` gives back only empty heaps, and a piece is never moved, so at 95% of the card's budget or more (and for 5 s after the memory watch's trim) the heaps are emptied faster: idle chunks of the reserved geometry and ray-tracing buffers are unmapped after 250 ms instead of 2 s (their pieces go back to the heaps), pieces are still cut from the fullest heap, and every empty card heap is released by `larp-heap-ahead` within 100 ms (no spare kept) and by the memory watch's trim at once. The 5 s heap line adds `free ranges (LARP_HEAPS_FREE_RANGES=1): at 95% now yes/no (use U of B MB); idle chunks unmapped early N (X MB back to the heaps); card heaps released N (X MB given back); memory watch trims N; free inside partly used card heaps X MB in N heaps (longest free piece X MB)`. |
| `LARP_HEAPS_BUDGET=1` | Budget-aware card heaps. A take short of room in the card heaps (geometry, ray tracing) made a whole 128 MiB heap on demand whatever the card's use (the parlour's 3070 made 3 at 106% of its budget, +403 MB, then ran at 3 fps). With `1`, when one more heap would take the use past the target (by the last look's figures, no lock and no call), the take looks at the heaps' free space once more, asks a trim with no wait (idle chunks unmapped early for 2 s; the kept textures make a heap's room at the next frame's trim, up to 512 MB between two trims), and then makes a 32 MiB heap instead of 128 MiB (every piece fits one). A draw never fails for it. The 5 s heap line adds `budget (LARP_HEAPS_BUDGET=1): card takes short of room past the target N (room found at the second look N); trims asked N; small heaps made N (X MB, Y MB not made against 128 MiB heaps); small card heaps held now N`; heaps released are counted in MB by their own size. |
| `LARP_SMALL_CARD_TRIM=1` or `<90-95>` | Earlier trims on small cards: on a card of 12 GB or less (its own memory, or the launch's budget where lower, so `LARP_VRAM_BUDGET_MB=7000` makes a 16 GB card one) the memory watch's trim comes at 93% of the card's budget (`1`) or the percentage given, instead of at the budget itself, and the "Memory running low - save and restart soon" notice shows after 2 looks over the budget after a trim instead of 3. Since 1.2.4.1 the trim waited for the budget, and a trim there holds nothing (the hold is the use, over the system's budget). `LARP_MEM_TRIM_PCT` still wins. The memory watch's start line says `a small card (N MB, LARP_SMALL_CARD_TRIM): trims at P%`; each trim has its line (`memory watch: trim: ...`, with kept textures and geometry heaps given back), and the 10-minute line counts the trims and MB given back. |
| `LARP_KEPT_AGAIN=1` | Kept-texture thrash (#61): on 8 GB cards 868-923 of every 1,000 dropped kept textures were asked for again (29 GB dropped and read again in 14 minutes on #313). With `1`, a kept texture asked for again within 60 s of its drop is protected while it is found or asked again at least every 5 minutes, up to 3 of 4 of the kept textures' count; when a protected one comes up to be dropped (by the cap or the budget, in any `LARP_MIDLAYER_BUDGET` order) it is kept as if new and the next one goes, at most one pass a kept texture each frame, so the budget's drops still happen. Its 30 s line: `kept textures asked again (LARP_KEPT_AGAIN=1): the last 30 s: drops N, asked again N (X per 1000 drops; within 60 s N), drops passed over (protected) N (X MB kept); the run: ...; textures protected now N`. The A/B's measure is `again_per_1000_drops` of the mid-layer line, the same in every mode (aim: well under 300 on a small card); the baseline arm is `LARP_MIDLAYER_BUDGET=age`. |
| `LARP_SPIKE_GIVE_BACK=1` | Memory back after a burst (#318: a 4050 at 116% with the map open stayed slow after it closed). A burst is the card's use past its budget, or up a tenth of the budget within 10 s. Once the use is back under the budget (and down a twentieth of the budget from the burst's peak, or the burst 60 s old) for 10 s in a row, for 60 s: the streamed textures' pools keep 2 empty heaps (not up to 64), the card heaps keep none and none is made ahead, and idle chunks of the reserved buffers are short-held, so what the burst left empty goes back once. Log: `card memory: a burst (...)` and `card memory: back under the budget for 10 s after a burst (peak X MB ...)`; the 5 s heap line adds `spikes (LARP_SPIKE_GIVE_BACK=1): bursts N, given back after them N (texture heap spares X MB, card heaps X MB), giving back now yes/no`. In every run (switch or not) the 5 s heap line now ends with `the card over its budget X s of the last 5 s (Y s in the run)`, the bench's measure for all of these switches. |
| `LARP_RT_REHYDRATE_SLIM=compact\|positions\|1` | Card memory for the ray-tracing structures the title rehydrates (loads prebuilt). `compact`: a rehydrated bottom level without `ALLOW_UPDATE` is built with `ALLOW_COMPACTION`; 30 frames later, once the card has written its compacted size, a frame's first build call copies it in COMPACT mode into a slab range of that size (at most 128 a frame, no CPU wait), and the layer points its record at the new range only after that submission has finished and only if the record is still the build copied; the old range is freed once no top level built over it and no list that used it holds it. A copy must save 1 KiB and 1/8 of the range. `positions`: no bottom level's copy of positions (36 bytes a triangle) is written while no replacement in use binds the pool (`u254`); the shipped reflection replacements do, so this saves nothing unless `LARP_SHADER_REPLACE=0`. `1`: both. The 5 s line `LARP_RT_REHYDRATE_SLIM=... in the last 5 s: rehydrates compacted N (X MB -> Y MB, Z MB saved), not worth it N, ..., abandoned N (...); copies of positions not written N (X MB saved) \| kept (a replacement in use reads them); waiting N, copies in flight N; so far ... saved`, and one at exit. Picture risk: a late or wrong remap shows as missing or garbled RT shadows or reflections on newly loaded props; check the abandoned counts and compare screenshots with a run without the switch. |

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
- `LARP_QUAD_WARM=targets` (off; default `keys`; 1.3, A/B): the start also makes ahead, for its blob, the quad
  mask variant (dithered fade) of every listed graphics pipeline drawing to the same target set (render target and
  depth formats) as one a draw asked a variant of (`quad-pipelines.txt`), used or not; by default only the used
  pipelines' and the asked ones'. Against variants compiled at their first draw in play (8 to 22 a run, up to 2 s
  each). Some 13,000 more variants: a longer first-start menu, more memory and driver cache. The log's
  `pipelines: those of the title's creations in earlier runs are queued` says `quad_rule` and `quad_target_sets`
  (a patch for larp-dilih 1.2.1 shared by the owner, author unknown).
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
| `LARP_EVEN_PACING=1` | The title's blocking wait for a frame to begin ends one frame interval (the title's own, e.g. 33.3 ms at a 30 fps cap) after the last frame began, instead of at once after a late frame (which caught up in a burst of short frames). A sleep that overshoots by under 2 ms keeps the cadence; a missed start begins a new one. Only matters where the frame rate reaches the title's cap. From Zelbrad's fork (CREDITS.md), via larp-frontier. |
| `LARP_KEPT_MAX_MB=<MB>\|auto` | A cap on the bytes of the streamed mip textures the layer keeps after the title let them go (found again, they are not decoded again), checked once a frame with the trim to the card's budget; the oldest go first. `auto`: a 24th of the card's memory target, within 128 MB-1 GB (DelusionFix's 24th; 512 MB up to a 12 GB target). Unset: the same 24th on every card since 1.2.4.1 (before, only on cards of 12 GB or less; settings.ini `kept_auto_cap = off` or `LARP_KEPT_AUTO_CAP=0` turns it off; since 1.3 RC4 `LARP_MIDLAYER_CAP`, on by default, lets it grow into the card's spare room). With no card budget reported only a number keeps anything (larpcity/larp #2544). settings.ini `kept_textures` (2 to 16 GB) sets a cap too. `LARP_KEPT_MIPS_MB` (CNF's name) is read when it is unset. |

## larpcity/larp v1.2.6-rc.1 ports (1.3)

From larpcity/larp v1.2.6-rc.1 (GPL-3.0-or-later). The three switches are off by default, to be A/B tested; each is
read once at start.

| Switch | What it does |
|---|---|
| `LARP_RESIDENCY_PRIORITY=0` | On by default since 1.3 (`=0` turns it off); since 1.3.2 off by default on cards of 12 GB or less, where the priorities cost video memory (`=1` turns them on there). Windows video-memory residency priorities: render targets, depth twins, frame generation and sharpening surfaces and the card's buffer heaps high; textures and buffers shaders write, and buffers in card memory the CPU maps, above normal; upload, read-back and shared buffers low; streamed and sampled textures stay normal. Under memory pressure (6-12 GB cards) Windows then pages out cold streamed textures before the frame's own targets. |
| `LARP_DESCRIPTOR_STRIPES=1\|2` | The locks behind writes to host descriptor slots: `0` (default) 64 locks by the slot's low bits; `1` the slot hashed onto up to 1,024 locks, `2` up to 16,384, scaled with the heap's size. May help when different slots share a lock; one slot still takes one lock. |
| `LARP_TEXTURE_AT_CACHE=1` | Each recording thread remembers which resource a texture placed in the game's memory is (by address and description), so a repeat takes no shared lock. At most 16,384 entries a thread. |

Always on: when the game's spatial audio setup fails on the default playback device (a virtual audio router such as
SteelSeries Sonar, or a device that refuses spatial audio), the log names the failing call, and the setup is tried
again in stereo, then on the other working playback devices (headphones first, then speakers, then the rest),
instead of the game running silent.

## larpcity/larp v1.3.0 ports (1.3)

From larpcity/larp v1.3.0 and its main branch to 2fb7dd361 (GPL-3.0-or-later). The three switches are off by
default, to be A/B tested; each is read once at start.

| Switch | What it does |
|---|---|
| `LARP_DSTORAGE_READERS=1` | Every DirectStorage worker reads an archive through a handle of its own (reopened from the file's, kept for the next read), instead of all of them queuing on the file's one handle, which Windows serves one read at a time. Only on a drive that reports no seek penalty (an SSD); a hard disk, or a drive that does not answer, reads as before. Faster loading and streaming there (read time a request 0.54 to 0.12 ms on NVMe). |
| `LARP_UNSPILL_FALLBACK=1` | Shader translation: when a program's scalar pairs parked in lanes that also hold other scalars cannot all get registers, they are moved one scalar at a time instead of the whole program being left with its lane spills. Only programs short of registers change; every shader is translated again once when it changes. |
| `LARP_RT_INDEX_ALL_BLOCKS=1` | Ray tracing: the size of a mesh's packed index buffer is taken from all of its block records, not the first 4,096, so a very large mesh's indices are copied whole (before, the copy could end short and the build read past it). Those meshes' structures are built again once. |

Always on (crash and race fixes that change no picture): a queue's held wait or signal keeps its own reference to the
fence, so a fence the game releases meanwhile is not used after it is freed; a descriptor table whose list before is
short of a record, word or place is built whole (the "index out of bounds" crash after about 30 minutes); a
rectangle draw's vertex range is checked in 64 bits; a sampler's record left in a slot of a heap of views gets a null
view instead of a sampler made there; and barrier sync scopes the D3D12 rules do not allow (NONE with an access, ALL
with other bits) are widened to ALL.

## larpcity/larp open pull request ports (1.3)

From larpcity/larp's open pull requests #3092, #2910 and #3895 (GPL-3.0-or-later). The two switches are off by
default, to be A/B tested; each is read once at start.

| Switch | What it does |
|---|---|
| `LARP_TEX_EARLY=1` | A mip handle's texture is made ahead of the submission that drains its upload, on one thread of its own (`larp-mips-textures`), once its read was detiled (or a loaded texture's bytes were), instead of on the submit thread in the middle of recording a list (`Host::mips_send`). At most 256 textures and 64 MB made early wait for their drain; past that, the drain makes the texture as before. One the card has no memory for when made early is made again by the drain. Takes the place of `LARP_TEX_AHEAD=1` (which makes them on the 16 storage threads, all waiting on the allocator's lock) when both are set. Diagnostics builds log `mip handles' textures made early per frame` every 5 s. |
| `LARP_ANISO_16=1` | Every anisotropic sampler filters at 16x: the game's own samplers and the shaders' static ones (the title asks 2x to 8x). Sharper roads, wood and shores at a slant under DLSS/FSR's lower render resolution. Point and bilinear samplers are left as they are. On NVIDIA the 16x forms of the title's static samplers are made after the title's (places 25 to 28), so pipelines that use one get blobs of their own, compiled once on the first run with it on; off, the samplers, places and blob names are the same as before. |

Always on: when the streaming budget is lowered (`--stream-budget`, `LARP_STREAM_AUTO=1`), the title's small stream
category budgets (16 MB or less) keep their own size, capped at the new pool budget, and only the larger ones are
lowered by the pool's ratio (#3895: lowering them all left the map on its loading screen at 2000 MB). Nothing
changes when the budget is not lowered.

## larp-frontier v2026.12.08-exp2 ports (1.3)

From cuddlyblanket/larp-frontier's EXP1 and EXP2 builds (GPL-3.0-or-later; CREDITS.md names where each came
from). Each switch is read once at start.

| Switch | Default | What it does |
|---|---|---|
| `LARP_HAIR_SHADOWS=stripped\|guarded\|pairs` | `stripped` | The hair's two tiled self-shadow programs (`b4b0427232707598` CS_ShadowRenderTiledMiscHairPPPC, `abd7a22106898c66` CS_ShadowRenderTiledMiscHairAlphaPPPC), for over-bright hair with the sun behind a character: `guarded` keeps the stall guard's cautious half in their stripped form, `pairs` runs them whole with two console lanes to a host thread instead. Only those two programs translate again when it changes. Since 1.3-rc4 both are lane pairs by `LARP_TILED_SHADOWS` (on by default), so this switch only matters with `LARP_TILED_SHADOWS=0`. |
| `LARP_RCP_ROUNDED=0` | on | Turns off the reciprocal fix: a `v_rcp_f32` that a rounding to a whole number reads soon after is moved to the rounded reciprocal, where the host's divide can be one ULP high (NVIDIA) and `ceil(w * rcp(w / 2))` came out a whole step high. That put screen-space reflection rays in the wrong tiles: 4 x 4 squares on water, boats and glass. |
| `LARP_LEGACY_MUL=fast` | off | Every legacy multiply (0 times anything is 0) as a plain product whose NaN result is 0: one compare instead of two and an or. Differs only for a NaN times a non-zero number and the sign of a zero product; check the picture. Taken before `LARP_LEGACY_NEUTRAL` / `LARP_LEGACY_FINITE`. Translates the shaders again. |
| `LARP_SOFTWARE_RT=1` | off | The ray-traced programs keep the game's own structure walks, run in software, instead of host ray queries. On cards without ray tracing tier 1.1 (GTX 10/16, RX 5000, Vega), which refuse those programs otherwise (the effects are left out, as in 1.2.4.2), the effects run; slow and untested there. On any other card, to compare. Only the ray-tracing programs translate again. |
| `LARP_TILES_AFTER_COPIES=0` | on | Turns off the wait that puts the graphics queue behind the copy queue's writes before mapping or unmapping chunks of the streamed geometry buffers (a race the D3D12 debug layer flags; a page fault on an RX 9070 XT). |
| `LARP_OWNED_SLABS=1` | off | The card's copies of memory the GPU owns (up to 1 MB each) are placed in shared 16 MB heaps instead of each being a committed buffer (a 1-3 ms kernel call on the render thread; about 210 at a frame reset, 2,300 at the world's entry). The heaps kept stay within twice the bytes of copies alive plus 64 MB; past that a copy is committed as before. After `LARP_COPY_SLABS`' standing pieces. |
| `LARP_COMPILER_GUARD=0\|1` | on for AMD and Intel cards, off for NVIDIA | `=1` or `=0` forces it on any card. Each host pipeline creation runs inside a Windows exception guard: a crash in the driver's shader compiler (Intel's `igc-default64.dll`, AMD's `amdxc64`) leaves that pipeline out and the game goes on, with `host pipeline: the driver's shader compiler faulted, caught` and the module and offset in the log. Not caught: a compiler that ends the process itself, or a fault the driver answers with a removed device. |
| `LARP_LOG_PIPELINE_COMPILE=1\|<file>` | off | A line written and flushed before every host pipeline creation (thread, load or make, kind, blob, shaders), on stderr or appended to the file; with the guard, a `pipeline-compile-CRASH` line for each fault caught. |
| `LARP_DSTORAGE_FILE_READS=1..64` | no limit | The most DirectStorage archive reads at once; `2` for the game on a hard disk or a slow SSD. |

Always on: a shader-cache file another process published while this one converted the same shader (the
precompile and the game, or two runs) is a hit, not an error; `LARP_STACKS` times that are too large or not
numbers no longer stop its thread; the log names any other replacement shader folder that exists but lost to
the one taken.

## Picture fixes from other larp forks (1.3)

From larpcity/larp's pull requests and other larp forks (GPL-3.0-or-later; CREDITS.md names where each came
from). Each switch is read once at start. Fixes are on; `=0` turns one off to compare.

| Switch | Default | What it does |
|---|---|---|
| `LARP_FOG_TILE_BOUNDS=0` | on | Turns off the bounds check in the fog reconstruction's tile classifier (`022eb4531da1421b` CS_GenerateRayCoords): its last group of each row and column reached one tile past the visible grid and took work-list slots from visible tiles, which then kept last frame's sky colour (rectangles of sky on poles, trees and people while panning past a bright sky). Only that program is translated again when it changes. |
| `LARP_WATER_LDS_GUARD=1` | off (1.3 playtest) | Turns on the guard on two more programs' reads of group memory by lanes the console keeps idle (as for the programs already guarded): the water's patch culling (`cbf9b65f2249ba96` CS_CullWaterPatchesUsingCalmingInfo; an NVIDIA Xid 109 report) and the plane shot (`bad01f53f53248e5`; an out-of-range read caught by Nsight Aftermath). |
| `LARP_TURN_LIMIT=1` | off (limit taken out) | Leaves the game's limit on the camera's turn between two frames in place. Without it the limit is taken out (one jump in the game's code at title+0x8752d4 made `nop`s, build 1.0.2.1): above about 330 degrees a second the game turned the last frame's camera only part of the way towards the current one, and the motion vectors made from it were far too short (105 pixels where the picture moved 530), so DLSS, Ray Reconstruction and frame generation doubled and broke up the player, the car and the background in fast turns. The log says `hook: motion vectors follow the camera through fast turns`. |
| `LARP_EXEC_LOAD_SKIPS=0\|1` | auto | The console decides once per wave whether to run a stretch of scalar constant loads (`s_cbranch_execz`); the translation made that a per-lane branch, and in the terrain programs that feed the shore (`MSTS_VS_TerrainTransformPassthrough_*`) sand and seabed "sheets" stood up through the water near the shore. With the fix those skips are a vote of the whole wave. `auto` (unset): that terrain family on cards with 32-lane waves (NVIDIA); `1`: every eligible wave64 compute program on any card; `0`: off. |
| `LARP_LOCAL_SHADOW_CLASSIFIER=0` | on | Turns off the whole-wave rule for the ray-traced local shadows' tile classifier (`2620618869072a85` CS_RTConstantCostShadowsTileClassificationNormalCones). Without it each 32-lane half of a console wave decided for its own 8 x 4 tiles whether a lamp's shadow is traced or taken flat: flat 16 x 16-pixel blocks in horizontal bands in lamp and car-light shadows. Only that program is translated again when it changes. |
| `LARP_THICK_SLABS=0` | on (since `cand/vodka`, as skuza-oss/vodka 0.7.1) | Straight seams or stripes through the clouds, to test: a thick 3D texture deeper than one tile block (the clouds' volumes) laid out as the console's address library does, each depth slab of 16 slices holding the whole mip chain, every mip at the full block depth, and a mip's depth no longer keeping it out of the mip tail. Off, each mip's slabs are packed together, so the second slab of a volume (64 x 64 x 32 RGBA8: 0x80000 on the console) was read from other bytes (0x60000). Changes texture sizes, not shaders (`crates/larp-formats/src/texture.rs` `thick_slabs`). larpcity/larp issue #3845 (garlique). |
| `LARP_RESOLVE_VOLUMETRICS_WHOLE=1` | off | Ours. Runs the volumetrics resolve (`89ed0b981f99573c` CS_ResolveVolumetrics, fog and sky haze to the screen) as one console wave of 64 lanes on cards with 32-lane waves (NVIDIA), as the whole-wave rule; off, each 8 x 4 half of its 8 x 8 tile ORs its own fog-volume masks, the only sky or atmosphere program still translated approximately (`shader: wave64 program in an approximate 32-lane form` in the log names each such program when shaders are prepared). Only that shader is prepared again. |
| `LARP_INTERP_HIGH_HALF=0` | on | (Moved on by default; its row above.) The 16-bit pixel interpolation lowered as the instruction says: output modifier, clamp, and the destination half op_sel names. Off, smoke, fire, blood and car-window effects could draw as solid blocks or rectangles. |
| `LARP_TILED_SHADOWS=0` | on (lane pairs, 1.3) | Hair and see-through shadows without blocky or lit edges on NVIDIA: eleven tiled shadow programs (`CS_ShadowRenderTiledMisc*`, `CS_ShadowRenderTiledCascadesAlpha*`, the hair's among them) run as lane pairs, two console lanes to a host thread, as larpcity's main (PR #2586, aptenstudio) and other forks run them. The list is #2586's ten and MiscCB (`crates/larp-shader/src/emit/by_hash/tiled_pairs.rs`). `=0` (or `off`) gives them larp-dilih's earlier stripped form, which ended tile blocks here on 2026-12-05 but with lamp shadows Medium lit the edges of hair (owner, 2026-12-09); while it is on, `LARP_HAIR_SHADOWS` changes nothing. Only those programs are translated again when it changes. |
| `LARP_TILED_GUARD=whole` | off (cautious half left out) | larpcity PR #432's final form (brunofgmag), to A/B against blocky, flickering or over-bright shadows: the nine tiled shadow programs of `LOOPS_OPEN` (`CS_ShadowRenderTiledCascades*`, `CS_ShadowRenderTiledMiscAlphaPPPC` and the hair's two PPPC programs) keep the whole stall guard in their stripped form, its cautious half included (skips in front of a region that reads lanes and has a loop), and a program whose parked scalar pairs do not all get registers moves them one scalar at a time (as `LARP_UNSPILL_FALLBACK=1`). Off is larp-dilih's form, #432's early one, which leaves that half out; on larpcity's main that form hung an RTX 4080 (Xid 109), and `whole` is the safer of the two, so it is not held back by `LARP_DEV`. With the default lane pairs (`LARP_TILED_SHADOWS` unset), the three programs on both lists take lane pairs and the other six the whole guard, as larpcity's main has them. Every shader is translated again once when it changes (the unspill half reaches every program). |
| `LARP_RT_TMIN_CLAMP=0` | on | Turns off the clamp of a ray query's start distance (t min) to +0.0 in translated ray-traced shaders. A negative t min given to the card's trace is undefined, and one with t min <= t max < 0 traced a ray behind its origin; every ray query whose t min is not a constant of 0 or more is clamped, and a ray with t min <= t max < 0 (or a t min that is not a number) counts as invalid. |
| `LARP_NO_LIVE_QUADS=0\|1` | on for AMD cards under Windows, off elsewhere | Pixel shaders whose cut-out (killed) pixels would carry on with their 2x2 quad (`structure::live_quad_sources`: an `s_wqm` of the live mask after a kill) are translated in the other form, where those pixels leave at the kill. On AMD's Windows driver the first form removed the device (0x887A0006, a page fault inside no allocation) when some weapons were drawn (#286; larpcity/larp #353, #430). `1` takes that form on any card, `0` never (only as the fallback when the first form does not translate, as before); a comma list of 16-digit shader hashes takes only those. Unset on NVIDIA and Intel, and under Wine, nothing changes. Edges of alpha-tested surfaces can differ slightly. The log says which form at start (`shader translation: killed pixels ...`). In the shader cache key (the effective value): the first run after it changes prepares every shader again. |
| `LARP_LOD_HOLD=1` | off | Since 1.4 off by default, as in 1.2.4: the game keeps its own world LOD scale (its LOD start-up writes 1.0 and a later init 0.0 about 40 s in, so a settings file's "Object detail distance" (`lod_scale`) is not kept). `1` holds the world LOD scale at `lod_scale` (checked every frame in the world; the log says `object detail distance put back to ...`, 16 lines at most). |

To A/B the tiled shadow switches: `LARP_DEV=1`, lamp shadows Medium (the most the settings guard allows), and two spots, each looked at for a minute with the camera still and then panned: a character with the sun behind them (backlit hair) and a street lamp at night with an NPC casting its shadow under it. Four runs, one switch set each: `LARP_TILED_SHADOWS=0` (the earlier form, no fix), the default (lane pairs), `LARP_TILED_SHADOWS=0 LARP_TILED_GUARD=whole`, and `LARP_TILED_GUARD=whole` (lane pairs and the whole guard, larpcity's main). Look for 16 x 16 blocks or stair steps on shadow edges, lit hair edges, flicker and missing shadows; and compare frame and GPU ms. Each arm translates its shaders on its first run (`LARP_TILED_GUARD` all of them), so judge speed from a second run of the arm.

## dsvk/bandaid ports (1.3)

From dsvk/bandaid (GPL-3.0-or-later; CREDITS.md names where each came from). Performance changes, all off
by default for A/B runs; each switch is read once at start.

| Switch | Default | What it does |
|---|---|---|
| `LARP_MESH_WARM=0` | on (1.3) | A mesh pipeline made in play is drawn with once on the pipeline worker that made it, into a list of the worker's own that is closed and never run, so the driver's compile of it (done at a mesh pipeline's first draw, not at its creation) lands on the worker and not in a frame. Log: `a mesh pipeline made in play drawn with once on its worker`. |
| `LARP_TEX_AHEAD=1` | off | A mip handle's texture is made where its read lands and is detiled (on the DirectStorage worker that served the read), before its upload is queued, instead of at the first submission that drains the upload (`Host::mips_send`, under the submission's lock). The same texture, made once, by whoever comes first. |
| `LARP_D3D12_BACKGROUND` | background work off since 1.3 RC4 (`=1` leaves it as it is) | The D3D12 runtime's background processing (the driver compiling shaders again on its "D3D Background Thread"s, for minutes after pipelines were made or loaded; 30 to 150 ms of processor a frame in a bandaid trace) is switched off for the run (`ID3D12Device6::SetBackgroundProcessingMode`). The shaders the driver would have improved stay as first compiled: check the card's time as well as the frame's. Log: `the runtime's background shader work is switched off`. |
| `LARP_QOS=high` | off | The process opts out of Windows' throttling of its execution speed (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`), which tags it High quality of service whatever its window's state; without it Windows rates a covered or only visible window Medium or Low and may put its threads on efficiency cores. Matters on hybrid CPUs (Intel 12th gen and later). |
| `LARP_ARENA_KEEP=<MB>` | off | Up to that many MB of the streamed-memory arena's pages given back stay committed, in place of a decommit (`VirtualFree`) at each block given back and a commit of fresh, zero-filled pages at the next hand-out there. The title then finds the last owner's bytes in a new block (as on the console, whose pool pages are not cleared either). Kept pages count as committed (they add to the game's commit charge); bandaid runs 256. |
| `LARP_VIEW_PASS_AHEAD=0` | on (1.3) | The once-a-frame pass over the view heap's buffer views (for shaders that pick buffers by index) is made ahead of the frame on the thread `larp-view-pass`, begun at the title's present, into a host list of its own that the first submission holding a list which asked for it sends first. If the pass is not done then, that submission waits for it. The pass then sees the slots the title wrote up to the present (most were seen a frame late already); watch for stale or flickering buffers (characters, foliage, particles) in a play test. Log: `view pass ahead (LARP_VIEW_PASS_AHEAD), a frame: ...` with the frame line, only with `LARP_VIEW_PASS_AHEAD=1` (off by default). (bandaid calls it `LARP_HEAP_AHEAD`; that name is larp-dilih's heap maker here.) |
| `LARP_TRIM=0` | on (1.3) | The two clock reads of every announcement's section of the fed heap's lock (about 8,500 a frame on the title's threads) are left out; they only feed the frame line's "ms the lock was held", which then reads 0. Pairs with `LARP_HEAPFEED_UNLOCKED=1` (bandaid's `LARP_FEED_COPY=unlocked` is the same change). |

## LarpCeption ports (1.3)

From larpalpatin/LarpCeption (GPL-3.0; CREDITS.md names where each came from). Performance changes, all off by
default for A/B runs; each switch is read once at start. The game patches are for build 1.0.2.1 only and compare the
game's bytes at every place first: on a mismatch nothing is placed and the log says so.

| Switch | Default | What it does |
|---|---|---|
| `LARP_SUBRENDER_LPT=1\|<n>\|all` | off | With the recording threads above five (`LARP_SUBRENDER_WORKERS`, or the automatic count): the workers' wakes at a batch of render phases wait until the batch is queued; then, under the queue's lock and before any worker has taken one, the `n` heaviest phases that wait on nothing (by measured processor time: lighting about 22 ms, then 13.5, 12, 11 ms, ...) move to the front (`1`: four; `all`: every phase by weight). The card's order of the phases is not changed. Log: `subrender LPT: the heaviest independent render phases first`. |
| `LARP_LIGHTING_BOOST=1` | off | With the recording threads above five: the worker running the lighting phase (the longest) runs it at time-critical priority, then goes back to its own. |
| `LARP_ASYNC_COMPUTE=1` | off | The title's compute queues run beside its graphics queue on the card: the title keeps its async compute (its five recording threads, unless `LARP_SUBRENDER_WORKERS` asks for more, which turns it off again: its twelve track slots), the host queue its compute queues run on is a `COMPUTE` queue instead of a second direct one, and their host lists, preludes, lists behind and the compare of card copies are compute lists. Barriers recorded into a compute list lose the graphics stages' sync scopes (ALL instead) and accesses; the layer's depth-twin copies are left out of a compute list. Needs two host queues (no `LARP_ONE_QUEUE=1`) and submissions sent ahead (no `LARP_GPU_TIMING`). Log: `async compute: on` at the start, and every 5 s `async compute per frame: ...` with the lists and calls sent to the compute queue, the time each queue had work queued and stood at a wait, the time both had work, and three counts that must stay 0 (layouts a compute queue cannot hold, graphics-only work left out, lists of the wrong type left out). Not measured in game yet. |
| `LARP_JOIN_WAKE=1\|all\|report` | off | When the game's main thread waits for a task graph that is not done, the job workers of pools 0 and 1 are woken (the game's own wake call) for the work queued in them, instead of that work waiting until Windows runs a worker signalled earlier. `1`: as many as there is work queued (and pool 0's overflow pool); `all`: every worker of both pools; `report`: no wakes. A `join wake:` line every 60 s counts joins, joins with work queued, workers woken and joins over `LARP_JOIN_WAKE_MS` (12). |
| `LARP_RENDER_FENCE_WAIT=0` | on (this build) | Game build 1.0.2.1: the game's wait for a fence value (where its render thread ends each frame) reads the fence's memory in a loop with `Sleep(0)`, ~8,000 calls a frame. That `Sleep(0)` alone (known by its return address; the three code sites compared byte for byte at start) parks the thread until the layer moves a fence or writes game memory, 1 ms at most, and the game reads its fence again. `=0` leaves the spin as it was (for A/B). Log at start: `render fence wait: on` / `off`; every 10 s `render fence wait: ... parked waits ... woken, ... timed out`. |
| `LARP_WRITEBACK_SKIP=1` | off | The game's `xmem_cache_writeback_range` (a `clwb` loop over up to several MB a frame, for the console's card) is not run after its range is announced to the fed heap, and 0 is returned; the host card reads the fed heap's copies, and the loop only pushed hot lines out of the processor's caches. |
| `LARP_HEAPFEED_WAIT=block` | off | With `LARP_HEAPFEED_UNLOCKED=1`: a send waiting for an epoch's copies to take their bytes spins 64 times, then sleeps until the last copy taken wakes it, instead of spinning 2,000 times and then yielding in a loop (on Windows a yield gives the processor only to threads of the same or higher priority, which can keep a lower-priority game thread holding the bytes waiting). |
| `LARP_VIEW_PASS_CATCHUP=0` | on (1.3 RC4) | With `LARP_VIEW_PASS_AHEAD`: buffer views the title writes after the pass ahead took its look (a ped's new bone or vertex buffer, a weapon switch) are made, and their memory brought up to date, before the lists that read them by index: in each such list as it is recorded, and in the pass's own list at the submission that sends it. Without it they were read with their old view (or none) for one frame (one-frame T-poses in the 1.3 playtests). A pass still being made at a present is made again for the new frame. Log every 5 s: `view pass ahead: slots written after the pass's look, caught up N ...` (with `=0`: `read stale`). |
| `LARP_VIEW_PASS_PRIORITY=above` | off | With `LARP_VIEW_PASS_AHEAD=1`: the `larp-view-pass` thread runs above normal priority, so the pass is done before the first submission that waits for it. |
| `LARP_CORES=spread` | off (`fast`) | As `LARP_CORES=title` (the game's masks translated), but console processor k is the k-th host processor in an order that takes one hardware thread of every core (fastest class first) before any core's second: on one CCD with SMT the game's threads go to different cores first. |
| `LARP_BCPACK_BC7=fast` | off | Streamed BC7 textures are unpacked with BMI2 (on processors that have it): endpoints rebuilt a row at a time, indices summed four bits a pixel in two words, the block packed with PEXT from control-word layouts made once. The same bytes as the scalar path (a test on every control word and on noise). The "unpack" ms on the "dstorage time per request" line is what it speeds up. Log: `dstorage: BCPack BC7 blocks made with BMI2`. |
| `LARP_FAST_HEAP_PASS=1` | off | The once-a-frame pass over the heap's buffer views keeps, beside its maps, an index of the watched ranges by start (the views a change of host copies names found by a range search, not a look at each of some 60,000), its list of copies' spans as views come and go (not made anew each pass), and asks a list's refreshes under one lock of its work instead of one each (some 6,000 a pass). The same refreshes and holds. |
| `LARP_HEAP_HELD_SNAP=1` | off | With `LARP_FAST_HEAP_PASS=1` (not in diagnostics builds): the copies the pass only holds (the layer's own card buffers) go to a list as one shared set of 64 buckets, made again only where a copy came or went, instead of one entry each; the submission's overlap check reads the set. Such copies are then held even by a second pass in a frame. |
| `LARP_TEXHEAP_FAST=1\|cache\|late` | off | Streamed textures' placement: `cache`, the card's sizes of a texture description (and whether it goes on 4 KiB) kept per thread for the last 128 descriptions, instead of one or two `GetResourceAllocationInfo` calls a texture; `late`, the card's budget asked only when the heaps there are have no room for the texture, instead of before each. `1`: both. The textures land where they did. |

Fixes from LarpCeption to try, off by default (each read once at start):

| Switch | Default | What it does |
|---|---|---|
| `LARP_SRV_EXACT_OFFSET=1` | off | A typed buffer view that does not begin on an element of its host copy, where no copy of the same bytes on the element's grid exists, is made by byte offset at its exact first byte (on cards with byte-offset views, `ID3D12Device15`), instead of being left empty. |
| `LARP_PLACE_ATOMIC=1` | off | The check that copies placed in the card's memory stay under four fifths of its budget, and the count of what it allowed, are one atomic step: copies made at once on several threads could each pass on the same count. |
| `LARP_SHADER_FLAGS_EXACT=1` | off | After the shader clean-up, the rasterizer-ordered-views flag is cleared when no ordered view is left and the wave operations flag is set when the code has one, so the flags match the code (the validator's rule). Translates the shaders again. |
| `LARP_RT_NULL_GUARD=1` | off | The reads of the game's ray-tracing and BVH structures refuse any address under 64 KiB (a null pointer plus a field's offset) without asking the kernel, as they refuse 0. |

## PR #272 ports (1.3)

From sozialamt's pull request #272 on the public repository (GPL-3.0-or-later; CREDITS.md names each community author
it carried). Ported by hand onto 1.3. Every switch is off by default, to be A/B tested (`scripts/bench-ab.ps1
-Experiment pr272`, a paired bench from the same PR); each is read once at start. Left out: `LARP_SHIFT_CLAMP` and
`LARP_CLAMP_RANGE` (device removed at load in runs PERF-SO-arm1 and PERF-SO-arm2) and the shader clean-up that would drop a buffer clamp the same way, the
PR's bottom-level refit in place (1.3 has its own, `LARP_RT_REFIT` from perf/rt-builds, off), the fast-math float lowering (`LARP_HOST_FLOAT`; the PR withdrew it),
and the PR's defaults that turned switches on (`LARP_VRS`, which lowers the shading rate, among them).

| Switch | What it does |
|---|---|
| `LARP_DXIL_EXACT=1` | More exact clean-up of translated shaders (integer folds and reassociation, shift and mask idioms, compares a value's known bounds decide, boolean selects, cast chains, commutative reuse) and native integer min/max and 24-bit multiplies in the lowering; with `LARP_F16_NATIVE=1` also no rounding of a half that is already exact (GIMZZY's `f16_short`). The same results for every input. Part of the shader cache key: its first run translates every shader again. |
| (no switch) | The ray-tracing build stats are 1.3's own (perf/rt-builds, `crates/larp-gpu/src/rtbuilds.rs`), always on, so the PR's `LARP_RT_BUILD_STATS` switch is not ported: an info line each report counting the host's ray-tracing builds by kind (calls; top levels, bottom levels in full, updates, rehydrates with their prims and MB; fresh, same-shape, same-input and refittable full bottom builds; top levels rebuilt with no bottom level changed; instance table uploads and barriers). In `LARP_CARD_TIMES` runs each kind gets a card zone of its own. |
| `LARP_RT_TOP_BATCH=1` | The top levels of one build call share one upload of the bottom levels' table and one barrier before their instance passes. |
| `LARP_RT_FEWER_BARRIERS=1` | The ray-tracing builds leave out three barriers others cover: the one before a call of top levels alone (not with `LARP_RT_NARROW_BARRIERS`), the one beside the post-build transition, and the last one when no compacted size was copied. |
| `LARP_BARRIER_SUBSUME=1` | A global barrier that another of the same title barrier call covers (every stage and access it orders) is left out, with or without `LARP_BARRIER_DEDUP`. |
| `LARP_SUBMIT_TRIMS=1` | What submissions let go of goes to the reaper thread in batches (one entry a send, not one an object), the reaper with room for 256 MB and 256 batches at normal priority; upload arenas of 32 MB with pieces up to 16 MB; small texture uploads cut from the list's scratch memory instead of an upload buffer each; allocators given back outside their lock. |
| `LARP_COPY_PARALLEL=1` | A submission's large run of copy-queue copies (256 or more after joining) is recorded on up to four threads, the later runs behind a barrier on one more list, all sent in one call. |
| `LARP_OPT_SKIP_UNTOUCHED_LISTS=1` | A title command list with nothing recorded on it (no work, no barrier, no occlusion query) is left out of its submission (Logan, larpcity/larp #1230). |
| `LARP_EARLY_COPY_SIGNAL=1` | The copy queue is signalled right after a submission's small and heap copies, so it starts on them while the rest is prepared (larpcity/larp #1161). |
| `LARP_UNMAP_AFTER_COPIES=1` | Tile unmaps of reserved buffers wait for every copy-queue write sent so far (vanya890, larpcity/larp #2378). |
| `LARP_DRAW_DEDUP=1` | Draw state set again as it stands is not sent again (topology, viewports, scissors, blend factor, stencil reference, depth bounds, shading rate, vertex and index buffers; larpcity/larp #1557), root constants send only the words that changed (gamingwithhomie #1065), and a list's repeated refresh asks skip its lock. |
| `LARP_INDIRECT_CLAMP_FAST=1` | The indirect-argument clamp's compute pass charges a group whose records all fit in one step and counts its diagnostics once a group (eyyun, larpcity/larp #1477 with its saturation fix). |
| `LARP_BIG_CARD_COPIES=1` | Host copies of the game's buffers in the card's memory up to 4 GiB (from 1) and mapped windows up to 8 GiB (from 4), still under the card's budget: for 16-24 GB cards. |
| `LARP_DETILE_LUT=1` | Textures copy a mip outside the tail one 64 KB/4 KB/256 B block at a time with precomputed swizzle tables, rows sharing a 64-byte line copied together (upstream #1716). The same bytes as the row copy (tested); falls back to it when a block lies past the memory given. |
| `LARP_DSP_REAL_FFT=1` | The reverb's transforms run as half-size real FFTs, about half the work, the same output up to float rounding (gamingwithhomie #1824). |
| `LARP_FILES_FAST_DRIVES=0` | On by default since 1.3 (`=0` turns it off). A game path on a drive letter nothing mounted is passed on without taking the drives' lock or converting it (RussianSanta12, #1952). |
| `LARP_DEFER_UNUSED_COMPUTE=1` | The PR's `LARP_PIPELINE_TIERS` is the same change as PR #261, already in 1.3, so it is not a switch of its own: `LARP_DEFER_UNUSED_COMPUTE=1` makes the compute pipelines no earlier run dispatched with in the background after the hold, and the listed pipelines are always queued largest first (a cold first start went from 13.0 to 8.4 min in the PR). 1.3's worker tiers (menu, play, `LARP_PLAY_COMPILERS`) set the worker count. `LARP_PSO_CSV=<file>`: one row per program from the offline `larp translate --pipelines`. |

Also from the PR: modes `3` and `4` of `LARP_RT_FAST_TRACE` (on the breaking list) and the post-build barrier of
`LARP_RT_NARROW_BARRIERS` (both above). On by default, as fixes with nothing to choose: paths on `\\?\` and UNC roots
and drive-root mounts translated correctly (#1952); a destroyed descriptor heap's cached views go with it (#1836); a
slot given back keeps a new owner's resource (#1735); the diagnostics allocator's realloc race (#2537); host lists'
ray-tracing, mesh, depth-bounds, resolve and shading-rate calls without a QueryInterface each time.

## PR #289 ports (1.3)

From Nipeno's pull request #289 on the public repository (GPL-3.0), ported by hand onto 1.3. Both writes in place
are on by default since 1.3 RC4 (the owner's A/B with the other RC4 defaults: 1 % lows 24.3 -> 33.3 fps, long frames
4.6 -> 0 a minute); `=0` turns each off. Each switch is read once at start. They need GPU upload heaps (Windows 11
24H2 or later with Resizable BAR; Windows 11 22H2 and 23H2 have none): without them, or with `LARP_CARD_MAP=off`
or `cvv`, the fed heap and the objects stay in the card's own memory and go up through the copy queue whatever the
switches say.

| Switch | What it does |
|---|---|
| `LARP_HEAP_DIRECT` (on; `=0` off) | The fed graphics heap's card buffer is made in card memory the CPU maps (GPU_UPLOAD), and the game's announcements are written into it in place, with no copy-queue copy for the next submission to wait for. Per 64 KiB stripe, a range is still queued as before while a copy into its stripe has not run, or while the host submission that was first to see its last write in place is running. Writes in place are numbered by the host submission's cut (where `Host::submit` takes the fed heap's copies, on `larp-submit-ahead` with submit-ahead on), so a write reaches exactly the submissions a queued copy would have. Not with `LARP_HEAPFEED_SHARDS`. A line every 5 s: `the fed graphics heap written in place (LARP_HEAP_DIRECT) per frame: ...` (ranges in place, those made while title calls waited for submit-ahead, ranges queued and why). Diagnostics builds: with `LARP_HEAP_CHECK=1` the card buffer is compared with what the feed put there. |
| `LARP_OBJECT_DIRECT` (on; `=0` off) | A buffer object's copy is made in card memory the CPU maps, and the whole object is written there in place at a write lock's close, by the same rule (the object as one stripe); else its upload is queued as before. Its writes go over the bus on the thread that closes the lock (about 14 MB a frame in the PR). A line every 5 s: `buffer objects written in place at their closes (LARP_OBJECT_DIRECT) per frame: ...`. |
| `LARP_CARD_SPLIT=<hash>,<hash>` | With `LARP_CARD_TIMES=1`: the draws of pipelines with one of these programs take a card mark just before and just after the draw call, so the draw's own time (`...: the draw`) stands apart from its preparation and what follows (`...: after the draw`); the first twelve say what ended their stretch. With `LARP_CARD_TIMES=1` alone, the game's copies, barriers, clears, resolves and query resolves and a list close's own work get marks of their own too. |
| `LARP_CPU_SAMPLE_START=<file>` | With `LARP_CPU_SAMPLE`: sampling begins when this file appears (checked four times a second), in place of `LARP_CPU_SAMPLE_FROM`, for unattended runs. |
| `warm+<seconds>s` | In `LARP_INPUT_SCRIPT` files: a step's time counted from when the game gets its input back after "Loading cached pipelines". |

Also from the PR, as fixes: `LARP_UPSCALER=0` leaves the game's own upscaler as `off` does; the on-demand capture's
run length is `LARP_CAPTURE_RUN` (was `LARP_CAPTURE_FRAMES`, which lists frame numbers); stall reports name waits
on the card-work and descriptor-view locks; two per-draw counters no longer write a shared cache line in release
builds.

## Indirect draws in runs (LARP_INDIRECT_BATCH, on by default)

`LARP_INDIRECT_BATCH` (on; `=0` off): consecutive `ExecuteIndirect` calls of one game command list are executed on
the card as one when nothing else of that list comes between them and they read consecutive records of the same
signature of one draw argument (draw, indexed draw or mesh dispatch), with no count buffer: one execution of the
first call with the sum of their records, the same draws in the same order. Dispatches, executions with a count
buffer, and everything after a dropped refused pipeline's dispatch (when every record is bounded on the card) go one
by one as before; a joined execution that cannot run (its records leave the game buffer that holds the first one)
goes call by call. A line every 5 s: `indirect runs (LARP_INDIRECT_BATCH=1) the last 5 s, per frame: ...` (the
game's indirect executions by kind, how many the card got, the runs joined from two or more calls and the calls in
them). The rules and why they keep the work the same are in the doc of `crates/larp-gpu/src/indirect_runs.rs`.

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
  `dred-next-start` in the pipeline cache folder). Since 1.3 a release build
  marks the command trail only where a list's program changes (not at every
  draw); the report reads the commands after a mark as running its program.
- `LARP_REFUSE_PIPELINES=<hash>[:all],...` (a test switch): the listed
  compute programs' pipelines are taken as refused, without asking the
  driver; `:all` refuses the conservative retry too.
- `larp translate --conservative` translates as the retry does
  (`LARP_HOST_MIN_WAVE=32 LARP_HOST_MAX_WAVE=32` for an NVIDIA card).

## First-start pipeline hold (sozialamt, PR #261, 1.3)

After a translator change, a driver update or a fresh cache the game is held at its menu ("Compiling pipelines")
while every compute pipeline and the other pipelines it is held for are compiled. From sozialamt's PR #261:

- **Largest first (on).** The listed pipelines are queued compute first, as before, and within each kind the
  largest programs first, so no long compile starts last and keeps the menu waiting for one pipeline at the end.
- **More workers while the menu waits (on).** While the game is held at its menu for its pipelines, one pipeline
  worker per logical processor (2 to 32; 16 on an 8-core, 16-thread CPU) compiles at once; once the hold is over
  (`pipelines: every queued one is made, the title gets its input`) three quarters of them (2 to 24, 12 there) as
  before, so play keeps its CPU headroom. The start's line `host pipeline workers: started` says `workers` (at the
  menu) and `in_play`. `LARP_THREADS_AUTO=0` keeps the old count at the menu too; `LARP_PRELOAD_THREADS=<n>` (or
  `low`, `medium`, `high`, `max`) sets one count for both.

| Variable | Default | Effect |
|---|---|---|
| `LARP_DEFER_UNUSED_COMPUTE` | off | `1`: compute pipelines no earlier run dispatched with (not in `used-pipelines.txt`, about half of the 2,682) are made in the background, behind the rest, by at most a quarter of the workers, and the menu is not held for them (the PR's default; its `LARP_HOLD_UNUSED_COMPUTE=1` was the way back). A dispatch that needs one not made yet asks for it ahead of the queue. A first start (no used list) still holds for all. Log: `pipelines: listed compute pipelines no earlier run dispatched with are made in the background` (`deferred`), `pipelines: a deferred compute pipeline was asked for before it was made` (`in_play`, `so_far`; the first 20, then every 50th), `pipelines: a dispatch dropped, its deferred compute pipeline not made yet` (first 10, then every 100th), `pipelines: deferred compute at the end of the hold` and `pipelines: the deferred compute pipelines are made` (totals) |
| `LARP_DXIL_SALT` | off | developer switch: `<text>` adds a salt to every translated program's DXIL (its `llvm.ident`), so neither larp's translation and pipeline caches nor the driver's own shader cache (NVIDIA's DXCache) have anything for it and every pipeline is compiled cold, as on a first start after a translator change; a new value for each cold test run. New cache entries are written beside the old ones (more disk). Not for play |
| `LARP_PSO_CSV` | off | `larp translate --pipelines`: `<file>` gets one CSV row per program (stage, label, DXIL bytes, translation ms, host pipeline creation ms, ok); with `--pipelines` the summary also says the creation ms summed by kind and the process's user and kernel processor time |

## Pipeline chunks (LARP_CHUNKS, on by default)

New in 1.3 (not in 1.2.4). On by default, with the Atlas; `LARP_CHUNKS=0` turns them off.

The first time a run enters a place, the title asks for that place's pipelines at the draw and they are made
then (a hitch, or draws skipped while the workers make them). The chunks learn, by playing, which pipelines are
first asked for in which cell of the world (25 m x 25 m x 8 m, by the player's position read from the title's
globals), and make the pipelines of the cells around the player in the background before the title asks: on
foot 0-50 m at once and 50-100 m lazily, in a vehicle 0-100 m and 100-150 m. Pipelines used everywhere (the
general set) are made at the menu and kept; place-bound ones are released once every place they were seen is
300 m (on foot) or 400 m (in a vehicle) away, and made again on return.

- With the chunks on, the graphics pipelines of the used list (`LARP_WARM=used`, the default: every one an
  earlier run drew, made at the menu and kept for the whole run) are no longer made at the menu: the chunks make
  them by place. Compute pipelines and quad mask variants are made at the menu as before. So the menu's hold is
  shorter and memory no longer grows with every place ever visited, but the first run with the chunks (an empty
  library) makes the world's pipelines at their first draw, and learns them.
- Learned per player, beside the pipeline blobs (`LARP_CACHE_DIR`, `pipelines`): `chunk-pipelines.txt`
  (`cx cy cz key` a line), `chunk-general.txt` (`key reason`), `chunk-last-position.txt`. Nothing of it is
  shipped. Delete them to start learning again.
- The player position is known for the Xbox Series master build only (`larp_game::hooks::PlayerPosition`);
  for another exe the log says so and the chunks stay off.
- Log lines: `pipeline chunks: player` (every 2 s), `pipeline chunks: ahead`, `pipeline chunks: released out of
  range`, `pipeline chunks: general pipelines queued at the menu`, `pipeline chunks: since the start` (every
  30 s: `first_uses_ready`, `first_uses_ahead_not_ready`, `first_uses_not_ahead`, `first_uses_made_otherwise`,
  `draws_skipped_while_made`, `released_out_of_range`, `asked_again_after_release_ready` / `_late`,
  `noted_again`, `general`, `held_ahead`, `private_gb`), `pipelines: a making took long` (100 ms or more).
- Lists beside the library, one run each: `chunk-asks.tsv` (every first ask: where, ready / late / not ahead),
  `chunk-slow.tsv`, and with `LARP_CHUNKS_ACTIVE=1` `chunk-timeline.tsv` and `chunk-usage.tsv`.

| Variable | Default | Effect |
|---|---|---|
| `LARP_CHUNKS` | on | `0` turns the system off (learning, making ahead, release) |
| `LARP_CHUNKS_RELEASE` | on with the chunks | `0` keeps everything made ahead |
| `LARP_CHUNKS_MAX` | 8000 | most pipelines held made ahead at once |
| `LARP_PIPELINES_CAP` | off | Being tested. A bound on the host pipelines held for draws, whatever the PC's RAM (`LARP_PIPELINES_RELEASE` acts only at commit 85% or private bytes 70% of the RAM, which a PC with much RAM may never reach). `1`: 20,000 (about 2.6 GB at 134 KB each); `<n>`: n; `<n>mb`: about n MB; at least 2,000. Every 30 s, while more are held than the cap, the least recently used go down to a tenth under it, at most 2,048 a pass: first those not in the general set, unused 2 minutes and with no known cell within 150 m (250 m in a vehicle), then general ones unused 5 minutes. One asked for again waits for its blob (the draw is not skipped) and no longer joins the general set, so it can go again. Never released: compute pipelines, bakes, quad mask variants. Needs the chunks on. Log: `LARP_PIPELINES_CAP: host pipelines held over the cap` / `back under the cap`; the memory watch's summary adds `cap (LARP_PIPELINES_CAP=N): held H at the last look, released R`; a warning once if a pass over the cap could release nothing |
| `LARP_CHUNKS_ACTIVE` | off | `1`: the first-ask counts and the timeline and usage lists, also with the chunks off (for an A/B) |
| `LARP_CHUNKS_PROBE` | off | `1` writes raw memory words (`chunk-probe.csv`), to find the position field in another exe |
| `LARP_CHUNKS_ATLAS` | on (`1`) | `1`: the Atlas beside the learned library; `only`: the Atlas alone (the library is not read, learned or written; the general set stays); `0` off |

**The Atlas (`LARP_CHUNKS_ATLAS`, on by default since 1.3).** A second source beside the learned library, from the
Atlas package: for every 25 m x 25 m cell (x, y only: every floor of a building is one cell) the material
effects of the map objects placed there, and for every effect the pipeline keys of its passes. The cells in the
player's near and far rings hand those keys to the workers after the library's, so a place never visited is made
ahead too; release keeps what an Atlas cell within 300 m / 400 m still wants. It reads two tables,
`atlas-effects.txt` (`e <effect> <p|s> <key>`) and `atlas-cells.txt` (`c <cx> <cy> <all ids|-> <plain ids|->`):
from the pipeline cache folder (beside the blobs, `<LARP_CACHE_DIR>\pipelines`) if both are there (new tables
tried without a rebuild), else the ones built into larp.exe. They are made from the game's own files with the
package's tools and are never in the repository nor shipped as files: a build with `LARP_ATLAS_DIR` naming the
folder that holds them packs them into the program, compressed (`crates/larp-gpu/build.rs`; set and a table
missing, the build fails; unset, the program has none). The built-in tables fit game build 1.0.2.1 only and are
not used with another exe. One log line names the source, `pipeline chunks: atlas tables: embedded (built
<date>, N effects, M cells)` or `pipeline chunks: atlas tables: from <folder>`; with neither the Atlas stays off
with one log line (`pipeline chunks: no atlas tables`). With it on,
pipelines handed over and never asked for are dropped once 300 m / 400 m from where they were handed over and no
cell in range wants them (`dropped_ahead_out_of_range` in the summary), so they no longer fill
`LARP_CHUNKS_MAX`. A test-only tool writes the cache's keys for the table builder:
`LARP_KEYDUMP_DIR=<cache>\pipelines LARP_KEYDUMP_OUT=<file> cargo test -p larp-gpu --release --lib keydump -- --ignored`.

The package's map viewer (`tools/chunkmap`: HTML and Python) is not in the repository: the asset policy admits
neither. Its tiles are a community map under CC BY 4.0 (CREDITS.md names it).

## Atlas mid-layer: streamed textures (off by default, being tested)

New in 1.3. The Atlas's texture side, from the Atlas mid-layer package. A streamed texture is named by its mip
file (the hash of its path) and its index in that file, the same pair across runs and the game's own name for it
in its texture pools, so offline tools can tie what the game streams to the map's materials and places. The
player's position comes from the chunks' thread (with the chunks off, a small thread of its own reads it while
one of these switches is on). With all of them unset nothing here runs and nothing changes.

- Files beside the pipeline blobs (`<LARP_CACHE_DIR>\pipelines`), one run each unless said: `tex-links.tsv`
  (`LARP_TEX_LINKS=1`: each texture's first hand-out and each finer one, with its shape and where the player
  stood), `tex-drops.tsv` (either switch: every kept texture dropped and every one asked for again after its drop),
  `tex-places.tsv` (any `LARP_MIDLAYER_BUDGET` mode: each texture's places, learned across runs; delete it to
  start again). They name game content: keep them local.
- Log lines: `texture links: listed so far` (every 10,000 rows), `mid-layer budget: kept textures dropped [...]`
  (every 30 s: drops and bytes by class, how many were asked for again after their drop, and the A/B's measure
  `again_per_1000_drops`, counted the same way in every mode; `order_ms_*` for `1`, `pick_ms_*`,
  `picks_passed_oldest_over` and `picks_all_near` for `hybrid`), `the layer's memory on the host device` (with
  `LARP_VRAM_LINE=1`).

| Variable | Default | Effect |
|---|---|---|
| `LARP_TEX_LINKS` | off | `1`: lists the streamed textures handed out (`tex-links.tsv`) and the drops (`tex-drops.tsv`); changes nothing the game or the layer does |
| `LARP_MIDLAYER_BUDGET` | `atlas` (since 1.3 RC4) | Which kept mip texture leaves the card when bytes must go (the kept cap or the card's budget; how many bytes leave is unchanged). `0` (or `off`): oldest first, nothing learned or counted (the default before RC4). `age`: oldest first as with `0`, with the places learned and drops and re-reads counted (the A/B's baseline arm). `hybrid`: oldest first, but among the oldest eighth of the kept textures (1 to 64) one whose places are all within 300 m (400 m in a vehicle) of the player or of the point a vehicle is heading to is passed over; all near, the oldest goes. `1`: the package's order over the whole kept list: textures whose every place is beyond that range first, farthest first; then ones with no place yet and textures used everywhere, oldest first; near ones last. In the package's runs `1` caused more re-reads than oldest first (297 against 83 per 1,000 drops): an A/B only. `atlas` (also unset or any other value): the Atlas package's budget v2 (next section) |
| `LARP_MIDLAYER_KEEP` | off (today's cap) | `<MB>`: the kept textures' cap for the A/B, for example a larger kept store on a 12-16 GB card (today's: a 24th of the card's memory target, 128 MB to 1 GB). Same as a `LARP_KEPT_MAX_MB` number, which wins if both are set; the trim to the card's budget still holds |
| `LARP_CHUNKS_LEAD` | on with `LARP_MIDLAYER_BUDGET` | `0`: the budget does not count the point 6 s ahead of a moving vehicle (at most 250 m) as near |
| `LARP_VRAM_LINE` | off | `1`: the layer's card memory line (MB per pool on the card, free space in its heaps, the system's use and budget, what is on the card in no pool) every 30 s at info level, so a release build's log has it |
| `LARP_VRAM_LINE_S` | 30 | `1`-`30`: that line every so many seconds instead (bench: the card's and the PC's shared memory around a change of the upscaler mode) |

## Atlas package ports (1.3 RC4: six on by default)

From the Atlas package (Atlas, Mid-Layer, Loom; GPL-3.0-or-later, CREDITS.md), ported onto 1.3 by intent, each behind
its own switch. Since RC4 six are on by default (the owner's RC4 playtest with them on: "really good"):
`LARP_MIDLAYER_BUDGET` (`atlas` unless set; `=0` the old oldest-first order), `LARP_MIDLAYER_CAP`,
`LARP_DRIVER_CACHE_QUIET`, `LARP_COMPUTE_CHAIN_TEX`, `LARP_SYNC_AFTER_COMPUTE` and `LARP_RT_ENHANCED_BARRIERS`; `=0`
turns each off. `LARP_COMPUTE_CHAIN` alone and `LARP_BARRIER_COALESCE` stay off unless `=1`. The claims in the right
column are the package's own runs (an RTX 4070 12 GB, Series S profile, 1080p).

| Switch | What it does | The package's measure |
|---|---|---|
| `LARP_MIDLAYER_BUDGET=atlas` (default; `=0` off) | Mid-layer budget v2 (its C36, C37, C40): kept textures leave by the map's places first (`atlas-textures.txt`, from the pipeline cache folder or built in from `LARP_ATLAS_DIR`), then places learned in play at fine levels only (`tex-places-v2.tsv`); the keep range doubles per mip level (300 m on foot x 2^first, up to 3); textures kept under 150 frames (unknown ones under 600) are spared; mip files of the general families (`tex-general-pools.txt`) are general; in general and unknown the large fine levels leave before the small base levels; the order is made on the position thread, off the handles' lock, only near the cap. The 30 s budget line gains `atlas_known`, `coarse_not_learned` and `copy_ms_*` | drops -68 to -80 %, re-reads -85 % (base-level re-reads 5,824 to 89), texture submit 0.72 ms a frame |
| `LARP_MIDLAYER_CAP` (on; `=0` off) | The kept textures' cap grows into the card's unused room: the target less what is used besides them, the reserve and a 32nd of the target, at least today's cap (a 24th of the target) and at most a 12th of the target within 256 MB..1 GB; back to today's cap as soon as the card fills. A `LARP_KEPT_MAX_MB` number wins | with v2: VRAM 8.95-9.12 GiB on 12 GB, copy stall 9.5 to 1.1 ms (a 1.5 GiB ceiling had pushed it to 10.5 GiB) |
| `LARP_DRIVER_CACHE_QUIET` (on; `=0` off) | NVIDIA's driver shader cache views are taken out of the working set only at a quiet time: at the menu once the warm-up let the title go, or from 120 s after the world was first drawn; never during the warm-up or the world's first minutes. The re-trim under memory pressure is not held | first uses late 344 to 0 (trim at world entry against at the menu) |
| `LARP_COMPUTE_CHAIN=1` (off) | A title barrier inside a compute chain (only compute dispatches since a barrier that ordered all work, or all shading, for the same after) waits for compute only (SyncBefore COMPUTE_SHADING). Anything else recorded ends the chain | leaning positive, picture OK |
| `LARP_COMPUTE_CHAIN_TEX` (on; `=0` off) | The same for texture entries whose layout before compute can use (common, generic read, unordered, shader resource), and a call with a broad global entry starts a chain beside texture entries. Turns the chain on by itself | -1.77 ms active GPU (20.0 to 18.2), car 22 to 26 fps; 839 entries a frame narrowed |
| `LARP_BARRIER_COALESCE=1` (off) | Back-to-back title barrier calls with nothing between go to the host as one call (identical global entries once; split before a second entry on the same texture) | 0.6-1.0 calls a frame merged: below measurement |
| `LARP_SYNC_AFTER_COMPUTE` (on; `=0` off) | Title barriers recorded right before a compute dispatch have a shading-only SyncAfter narrowed to compute; one COMPUTE_SHADING to ALL_SHADING barrier is recorded before the list's next work that is not a dispatch (never on a compute list) | with the chain switches: 1,802 entries a frame narrowed, -2.23 ms world GPU |
| `LARP_RT_ENHANCED_BARRIERS` (on; `=0` off) | The ray-tracing builds' barriers on all UAV writes become scoped enhanced barriers: compute and builds before the builds, builds to compute, builds and copies after them, compute to compute at the instance arrays, copies after a size copy only; the one beside the size copy's transition goes. Graphics work in flight is not waited for | about 90 full waits a frame gone (1.45 ms a frame of builds) |

The log says each once at start (the default-on ones: "on by default (=0 turns it off)"); with any of the four barrier switches, `barriers: Loom per frame over the last 30 s`
counts title calls, entries narrowed, calls merged and graphics waits owed.

## dilih-stable 1.4.1 ports (ATLAS GPU pieces and LarpCeption)

From dilih-stable 1.4.1 (RicerBoy/DropItLikeItsHot, tag v1.4.1, e8a552a; CREDITS.md), ported by hand, each behind its
own switch with 1.4.1's default: on unless `=0` (or `off`), except where the row says otherwise.

| Switch | What it does |
|---|---|
| `LARP_RT_POST_BUILD_SYNC` (on; `=0` off) | With `LARP_RT_ENHANCED_BARRIERS` (on by default): the barrier after the ray-tracing builds also waits for the position copies' compute writes recorded beside them, and on graphics lists orders every shader stage after it (pixel and vertex shaders that read a structure), not compute alone (`rt.rs` `post_build_syncs`). Logged once at start. LarpCeption a521335 by way of 1.4.1. |
| `LARP_RT_LEAN` (on; `=0` off) | The table of bottom-level ray-tracing structures that the top-level builds read is made in one pass, holding each buffer the structures lie in once; and a build call's decoded inputs, instance arrays and build scratch reuse buffers that earlier lists have finished with (up to 32 kept, 64 MB in all; at most 32 MB each) instead of making new ones each call (`rt.rs` `live_lean`, `transient`). Logged once at start. LarpCeption 7dbdce8 and a521335 by way of 1.4.1. |
| `LARP_DEEP_BARRIERS` (on; `=0` off) | Three narrowings of the title's barriers on top of Loom (`barriers/deep.rs`): a global entry Loom buffers that a wider buffered one covers in both syncs and both accesses is left out (split barriers and no-access ones only when identical); before a dispatch, a texture entry into GENERIC_READ after shading stages and the host's copy stage gets SyncAfter COMPUTE_SHADING with the copy stage kept, its graphics read owed as Loom's own narrowing does (with `LARP_SYNC_AFTER_COMPUTE`); a title call's texture entry from read-only accesses to read-only accesses in one layout (no discard) is left out, and SyncBefore of one leaving a render target or depth write that names all work or all shading becomes the render target or depth stage. The Atlas package's Loom C46 and C51A/C51B. Check for flicker or missing effects. |
| `LARP_RT_PARALLEL_BUILDS` (on; `=0` off; with `LARP_RT_ENHANCED_BARRIERS`) | The global barrier after a build call of one level (bottom levels alone or top levels alone, no compacted size copied on the card) is held on the list with the address ranges its builds wrote (structures and scratch). The next such call of the same level with ranges that meet none of them and nothing recorded between leaves out its barrier before the builds, so both calls' builds run side by side. The held barrier is recorded before any title call that records work, a title barrier, a wait of the layer's own, a structure copy, a call of the other level or with ranges that meet, and the list's close (`barriers/rtpar.rs`); it has the syncs of the barrier it stands for (`LARP_RT_POST_BUILD_SYNC`). Its post-build buffer then takes no transitions. Line every 30 s with the Loom line: `LARP_RT_PARALLEL_BUILDS per frame`. The Atlas package's Loom C50A/C65A/C66/C67A. Check ray-traced shadows and reflections on moving cars and people. |
| `LARP_NARROW_INDIRECT` (on; `=0` off) | (1.2's C24) The title's barriers that order execute-indirect keep their own scopes (not widened to compute shading and shader resource for the indirect clamp), so later compute dispatches do not wait on them; the clamp waits for its own read of the record before it runs (`barriers/clampwait.rs`, `Wait::ClampBefore`). `LARP_CLAMP_WAIT_NARROW=1` (off; 1.2's C51C) makes that wait name only what can write a record (compute, copies, UAV clears). 1.4.1's `LARP_SYNC_AFTER_COPY` is not here. |
| `LARP_WDDM_BATCH` (on; `=0` off) | The lists of the layer's own that the texture events close for the graphics queue each submission (the mip handles' copies and the texture events' uploads) go to the queue in one `ExecuteCommandLists` call at the end of the texture events' drain, in their order, instead of one call each (`host/preludes.rs`). Line every 30 s: `LARP_WDDM_BATCH: ... calls a frame left out`. The Atlas package's Loom C63, narrowed (the title objects' uploads and the prepend onto the title's submission are left out). |
| `LARP_PIPELINE_BUDGET_FIX` (on; `=0` off) | The half-second a frame may wait for pipelines belongs to the newest frame a wait began in: a recording thread still on an older frame gets none of it and does not start that frame's budget again. Without it, threads on two adjacent frames each found the other's frame in the count and began it anew, so one frame could wait longer than the budget (`pipeline/make.rs` `budget_take_newest`). LarpCeption 57fa115 (after LarpCity #4270/#4283) by way of 1.4.1. |
| `LARP_LPT_DYNAMIC_POP=1` (off here; on by default in 1.4.1) | With `LARP_SUBRENDER_LPT` on: render phases that wait on a dependency can move too. At a batch's start, those whose dependency is already met count with the others; at each worker's pop, the heaviest phase that is ready by then (3 ms or more and heavier than the queue's head, or any ready one when the head still waits on its dependency) is taken first, and the rest keep their order. Weights are each phase's measured processor time (a moving average by phase and function; the fixed table until measured). Guards: only ready phases move (dependency semaphore met), only within 60 task numbers of the lowest still queued, never past the batch's end, and at most the recording threads less two run out of turn at once. Not on light frames (`LARP_SUBRENDER_LPT_MIN_DRAWS`). Log: `subrender LPT: dynamic pop (LARP_LPT_DYNAMIC_POP=1) ...` and every minute `subrender LPT: dynamic pops so far`. Off here until measured in game (an earlier dynamic pop, SFL-Larp's, moved phases with unmet dependencies). `LARP_SUBRENDER_GANTT=<file>` (off) writes each phase's start and end per recording thread to a CSV file. |

## Shadow tile balance cap

`LARP_TILE_ALLOC_PATCH=1` (off; 32-lane cards): a console compute program's two tile-list allocations
(`buffer_atomic_add` at offsets 0 and 32 of one buffer) are rewritten so each lane takes its own slot, as
the 64-lane console wave did in one step.

`LARP_TILE_BALANCE_CAP=1` stops `CS_ShadowTileBalanceRTCost`'s loops after
1,024 rounds instead of 4,096 (Darner's default; cafe measured 0.88 ms less a
frame on an RTX 2080 Ti). Off by default: with it, run LA2 showed the sun
shadow in 16 x 16 tile staircases that grew over the run (shorts, railings).

## Lamp shadow atlas layout (A/B)

`LARP_SHADOW_ATLAS_LAYOUT` (on by default, `=0` turns it off; ray-traced local shadows Medium, High or Ultra): the shadow-mask
atlas of the lamp shadows is written and read as `round(63 sqrt(v)) << 2 | min(class, 3)` by every pass
of it, so the tiled lighting's `byte / 255` reads the visibility (the console's `class << 6 | value`
lit shadowed pixels at 25 to 75 %, by their history count). Two translated passes take code rules
(`crates/larp-shader/src/emit/by_hash/shadow_atlas.rs`); the seven replacements of the path take their
`<hash>.compute.atlas.dxil` variants, compiled from `LARP_SHADERS_DIR` `replace-atlas` (local, not in the
repository) into `target/shader-replace`. Off, the variants are not read and the default files keep
their plain-visibility copies. After larpcity/larp PR #3096.

## Periodic frame reset (A/B)

`LARP_FRAME_RESET_MINUTES=<n>` (off; 1 to 600): every `n` minutes of play the title's frame reset is
asked for (`g_frame_reset_request`, as an upscaler change asks for it), with no setting changed: the
render thread gives its alias pool back and makes its targets, pools and passes again
(`crates/larp-gpu/src/periodic_reset.rs`). Soft shadows above Low draw 16 x 16 blocks that grow over a
session and go when the setting is changed, which runs this reset; this tells whether what grows is
state the reset makes again, and works round it meanwhile. Each reset is a hitch. Soft shadows left at default
run at larp's Low (see Console defaults).

## Older cards (GeForce GTX 10)

At the start the log's `host GPU` line has the card's features and a warning follows for each
one it lacks. A GTX 1080 Ti (Pascal) lacks mesh shaders
(every mesh draw is dropped: most of the world is not drawn yet), ray tracing tier 1.1 (host
ray tracing is off and the ray-traced programs are not run; `LARP_SOFTWARE_RT=1` walks the
game's own structures in software instead, slowly and untested), barycentrics and a pixel program's stencil reference output (programs that
need them are not run), GPU upload heaps and DLSS (FSR upscales instead, also where DLSS was
asked for). Not tested on such a card. `LARP_PRETEND_GPU=pascal` hides those features of a
newer card, and holds its memory budget to 10,496 MB, to try the same paths on it.

## Drive bench (LARP_DRIVE_BENCH, off; from dilih-stable 1.4.1)

`LARP_DRIVE_BENCH=1` (off by default: nothing is installed) plays the game for you: Enter through the menus, the clock
frozen at 12:00, a warp to a fixed start, then a noclip fly round a fixed 4,698.6 m loop at 20 m/s, with the lap
times in `tp-log.txt` and every frame of the fly in `frames.csv`. `drive_score.py` (on dilih-stable's dev branch `1.4-atlas`, not here: the file policy takes no Python) scores one run or an A/B.
One build of the game only: every address is checked first, and on another build it stops with a `STOP:` line and
writes nothing. All of it, with the output files and how to score them: docs/DRIVE-BENCH.md.

| Switch | What it does |
|---|---|
| `LARP_DRIVE_BENCH=1` | Turns the bench on. Read once at start. |
| `LARP_DRIVE_LAPS=<n>` | Laps of the loop, 1-100 (default 2). |
| `LARP_DRIVE_SPEED=<m/s>` | Speed in metres a second of real time (default 20). |
| `LARP_DRIVE_STEP=<m>` | A fixed number of metres a frame instead of a speed (a frame-locked route). |
| `LARP_DRIVE_UP=<m>` | Metres above the road during the fly (default 6). |
| `LARP_DRIVE_SETTLE=<s>` | Seconds at the start point before the fly (default 60). |
| `LARP_DRIVE_TAPS=0` | No short W/S taps every 5 s during the fly (they keep the player awake; on by default). |
| `LARP_DRIVE_BOOT=<s>` | Seconds allowed to reach the world before giving up (default 600). |
| `LARP_DRIVE_GOD=1` | Stop the fly at once if a death or respawn is seen (damage itself is not blocked). |
| `LARP_DRIVE_DIR=<folder>` | Output folder (default: the folder of `LARP_DRIVE_DONE`). |
| `LARP_DRIVE_DONE=<file>` | File written at the end, with the reason (finished, or a `STOP:` line). |

## Upscaler mode changes in a bench run (LARP_BENCH_UPSCALER_SWITCH, unset)

`LARP_BENCH_UPSCALER_SWITCH=<mode>@<seconds>,...` (for example `quality@90,balanced@180`) changes the upscaler mode to each
`<mode>` that many seconds after the player is first in the game world, the way F10 changes it (the title's frame
reset the layer asks for), without writing settings.ini. Each change is logged (`settings script: upscaler_mode = ...`
and the menu's `menu: upscaler_mode a -> b`). Unset, it does nothing. For measuring what a change of mode in play does
to the card's memory and speed.

## Menu hover guards (from dilih-stable 1.4.1)

`LARP_MENU_POINTER=hover` (off; nothing here sets it) moves the focus in the game's menus under the mouse. 1.4.1's
guards against the crash some players had opening the pause menu, Options or F10 with it on: no walk while the F10
menu is open or its key is down, nor for a second after it opens or closes; the screens must hold still 250 ms
(their signature now covers each screen's top node and root widget) and again after the walk before any focus
setter runs; the game's helpers are called only on objects with an 8-aligned vtable in the image whose first entry
and called entry are in the image too; the tree dump at each new steady menu only with `LARP_NATIVE_DIAG=1`.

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

## skuza-oss/vodka 0.6.2-0.7.1 stability fixes (cand/vodka, 14-dic-2026)

Ported by hand from skuza-oss/vodka (GPL-3.0-or-later) releases 0.6.2 (bc10254), 0.7.0 (ad61e45) and 0.7.1
(0585b40), one commit each. Each is on by default; `=0` gives the behaviour before the port.

| Switch | What it does |
|---|---|
| `LARP_PAIR_HAZARDS` (on; `=0` off) | A compute program of one 64-lane console wave per group whose chosen form runs it as two 32-lane host waves with a group barrier inside a loop each lane leaves on its own (the halves can reach different numbers of barriers: a possible GPU hang), or with two or more returning LDS counter atomics (each half takes them in its own order: particle emitters matched to the wrong textures and positions, blinking or wrong-textured smoke) is translated once more as lane pairs, one host wave carrying the whole console wave; the pairing now carries a one-wave group's group memory lane by lane and its barriers as they are (`bitcode/pairs.rs`). Where it cannot pair, a host of 32-lane waves refuses the program (`... lane pairs refused: <why>` in the log); a replacement with an `.interface` still runs. Part of the translation (the shader cache keys on it). vodka 0.7.1, after larpcity #4326, #6131 and #6509. |
| `LARP_SHADOW_RAYS_LDS_GUARD` (on; `=0` off) | The screen-space local shadow rays (CS_TraceShadowRays_ScreenSpaceOnlyFullRes, eb9a057a81d18c42) get the guard on reads of group memory by lanes that are idle (the same as `idle_lds_reads_of` gives other programs): a read past the array by a lane that left its loop no longer reaches other memory (grainy columns and square blocks in local ray-traced shadows). Part of the translation. vodka 0.7.0, after megafist-dragon (vodka #468) and tequila 94e3ef88. VODKA's other half of this fix, the ballot reuse in four rebuilt lamp shadow HLSL programs, is not ported: this fork's `.atlas.dxil` have no source here (see the log of `cand/vodka`). |
| `LARP_SHADER_CACHE_KEEP` (on; `=0` off) | A translation whose cache file cannot be written (disk full, a folder in the way, a locked file) is used anyway, kept in memory for the run, instead of the shader counting as "does not translate" and its draws being dropped for the whole run. The write is a temporary file renamed into place (`larp_pipeline::ShaderCache::store`); a later run writes it again. The heartbeat and `precompile` say how many were not written. vodka 0.7.1 (after Whiskey v0.1.1, @frizzynero). |
| `LARP_VOLUME_MIP_DEPTH` (on; `=0` off) | A 3D texture placed from a later mip (the title's in-place levels) gets that mip's depth, not the depth of level 0: the host texture's depth halves with each level dropped, as its width and height do, so its slices are not read past their end (the 3D depth layout). vodka 0.7.1, with its tests. |
| `LARP_THICK_SLABS` (now on; `=0` as before) | See above: the addrlib slab layout of thick 3D textures deeper than one block, which VODKA 0.7.1 ships by default (with oVolkra's fix, vodka PR #991). |
| `LARP_TEX_KEEP_WHOLE` (on; `=0` off) | An in-place texture change that is not whole (a piece of its new levels in no read, or of the levels it keeps not in the texture shown), or that keeps no level, does not replace a complete texture: the handle goes on showing the complete one it had (coarser, but with every piece). A handle that shows nothing complete yet still takes the partial one. vodka 0.7.1, without its recovery reads for volumes. |
| `LARP_RR_RESET_GUIDES` (on; `=0` off) | On a camera reset (a cut, a teleport, a loading screen) Ray Reconstruction takes only this frame's G-buffer as its guides (or the last frame's, the frame counter turning between bind and dispatch), not one bound up to `FRESH_FRAMES` before; and a reset frame without them goes to Super Resolution instead of the hold (#214), which would run the feature with the guides and camera of the scene before the cut. vodka 0.7.0 ("drop stale inputs on camera resets"). |
