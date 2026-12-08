# larp-dilih changelog

## 1.2.4.2 (2026-12-08)
- **DualSense: adaptive triggers, R2 notch, PS5 rumble and the game's light bar also for a pad connected after the
  start** (#239). They came on only when a DualSense was listed when the game started, so a pad plugged in later, or
  a Bluetooth pad that woke late, got none. Now the hooks wait in standby and come on when a DualSense (USB or
  Bluetooth) connects, and go off again when it goes. The log says once, and again on change, whether trigger
  effects are sent and whether the write to the pad (HID or `SDL_SendGamepadEffect`) went out.
- **Launcher: Skodar and DLSS frame generation are no longer forced back to FSR on RTX 20/30 cards with the MFG
  Unlocker on.** The game asks NVIDIA's driver, which says yes with the unlocker, and still falls back to FSR frame
  generation by itself when it says no. Before, the launcher reset the choice to Automatic by the card's name.
- **Keyboard: button prompts name the key of the situation you are in.** A prompt showed one key for every
  situation (on-foot keys first), so it could say Shift in a menu where Enter is the key, or Space at a petrol pump in
  a car. Now on foot, in a car, in menus, the weapon wheel and so on each show their own keys.
- **Keyboard: Q refuels and repairs at a petrol station** (#230). The pump wants the controller's X button, and no
  driving key pressed it. New `[vehicle]` line in controls.ini: `refuel = Q | held`.
- **Keyboard: a leftover "Mouse and keys" (bindings.ini) path no longer turns off mouse look** (#231). When that file
  does not read (for example it is a controls.ini), larp says so in the log and uses controls.ini with 1:1 mouse look.
  The launcher clears a path whose file is gone, and the empty row now reads "(not set: controls.ini)".
- **Keyboard: more keys from #231.** Enter and Backspace confirm and go back on the phone and keypads (controls.ini
  `[general]` `pad_a = Enter`, `pad_b = Backspace`; they are the controller's A and B everywhere, so on foot
  Enter also runs and Backspace is melee). Q switches between weapons and items in the weapon wheel
  (`[tab_menu]` `switch_tab = Q`). `pad_*` and `dpad_*` lines (any controller button, the D-pad too) now work in
  every section of controls.ini, `[general]` included.

## 1.2.4.1 (2026-12-08)
- **Fixes a crash after about an hour on large graphics cards: video memory kept growing.** On a 24 GB card the
  memory used went from 14 GB to over 20 GB in 40 minutes and the game crashed (device removed) after 100 minutes.
  Three things changed:
  - The cache of texture detail the game let go is now capped on every card, at a 24th of the memory target
    (128 MB to 1 GB; about 870 MB on a 24 GB card). Before, cards over 12 GB had no cap and it grew by 6 GB or more.
    `kept_auto_cap = off` (`LARP_KEPT_AUTO_CAP=0`) turns the cap off; `kept_textures` or `LARP_KEPT_MAX_MB` set your
    own, which also works when Windows reports no budget for the card (larpcity/larp #2544).
  - Empty texture memory blocks kept for reuse are given back once the card is over 85% of its budget (before: only
    past 94%, so up to 8 GB could stay held).
  - The memory watch no longer trims a card that is simply full: it trims only past the card's budget
    (`LARP_MEM_TRIM_PCT=90` for the old point), and "Memory running low" needs 3 looks in a row (from DelusionFix).
    Its 10-minute log line now says what acted: what the texture cache's cap and the budget dropped, how often empty
    blocks were given back, and the trims.
- **TV screens and textures no longer flash green while loading** (setsumi-vrc, larpcity #1818): a texture not
  loaded yet shows plain grey instead.
- **Phone photos are no longer black** (laranjeirajulianoo, larpcity #2259): the copy that saves a photo waits for the
  finished picture.
- **Screen gradient can't be turned off for now: it broke the sky around the sun (#203).** The launcher's row is held
  On and `LARP_NO_SCREEN_GRADIENT=1` is ignored (one log line) unless `LARP_DEV=1`.
- `LARP_RT_NARROW_BARRIERS=1`: the ray-tracing instance table waits for all the game's writes again (funk-larp
  13fdf3c31); off by default, unchanged.
- **Keyboard: E gets in and out of vehicles** (and interacts on foot; F still works too). Shift sprints and Space jumps, as before.
- **Launcher: DLSS no longer locked on PCs with two graphics cards** (an Intel Arc laptop with a docked RTX showed
  "RTX cards only" and was held on FSR): it now looks only at the cards Windows reports present and working, and
  takes an NVIDIA RTX among them first.

## 1.2.4 (2026-12-07)
- **Frame generation on every NVIDIA card:** RTX 20/30 get FSR frame generation with DLSS upscaling (and Ray
  Reconstruction); GTX cards get FSR upscaling and frame generation. DLSS or Skodar frame generation chosen on a card
  that cannot run it (it needs an RTX 40/50) now gives FSR frame generation instead of none, in the game, the F10 menu
  and the launcher, whose lists mark those choices "RTX 40/50 only" (DLSS upscaling "RTX cards only" on GTX).
- **NVIDIA CVV is no longer an option** (launcher, F10): it measured slower than Windows' GPU upload heaps (23.3 against
  25.5 fps). `LARP_CVV` now needs `LARP_DEV=1`.
- **Launcher: MFG Unlocker button** (Frame generation page): downloads the latest MFG Unlocker
  (github.com/dashdogy/MFG-Unlocker, MIT, not part of larp), checks the zip and the DLL against the release's
  SHA256SUMS.txt, installs it as `bin\mfg\winmm.dll` and turns the MFG Unlocker row on. Press it again to update.
- **Launcher: bring over from an older version**: unzip an update into a new folder and start its launcher; it
  offers to bring over the older folder's settings and saves (`data\`, copied), shaders (`cache\`, moved on the same
  drive, else copied with a progress bar) and your own `controls.ini`. Also on the Folders page. What it replaces is
  kept as `.before-carry-over-<date>`; nothing in the old folder is deleted.
- **Keyboard and mouse, better defaults:** keys that pressed nothing now work: holster (X, a tap of LB), objective
  (G, D-pad Down) and ducking in a car (Ctrl). Keys that pressed the wrong thing are fixed against the game's own
  actions: detonate (J) is D-pad Right, the radio menu while driving (R) the D-pad Left vehicle menu, headlights (L)
  a tap of B (D-pad Right did nothing), switch shoulder while aiming (E) D-pad Left (it took cover), the weapon
  wheel's mouse wheel steps through items, and the parachute opens on A with its brakes on the triggers.
- **Cycling has its own keys:** on a bicycle the [bicycle] section of controls.ini is used (before: [vehicle]).
- **Mouse sensitivity per situation:** besides the look sensitivity, one for aiming, one for vehicles and one for
  aircraft (times the look's), in controls.ini, settings.ini, the F10 menu's Controller page (taken at once) and
  the launcher (look, aiming, vehicle). The lowest is now 0.1, for mice of very high DPI.
- **Mouse wheel:** one press a notch, 150 ms apart, so a fast scroll no longer runs notches together; high-resolution
  wheels count whole notches.
- **Left click shoots; melee is V:** on foot a left click no longer shoots and punches at once. The keymap's old way
  is an option: `melee_on_mouse1 = with_shoot` in controls.ini, or the launcher's "Left click on foot: Shoot and
  melee".
- **Set the game's control scheme to Classic** (Settings > Controls > Control scheme) for keyboard and mouse: the
  keys are laid out for it, and larp can neither read nor change the game's scheme. The launcher's Keyboard and
  mouse section and its key-bindings list say so.
- **Native keyboard and mouse (experimental, off by default):** the game's own controls can read the keys and mouse,
  as on a PC, instead of a stand-in controller (Night6767's native-truekeys; launcher: "Keys reach: The game",
  or `LARP_NATIVE_INPUT=1`). larp makes its bindings from your controls.ini; what it cannot bind natively stays as
  before. Not tried in play in this build yet.
- **Launcher, Controls page:** a "Keyboard and mouse" section with the mouse rows, the new sensitivity and left-click
  rows, the key-bindings list of every situation (the built-in keymap with your controls.ini over it), and buttons to
  open controls.ini (made from the default if missing) and to reset it to the default (your file kept as
  controls.ini.bak).
- **Launcher: a sidebar of pages** (by uwutaube, #222): Game, Display, Upscaling, Frame generation, Picture,
  Controls, Folders and Advanced in one smaller, darker window (the Advanced window is gone); each page's entry shows
  what it is set to. No setting, value or default changed, and settings.ini's lines keep their order.
- **NVIDIA: black, grey or flickering objects fixed.** Cars, signs, faces, terrain and trees that turned black or grey
  or flashed on NVIDIA cards, more and more the longer you played, now keep their look. The driver handed some pixel
  programs an older draw's values; larp now reads those values in a way the driver cannot get wrong (one extra read
  per program, NVIDIA only). Shaders are translated once more on the first start. `LARP_NV_USER_ZERO=0` turns it off
  for comparing. Ported from larpcity/larp#2811 by cafeoh, tests by PoPoGH (#3112).
- **Heap ahead on by default** (`LARP_HEAP_AHEAD`, `0` turns it off): the next buffer heap is made on a worker
  before a pool runs out, not on a game thread at that moment. On the porch bench it won both interleaved pairs:
  33.3 against 31.7 fps on average, and about half the long frames (1.1 against 2.3 a minute).
- larp.exe and the launcher now have the DILIH logo as their icon (the F10 menu's ember drop mark on graphite), in
  Explorer, on the taskbar and in the title bar of the game's and the launcher's windows. It is drawn from code at
  build time (`apps/larp/src/icon.rs`); no image file is kept in the repository.
- **Safe settings:** the game never runs on a setting known to break it or one that makes no sense, from
  settings.ini, F10, the launcher, the game's own menu, `LARP_*` variables or `larp run` options; the nearest safe
  value runs and the log says so once (README, "Safe settings"). `LARP_NVIDIA_SHADOW_REPLACE=1` (blocky shadows)
  and `LARP_AMD_GLASS_PREPASS=1` (AMD crash) now need `LARP_DEV=1`; out-of-range variables are held to their range;
  frame generation is off while the upscaler is off; DLSS, DLSS/Skodar frame generation and Reflex choices are not
  offered on cards without them; memory budgets under 1536 MB or above the card's memory are corrected.
- **Any resolution:** `resolution` is now in settings.ini, the F10 Display page and the launcher (Auto, larp's
  sizes, the display's modes, Custom). `auto` (larp.exe's default) is the display's desktop size; any WxH from
  1280x720 to 8K works, with 16:10, 21:9, 32:9, 5K and 8K listed; odd sides are rounded to a multiple of 8, 4:3 and
  5:4 shown as 16:9 with bars, and every size but the game's own five becomes a native display mode. Above 4K the
  render size stays within 4K's pixels. The back-buffer pool has one owner, sized per output (no more "back-buffer
  pool size not patched" warning). Shorthands (`1440p`, `4k`) after TrinityForever15; every custom size native after
  Tom Stefanou; the indirect split's tests from Testarossa. See README, Resolutions.
- **Fed heap: announcements under several locks** (`LARP_HEAPFEED_SHARDS=<n>`, 2-16, off by default): the title's
  cache write-backs and draw records queue their copies to the card under n locks by 64 KiB stripe of the heap
  instead of one lock every title thread waited for (about 10 ms of CPU a frame spent waiting in a 60 s sample at
  Jason's porch). The copies of each byte keep their order; the card buffer ends the same.
- **Faster inflate for streamed data** (`LARP_INFLATE=fast`, off by default): DirectStorage's zlib streams inflated
  by libdeflate (libdeflater, Apache-2.0; libdeflate, MIT; built from C) in one call into the destination instead of
  zlib-rs (about 7 ms of CPU a frame on the dstorage threads at Jason's porch). Same bytes and the same failures.
- **Binds: fewer list notes** (`LARP_BIND_FAST=1`, off by default): a bind back to a pipeline its list already had
  skips telling the list its name and keeping it and its root signature again. Unconditional: a host list remembers
  the 32 copies it held last instead of 8, so binds find them without the list's lock more often.
- **NVIDIA shader heap sized properly** (against 0x887A0005 device-removed crashes): the driver profile setting
  0x001ABC0F is a heap size, not a flag. It is now 2048 MiB on cards with 12 GB or more and 1024 MiB below (as
  larpcity's `nv-profile --mb`); a larger size set on purpose is kept, and the 1536 / 3072 MiB that earlier builds
  made by OR-ing 1024 MiB into an existing value are put right.
- **Blocky shoreline water fixed, on by default** (`LARP_WATER_CLEAR=0` turns it off; picture clean and speed unchanged
  in four interleaved porch runs). **Picture switches for player reports on 1.2.3:** `LARP_WATER_CLEAR` zeroes the shallow-water
  simulation's targets (water set A) on the card where the title clears them through CPU pointers that here reach
  only readback buffers; they kept whatever their memory held, and the simulation around the player and near the
  shore started from that (DelusionFix v1.6.0, the clear by larp-dan). `LARP_NO_VIGNETTE=tint` leaves out the
  vignette's darkening but keeps its radial edge colour, the suspect for focus mode's missing waves with Vignette:
  Off (`1`, the launcher's Off, leaves out both as before).
- **Store fix: an add-on or store query could read past a table and crash or misbehave** (Skodar, larp-dilih 1.2.2
  Skodar build): the offline store now answers the five result calls it lacked (consumable balance and
  fulfillment, purchase, redeem and product pages) with the store's offline error, as the calls before them do.
- **Shaders are prepared before play:** Play first makes the game's shaders and pipelines with the game closed, on
  every core, in a "Preparing shaders" window with a progress bar and the time left, then starts the game. It runs
  only when something changed (first install, a larp, game or driver update, other settings, new pipelines the last
  session used) and returns in about 3 seconds otherwise; Cancel plays right away. The first session after a fresh
  install still makes its pipelines while it plays (they need what a run records); every Play after it makes them
  first. Setting: Advanced > Prepare shaders and F10 > Display (auto, on, off).
- **Crash fix: lower resolutions no longer end the game at start** (a breakpoint, 0x80000003, at title+0x247af2d,
  seen in a player's crash log): the title's back-buffer pool breaks when smaller back buffers leave more than 2 MiB
  of it unused; that check is removed and the pool raised to 192 MiB (Bad3r, from larp-linux 9a1a24e).
- **Dynamic weather fix, on by default** (sov87, PR #209): weather progresses and seasons follow story progress
  again: timed weather transitions no longer leave a permanent forced-weather lock, seasonal weather is looked up
  in the active season's day patterns, the day-0 pattern wraparound and the title's empty weather-reset stub are
  fixed, saves whose season fell behind the story catch up, and weather frozen by a finished script is released in
  free roam (never during missions). `LARP_WEATHER_FIX=0` turns it off. Retail build 1.0.2.1 only.
- **The F10 menu and the F9 panel in larp-dilih's own look** ("DILIH Heat"): see-through graphite panels with cut
  corners, the ember accent and the drop mark, text in Chakra Petch, Inter and JetBrains Mono (SIL OFL 1.1, in
  `bin\fonts`), drawn at the output's size so it is sharp at 1080p, 1440p and 4K. The menu has pages by topic
  (Display, Upscaling, Ray tracing, Detail, Frame generation, Controller, Performance overlay, About) instead of
  Picture / Untested; settings whose effect is not tested carry an UNTESTED mark, those taken at the next start a
  RESTART mark. Left / right step a value (A sets it, B cancels), Y (Delete) puts it back to its default, LB / RB
  change the page; the prompts show PlayStation's symbols with a PlayStation pad. About opens the log folder.
  settings.ini's keys and sections are unchanged.
- **Performance panel: position, size, layout, background** (F10, Performance overlay; settings.ini `perf_position`,
  `perf_size`, `perf_layout`, `perf_background`; position and size also on the launcher's Display page): any
  corner or the middle of the top or bottom edge, 75% to 200%, full or compact (frame rate and time alone),
  see-through or solid. Taken at once.
- **PlayStation 4 and 5 controllers work better:** a DualSense's adaptive triggers and light bar now work with the tester
  package (SDL3.dll beside larp.exe, which before kept them still), and the game's effects reach the right trigger
  (L2 effects went to R2) at the right strength: weapon resistance, the PlayStation version's R2 notch when driving,
  trigger rumble, and the light bar colours the game sets (police lights). New: the PlayStation version's rumble
  between the two motors, haptics on a DualSense connected by USB (off by default: `ds_haptics = on`), and a trigger
  strength (`ds_trigger_strength`: 100%, 75%, 50%, 25%). Triggers are released and rumble stops when the game loses
  focus and when it ends (a crash, Ctrl+C or the window closed too), so no trigger stays stiff. Rumble can be turned
  off (`pad_rumble = off`); an Xbox One or Series pad gets the game's trigger rumble on its trigger motors. The log
  names each controller at the start (SDL or XInput, and its type). Ported from larp-frontier RC1, which carries
  larp 1.2.0's PS5 controller work from lobomfz/VIctory-xmem#273 (CREDITS).
- **DualShock 4 first-class:** its light bar shows the game's colours too (magenta, police red and blue, amber) through
  SDL and larp's own reader (USB and Bluetooth); `ds_lightbar` fixes a colour or turns it off for either pad. A
  DualShock 4 keeps its own rumble (the PS5 split is the DualSense's alone) and is never sent trigger effects or
  haptics. Checked on a real DualShock 4 over Bluetooth, through SDL and through larp's own reader: rumble and the
  light bar colours. `larp pads --test` rumbles each pad and shows the light bar colours, for support.
- **Launcher, Controls page:** rows for Rumble, Adaptive triggers, Trigger strength, Haptics and Light bar, and a line
  naming the connected controllers (from `larp pads`), with a note when SDL3.dll is missing; with a DualShock 4 the
  DualSense-only rows are greyed out. The sidebar shows the controller in front ("DualSense", "DualShock 4", "Xbox" or
  "Keyboard"). The window is a little taller for the rows.
- **Controller page:** button prompts (`button_prompts`), DualSense adaptive triggers (`ds_triggers`) and lightbar
  (`ds_lightbar`) in settings.ini and F10, taken at the next start; `LARP_PROMPTS`, `LARP_DS_TRIGGERS` and
  `LARP_DS_LIGHTBAR` still win.
- The panels are laid over the picture by a small blend draw, recorded only while one shows; with none shown a
  present still reads one flag and nothing else.
- **Fixed on NVIDIA: blocky shadows and dark skin after a restart.** NVIDIA's driver numbers static samplers in
  the order they are first made, and a pipeline loaded from the disk cache in a later run kept the old numbers,
  so it sampled through the wrong samplers. The title's 25 samplers are now made first, in one fixed order
  (larpcity/larp #1858 by Oztürk Yunus). The pipeline cache is made again once on the first start.
- **Swap chain made again when the title destroys its window** (a white screen from then on before;
  DelusionFix 1.5.0, by way of CNF's larp source of 2026-12-07).
- From CNF's larp source of 2026-12-07 (GPL-3.0-or-later), **all off by default**, for A/B tests:
  `LARP_SEND_AS_PREPARED=1` (the title's lists of one submission go to the card in groups, each as soon as it is
  prepared, only where the groups are independent; `report` only counts; `LARP_SEND_AS_PREPARED_PARTS=2..8`,
  default 3; by MackarelGhost's cnf-extras), `LARP_SCOPED_COPY_BARRIER=1` (the waits around buffer copies on the
  card no longer drain render target and depth work) and `LARP_BARRIER_DEDUP=1` (a title barrier call's
  repeated global barriers recorded once; both DelusionFix 1.5.2), `LARP_TILE_ALLOC_PATCH=1` (32-lane cards: a
  console program's two-step tile-list allocation done per lane, so the two halves of a 64-lane wave no longer
  take each other's tiles; turning it on translates the affected programs again).
From larpcity/larp's open pull requests (GPL-3.0-or-later), ported by hand, each off unless its switch is on where
it changes speed or behaviour:
- **Variable rate shading** (`LARP_VRS=1`, off by default; larpcity/larp #2120 by scratchyone): the title's own
  shading rates and rate image go to cards with D3D12 VRS Tier 2 (the rate image is cut down to 16 x 16 tiles on
  NVIDIA, keeping the finest rate of each block). Less pixel work where the title asks for it; the picture is then the
  console's coarser shading there.
- **Fewer barrier calls** (`LARP_BATCH_TRANSITIONS=1`, off by default; larpcity/larp #2112 by scratchyone): the
  title's legacy texture transitions of one call go to the card in one `Barrier` call (a new one only where a texture
  is named again). Same barriers, fewer calls; the picture is unchanged.
- **Faster warm start** (`LARP_WARM_ROOT_SKIP=1`, off by default; larpcity/larp #1925 by MoonYueya, after #481 by
  ZerefDragnee1l): at a start after the first, a pipeline whose blob is already on disk is passed over before its root
  signature is made, not after (some 85,000 root signatures fewer at a warm start). Nothing else changes.
- **Start-up fix: the Agility SDK check no longer trusts a damaged DLL's header** (larpcity/larp #2133 by
  amazedturnip): a section whose end wraps past 4 GB is read as no match instead of an overflow.
- **Shader cache fix: a temporary file left by a crashed run no longer fails a translation** (larpcity/larp #2161
  by amazedturnip): the write steps over a stale `.tmp-*` name to the next one.
- **Wave32 translation fixes** (`LARP_W32_DST_READS=1`, off by default; larpcity/larp #2096 by egemego): on NVIDIA's
  32-lane waves, a value an accumulate (`v_fmac`/`v_mac`), swap or dot product makes from its own per-lane
  destination is no longer taken as the same in every lane, and DPP row write masks test the console lane, so the
  upper half of a split 64-lane wave uses its own rows. Changes the picture only where the old translation was
  wrong; the shader cache is translated again with it on.
- **Exact sign moves and rounding in translated shaders** (`LARP_ISA_EXACT=1`, off by default; larpcity/larp #2095
  by egemego): `abs`/`neg` on plain moves and selects keep denormals and NaN bits, and round-to-nearest conversions
  no longer round 0.49999997 up to 1. Changes the picture only where those values occur; the shader cache is
  translated again with it on.
- **8 GB cards: smaller texture heaps and a resident alias pool** (both off by default; larpcity/larp #2073 by
  RussianSanta12, after #1017 by Doffi4): `LARP_TEX_BLOCK_MB=auto` cuts streamed textures from 32 MB heaps instead of
  64 MB on a card whose budget is 8 GB or less (or `LARP_TEX_BLOCK_MB=<8..256>`), so heaps empty and go back to the
  card sooner; `LARP_ALIAS_RESIDENCY=high` gives the targets' alias pool the system's high residency priority.
- **8 GB cards: an automatic streaming budget** (`LARP_STREAM_AUTO=1`, off by default; larpcity/larp #1122 by skid
  with #2136's floor by 4ledmt): with no `--stream-budget` (options.ini `stream_budget = default`), a card with
  under 10 GB of its own memory streams within a third of it (of the process's budget there if smaller), at least
  1536 MB, instead of the console's budget.
- **Ray tracing: damaged streamed meshes cannot reach the structure builder** (`LARP_RT_SANITIZE=1`, off by default;
  larpcity/larp #2004 by egemego): a triangle whose block or vertex index lies past its mesh's becomes empty, and a
  vertex at NaN, infinity or past 1e10 makes its triangle inactive, instead of what may hang the card (a TDR).
- **D3D12 rule fixes in recorded lists** (larpcity/larp #2010 by egemego, in part): a copy of a texture onto itself
  (two of the title's resources on one host texture) is skipped, a depth clear that clears nothing is not sent, and
  query result ranges are bounds-checked without overflow.
- **A WM_CLOSE from another program ends the game cleanly** (larpcity/larp #2035 by egemego): `taskkill` without
  `/F` or a tool that closes the main window now suspends and ends the title as the close button does, instead of
  destroying the window while the title keeps presenting to it.
- **DLSS: the render size without the grid's padding** (`LARP_DLSS_CROP_PADDING=1`, off by default; larpcity/larp
  #2111 by scratchyone): where rounding the render size up to 16 pixels left lines past the output's aspect (as
  1920x1088 for 4K Performance), DLSS is given only the lines the title draws. At 1440p Quality nothing changes.
- **Readback race fix** (larpcity/larp #1774 by AntoanBG3): a GPU readback landing while the layer checked a title
  buffer for CPU writes could be taken as a CPU write and sent back up over the newly landed data; the check is now
  a proper sequence lock (the comparison only counts if no landing or upload ran meanwhile).
- **Freeze fix: the game no longer hangs for good when the house repairs task completes** (`LARP_TINT_FIX=1`, off by
  default until tested in the game; larpcity/larp #553 by dot-mike): the title's lookup of an object in the frame's
  instance map gives up at an empty slot instead of probing for ever for an object it no longer holds; that object
  draws nothing for that frame. Only a truly empty slot ends the lookup (a deleted mark does not).
- From DelusionFix v1.6.0 (DelusionalWizard/DelusionFix, GPL-3.0; README, "DelusionFix 1.6.0 ports"), **off by
  default**, for A/B tests: `LARP_BYPASS_GAME_TAA=1` (the title's TAA, left at default, is turned off while DLSS or
  FSR answers in place of the title's own upscaler), `LARP_EVEN_PACING=1` (after a late frame the next one begins
  a whole frame interval after it, not at once to catch up; from VIda-LARP by Zelbrad), `LARP_KEPT_MAX_MB=<MB>|auto`
  (a cap on the streamed textures kept for reuse after the title let them go; `auto` is DelusionFix's default, a
  24th of the card's memory target within 128-512 MB; unset, they are only trimmed to the card's budget as before).
- **`LARP_KEPT_SWEEP=1` (off by default): stale buffer slots let go of their video memory.** A view-heap slot the
  title never writes again after releasing its buffer kept that buffer alive for the run; with the switch on, such
  constant and buffer slots are made null once a second and the card gets the memory back (larpcity/larp PR #905
  by Lakanya, as TrinityForever15's larp-rdna2 carries it with its type-safety fix). Measured before the port:
  video memory in use creeps 6-11 MB a minute over 40-minute runs, levelling in steps, in 1.2 to 1.2.3 alike.
  present still reads one flag and nothing else. `LARP_OVERLAY=0` draws no panel at all (no F10 menu, F9 panel or
  pipelines' progress), should a card refuse the draw.
- **Performance panel: CPU, and F1 opens it.** A CPU row (the game's share of the whole processor and the whole
  system's, with a bar) in the full layout and the game's share in the compact one, read four times a second with
  the panel's refresh (nothing per frame). F1 shows and hides the panel, as F9 still does; neither key reaches the
  game (`LARP_FIRST_PERSON_KEY=F1` keeps F1 for first person).

- **Memory watch** (on by default, `LARP_MEM_WATCH=0` off): a thread looks at the card's memory, RAM, commit and the
  layer's pools once a minute; every 10 minutes an info line with the 30-minute slope and the three categories that
  grew most; a warning past `LARP_MEM_WATCH_WARN_MB_MIN` (20) MB/min over 30 minutes or a category +1 GB; at
  `LARP_MEM_TRIM_PCT` (90) of the card's budget the layer's budget is held at the use, so kept mip textures and empty
  texture heaps go; still over 95% after a trim, or the commit over 92%, a 15 s "Memory running low - save and restart
  soon" notice. A summary line at exit and in every crash report. Nothing is added to the frame.
- **DirectStorage: the oldest batch first, one worker woken per read** (on by default; zeex64's ReVIctory f49e421,
  as DropItLikeItsHot d0150b1d7 carries it): the title retires its batch ring in order and waits on the oldest batch,
  so within a priority the workers now start the oldest submitted batch first, and in a batch its costliest reads
  first, instead of sharing themselves fairly between the queues (which made every batch in flight finish late when
  the workers were all busy). The weighted round robin between priorities, the staging limit and the head-of-line
  bypass stay; status entries and first-failure reporting are unchanged. `LARP_DSTORAGE_ORDER=fair` goes back.
  `LARP_DSTORAGE_WAKE=one` (a submit wakes one idle worker per read instead of all) stays off: one run with it sat
  at the loading screen.

**Quality of life** (ported from other larp repositories, each credited):
- **Photo mode saves its photos.** Taking a photo used to fail with "couldn't save, please try again later"; the
  picture on screen is now saved as a full-size PNG (`photo_<date>_<time>.png`) in a `larp photos` folder in your
  Pictures folder (OneDrive's too); `LARP_PHOTO_DIR` names another folder. The game's own gallery does not list them
  (larpcity/larp #1010 by Geckomacabre).
- **First-person field of view** (F10 Display page, `first_person_fov`, `LARP_FIRST_PERSON_FOV`): 70 to 120
  degrees (at 16:9; wider screens see more at the sides), changed at once; aiming and sprinting still zoom as the game
  zooms. Default: the game's own. Game build 1.0.2.1 only (larpcity/larp #1871 by reqlay).
- **Exit Game in the pause menu** (F10 Display page, `exit_game`, `LARP_EXIT_GAME=1`; off by default, taken at
  the next start): Pause, Game shows the game's own Exit item; after its Quit Game warning the game closes to the
  desktop like the window's close button (saved pipeline cache and all) instead of loading the last save. Game build
  1.0.2.1 only (larpcity/larp #613 by muhammed-aksoy).
- **Mouse clicks no longer stick** when the button was let go outside the game's window (a notification or another
  window in front for a moment): a button the mouse itself has up is let go after 150 ms (larpcity/larp #1889 by
  Anon0ne). Keyboard and mouse without bindings.ini.
- **The mouse stays in the game's window** after a notification or another window takes the front, or the window
  moves: the captured cursor's clip is put back (larpcity/larp #1890 by Anon0ne).
- **No mouse cursor over the picture when playing with a controller only** (`LARP_CONTROLS=pad`); the title bar
  and borders keep theirs (larpcity/larp #1538 by vanya890).
- **Launcher: picking the game checks its folder.** When `shaders.rpf` is not beside the chosen .exe (a wrong file
  or a half-copied game) the launcher says so and asks before keeping it, instead of the game failing to start later
  (after hawttawtyprincess's launcher 1.0.6/1.0.7 setup checks).
- **Launcher: an Owned add-ons row to turn on DLC you own (store IDs)** (the Advanced page; `LARP_OWNED`, or
  settings.ini's `owned_addons`): store IDs of add-ons you own on your Xbox account, commas between (9PN4LLBR8RCH is
  the Ultimate Edition Upgrade); words that are not store IDs (12 letters and digits) are dropped with a note. The log
  lists every add-on the game asks about and which were granted (search `store:`), and the F10 About page shows them.
  `LARP_OWNED_DURABLES` and `VICTORY_OWNED_DURABLES` are taken too (Bad3r, from larp-linux 8c32f20).
- **Keyboard and mouse: the full default key layout (every situation: on foot, aiming, driving, flying,
  phone, menus...).** The owner's keymap is the default, whole, and the package ships it as `controls.ini`: each
  situation has its own keys ([foot], [aim], [vehicle], [aircraft], [tab_menu], [menu], [minigame] and more) and
  [general] works in all of them. larp tells on foot, aiming, driving, flying, the weapon wheel and menus apart
  (the phone, bicycles, swimming and parachutes not yet: those use the on-foot or driving keys); U switches to the
  minigame keys. Combinations like `Shift+WheelUp` work; `tap` and `long` on one key (Ctrl: crouch / rest) are told
  apart. An older `controls.ini` still works (its keys bind on foot, in general and in menus). The launcher's mouse
  rows now win over `controls.ini`'s sensitivity and invert.

From cuddlyblanket/larp-frontier (GPL-3.0-or-later), ported by hand, each off by default where it changes behaviour:
- `LARP_UPSCALER_SCALE` takes a mode's name too: `quality`, `balanced`, `performance`, `ultra_performance`, `dlaa`.
- **Short key taps no longer missed** (with `bindings.ini`): a key or mouse button pressed and let go between two of
  the title's frames stays pressed until the title reads the pad (at most 100 ms). On; `LARP_KEY_TAPS=0` turns it off.
  From gamingwithhomie's larp 1.1.8, by way of larp-frontier.
- **Hide the cursor on a controller** (`pad_hides_cursor` in settings.ini and on F10's Controller page,
  `LARP_PAD_HIDES_CURSOR=1`; off by default): in fullscreen the mouse cursor hides while a pad plays and comes back
  with the mouse, a mouse button or a key. From CNF's larp, by way of larp-frontier.
- **Button prompts that follow the input used last** (`button_prompts = last`, F10's Controller page, `LARP_PROMPTS=last`):
  key caps after the keyboard or mouse, the pad's pictures after a pad, in each menu or HUD part loaded after the
  switch. A held or drifting stick does not count as using the pad. The default (`auto`) is unchanged.
- **Monitor choice** (`monitor` in settings.ini and on F10's Display page, `LARP_MONITOR`): the game's window opens
  in the middle of the monitor named, by its number in Windows' order (or a device name such as `\\.\DISPLAY2`
  in the variable). Default `primary`: where Windows puts it, as before. Taken at the next start.
- **RTX 40: DLSS frame generation at 3x and 4x, built in** (`dlss_mfg_unlock`, F10's Frame generation page,
  `LARP_DLSSG_UNLOCK=1`; off by default): through Streamline or Skodar, NVIDIA's model and Streamline's maximum are
  changed in memory (never on disk), only where their bytes match; else 2x stays. Not done while the MFG Unlocker mod
  is loaded. From CNF's larp, after dashdogy/MFG-Unlocker (MIT).
- `LARP_DLSS_REUSE=1` (off by default): the DLSS feature of a context the game destroyed is kept and taken again by the
  next context that asks for the same, instead of a new one made (a 1.5 to 2 s hold at scene changes and cut-scenes).
- **A cap on the pictures shown and smooth frame pacing** (`frame_cap`, `frame_pacing` in settings.ini and on F10's
  Display page; `LARP_FRAME_CAP=auto|<30..360>`, `LARP_FRAME_PACING=smooth`; both off by default): `auto` caps just
  under the monitor's refresh so variable refresh stays in range, frame generation's pictures counted; smooth pacing
  holds the game's frames to the time they have lately taken, for an even rate at some cost in average frame rate.
- **HDR tone mapping before the HUD** (`hdr_tonemap` and its rows on F10's Display page, `LARP_HDR_TONEMAP`; off by
  default): hdr-larp's RenoDRT, ACES, DICE or Reinhard (or the game's curve with the grading) to the display's peak, in
  place of the game's final composite, under larp-dilih's HDR10 output; peak, scene white, black floor, contrast,
  saturation and more change live. Needs the `replace-hdr` shaders in the build.
- The game window's title bar follows Windows' dark or light theme (`LARP_DARK_TITLE=0` leaves it as before, `1` always
  dark). Darner's, by way of larp-frontier.
- A line at the start when the PC's memory runs below its rated speed (XMP or EXPO off in the firmware);
  `LARP_NO_ADVISOR=1` silences it.
- `larp zip-logs`: the newest logs, settings.ini, crash notes and the launcher's settings in one .zip for a bug report,
  the Windows user name taken out of every path.
- Key-cap prompts with Darner's `bindings.ini` name the keys it binds (F for Interact), not the stand-in pad's.
- Ray tracing: the positions pass reads an instance's transform once a thread instead of three times a triangle; the
  structures' map is read under a shared lock, and two buffer addresses are kept instead of asked for each frame.
  Same results; less card and processor time in the structure builds (CNF's larp, by way of larp-frontier).
- `LARP_RT_NARROW_BARRIERS=1` (off by default, for an A/B): the ray-tracing structure copies and instance arrays wait
  on the buffers they wrote alone, not on every unordered-access write before them.
- **Video memory limit (F10/launcher): keep larp under a share of your card, for OBS or a browser.** `vram_limit` = off or
  50% to 90% of the card's own memory (`LARP_CARD_BUDGET_PERCENT`), taken at once; Windows' budget, `--card-budget` and
  the memory watch still hold where lower, and the log says which one bounds.
- **8–12 GB cards: the texture cache is capped by default** (a 24th of the memory target, 128 to 512 MB), so kept
  texture detail no longer crowds out what the game streams. `kept_auto_cap = off` (`LARP_KEPT_AUTO_CAP=0`) turns it off;
  `kept_textures` (2 to 16 GB) or `LARP_KEPT_MAX_MB` sets a cap of your own. Larger cards are unchanged.


## 1.2.3 (2026-12-07)
**Against 1.2.2 on the same bench** (Jason's house, continuous pans, 1440p DLSS Quality + Ray Reconstruction, RT on,
empty settings, RTX 5080; PERF-123-final vs PERF-REG-r122): **33.6 fps vs 28.8 (+17%)**, median frame 24.9 ms vs 30.1,
**frames over 50 ms 3.6 a minute vs 10.3 (-65%)**, p99 39.9 ms vs 47.4, worst 59 ms vs 71, card busy 22.9 ms vs 24.7.

- **Pink / white blobs guard:** no NaN or infinity reaches DLSS any more (jitter, motion-vector scale, pre-exposure,
  frame time); one bad value there spreads through the upscaler's history as pink or bright blobs (ZerefDragnee1l
  3c88d8940, 1fd05bbf0).
- **DualSense: adaptive triggers and the lightbar turn on by themselves** when a DualSense (or Edge) is connected
  at the start (the triggers carry the game's effects; the lightbar is the PlayStation version's magenta).
  `LARP_DS_TRIGGERS=0` / `LARP_DS_LIGHTBAR=off` turn them off; `LARP_DS_LIGHTBAR` takes any colour.
- **Audio crackle fixes** (player report: crackling with gunfire and a yelling crowd, and after a crash's slow motion
  until a restart): the XMA decoder no longer writes about 1 KiB past the title's small overlap buffers into the
  title's own audio memory at every seam between a voice's buffers (only a 16-byte marker now; larpcity 29ba7abf8);
  its writes to the context words the title also writes are atomic, so a title's "input valid" can no longer be
  undone; and Opus voices decode on the title's audio thread without a 46 KB allocation per packet or a new decoder
  per voice (the process heap's lock and fragmentation stalled the mixer). The "audio, last minute" line now also
  gives the time spent on the title's audio threads (Opus packets, reverb blocks).
- **Blocky (8 x 4 / 16 x 16) and jagged shadows fixed** (community patch; larpcity/larp's exact wave32 rules):
  the deferred lighting pass and the ray-traced lamp-shadow trace pass are translated exactly, and the lamp-shadow
  replacement shaders no longer race on their tile word. Soft shadows High and lamp shadows Low now draw clean.
- **New ray-tracing defaults** (faster, same picture): lamp shadows Low (the game's own), ray-tracing structures Low,
  soft shadows Low, sun shadows Medium. In our bench: 32.8 fps and 3.2 long frames a minute against 28.8 and 10.3
  for 1.2.2. Any of them can still be raised in F10 or the launcher.
- **Ray-traced sun shadows run at Medium at least**, whatever `settings.ini`, the F10 menu or the launcher ask
  (their Low gave blocky tiles). `LARP_RT_SUN_FLOOR` is gone.
- **Launcher: Ray Reconstruction is a row of its own** under the Upscaler (Off / On, with NVIDIA DLSS), with an
  **RR model** row (Default, D, E, F: NVIDIA's Ray Reconstruction models, `LARP_DLSS_RR_PRESET`). The render size
  is the Upscaler quality row's. A `dlss-rr` chosen before (launcher or F10) shows as DLSS with Ray Reconstruction on.
- **Skodar frame generator** (by Skodar, after Darner's Streamline driver): DLSS frame generation through NVIDIA
  Streamline, whose own swap chain shows and paces the frames, with Streamline's Reflex. Chosen with Frame generator:
  Skodar in the launcher (or `frame_generator = skodar`, `LARP_FRAME_GENERATOR=skodar`). The package now ships
  NVIDIA's Streamline 2.14.16 files (bin\streamline, signed by NVIDIA; licences in licenses\streamline).
  **Skodar is the Automatic frame generator on RTX 40/50 cards** (its picture is clean where the layer's own DLSS
  frame generation tore edges); other cards keep DLSS or FSR. `LARP_SKODAR_AUTO=0` keeps the layer's own.
  Skodar's second build: DLSS frame generation now gets the game's real camera (its matrices and how it moved) and the
  picture without the interface, and resets on the first frame with a camera: fewer torn edges while the camera moves.
From larpcity/larp (the main larp project, GPL-3.0-or-later), its fixes after gamingwithhomie's v1.2.0:
- **Shadows, reflections and lighting on 32-lane cards (NVIDIA):** nine of the game's compute programs (shadow
  masks incl. the ray-traced one, the deferred fallback and probe gather passes, the voxel resolve, the
  intensity-based light clustering) now translate exactly instead of half a wave at a time, which drew coarse
  squares in reflections and lighting; the irradiance cache's shading pass translates cleanly too
  (aptenstudio 3782be1c2). The shader cache is translated again once on the first start.
- Quad mask variants (dithered clouds and fades) stay made once made, so they no longer flicker drawn whole
  after the start (hederbrian d241fd198, #1640).
- Controllers: a trigger effect on one trigger leaves the other trigger's rumble alone (smacket 658645a97, #1617).
- `LARP_D3D12_DEBUG=0` / `LARP_D3D12_GBV=0` now mean off (before, any value turned them on) (Pavan Rikhi 1e2ebf448, #774).
- Performance: GPU write-watch and slot-free scans (eyyun 56e8ad001, 419f724ad), pager block reuse (vanya890
  c8cbcec70), 3D texture tiling (Zeref e108d2478), DirectStorage staging fairness and workers capped by installed
  RAM (Zeref a9a94f505), input statistics only gathered with debug logging (ExzoTikStyle ff772f36e, 297d8852c),
  opt-in worker wait polling (vanya890 bc426bfc8); `LARP_CARD_TIMES` times the FSR upscale and logs the copy
  queue (P2xe1 0b83a2186, 4e27c791e).
- **Blocky lighting and lamp shadows on 32-lane cards (NVIDIA):** the deferred lighting pass and the 64-lane
  ray-traced local shadows trace pass translate as whole console waves, which left flat 8 x 4-pixel blocks in the
  lit picture and in lamp shadows (RT local shadows above Low). `LARP_SHADER_SAVE_ONLY=<hash>,...` limits
  `LARP_SHADER_SAVE` to those shaders (community patch via nullpaste.org/rAgI_uV_eEkj). The shader cache is
  translated again for those two programs.
- **Small buffer copies from standing heaps, on by default** (cnf-extras `LARP_COPY_SLABS` + `LARP_ONE_MAKER`, with
  our slab fix: stock kept ahead of bursts, one thread makes each new copy): on the retest at the 1.2.3 defaults
  34.7 fps and 7.4 long frames a minute against 32.7 and 13.8 without (two runs each, memory level). `=0` turns
  either off.
- From the cnf-extras public package (GPL-3.0-or-later), **the rest off by default** (each `=1` to try, `report` to
  count only): `LARP_HEAP_AHEAD` (the 128 MiB heaps larp places small buffers in made ahead on a worker thread
  instead of mid-frame; smoother on the 1.2.3 retest, but its memory grew 100-120 MB a minute), `LARP_CARD_WAIT` (card waits timed in 1 s slices, a removed card ends the run with a report),
  `LARP_FEED_ON_STALL` (keeps the game's 30 s watchdog fed while one of larp's own waits is open),
  `LARP_VIEW_FINISH_GUARD` (a bound on a game lookup that can spin forever) and `LARP_RECSET_GUARD` (a guard
  on the game's 16-bit record-set overflow, from DILIH).
- **Fewer long frames: the title's render and recording threads run at its job threads' priority**, Windows' wake-up
  priority boost stays on and title threads flush denormal floats (GIMZZY's `LARP_RECORD_SIDE=1` priority part,
  `LARP_PRIORITY_BOOST=keep`, `LARP_DENORMALS=flush`, now on by default). Two 5-minute pans each: frames over 50 ms
  20.6 and 15.5 a minute before, 0.4 and 2.6 after; worst frame 222/131 ms before, 51/56 ms after. `=0` turns each off.
- **Also on by default now** (owner: "set all our winners as default"; one 5-minute pan each, `0`/`off` turns each
  off): `LARP_BUFFER_AHEAD` (cnf-extras; buffer copies made ahead of the draw: 6.0 long frames a minute and p99 41.2 ms
  against 13.8 and 43.1 without, memory level) and GIMZZY's `LARP_WC_KEEP` (the title's write-combined heap keeps a
  freed allocation's pages, up to 64 MB) with `LARP_MEMORY_SAVER` (idle copies in the PC's memory let go after 5 s
  instead of 10): 33.0 fps and 4.2 long frames a minute against 31.4 and 15.5-20.6.
- **CPU, memory and audio switches ported from GIMZZY's larp fork v3.0.0** (README, "Threads and memory"); besides
  the thread set above, each off unless set: `LARP_RECORD_SIDE_PARTS=reserve` (cores kept for the render side on
  hybrid CPUs), `LARP_BULK_CORES` (pipeline and storage workers on E-cores), `LARP_FIRST_DRAW`
  (pipelines created in play made at once), `LARP_HEAPL_KEEP` (the title's small-block heap keeps its pages),
  `LARP_AUDIO_DEVICE_MS`,
  `LARP_NVPROFILE=report|0`.
- **Ported from GIMZZY's larp fork v3.0.0 (dev switches, all off by default):** `LARP_RT_STRUCT_CACHE` (reuse
  ray-tracing structures the game loads again with the same inputs instead of rebuilding them on the card),
  `LARP_SLFG_CAMERA` / `_DILATED` / `_JITTERED` (frame generation motion flags), `LARP_INTERP_HIGH_HALF` (16-bit interpolation into the right
  register half: smoke and fire drawn as solid rectangles), `LARP_F16_NATIVE` (shorter, bit-identical 16-bit float
  narrowing in translated shaders), `LARP_CARD_RESERVE_MB`. See README, "GIMZZY ports".

## 1.2.2 (2026-12-06)
- **Fixed: the game hung for several seconds about once a minute (1.2, 1.2.1).** Two once-a-minute jobs added
  in 1.2 are now off by default: the "memory, last minute" log line (it walked the game's whole address space
  while holding locks; `LARP_MEMORY_LINE=1` turns it back on) and the driver shader cache re-trim under memory
  pressure (the driver then paged its cache back in; `LARP_DRIVER_CACHE_PRESSURE_MB=3072` restores it). The
  memory leak fix itself (1.2) is unchanged. The driver shader cache is again looked for during the first 5
  minutes only, as in 1.1 (each look walked the whole address space; in 1.2 it ran every minute all session).
- **Launcher:** Further switches take several switches on one line, separated by spaces (in 1.2 `LARP_A=0 LARP_B=0`
  on one line was read as one switch with the value `0 LARP_B=0`). One per line still works.
- **AMD Radeon:** compute programs that RDNA cards refused at 64-lane waves (and larp dropped) now translate,
  retrying without early-outs, then in the 32-lane form tested on NVIDIA; the replacement shaders are compiled
  pinned to 32-lane waves, the width they were tested at (PR #200 by c0ldpiston, with iceboerg00/larp-amd
  750aabb by larp-amd-fix). No change on NVIDIA, but the shader cache is translated again once on the first start.
- **Building from source:** `scripts\get-runtime.ps1` downloads the D3D12 Agility SDK, SDL3, FSR and (with `-Dlss`)
  DLSS into the build folder, each checked by Microsoft's/AMD's/NVIDIA's signature or a pinned SHA-256
  (PR #198 by c0ldpiston; SDL3 pin and `-NoFsr` / `-Dlss` added).
- `LARP_RT_SUN_FLOOR=0` (testing only) lets ray-traced sun shadows go below Medium; a 1.2.2 test run showed their
  Low brings back the blocky tiles, so the Medium floor stays.
- **Launcher: a Ray tracing row** (Auto, Ultra, High, Medium, Low) that sets the game's ray-traced shadow and
  structure settings together; Low lowers lamp shadows and structures and turns distant-light shadows off, the
  sun's shadows stay Medium. A mix set in F10 shows as Custom and is left alone.
- **Launcher: a choice in the Advanced window now stays** (MVFG went back to AMD FSR after closing it; HUD placement
  and scale too).

### HDR (`LARP_HDR=1`)
- With a custom resolution HDR10 never turned on (black start screen, then a washed-out picture): the HDR10
  scene plane is now the base and the HUD plane is laid over it (gamingwithhomie 0271a2a76 by Mathi5).
- HUD edges and shadows over HDR were too bright (premultiplied alpha); frame generation (DLSS-G, FSR, MVFG)
  took the HDR10 picture for SDR (ZerefDragnee1l 2e9e9fd87).
- The F10/F3 panels showed white at 10,000 nits; now at paper white. HDR is found on a second monitor or a
  monitor on the CPU's graphics; the swap chain carries HDR10 metadata at the display's peak (from Darner).
- `LARP_HDR=1 ` (a space after it, as cmd's `set LARP_HDR=1 && ...` leaves) turns HDR on (gamingwithhomie 39f2d1ae7, #982).

## 1.2.1 (2026-12-06)
- **Launcher: 3840x2160 in the resolution list.** In 1.2 the launcher had no 4K choice: a 4K value in its
  settings fell back to 2560x1440, and its resolution overrides the F10 menu, so 4K players got 1440p upscaled.

## 1.2 (2026-12-06)

### Fixed
- **Audio crackle and stutter after 30-40 minutes of play.** larp kept a table entry for almost every texture
  view the game made (the game leaves unused padding in its view descriptions, and larp counted each as a new
  "shape"). After half an hour the table filled RAM, Windows started paging, and frames and audio stalled.
  Now memory stays flat for a whole session (45-minute test: 22.3 GB the whole way, 8.6 GB of RAM still free,
  no stall burst; before: RAM down to 0.7 GB and hundreds of long frames between minutes 30 and 40).
  `LARP_PLACED_PADDING=0` restores the old behaviour.
- **NVIDIA's driver shader cache** is now trimmed for the whole session, not just the first 5 minutes, and
  handed back to Windows first when RAM runs low (`LARP_DRIVER_CACHE_PRESSURE_MB`, default 3072).
- **Audio clicks** where streamed sound crosses from one buffer to the next (`LARP_XMA_CARRY`, on).
- **Phone call voices** (gamingwithhomie 1250552dd): both voices present, at normal pitch.
- **Blocky 16 x 16 shadow tiles:** soft shadows now default to Low (the blocks come from the soft-shadow pass
  above Low). A soft-shadow value you choose yourself is kept.
- **Keyboard and mouse taken away by a drifting stick:** a stick now has to be pushed past half way.
- **GPU device-removed fixes** from other larp forks: a late read of a freed texture heap, queued uploads
  written into released space, a range allocator race that could hang the game, an AMD 64-bit compare, and
  oversized indirect dispatches.
- **Launcher:** the shader-heap step is asked once (cancelling the admin prompt no longer asks at every Play)
  and no longer freezes the window.
- Three harmless warnings that were in every player's log are now quiet.

### New
- **Native mouse look:** the mouse turns the camera directly (1:1, no stick acceleration or dead zone) when
  you play with keyboard and mouse. Cars: the camera stays where you put it and re-centres after 1.5 s.
  Launcher rows for mouse look, sensitivity, invert Y and the vehicle camera. `LARP_MOUSE_MODE=stick` brings
  back the old stick emulation.
- **Keyboard and mouse:** every mouse button can be bound, a melee alias, one-key Focus, keyboard key-cap
  button prompts (`LARP_PROMPTS=keys`), the default keys are a full keymap (tap / long / held / toggle), and the
  log names the controls.ini paths it searched when none is found.
- **Frame generation 3x / 4x on RTX 50 cards**, through NVIDIA's own driver path (no Streamline needed);
  Streamline is opt-in (`LARP_FG_BACKEND=streamline`). The HUD is no longer doubled by frame generation.
  Also: MVFG (motion-vector frame generation for any card), DittoSR, and DLAA (100% render scale).
- **MFG Unlocker and mods loader** (gamingwithhomie): loads an MFG Unlocker or mods you put in the folder;
  works with GIMZZY's layout and Kerosene's larp zip. Launcher row.
- **Ultrawide:** native 2560x1080, 3440x1440, 5120x1440 or your monitor's size; black bars for 16:9 on wide
  screens; HUD placement and scale (live in F10); the F10 menu keeps its shape.
- **First-person view** (F7, F10 menu, launcher row).
- **Intro:** play or skip the Rockstar intro (launcher row), or skip every movie (`LARP_SKIP_BINK`).
- **Picture switches** (all off by default, launcher rows): screen gradient, screen overlay, depth of field
  (from Darner PR #483) and lens flare.
- **Audio:** volume boost or cut (`LARP_AUDIO_GAIN`, 0.25-4) and reverb off (`LARP_AUDIO_REVERB=0`).
- **Faster texture streaming on CPUs with AVX2:** compressed-texture decoding about 1.6x faster
  (`LARP_BCPACK_SCALAR=1` uses the old path).
- **NVIDIA CPU-visible VRAM** (`LARP_CVV=1`, opt-in, launcher row) for cards with a large BAR.
- **Launcher rebuilt:** Play and the everyday settings on one page, the rest under Advanced; settings it
  shares with F10 (upscaler, quality, sharpening, frame generation, frame rate, texture detail, first person,
  HUD) are the same values in both; HDR, exposure, button prompts rows; an **Open logs folder** button.
- Borderless window at start (`LARP_DISPLAY_MODE=borderless`); Z-ROX controller hold for mod menus
  (`LARP_TRAINER=1`); the pipeline bar says when it is loading cached pipelines rather than compiling.
- A once-a-minute **memory** line and **audio** line in the log, so long-session problems can be traced.
- **CPU-side experiments, off by default:** `LARP_COPY_SCATTER=2` sends thousands of small per-frame copies as a
  few GPU passes (halves that CPU work, about 3 -> 1.5 ms a frame, but frames are not faster yet: the card
  waits about 1 ms longer); `LARP_SUBMIT_SPLIT`; `LARP_SUBMIT_TIMES=1` for measuring. See README.

### Changed
- The tiled cascade-shadow pass runs larp's own translation instead of a hand-written replacement shader
  on every card (costs about 0.3 ms; `LARP_NVIDIA_SHADOW_REPLACE=1` brings the replacement back).

### Known issues
- Soft shadows above Low still show blocky tiles that grow over a session (see ISSUES.md).
- Jason's hair can look bleached in some light; not reproduced in testing yet.
- Speed is about the same as 1.1 (about 31 fps on the test bench: 1440p, DLSS Quality + Ray Reconstruction,
  ray tracing on, RTX 5080).
- GeForce GTX 10 cards still lack a mesh-shader fallback (most of the world does not draw); next release.

Thanks to the larp community authors credited in CREDITS.md: gamingwithhomie, iws322112, yyc160, susu, feng,
Kassadd, compl3xity1337, j, SheppardX / Christopher Helmbold, niiniiniintje, greedtv92, Zettrox, theforgotten669,
fuzeofficial, and the DropItLikeItsHot (DILIH) and Darner authors.

## 1.1 (2026-12-06)
- Mouse and keyboard came back after a controller was used (last device wins).
- PlayStation controllers (SDL3.dll in the package).
- The launcher sets the NVIDIA shader heap at the first Play (one admin prompt).

## 1.0 (2026-12-06)
- First larp-dilih release: CNF's larp with DILIH's work and community fixes.
