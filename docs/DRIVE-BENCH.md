# Drive bench: the repeatable teleport + noclip benchmark route

The standard bench for every A/B on this branch. An in-process, hands-off benchmark: you start the game and it does
the rest.

1. It presses Enter (pad A) every 4 s through the menus until the world is loaded (500+ draws a frame for 5 s).
2. It sets the clock to 12:00 and freezes it, then teleports the player to a fixed start point in the city.
3. It waits 60 s so the area streams in.
4. It flies the player round a fixed closed loop of 4,698.6 m (2 laps by default), 6 m above the road, at 20 m/s of
   real time. The flight is a "noclip": the player's matrix is set every frame on the game's main thread through
   the game's own setter, so gravity, collisions and traffic never change the path.
5. It writes the lap start and end times to `tp-log.txt`, and every frame of the fly (its time, lap and place on the
   loop) to `frames.csv`.

Every run covers the same ground at the same speed and time of day, so two builds or two settings can be compared
lap for lap and stretch for stretch. One lap takes about 235 s at 20 m/s, so a 2-lap run is about 8 minutes plus
loading.

Off by default. With `LARP_DRIVE_BENCH` unset nothing is installed and nothing starts. The only costs are one relaxed
atomic load in the input poll and one in the frame meter.

From the drive-bench patch (upstream larp `67a25de`); the frame record (`frames.csv`) and the scorer `drive_score.py`
were added here. The scorer is Python, which the repository's file policy does not take: it is on the dev branch
`1.4-atlas` (`scripts/drive_score.py`), not on this one.

## Code

| File | What |
|---|---|
| `crates/larp-hle/src/benchfly.rs` | the driver (menus, warp, clock, fly, logs) |
| `crates/larp-hle/src/benchfly/titlecalls.rs` | runs our jobs on the game's main thread at a frame boundary |
| `crates/larp-gpu/src/abplace.rs` | the fly's lap and place, and the per-present frame record written to `frames.csv` |
| `apps/larp/src/run.rs` | `larp_hle::benchfly::install(image.base())` after the other hooks |
| `crates/larp-hle/src/modules/gameinput.rs` | the driver's key presses added to the pad the game reads |
| `crates/larp-gpu/src/host/meter.rs` | each present handed to `abplace` |
| `crates/larp-gpu/src/lib.rs` | `draws_so_far()` (the "world loaded" test), `pub mod abplace` |
| `drive_score.py` (branch `1.4-atlas`, not here) | scores one run, or two as an A/B |

### It only works on one build of the executable

The addresses (player global, matrix setter, clock, the per-frame update call site) come from disassembly of one
build of the game executable. They are checked before use, not trusted:

- The frame boundary is placed only if the 5 bytes at the call site are exactly the expected `call`. Otherwise
  nothing is changed and the benchmark stops with `frame boundary not installed`.
- The player pointer, its transform (it must be a unit, orthogonal basis at a position inside the world) and the
  entity's vtable slot (it must hold the known setter or one of two known overrides) are checked before the warp.
  The vtable slot is checked again every 60 frames during the fly.

On a different build you get a `STOP:` line in the log, and nothing is written into the game.

## Running it

The switches are environment variables. larp inherits them from the shell that starts it:

```powershell
$env:LARP_DRIVE_BENCH = '1'
$env:LARP_DRIVE_DIR   = "$PWD\bench-run-1"          # where tp-log.txt, frames.csv and fly-*.txt go
$env:LARP_DRIVE_DONE  = "$PWD\bench-run-1\done.txt" # written at the end, with the reason
.\series-x.cmd
```

Before you start:

- Use a save that is already in free roam, so that pressing Enter alone gets you from the title screen into the
  world. Keep a copy of your saves first: the run plays the game for you.
- Don't touch the pad or keyboard during the run.

When `fly-end.txt` ends with `done` (or `done.txt` appears), `frames.csv` is complete: close the game yourself. The
bench never ends the process.

### Switches

| Variable | Default | Meaning |
|---|---|---|
| `LARP_DRIVE_BENCH` | off | `1` turns the benchmark on |
| `LARP_DRIVE_LAPS` | 2 | laps of the loop (1-100) |
| `LARP_DRIVE_SPEED` | 20 | m/s of real time |
| `LARP_DRIVE_STEP` | unset | if set: a fixed number of metres a frame instead of a speed (a frame-locked route) |
| `LARP_DRIVE_UP` | 6 | metres above the road during the fly |
| `LARP_DRIVE_SETTLE` | 60 | seconds at the start point before the fly |
| `LARP_DRIVE_TAPS` | on | `0` stops the short W/S taps every 5 s during the fly (they keep the player awake) |
| `LARP_DRIVE_BOOT` | 600 | seconds allowed to reach the world before giving up |
| `LARP_DRIVE_GOD` | off | `1`: stop the fly at once if a death or respawn is seen. Damage itself is not blocked |
| `LARP_DRIVE_DIR` | folder of `LARP_DRIVE_DONE` | output folder |
| `LARP_DRIVE_DONE` | unset | file written at the end, with the reason (finished, or a `STOP:` line) |

## Freezing the time of day

The benchmark freezes the clock at 12:00 just before the warp, so every run has the same sun, shadows and
lighting.

- The game's clock is three `i32` values, hour, minute and second, at `0x14ab5cdd0` (Ghidra address, image base
  `0x140000000`). How often it advances is an `i32` interval at `0x147f028e4`.
- The benchmark writes `12, 0, 0` into the clock and `0` into the interval, on the game's main thread at the frame
  boundary (`titlecalls::run_on_main`), between two of the game's updates.
- 1 s later it reads the clock again and logs `clock 12 0 freeze -> clock: set and frozen; ...; interval was
  0x........`.

To freeze at another time, change the `clock(12, 0)` call in `drive()` in `benchfly.rs`. Both addresses are checked
to be inside the image and writable before anything is written; on another build the line says why nothing was
written, and the run goes on with the game's own clock. Don't combine with `LARP_LIVE_TIME_RESET`.

## Output

In `LARP_DRIVE_DIR`:

- `tp-log.txt`: each step with the UTC time of day, and the lap lines:
  ```
  lap 1 start unix=1796515200.123 utc=2026-12-06T00:00:00.123Z
  lap 1 end unix=... utc=...
  lap 2 start unix=... utc=...
  lap 2 end unix=... utc=... (finished)
  ```
- `frames.csv`: every present during the fly, `unix_s,frame_ms,lap,along_m` (the time between it and the present
  before, the lap, metres along the lap). Written at the fly's end, before `fly-end.txt` gets its `done`, so the
  record costs nothing in the timed frames beyond a push to a list.
- `fly-progress.txt`, rewritten every second: lap, metres, frames, the largest gap between two frame boundaries,
  and how far the game moved the player between two of our sets ("drift").
- `fly-end.txt`: the same at the end, followed by `done`.

### Is the run valid?

Check these lines in `fly-end.txt` before you use a run (`drive_score.py` checks them):

- `deaths/respawns seen 0 (must be 0; clean)`. Anything else says `POLLUTED: this flight's timing is not valid`.
- `fly: finished`, not `stopped` or `failed`.
- The drift `most` stays small. In clean runs the largest seen was 3.4 m.

## Scoring

```powershell
python -I scripts\drive_score.py <run dir>
python -I scripts\drive_score.py <run A dir> <run B dir>
```

Per lap: frames, mean fps, the median frame time, the 99th percentile, the mean of the worst 1 %, the frames 15 ms or
more longer than the one before, and the total time in frames over 2x the median. Lap 1 is loading and warm-up;
laps 2 and later are the ones to compare.

With two runs it also compares by place: each lap is cut into 100 m stretches (the first 20 m of each not scored),
the median frame time of each stretch is taken, and B's stretch is subtracted from A's same stretch on the same lap.
It reports the mean difference, its standard error and a sign test. Two stretches of road differ more than most
switches do, so pairing by place is far tighter than comparing whole laps. A difference inside about 2 standard
errors is noise.

### One run per arm

1. Run A: the bench switches, plus the switch under test at its old value (or unset).
2. Run B: the same, with the switch at its new value.
3. `drive_score.py A B`.

Keep the machine the same between the two runs: no build or download running, the same power plan, the same shader
cache state (run one warm-up flight first if the cache was cleared). An A/A run (the same settings twice) shows how
big the noise is on this PC.

### In one run (switches flipped during the laps)

Not built yet. The fly's place is already in `larp_gpu::abplace` (`LAP`, `ALONG`); a switch that is live
(`LARP_LIVE_FILE`, docs/SWITCHES.md "Live switches") could be flipped by place at the present, rotating the arms
each lap so every stretch meets every arm.

## How it works (short)

- **Frame boundary** (`titlecalls.rs`): the one call of the game's per-frame update in its frame state machine is
  redirected through larp's `callhook::redirect_call`. Our routine runs first, on the game's main thread, then the
  update runs. Jobs (the warp, the clock) are queued from the driver thread and run there. The fly runs there every
  frame.
- **Warp and fly**: they call the game's own entity matrix setter with flags notify, physics and warp, the same call
  its respawn code makes. The setter is checked against the entity's vtable before each use. The fly moves along
  the polyline by real time (or by a fixed step per frame) and turns the player to face along each leg.
- **Keys**: the driver's presses are added to the pad state inside larp's input poll, whatever window has the focus.
- **Deaths**: a jump of more than 50 m between two of our sets, or the player more than 50 m off the warp point
  when the fly starts, counts as a death or respawn.

Nothing outside the player matrix, the clock and the pad is written. Every job and every stop is logged.
