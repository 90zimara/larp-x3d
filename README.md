# larp-x3d

A performance fork of **larp-dilih / DropItLikeItsHot** (the compatibility layer that runs the Xbox Series version of
the game on Windows PCs), tuned and measured on one PC: **NVIDIA GeForce RTX 5080 + AMD Ryzen 7 7800X3D**, 32 GB RAM,
4K with DLSS. It is larp-dilih 1.3.2 with parts of dilih-stable 1.4 and 1.4.1 ported in, plus this fork's own work
on the shader translator, the GPU layer and the controls.

**This repository and the release contain no game files.** You need your own legal copy of the game (the Xbox
Series files). Not affiliated with or endorsed by the game's developer or publisher.

The upstream README (settings, controls, troubleshooting, every switch) is kept as
[docs/README-larp-dilih.md](docs/README-larp-dilih.md); every switch is in [docs/SWITCHES.md](docs/SWITCHES.md).

## Requirements

- Windows 10 or 11, 64-bit; 32 GB of RAM recommended; the game on an SSD.
- **CPU: any x86-64 CPU with AVX2** (x86-64-v3: Intel Haswell / AMD Excavator or newer). The release has two builds
  of the same source and `play.cmd` picks one by reading the CPU: `bin\larp-zen4.exe` for **AMD Zen 4 / Zen 5**
  (Ryzen 7000/9000: `-Ctarget-cpu=znver4`, AVX-512, fat LTO, PGO; the build every number below was measured with) and
  `bin\larp.exe` for every other AVX2 CPU (`x86-64-v3`, same LTO and PGO profile; not measured). Without AVX2 it
  says so and stops: use upstream. `play.cmd -Exe generic` / `-Exe zen4` overrides the choice.
- **GPU: tested only on an NVIDIA RTX 5080** (current driver). Other RTX cards should work as with upstream; AMD and
  Intel cards are untested here.

## Measured results

All numbers come from one bench, on the PC above: the game started from a fixed save, 4K output, **DLSS Quality**
(preset M), **frame generation off**, **Reflex off**, a fixed camera for 90 s per run, arms run in mirrored rounds (A B
B A), effects corrected for drift, a change counted only when both rounds agree; frame time is the median.
Screenshots of every arm were compared for picture changes. Numbers are only compared within one series (the scene
changes between series).

| Change | Effect on frame time |
|---|---|
| Six ray-tracing replacement shaders without their diagnostic counters (with the integrated fork build) | **-3.25 ms (-10.9 %)**, 33.7 to 37.8 fps (night beach scene) |
| Table constants read through cached root views (`LARP_CONSTANTS_CACHED`) | -0.77 ms (-2.9 %) frame time; **-1.6 ms** of GPU time over the translated programs in a GPU trace |
| Official dilih-stable **1.4.1**, same settings, against this fork before the 1.4.1 ports | official is **4.8 % slower** (27.70 vs 26.60 ms); with its own defaults 14 % slower |
| This release (1.4.1 runtime ports + `LARP_FAST_FP`) against this fork's previous build | **-6.0 %** (27.70 to 25.70 ms, 36.1 to 38.9 fps); -4.4 % in the flying bench (one run) |

The official 1.4 had been 18 % slower than this fork in the same kind of comparison (12-Dec-2026).

## What `LARP_FAST_FP` changes

It is VODKA's fast float lowering in the shader translator (from dilih-stable 1.4.1), **on by default** here: 32-bit
float math is marked `fast` for the driver's compiler, f16 conversions round toward zero, and NaN / infinity tests
and the sign of a zero are no longer kept exact. It was -7.2 % frame time alone and -6.0 % over the rest of this
release's defaults. The picture looked the same to the eye in every comparison, but **its last bits change by
design** (water, skin, shadows and sky are where to look). `LARP_FAST_FP=0` gives the exact translation back (the
shaders are translated again once).

## Main switches

In the release, put them in `switches.txt` (`NAME=value` lines, read by `play.cmd`). `=0` / `off` turns an
on-by-default one off.

| Switch | Default | What it does |
|---|---|---|
| `LARP_FAST_FP` | on | Fast float lowering (above). `0`: exact translation. |
| `LARP_MEM_GUARD` | on | Gives card memory back on every card, not only small ones (for 16 GB cards that 4K + DLSS + frame generation + ray tracing fill). |
| `LARP_TEXTURE_BIAS` | auto | The game's upscaler texture bias reaches the PC's samplers, eased by DLSS/FSR mode: sharper textures at no measured cost. `off`: as before; `0`-`2`: levels. |
| `LARP_HAIR_TILE_SHADOWS` | on | Hair shadowed in sunlight (a byte-checked title patch); `off` leaves the game's shiny hair. Changes the picture. |
| `LARP_RT_GI_ULTRA` | off | Global illumination Ultra runs as High (Ultra is broken under the layer); `1` allows Ultra. |
| `LARP_THIN_LIGHT_ABOVE_RETAIL` | off | Light through thin surfaces capped at the game's own level; `1` lifts the cap. |
| `LARP_CONSTANTS_CACHED`, `LARP_TABLE_HOIST` | on | This fork's translator work: constants through root views, table reads hoisted. |
| `LARP_SHADER_D2`, `LARP_VODKA_PASSES`, `LARP_MESH_EXACT`, `LARP_VODKA_SHADERS` | off here | 1.4.1's other translator pieces: no measured gain (or slower) on this PC; `1` runs them. |
| `LARP_LPT_DYNAMIC_POP`, `LARP_PIPELINES_CAP`, `LARP_DRIVE_BENCH` | off | 1.4.1's dynamic render-phase scheduling, pipeline cap and flying bench. |

## Install and play (release zip)

1. Unzip the release into a **new, empty folder** (not inside the game's folder, not in Program Files).
2. Run **`play.cmd`**. The first time it asks for the game's folder (the one with `game_scarlett_master.exe` and
   `shaders.rpf`) and, on NVIDIA, asks once for administrator rights to set the driver's shader heap for larp.
3. Before the game starts it prepares the shaders (`larp precompile`). **The first time this takes many minutes**;
   later it returns at once unless something changed.
4. In the game: **F10** opens larp's menu (upscaler, frame generation, Reflex...), **F1/F9** the performance panel.

Saves, settings, the shader cache and logs stay in the release folder (`data\`, `cache\`, `logs\`). Run
`configure.cmd` to point at another game folder.

## Building

`cargo build --release -p larp` builds a portable exe (Rust toolchain from `rust-toolchain.toml`).
`scripts/build-x3d.ps1` makes this release's exes: `-Cpu znver4` (the default, Zen 4 only) or `-Cpu x86-64-v3` (any
AVX2 CPU), fat LTO and a PGO profile trained in the game on the Zen 4 build (the profile is not in the repository;
without one use `-Variant fat`). The replacement shaders are compiled from HLSL that
is derived from the game's own shaders, so their sources are not in this repository (`docs/asset-policy.md`); the
release ships them compiled in `bin\shader-replace`.

## Credits

This fork stands entirely on other people's work (GPL-3.0-or-later); [CREDITS.md](CREDITS.md) says what came from
whom, file by file.

- **larp** by **CNF**, itself based on **VIctory** by Marvisak and its contributors.
- **DropItLikeItsHot / larp-dilih** and **dilih-stable** (1.3, 1.3.2, 1.4, 1.4.1) by **RicerBoy** and its
  contributors (ParkerMcI and others), including the pull requests of **sozialamt**, **Nipeno** and **sov87**.
- **larpcity** (larpcity/larp and its contributors): controls and the classic PC layout, many pull requests ported
  here, among them **xinsys**' #5475 (ray-tracing replacements without counters) and **eipastel**'s #3096 (the
  local shadow atlas layout).
- **GIMZZY**'s larp fork (stability work; parts from Darner and StarRock).
- **larp-frontier** by **cuddlyblanket** (texture bias, hair shadows and settings caps; Zelbrad's work through it).
- **Skodar** (the Skodar frame generator).
- **VODKA** by **skuza-oss** (fast float lowering, clean-up passes, mesh counts), through dilih-stable 1.4.1.
- The **ATLAS** package by **ciips / WhoTookCiips** (after VIKit by jaylikesbunda) and **LarpCeption**: the runtime
  barrier, ray-tracing build and pipeline budget work ported from 1.4.1.
- **Night6767** (native-truekeys), **egemego** (larpcity #3458, behind the cached constants), VictoryArch.
- Studied and measured for this release, not in it: **SFL-Larp** by Skodar and **zeldapkmn**'s larp-RT lamp shadow
  fixes (as dilih-stable 1.4 ships them).
- Third-party libraries and runtimes: D3D12 Memory Allocator and FidelityFX (AMD), NVIDIA Image Scaling, DLSS and
  Streamline (NVIDIA), SDL3, fontdue, libdeflate; licences in `package/licenses` and the release's `licenses\`.

This fork: 90zimara, with Claude (Anthropic) as coding assistant.

## Licence

GPL-3.0-or-later: [LICENSE](LICENSE). The NVIDIA, AMD and Microsoft runtime files in the release keep their own
licences (`licenses\`).
