# larp-dilih

larp-dilih runs the Xbox Series version of the game on Windows PCs. It is a compatibility layer: it runs the
console program on your PC and translates its graphics work to Direct3D 12 on your own graphics card, with DLSS or
FSR upscaling, frame generation, HDR, keyboard and mouse, PlayStation controller features and a launcher. It is a
fork in the larp family: CNF's larp with the DropItLikeItsHot (DILIH) work and fixes from other larp forks ported
in.

**Current version: 1.3.2.** Changes: [CHANGELOG.md](CHANGELOG.md). Known problems: [ISSUES.md](ISSUES.md).

**This repository and the release contain no game files, code or assets.** You need your own copy of the game
(the Xbox Series files). larp-dilih is not affiliated with or endorsed by the game's developer or publisher.

- [What you need](#what-you-need)
- [Quick start](#quick-start)
- [What's new in 1.3](#whats-new-in-13)
- [Bench results](#bench-results)
- [Settings](#settings)
- [Controls](#controls)
- [Troubleshooting](#troubleshooting)
- [Advanced: every switch](#advanced-every-switch)
- [Building from source](#building-from-source)
- [Credits](#credits)
- [Licence](#licence)

## What you need

- Windows 10 or 11, 64-bit.
- A DirectX 12 graphics card with ray tracing and mesh shaders: NVIDIA RTX 20 series or newer, AMD RX 6000 or
  newer, or Intel Arc. GeForce GTX 10 cards are not supported (they have no mesh shaders, so most of the world does
  not draw).
- 16 GB of RAM at least, 32 GB recommended. The game on an SSD.
- A current graphics driver. DLSS needs an NVIDIA RTX card; other cards use FSR.
- Resizable BAR on in the BIOS is recommended. On Windows 11 24H2 or later with Resizable BAR on, larp writes some
  of the game's data straight into card memory (faster); other PCs use a copy queue instead.

## Quick start

1. **Download** the release zip from this repository's [Releases](../../releases) page.
2. **Unzip it into a new, empty folder.** Not inside the game's folder and not in Program Files.
3. **Start `larp-launcher.exe`.** The first time it asks for the game's exe: pick `game_scarlett_master.exe` in
   the game's folder. If SmartScreen or an antivirus warns: the launcher is new and unsigned; the source is here.
4. **Pick a settings tier.** At the first start the launcher offers Low end, Medium or High end, with the one for
   your card already picked (8 GB cards and laptops: Low end; 10 to 12 GB: Medium; 16 GB and more: High end). You
   can change every setting afterwards.
5. **Press Play.** On an NVIDIA card the first Play asks once for administrator rights: larp puts a larger shader
   heap into its NVIDIA driver profile, which prevents GPU crashes. Say yes. If you say no, Play does not ask again,
   but an orange "NVIDIA shader heap not set" line stays above Play until Launcher > Advanced > **Set NVIDIA shader
   heap (admin)** sets it.
6. **Wait for the shaders once.** Before the game starts, the launcher prepares the game's shaders in a
   "Preparing shaders" window with a progress bar and the time left. The first time this is long (many minutes,
   longer on CPUs with fewer cores). Later it only does what changed: after an update, a driver update, some setting
   changes, or new pipelines from the last session. Cancel starts the game at once; the next Play goes on where it
   stopped. The first session in the world still makes some pipelines while you play, so expect some stutter at
   first; later starts are much faster.
7. **Play.** In the game, F10 opens larp's settings menu and F1 (or F9) the performance panel.

**Updating:** unzip the new version into a new folder beside the old one and start its launcher. It offers to bring
over your settings, saves (`data\`), shaders (`cache\`) and your own controls. Press Yes, or later Folders > **Bring
over from an older version…**. Nothing in the old folder is deleted.

## What's new in 1.3

The full list, with every switch, is in [CHANGELOG.md](CHANGELOG.md).

### Smoothness and performance

- **Far fewer long frames.** These changes are now on by default: the game's graphics heap and buffer objects
  written straight into card memory (PCs with GPU upload heaps), a new texture budget that lets streamed textures
  go by where they are on the map, kept textures sized to the card's spare memory, the driver's shader cache
  trimmed only at quiet times, narrower barriers between compute passes and ray-tracing builds, and the D3D12
  runtime's background shader work off. Together: 1% lows from 24.3 to 33.3 fps and long frames from 4.6 a minute to none, at the same average fps
  (see [Bench results](#bench-results)).
- **Smooth frame pacing is the default.** Frames come at one even rate instead of quick-slow-quick. It no longer
  locks slower PCs at 20 fps: a frame is held at most a fifth over the typical frame.
- **GPU submissions prepared on a thread of larp's own**, so the game's submit thread no longer spends about 8 to
  9 ms a frame inside them. Fewer clock reads, mesh pipelines compiled before first use and the buffer-view pass made
  ahead of the frame add about 7% fps on our pan test.
- **Shorter first-start wait.** Pipelines compile largest first and, while the game waits at its menu, on every
  logical processor. Pipeline chunks make the pipelines of the places around you before the game asks for them.
- **A steadier, closer time estimate while shaders are prepared.** "About N min left" now covers the whole job,
  learns this PC's own speed (kept in the cache, so the next Play starts from it), counts down smoothly between
  updates and never says 0 while work remains.
- **The shader cache cleans itself.** Old shader sets, pipelines of old drivers and leftovers of a crash are
  deleted in the background a few minutes into a game, and the cache is capped at 24 GB.
- **No stutter from the controller features when no PlayStation pad is connected.**

### Picture

- **Ray-tracing and shadow settings follow the console's own defaults instead of being locked.** Left at their
  default, they run what the game runs on the console you chose (Series X or Series S), except soft shadows and the
  ray-tracing structures, which larp runs at Low. Any value can be picked; one neither console uses is marked in F10
  and asks first, naming its known issue (see [Console defaults](#console-defaults-ray-tracing-and-shadows)). At
  the defaults hair casts its shadow in the sun and lamp shadows have no black blocks.
- **Water edges with DLSS:** DLSS now gets the game's mask for water and other moving surfaces, so no blue outline
  builds up along railings, poles and shores, and the old once-a-second reset that made the world flicker is off.
- **No more dimming and brightening at night:** the upscaler (DLSS, Ray Reconstruction, FSR) uses the game's own
  exposure. The old way is a setting now: **Upscaler auto exposure** (Launcher > Upscaling or F10 > Upscaling, off
  by default), taken at the next start.
- **Sharper interface at 1440p**, and no ghosting of the player and the car in fast camera turns with DLSS or frame
  generation.
- **Fixes in the world:** no sky rectangles on poles and trees, no 4 x 4 squares in reflections on water and glass,
  no sand sheets standing up through the water, no blocky smoke, fire or blood, and rain clouds bring rain.
- **DLSS with Ray Reconstruction is the default on RTX cards** (new installs): cleaner reflections, shadows and
  bounce light for about 2 ms a frame. RTX 20 and 30 cards use NVIDIA's lighter CNN model.
- **Native resolution with the game's own anti-aliasing:** Upscaler Off, Render scale 100%, and frame generation
  and sharpening still work.
- **HDR tone mappers work on more setups**, and the tone mapper is now a launcher row (Display, under HDR). Its
  shaders are read when the game starts: one turned on in F10 from Off is marked RESTART, and its peak and grading
  rows say "restart to apply" until the next start. Switching between tone mappers, or to Off, in a game that
  started with one still works at once.

### Stability

- **People no longer flash into a T-pose for a frame** (likely fixed: say if you still see it).
- **AMD: no GPU crash when drawing some weapons** (for example taking a rifle out of a car trunk).
- **AMD and Intel: a crash inside the graphics driver's shader compiler no longer closes the game** (#296). That
  one pipeline is left out and named in the log. The guard is on by default on AMD and Intel cards and off on
  NVIDIA.
- **Skodar frame generation no longer gets stuck at 2x** after the card runs short of video memory (#297).
- **No crash after about half an hour of play** ("index out of bounds"), plus several other crash fixes.
- **Cards with less than 10 GB show frame generation at 2x at most**: 3x and 4x filled 8 GB cards and reset the
  driver.
- **Audio:** no reverb crackle, no short cut-outs with frame generation on, and sound on a virtual audio device.
- **The game stays offline:** its own crash reporter no longer writes or uploads memory dumps.

### Controls

- **A new default keyboard layout:** melee on X, look up and down on I and K, phone and menu navigation on the arrow
  keys, map on M. It works on the game's default control scheme (1.2 needed Classic).
- **Rebind keys in the game: F10 > Controls.** Pick a situation (On foot, Driving, Weapon wheel, ...), then an
  action: A (Enter) listens for a key that replaces its keys, Right for one added to them. Shift, Ctrl or Alt with a
  key or mouse button makes a combination, and the mouse buttons and wheel can be bound. A key the situation already
  uses for something else is named, to keep on both, swap or cancel. Y puts an action back to the shipped keys. The
  change works at once and is written into `controls.ini`.
- **More default keys** (each can be rebound): P pauses (with Esc), CapsLock is focus (with T), Mouse4 opens and
  holds the weapon wheel (with Tab), Mouse5 takes cover (with Q). An older `controls.ini` gets them at the first
  Play, on lines you never changed.
- **Bikes lean on Shift (forward) and Ctrl (back).** So in a vehicle the handbrake is Space alone and duck is Z;
  a bicycle's sprint is V and its bell H; a plane's landing gear is G. Q no longer fires on bicycles and planes, and Ctrl
  no longer works a plane's landing gear or a bicycle's bell.
- **Held keys keep what they press when the situation changes:** the weapon wheel stays open while its key is held
  (#280), and a key held out of a car walks instead of pressing the throttle on.
- **Diagonals on keys are no stronger than a straight push** (no faster walking on W+D).
- **Alt+Enter and Alt+Tab are Windows' again:** they no longer jump, open the weapon wheel or turn the camera.
- **Very fast mouse flicks keep up:** a fast swipe no longer loses part of its turn or snaps back after a hitch, and
  the character no longer flicks while the camera blends into or out of first person.
- **First person:** the View (camera) button cycles the third-person views only (Close, Medium, Far). First person
  is F7, or, on a controller, **holding View** half a second: the **Hold for 1st person** option (Launcher > Controls
  or F10 > Controller; off by default). After F7 turned first person off, the next View press no longer brings it
  back.
- **The camera in charge is read** (the normal camera, the cinematic camera in a vehicle, cut-scenes) as groundwork
  for the controls; nothing changes with it yet.
- **Button prompts follow the device you use:** keyboard keys with keyboard and mouse, the pad's buttons with a
  controller (PlayStation symbols for a DualSense or DualShock 4).
- **Controller fixes:** R2 shoots again, and the other pad buttons keep working, with Keys reach = The game; the
  right stick turns the camera while you also use the mouse; the sticks work with native keyboard and mouse;
  keyboard and mouse no longer stop working after Alt+Tab or a touch of the controller.
- **DualSense:** haptics over USB on by default, haptics over Bluetooth (a test), a new F10 DualSense page,
  trigger rumble over the trigger resistance, rumble boost. The touchpad opens the map; L3 + Start opens F10.

### Launcher and menus

- **The settings tier picker** at the first start (Picture page > Settings tier to change it later).
- **Save a bug report:** one zip on your Desktop with everything we need (see
  [Troubleshooting](#troubleshooting)).
- **The NVIDIA shader heap is set before Play.** On NVIDIA cards Play checks it first and, where it needs
  administrator rights, asks once. Until it is set an orange "NVIDIA shader heap not set" line shows above Play;
  Advanced > **Set NVIDIA shader heap (admin)** sets it any time, and `configure.cmd` sets it too.
- **The launcher and F10 show only the settings you can change.** **Developer mode** (a box on the Advanced page,
  the same as `DEV=1` in Further switches) shows and unlocks everything, for testing only: it asks first, and a red
  DEVELOPER MODE shows above Play while it is on.
- **Launcher defaults now match the game:** the game's hidden menus off, VISE mods off, the vignette on, and Render
  scale (upscaler off) at the game's own default. Settings you chose before stay as chosen.
- **Exit Game in the pause menu is on by default:** Pause > Game > Exit closes the game to the desktop. F10 >
  Display turns it off (takes effect at the next start).
- **VISE** (a script extender and mod loader) installs from the Game page; its button also turns the VISE mods row
  on, and larp starts it.
- **Autosave:** the package ships a VISE script, `bin\vise\scripts\autosave.luau`, that saves the game every 5
  minutes (first save 2 minutes after loading). It runs once VISE is installed and on; delete the file to turn it off.
- Bring over finds older versions in nested folders; Reset controls resets the whole keyboard and mouse section;
  Enter makes a new line in Further switches.

## Bench results

Measured on 2026-12-09 for 1.3. Each row is one run with one change on top of the baseline; the last row is
everything together, as 1.3 ships it.

| Setting | Fit fps | 1% low | Long frames/min |
|---|---:|---:|---:|
| baseline (before) | 38.7 | 24.3 | 4.6 |
| heap writes in place | 39.0 | 28.4 | 1.6 |
| + buffer objects in place | 39.9 | 29.9 | 0.6 |
| texture budget v2 | 41.1 | 26.5 | 1.4 |
| + kept-texture cap + quiet driver trims | 39.6 | 31.6 | 0.6 |
| compute barrier narrowing | 41.1 | 26.5 | 1.8 |
| RT build barriers | 39.6 | 28.1 | 2.2 |
| D3D12 background shader work off | 38.4 | 27.7 | 2.0 |
| **all of the above (1.3 default)** | **38.9** | **33.3** | **0.0** |

**In short:** average fps is unchanged within noise (single runs differ by about ±2 fps), 1% lows are up 37%, and
long frames went from 4.6 a minute to none.

**How it was measured:**

- RTX 5080, 1440p output, DLSS Quality (Super Resolution, no Ray Reconstruction), no frame generation, 60 fps cap.
  Frame pacing was set to cap for measuring (players get smooth pacing by default).
- A fixed save at a fixed spot (a house on the coast), and 5 minutes of continuous side-to-side camera pans in each
  run. One run per setting.
- **Fit fps:** the frame rate fitted at a fixed draw count (a line fit of fps against the scene's draws), so runs
  that saw busier or quieter views compare fairly.
- **1% low** and **long frames** (over 50 ms) per minute come from PresentMon-style frame times.

The earlier record, 1.2.3 at its defaults, was 33.9 fps with Ray Reconstruction on. That is a different mode (Ray
Reconstruction costs about 2 ms a frame), so it is not directly comparable with the table.

## Settings

### The launcher

The launcher's pages: **Game** (the game's exe, console, first person, intro, the game's hidden menus, VISE mods),
**Display** (resolution, window, monitor, HDR and its tone mapper, HUD), **Upscaling** (DLSS or FSR, quality, Ray
Reconstruction, sharpening, upscaler auto exposure), **Frame generation** (frame rate cap, frame generation and its
generator), **Picture** (ray tracing, the game's screen effects, exposure, texture detail, the settings tier),
**Controls**, **Folders** (cache, saves, key bindings, bring over, clean old cache) and **Advanced** (Further
switches, Prepare shaders, Set NVIDIA shader heap (admin), Developer mode and the rest). Right-click a row to put it
back to its default.

The upscaler, its quality, sharpening, exposure, upscaler auto exposure, the HDR tone mapper, frame generation,
frame rate cap, texture detail and first person are the same settings as the F10 menu's: a change in one shows in
the other. Launcher settings live in `%LOCALAPPDATA%\larp-launcher\launcher.ini`, its logs in
`%LOCALAPPDATA%\larp-launcher\logs`.

### Recommended settings

| Setting | Recommended | Why |
|---|---|---|
| Frame rate cap | **60** (the default) | 30 and 40 hold the game's real frames at that rate however fast your card is; frame generation adds pictures, not responsiveness. |
| Frame pacing | **Smooth** (the default; F10 > Display) | Even frame times. `Cap` is the cap alone. |
| Upscaler | **DLSS** on RTX cards, **FSR** elsewhere | DLSS Quality on 16 GB cards; Balanced on 10 to 12 GB; Performance on 8 GB cards and laptops. |
| Ray Reconstruction | On (the default on RTX) or Off | On: cleaner ray tracing. Off: about 2 ms a frame faster (our benches run with it off). |
| Frame generation | **2x** with the Automatic generator | Automatic is Skodar on RTX 40/50 cards, DLSS on RTX 20/30 cards with the MFG Unlocker, and FSR on other cards. |
| Texture detail | **Full**; **1 level down** on 8 to 12 GB cards if memory fills | Each level down takes about three quarters off the nearest textures' memory. |
| Ray tracing | **Auto** (the default) | The console's own, with larp's Low structures, as the benches ran. |
| HDR | HDR10 when Windows' HDR is on | Then pick a tone mapper (Launcher > Display, or F10 > Display): RenoDRT, ACES, DICE, Reinhard or the game's curve (off by default). |

More frame generation. The frame generators are **Skodar** (DLSS frame generation through NVIDIA Streamline, which
shows and paces the frames; the default where the card runs it), **DLSS** (DLSS frame generation shown and paced by
larp, or through Streamline with the Frame gen. backend row), **FSR**, **MVFG** and **Ditto**. Only what the card
can do limits them:

| Card | Without the MFG Unlocker | With the MFG Unlocker |
|---|---|---|
| RTX 50 | Skodar / DLSS up to 4x | the same (not needed) |
| RTX 40 | Skodar / DLSS 2x | Skodar / DLSS up to 4x |
| RTX 20 and 30 | FSR (DLSS upscales) | DLSS 2x (Streamline refuses Skodar on these cards, #247) |
| GTX, AMD, Intel | FSR | FSR |

- **FSR** makes 2x and **MVFG** up to 4x on any card.
- **RTX 40, 3x and 4x without the mod:** `dlss_mfg_unlock = on` (F10 > Frame generation, shown on RTX 40 cards; off
  by default) offers 3x and 4x with Skodar or the Streamline backend. RTX 40 has no hardware frame pacing past 2x.
- **Cards under 10 GB** are held to 2x (3x and 4x filled 8 GB cards until the driver reset them);
  `LARP_FG_SMALL_CARD_ANY=1` in Further switches lifts it.
- On a base of about 30 fps the generated pictures come unevenly; keep Frame pacing at Smooth (the default).
- Generated frames make motion smoother; they do not make the game respond faster.

### The F10 menu

F10 (or L3 + Start on a controller) opens larp's settings over the game: display, upscaling, frame generation,
the World page (weather, time of day, field of view), the DualSense page, **Controls** (rebind keys) and more. Pad:
up and down move, left and right change a value, LB and RB turn pages, B closes. Keyboard: the arrows, Enter,
Escape, Page Up and Page Down. F10 shows only the settings you can change there; a page with hidden rows says so at
its foot. Exit Game (F10 > Display, on by default) puts an Exit item in the game's pause menu (Pause > Game);
a change takes effect at the next start.

F1 or F9 shows the performance panel: frame rate and time, lows, the card, CPU and memory.

### Console defaults (ray tracing and shadows)

The ray-tracing and shadow settings are not locked. Left at their default (the launcher's Ray tracing row at
**Auto**), each runs the game's own value for the console chosen on the Game page (Xbox Series X or Series S),
except two that larp runs at Low:

| Setting (F10 > Ray tracing; global illumination: F10 > Detail) | Series S | Series X | larp default | Known issue |
|---|---|---|---|---|
| Global illumination quality | Medium | Medium | the console's | Ultra: an 8 x 8 grid on cars and glass (PR #248) |
| Ray-tracing structure quality | Low | High | **Low** | |
| Ray-traced sun shadows | Low | Low | the console's | above Low: hair casts no shadow in the sun |
| Ray-traced local (lamp) shadows | Low | Low | the console's | above Low: black 16 x 16 blocks in lamp shadows (#244) |
| Ray-traced distant lights | Off | Off | the console's | |
| Ray-traced moving shadows | On | On | the console's | |
| Soft shadows | High | High | **Low** | above Low: 16 x 16 shadow blocks (#180) |

Larp runs the structures at Low because Series X's High costs card time (every bench and the 1.3 numbers ran at
Low), and soft shadows at Low because the consoles' High shows the #180 blocks.

**Since 1.3.1** the ray-tracing structures and the ray-traced sun and lamp shadows are held at Low (their default)
again, as in 1.3 RC4: settings files of older builds often held Medium for them, which cost about 12% fps. In a
player's run `settings.ini` takes only `default` or `low` for these three (another value is refused with a line in
the log and runs the default), F10 does not show their rows, and the launcher's Ray tracing row offers Auto, Low and
Custom (an Ultra, High or Medium chosen before runs as Auto). Developer mode allows every value. What follows holds for the other settings, and for these three
in Developer mode.

Any value can be picked in the launcher, F10 or `settings.ini`. F10 marks a value that is neither larp's default
nor a console's: `non-console`, or its known issue. Picking such a value asks first, in F10 (A applies, B keeps the
old value) and in the launcher (OK or Cancel). The launcher's other Ray tracing presets (Ultra, High, Medium, Low)
keep sun and lamp shadows at Low and set the structures; Ultra, High and Medium set values the consoles don't use,
so they ask first. A mix set in F10 shows as Custom, and Play leaves it alone.

**For testing only:** Launcher > Advanced > **Developer mode** (the same as `DEV=1` in Further switches) shows
every row and unlocks the few test switches known to break the game. It asks first; while it is on a red DEVELOPER
MODE shows above Play, and the log and F10's header say so. Not for normal play.

## Controls

A controller is recommended. Xbox pads work as they are; a DualSense, DualSense Edge or DualShock 4 works over USB
or Bluetooth, without Steam Input or DS4Windows.

Pick how you play at the top of the launcher's Controls page, **Play with: Keyboard & Mouse** or **Controller**; the
page then shows only that mode's options. With Keyboard & Mouse a controller still works when you pick it up.

### Keyboard and mouse

Click into the game's window to capture the mouse; the mouse turns the camera 1:1, with raw input and no
acceleration. **Use the game's default control scheme** (in the game: Settings > Controls > Control scheme). If you
play on Classic, put `control_scheme = classic` under `[mouse]` in `controls.ini`.

| Keys | On foot | In a vehicle |
|---|---|---|
| W A S D | move | gas, brake, steer |
| Mouse1 / Mouse2 | shoot / aim | shoot |
| Shift / Space | run / jump | lean forward (motorbike) / handbrake |
| Ctrl | crouch (tap), rest (hold) | lean back (motorbike) |
| C | crouch | look behind |
| Z | rest (hold) | duck |
| E, F | interact | get in or out |
| X | melee | melee |
| R | reload | radio menu (hold) |
| Q, Mouse5 | cover | refuel (Q) |
| Tab, Mouse4 (hold) | weapon wheel | weapon wheel |
| M | map (hold); a tap is the View button (next camera view) | the same |
| Y | phone | phone |
| Arrow keys | the D-pad: phone and menu navigation | the D-pad |
| I / K | look up / down | look up / down |
| J | detonate | detonate |
| H / L | | horn / headlights |
| G / U | objective / minigame mode | |
| T, CapsLock | focus | focus |
| Esc, P | pause | pause |
| F7 | first person on and off | first person on and off |

In a plane or helicopter W and S are the throttle, A and D yaw, I and K pitch, J and L roll and G the landing gear.
On a bicycle Shift and Ctrl lean forward and back, V sprints, Space bunnyhops and H rings the bell. larp keeps F1
and F9 (performance panel), F2 (lets the mouse go), F7 (first person) and F10 (its menu) for itself, and Alt+Enter
and Alt+Tab are Windows'.

Every key is in `controls.ini` beside the launcher. Change them in the game with **F10 > Controls**, or in the file
(the launcher's Controls page shows them; **Reset controls** puts them back).

- **Simple controller layout:** the same keys in every situation, like a controller, with I, J, K and L turning the
  camera so keys alone can play. Folders > Mouse and keys > Change... > Simple controller layout.
- **Sensitivity:** the launcher's Look, Aiming and Vehicle sensitivity rows, and four rows in F10.

### Controllers

- **Button prompts** follow the device you use: keyboard keys after a key or the mouse, the pad's buttons after a
  pad (PlayStation symbols for a DualSense or DualShock 4, Xbox's for other pads). Xbox, PlayStation and Keyboard
  fix them (Controls page or F10).
- **DualSense:** adaptive triggers, haptics over USB (on by default), haptics over Bluetooth (a test, on by default),
  the game's light bar colours, rumble boost and the F10 DualSense page. A DualShock 4 gets the light bar and rumble.
- The touchpad press opens the map. L3 + Start opens F10.

### First person

- The View (camera) button, on a pad or M on the keyboard, cycles the third-person views only: Close, Medium, Far.
- **F7** switches first person on and off, on foot and in a vehicle.
- **On a controller:** turn on **Hold for 1st person** (Launcher > Controls, or F10 > Controller, at once; off by
  default). Then holding the camera button (View on Xbox, Create or the touchpad press on PlayStation) half a second
  switches first person on and off as F7 does; short taps still cycle the third-person views. In menus, the map and
  pause the button works as before.
- The launcher's First person row (Game page) and F10 > Display set it too.

## Troubleshooting

**Before anything:** use the newest release and a current graphics driver, and read [ISSUES.md](ISSUES.md).

**The game closes with a GPU crash ("device removed", 0x887A0005).**
- NVIDIA: make sure the shader heap is set. If the orange line **"NVIDIA shader heap not set"** shows above Play,
  use Launcher > Advanced > **Set NVIDIA shader heap (admin)** and say yes to Windows' prompt. Without the launcher,
  run `configure.cmd` in larp's folder: it sets it too (Enter keeps the game folder it already has). It applies from
  the next start of the game.
- Cards with 8 to 12 GB: see the memory tips below.
- Turn frame generation down to 2x or off and see if it stops.
- If it happens again, send a bug report: after a crash larp turns on GPU breadcrumbs for the next start, which
  name the command that failed.

**Stutter or crashes on 8 to 12 GB cards (memory).**
- Texture detail **1 level down** (Picture page or F10), and a lower upscaler quality.
- Frame generation 2x at most (cards under 10 GB are held to 2x).
- **Video memory limit** (Advanced page) leaves room for OBS, a browser or a second program.
- If "Memory running low - save and restart soon" shows at the top of the screen, do that.

**The game runs at 30 fps, or feels slow even with frame generation.** Check the **Frame rate cap**: at 30 or 40 the
game's real frames are held there however fast your card is, and frame generation only adds pictures between them.
Set it to **60**.

**Frame generation on an RTX 20 or 30 card.** NVIDIA offers DLSS frame generation on RTX 40 and 50 cards; on RTX 20
and 30 cards FSR generates the frames. The **MFG Unlocker** is a third-party mod (not part of larp) that unlocks DLSS
frame generation on cards NVIDIA does not offer it on (2x on RTX 20/30; 3x and 4x on RTX 40). The **MFG Unlocker**
button on the Frame generation page downloads its latest release from its GitHub page, checks it against the
release's checksums and turns the **MFG Unlocker** row on. Then Automatic (or DLSS) uses DLSS frame generation, at
most 2x on RTX 20/30. Skodar goes through Streamline, which refuses RTX 20/30 cards with the unlocker too: there the
game uses DLSS in its place.

**Black blocks in shadows, or hair without a shadow in the sun.** Put the ray-tracing and shadow settings back to
their defaults (the launcher's Ray tracing row at Auto; right-click a row for its default). F10 marks the values
with a known issue (see [Console defaults](#console-defaults-ray-tracing-and-shadows)).

**No sound, for example after a GPU crash.** A graphics driver reset can take the sound device on your monitor or TV
(HDMI or DisplayPort audio) with it. Check Windows' sound output, then start the game again. If your default device
refuses the game's spatial audio (a virtual audio device, for example), larp tries stereo and then your other
playback devices, headphones first.

**The cache folder is large, or something looks wrong right after an update.** The cache cleans itself a few
minutes into each game and is capped at 24 GB. Folders > **Clean old cache** does it now and shows the cache's size.
Delete the whole `cache\` folder only to troubleshoot a crash or missing objects right after an update: the next
start prepares all shaders again (long).

**Keys do the wrong thing** (Shift jumps, Space punches): set the game to its default control scheme, or see
[Keyboard and mouse](#keyboard-and-mouse). To change a key, use F10 > Controls.

**Filing a bug.** Press **Save a bug report** (under Play in the launcher). It makes one zip on your Desktop with
your newest logs, your settings, `BUILD.txt` and your PC's details (Windows, CPU, RAM, card and driver, displays),
and shows it in Explorer. No saves, cache or game files are in it, your Windows user name is taken out of paths,
and nothing is uploaded. Open an issue, attach the zip, and say what you saw and how to make it happen.
[AGENTS.md](AGENTS.md) has the details.

## Advanced: every switch

Every `LARP_*` switch, the launcher's and F10's inner workings, the shader and cache steps, memory, audio and
ray-tracing switches, the ports from other larp forks and the tester package are in
**[docs/SWITCHES.md](docs/SWITCHES.md)**. Put a switch in Launcher > Advanced > **Further switches**, one
`NAME=value` a line (the `LARP_` prefix is optional). Test switches are off by default; some need Developer mode.

Also in docs/: [asset-policy.md](docs/asset-policy.md) (what the repository may hold) and
[vendor-support.md](docs/vendor-support.md) (AMD, NVIDIA and Intel cards; AMD and Intel processors).

## Building from source

You need Windows 10/11 x64, Rust (the version in `rust-toolchain.toml`), a C++17 compiler and `dxc`.

```powershell
cargo build --release -p larp           # larp.exe
.\scripts\get-runtime.ps1               # the D3D12 Agility SDK runtime, SDL3, FSR, DLSS and fonts beside it
.\scripts\build-launcher.ps1            # larp-launcher.exe
.\scripts\check.ps1                     # clippy with warnings as errors, and the tests, before a push
```

The replacement shaders are not in the repository and are not distributed by it (they are translations of the
game's own shader programs; see [docs/asset-policy.md](docs/asset-policy.md)). A build without them still runs, with
the translator's own output in their place. The details, and the tester package (`scripts\package-testers.ps1`),
are in [docs/SWITCHES.md](docs/SWITCHES.md#building).

## Credits

larp-dilih is CNF's larp with DropItLikeItsHot's work and many community fixes ported in.
**[CREDITS.md](CREDITS.md) names the projects and people it builds on, with their licences.** Also:

- **[XCL](https://github.com/ivall/xcl)** by ivall and its contributors (GPL-2.0-only) was used as a reference for
  how the same title behaves under another layer. Fixes inspired by it were written anew.
- **Darner** (TrustNo1/Darner) by TrustNo1 and its contributors (GPL-3.0) is the source of the mouse and keyboard
  support: the bindings, the 1:1 look hook and the map and menu hooks were ported from its v2026.12.04.01 release.
- Includes Atlas Package (Atlas, Mid-Layer, Loom) — GPL-3.0-or-later.

## Licence

larp-dilih is GPL-3.0-or-later: see [LICENSE](LICENSE). The release package holds no source code; its
`SOURCE-OFFER.txt` (GPL-3.0 section 6(b)) says how to get it. The release also ships Microsoft's D3D12 Agility SDK
runtime and Visual C++ runtime, NVIDIA DLSS and Streamline and AMD FidelityFX. They are not covered by the GPL:
their own licences are in the package's `licenses\` folder.
