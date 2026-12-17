larp-x3d - a performance fork of larp-dilih / DropItLikeItsHot
Source, measurements and credits: https://github.com/90zimara/larp-x3d

This package contains NO game files. You need your own legal copy of the game (the Xbox Series files).

REQUIREMENTS
- Windows 10/11 64-bit, 32 GB RAM recommended, the game on an SSD.
- CPU: any x86-64 CPU with AVX2 (Intel Haswell / AMD Excavator or newer). Two builds, chosen by play.cmd:
  bin\larp-zen4.exe for AMD Ryzen 7000/9000 (Zen 4 / Zen 5, AVX-512: the tested and fastest one) and
  bin\larp.exe for every other AVX2 CPU. Without AVX2 play.cmd says so and stops.
- GPU: tested only on an NVIDIA RTX 5080 with a current driver. Other cards: untested.

INSTALL AND PLAY
1. Unzip into a new, empty folder (not the game's folder, not Program Files).
2. Run play.cmd. The first time it asks for the game's folder (the one with game_scarlett_master.exe and
   shaders.rpf) and, on NVIDIA, asks once for administrator rights to set the driver's shader heap for larp.
3. It prepares the shaders before the game starts: the first time many minutes, later seconds.
4. In the game: F10 = larp's menu (DLSS/FSR, frame generation, Reflex...), F1 or F9 = performance panel.

   play.cmd -SeriesS        run as an Xbox Series S (cards with little memory)
   play.cmd -Intro          keep the intro video
   play.cmd -NoPrecompile   start at once (stutter while shaders are made in game)
   play.cmd -Exe generic    force the generic build (-Exe zen4: the Zen 4 build)
   configure.cmd            choose another game folder / set the NVIDIA shader heap again

Switches: switches.txt, described in SWITCHES.md. Release 3 turns on LARP_MUL_PLAIN (faster, not exact: =0 if
the picture looks wrong), LARP_BARRIER_DROP_COVERED, LARP_SHIFT_MAX and LARP_T252_ONCE there; LARP_FAST_FP=0 gives
exact shader math; also the optional shadow shader and picture and control options. Saves, settings, shader cache and logs stay in this folder: data\, cache\, logs\.

Licence: GPL-3.0-or-later (LICENSE). The NVIDIA, AMD and Microsoft runtime files in bin\ keep their own licences
(licenses\). CREDITS.md names everyone this builds on. SHA256SUMS.txt lists the hash of every file.
