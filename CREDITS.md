# Credits

This branch (`larp-base`) is **larp** by CNF, imported on 2026-12-05 from the
source archive the owner provided (`src.zip`); updated the same day from a newer archive (SHA-256 `936c4c11afc04b820ba17ac63f12114678adad36cccf2d78339cf5ce776a193b`).
larp is GPL-3.0-or-later (`LICENSE`) and is based on VIctory by Marvisak and its contributors (GPL-3.0).
Changes made at import: the `xtask` policy check and hook, `LARP_SHADERS_DIR` in `apps/larp/build.rs`, this file. Later changes are the commits on top.

Not in the repository: `shaders/replace/*.hlsl|.views|.interface|.hlsli` are larp's translations
of the title's own shader programs, which `docs/asset-policy.md` keeps out. The build reads
them from `LARP_SHADERS_DIR` (on the owner's PC: `C:/path/to/larp-shaders`).

Third-party code shipped by larp:
- D3D12 Memory Allocator (AMD, MIT): `crates/larp-gpu/d3d12ma/` (`LICENSE.txt`, `NOTICES.txt`).
- NVIDIA Image Scaling (NVIDIA, MIT): `crates/larp-gpu/src/nis/NIS_Scaler.h`.
- AMD FidelityFX CAS 1.20190610 (AMD, MIT): `crates/larp-gpu/src/cas/ffx_a.h`, `ffx_cas.h` (`cas/LICENSE.txt`),
  from GPUOpen-Effects/FidelityFX-CAS, unchanged but for `ffx_a.h`'s CPU-only half float tables, cut out (marked there).
- `xtask/` (asset-policy check, git hook) is ours, from DropItLikeItsHot.
- fontdue 0.9.5 (MIT OR Apache-2.0 OR Zlib) with ttf-parser, core_maths and libm (MIT), compiled into larp.exe for
  the overlay's text; the fonts the package ships in `bin\fonts` (Chakra Petch, Inter, JetBrains Mono: SIL OFL 1.1).
  Their licence texts and sources: `package/licenses/fontdue`, `package/licenses/fonts`, `SOURCES.txt`.
- libdeflate (Eric Biggers, MIT) through the crates libdeflate-sys and libdeflater 1.27.0 (Apache-2.0), compiled
  into larp.exe for `LARP_INFLATE=fast`. Licence texts: `package/licenses/libdeflate`, `SOURCES.txt`.
- `package/configure.cmd`, `series-x.cmd`, `series-s.cmd`, `bin/launch.ps1` are CNF's, verbatim from larp's release
  package (the tester package, `scripts/package-testers.ps1`, ships them as larp's does). `bin/configure.ps1` is CNF's
  too, changed since 1.3: it also sets the NVIDIA shader heap (`larp nvprofile`, as administrator when needed).
- `launcher/` and `scripts/build-launcher.ps1` (the larp launcher) are ours, from DropItLikeItsHot's DILIH launcher
  (`launcher/Launcher.cs`, `scripts/build-launcher.ps1`): its theme, controls, options rows and `launcher.ini` taken
  over, its settings remade for larp's `LARP_*` variables.
- Ray-tracing position fetch (`LARP_RT_POSITION_FETCH`: `crates/larp-gpu/src/posfetch.rs`,
  `xtask posfetch610`) is ported from DropItLikeItsHot's prototype (branch `feat/rt-position-fetch`,
  commit 42d3b0ad9, `dilih-gpu` `hwrt/posfetch.rs`). The preview runtime and compiler it uses (Agility SDK
  1.722.0-preview, DXC 1.10.2605.37-preview, Microsoft) are fetched locally, not committed.
- DLSS Ray Reconstruction (`LARP_UPSCALER=dlss-rr`: `crates/larp-gpu/src/gbuffer.rs`, `rrdecode.rs`, the RR path of
  `dlss.rs`) is ours, ported from DropItLikeItsHot (`dilih-gpu` `streamline/rr.rs`, `streamline/rr_decode.rs`; the
  denoiser hashes in `README.md` from its `rrdenoise.rs`), moved from Streamline to direct NGX. NGX feature and
  parameter names are from NVIDIA's public DLSS SDK headers (`nvsdk_ngx_defs_dlssd.h`,
  `nvsdk_ngx_helpers_dlssd_d3d.h`); nothing of NVIDIA's is in the repository.
- `LARP_RT_FAST_TRACE` (`crates/larp-gpu/src/rt.rs`, `fast_trace_flags`) is ours, after DropItLikeItsHot's
  `DILIH_HW_RT_FAST_TRACE` (`dilih-gpu` `hwrt.rs`, branch `integrate/all-on`).
- `LARP_NO_VIGNETTE` (`crates/larp-shader/src/emit/by_hash/no_vignette.rs`, its switch in `by_hash.rs` and the
  launcher's Vignette row) is ours, made for larp-dilih.
- `crates/larp-shader/src/emit/postfx.rs` (`LARP_NO_VIGNETTE`'s radial guard, `LARP_NO_SCREEN_GRADIENT`,
  `LARP_NO_SCREEN_OVERLAY`, `LARP_NO_DOF`) is ported from Darner (TrustNo1/Darner, GPL-3.0) PR #483 by
  theforgotten669, `darner-shader` `emit/postfx.rs`, itself ported from VIda (`victory-shader`'s `emit`); the
  screen gradient after the idea of ZiZc3's VI-Patch "No Dark Edges" (github.com/ZiZc3/VI-Patch; no code or bytes
  of it are here). The PR's executable patches (`vi_patch.rs`: no aim vignette, no lens flare) are not ported:
  they are VI-Patch's, which has no licence. The launcher rows are ours.
- `LARP_NO_LENS_FLARE` (`crates/larp-shader/src/emit/by_hash/no_lens_flare.rs`, its switch in `by_hash.rs` and the
  launcher's Lens flare row) is ours, made for larp-dilih from the title's own programs; no VI-Patch or Darner code
  or bytes.
- `LARP_SHARPEN_MODE=cas` (the CAS path of `crates/larp-gpu/src/sharpen.rs`), `LARP_LUMASHARPEN` and `LARP_VIBRANCE`
  (`crates/larp-gpu/src/postfx.rs`) and their launcher rows are ours, made for larp-dilih; luma sharpening and
  vibrance are written from the published algorithms, with no ReShade or SweetFX source.

- `LARP_FILLED_LEVELS` (`crates/larp-gpu/src/texevents.rs`: `filled_on` and what follows it, `find`) and
  `LARP_CULL_FIRST` (`crates/larp-gpu/src/cullfirst.rs`, its program-name reader and chain names as they were)
  are ours, ported from DropItLikeItsHot (commit 827990626 `DILIH_FILLED_LEVELS`/`DILIH_FILLED_WATCH`, `dilih-gpu`
  `filled.rs`; commit d9bfc1cf9 `DILIH_CULL_FIRST`, `dilih-gpu` `cullwatch.rs` and `pipeline/make.rs`
  `program_name`), fitted to larp's texture registry and pipeline waits.

- The Atlas (`LARP_CHUNKS_ATLAS`: `crates/larp-gpu/src/pipeline/chunks/atlas.rs`, the budget fix in
  `pipeline/chunks.rs` and `pipeline/make/chunked.rs`, the test tool `pipeline/keydump.rs`) and the Atlas mid-layer
  (`LARP_TEX_LINKS`, `LARP_MIDLAYER_BUDGET`, `LARP_VRAM_LINE`: `crates/larp-gpu/src/place.rs`, `texlinks.rs`,
  `texplaces.rs` as given, the hooks in `mips.rs`, `hostmem.rs`, `host/meter.rs` and `pipeline/chunks.rs` fitted to
  our store and chunks): from the Atlas package (`atlas-src`, 2026-12-08) and its mid-layer package (2026-12-08,
  patch against larp-dilih 1.2.4.2), given by the owner. The packages name no author, and the Atlas's README says
  "License: not chosen yet"; the mid-layer states none. The offline tools that build the tables (Python and C#,
  over Leonida's `world_index.py` / `shader_carve.py`, GPL-3.0-or-later, and rpf9-explorer's Core, which states no
  licence of its own; its third-party notices are MIT) are not in the repository, nor are the tables (made from each player's own copy of the game) or the
  packages' viewers. The packages' map viewers load the gtadb.org community map tiles (CC BY 4.0).

- Includes Atlas Package (Atlas, Mid-Layer, Loom) — GPL-3.0-or-later. Its release of 2026-12-10 ("Atlas Package
  Contributors"; its CREDITS name no handles), given by the owner for 1.3 RC5, ported by intent onto 1.3, each part
  behind its own switch (since RC4 on by default but `LARP_COMPUTE_CHAIN` alone and `LARP_BARRIER_COALESCE`): the mid-layer budget v2 (`LARP_MIDLAYER_BUDGET=atlas`,
  `crates/larp-gpu/src/texplaces/v2.rs`, `texatlas.rs`, the order's copy, ticks and the growth hook in `mips.rs`, the
  cell's lock-free read left out), the headroom cap (`LARP_MIDLAYER_CAP`, `mips.rs` `midlayer_kept_cap` and its test,
  theirs), the quiet driver cache trims (`LARP_DRIVER_CACHE_QUIET`, `drivercache.rs`, written from their update note
  C07: the code was not in the release), Loom (`LARP_COMPUTE_CHAIN`, `LARP_COMPUTE_CHAIN_TEX`,
  `LARP_BARRIER_COALESCE`, `LARP_SYNC_AFTER_COMPUTE`: `crates/larp-gpu/src/barriers/loom.rs`, their narrowing rules,
  buffer and tests, with the chain's start taken per entry and the graphics wait owed also for entries naming any
  access; the hooks in `list.rs`, `host.rs` and `barriers.rs` ours) and the scoped ray-tracing build barriers
  (`LARP_RT_ENHANCED_BARRIERS`, their C44, in `rt.rs`). The package lists as its references larp (CNF), VIctory
  (Marvisak), DropItLikeItsHot, Darner (cafe), vodka (skuza-oss), bandaid (dsvk) and Leonida (ItsNotRexed). Not
  ported: its tools (Python, C#), launcher and tables (the tables, made from a player's own copy of the game, stay
  outside the repository and are built into larp.exe from `LARP_ATLAS_DIR`).

- `LARP_SHADER_D2` from dilih-stable 1.4.1 (RicerBoy/DropItLikeItsHot, tag v1.4.1, e8a552a, GPL-3.0): the Atlas
  package's C47, C64 and C65B (ciips/ATLAS, GPL-3.0-or-later, after VIKit by jaylikesbunda, GPL-3.0), ported onto 1.4
  by WhoTookCiips with two fixes (a sync-only group barrier keeps group shared memory's fence; a heap index's
  first-lane read is kept): `crates/larp-shader/src/emit/bitcode/d2.rs` as 1.4.1 has it, its hooks in
  `bitcode/opt.rs` (the dominator tree's `idom`/`rpo`, `OptContext`) and `emit/shader.rs`, fitted here after this
  fork's table hoisting; 1.4.1's vodka passes are not part of it.

- Pipeline chunks (`LARP_CHUNKS`, branch `feat/pipeline-chunks`: `crates/larp-gpu/src/pipeline/chunks.rs`,
  `pipeline/make/chunked.rs`, the hooks in `pipeline/make.rs`, `larp_game::hooks::PlayerPosition`): from the
  pipeline chunks package (larp v2.1.3 based, 2026-12-07), given by the owner; the package names no author or
  licence and says it is from the larp build (VIctory fork) v2.1.3 (larp: GPL-3.0). Ported by meaning to
  larp-dilih's pipeline maker. The player globals' offsets are from Menyoo DX12's `config\rvas.json` for this
  exe; the packed position was checked by the package's author against the gtadb.org community map (its tiles
  CC BY 4.0, "GTA VI Map Tiles (CC BY 4.0) - map.gtadb.org"). The package's map viewer is not included.

- From GIMZZY's larp fork v3.0.0 (GPL-3.0-or-later, `COPYRIGHT-GIMZZY.txt`), fitted to larp-dilih:
  `LARP_RECORD_SIDE` (`crates/larp-hle/src/modules/recordside.rs`), `LARP_PRIORITY_BOOST`, `LARP_DENORMALS` and the
  title's `SetThreadPriority` (`modules/placement.rs`), `LARP_BULK_CORES` (`crates/larp-gpu/src/cpus.rs`),
  `LARP_FIRST_DRAW` (`pipeline/make.rs`, its creation-in-play part), `LARP_WC_KEEP` (`wcdemand.rs`),
  `LARP_HEAPL_KEEP` (`modules/heapkeep.rs`, its `1` mode; GIMZZY ported it from the old layer's
  `VICTORY_HEAPL_KEEP`), `LARP_MEMORY_SAVER` (`host.rs` `ram_idle_ms`; GIMZZY credits StarRock, GPL-3.0),
  `LARP_AUDIO_DEVICE_MS` (`modules/audio/device.rs`, the `Initialize` hook of its `audio/dev.rs`) and
  `LARP_NVPROFILE` (`nvprofile.rs`).

- Refused pipelines (`crates/larp-gpu/src/hostcaps.rs`; `retry_conservative` and `LARP_REFUSE_PIPELINES` in
  `pipeline/host.rs`; `indirect::guard`/`bound`; the device-removed data mark in `host.rs`; `translate_conservative`
  and `set_host_min_wave` in `larp-shader`) are ours, from DropItLikeItsHot (branch `fix/larp-refused-pipelines`),
  after a player's report on a larp fork; shared with other larp forks as a patch under GPL-3.0-or-later.

Ported into larp's translator (`crates/larp-shader/src/emit/levers.rs`, each off unless its switch is `1`):
- From DropItLikeItsHot (RicerBoy/DropItLikeItsHot, GPL-3.0-or-later), `crates/dilih-shader/src/emit/`:
  - `LARP_MINMAX_NONZERO` (its `minmax_nz.rs`, after Darner de329bf `DARNER_MINMAX_NONZERO`, GPL-3.0);
  - `LARP_BFE_NATIVE` (its `bfe_native.rs`, after Tidewalk's `bfe_native`, GPL-3.0);
  - `LARP_COLOUR_GUARD` (its `colour_guard.rs`: `DILIH_NAN_GUARD` with `DILIH_HDR_CLAMP`, the bound after Darner);
  - `LARP_BARRIER_UAV` (its `barrier_uav.rs`, after Tidewalk's `barrier_uav` by jarvixaiassistant-glitch, GPL-3.0-or-later);
  - `Module::float_k` in `emit/bitcode/opt.rs` (its `bitcode/opt.rs`).
- Keeping the XMA rings full (`LARP_AUDIO_PRIORITY`, `LARP_AUDIO_BUFFER_MS`, `LARP_XMA_HOLD_MS`, `LARP_XMA_REFILL`:
  `crates/larp-hle/src/modules/audio.rs`) is ours, ported from DropItLikeItsHot's crackle fix (commit a5bf04829,
  defaults from caa712a1b; `dilih-hle` `modules/audio.rs`), fitted to larp's two locks per context.
- An XMA frame read on across the end of its input buffer (`LARP_XMA_CARRY`, `LARP_XMA_KEEP_DRY`;
  `xma::read_frame_across` in `crates/larp-formats/src/xma.rs`, `modules/audio.rs`): ported from DropItLikeItsHot
  4da900355 and 1fa25c727 (`victory-formats` `xma.rs`, `victory-hle` `modules/audio.rs`), with their tests.
- The audio DSP's submissions in turn per stream, its status block of atomics (`crates/larp-hle/src/modules/dsp.rs`):
  ported from DropItLikeItsHot fba29a4a9 by fuzeofficial.
- DirectStorage (`crates/larp-hle/src/modules/dstorage/`) is ours where ported from DropItLikeItsHot: the
  decoded-result store written round under its cap with the index written aside and renamed over, and no growing
  under 20 GB free (ba9803b76, `DILIH_DSTORAGE_DISK_CACHE_GB`; into larp's `store.rs`, `LARP_DSTORAGE_CACHE_GB`),
  hits read straight into the destination (`LARP_DSTORAGE_HIT_DIRECT`) and the workers' stage timing
  (`LARP_DSTORAGE_STAGES`, in `stats.rs`) (0d6870a78), and `same.rs` (`LARP_DSTORAGE_SAME`, 36749795e), which
  DropItLikeItsHot took from readmet3xt-lab/foxhound's DSTORAGE_SAME switch (its 0433dc9, ad49c2d, d406463;
  GPL-3.0).
- DirectStorage's oldest batch first, costliest reads first, and one worker woken per read
  (`LARP_DSTORAGE_ORDER`, `LARP_DSTORAGE_WAKE`; `crates/larp-hle/src/modules/dstorage.rs`, with its tests):
  ported from DropItLikeItsHot d0150b1d7 (cherry-picked as its 49aacaa08), which took it from ReVIctory f49e421 by
  zeex64 (GPL-3.0, of the VIctory lineage); fitted to larp's lanes, staging limit and head-of-line bypass.
- BCPack's lanes on AVX2 (`crates/larp-formats/src/bcpack/avx2.rs`, the dispatch and tests in `bcpack.rs`;
  `LARP_BCPACK_SCALAR=1` turns it off): ported from DropItLikeItsHot e4d8ad75c (`DILIH_BCPACK_AVX2`), which
  ported readmet3xt-lab/foxhound's `lanes_slice_avx2`, `ModelTable` and `decode_symbol_model` (its 2262afb by
  Texbirds, "accelerate BCPack CPU decompression"; GPL-3.0). DILIH's `verify` mode is left out.
- From Darner (tyr0nsur/Darner, GPL-3.0), commits by cafe:
  - `LARP_LEGACY_NEUTRAL` (6f070e3, `rdna::NEUTRAL` with `DARNER_RDNA_FLOAT`'s legacy products);
  - `LARP_LEGACY_FINITE` and `Module::assumed_finite` (de329bf, `DARNER_LEGACY_FINITE`);
  - `LARP_MOVREL_WATERFALL` in `src/resource.rs` (de329bf, `DARNER_MOVREL_WATERFALL`);
  - `LARP_TILE_BALANCE_CAP`, off unless `1` (de329bf, `DARNER_SHADER_LOOP_LIMIT_OF`'s default for
    `CS_ShadowTileBalanceRTCost`; cafe measured 0.88 ms less a frame on an RTX 2080 Ti, but here it left
    16 x 16 shadow tiles as staircases, so it is off by default).
- Vendor support (`docs/vendor-support.md`; `crates/larp-gpu/src/vendor.rs` is ours). From gamingwithhomie/larp's
  `amd-test` branch (GPL-3.0): `LARP_LOOP_EXIT` and `LARP_JOIN_EDGES` (ca64b8f7f by ambrosia-works, after
  cool_fox 6becc5fc2 and 1e316adbe); by gamingwithhomie: `LARP_BVH_FENCES` and `LARP_FSR_VERSION` (63a8adf4b, the fences after
  Belobug's AMD fork 72e748ea and Darner's `builder_fences`), `LARP_FSR_AUTO_EXPOSURE` and `LARP_FSR_PRE_EXPOSURE`
  (e576f3f25, after lobomfz's xmem fork PR #442), the 1,000,000-view heap with `LARP_VIEW_HEAP=uncapped` (88f695029,
  after iceboerg00/larp-amd 45cc4f60); here the shader switches are on by default for AMD cards only. `LARP_MAD64_CARRY_DWORDS` is
  ported from DropItLikeItsHot (79c0c93f9, `DILIH_MAD64_CARRY_DWORDS`).
- The AMD retry for console wave64 compute programs a 64-lane host refused (`larp_shader::emit::translate`,
  `with_forced_wave32`): iceboerg00/larp-amd (GPL-3.0), 750aabb by larp-amd-fix, cherry-picked as ae8ef35. Its four
  replacement shaders' `WaveSize(32)` is made here at build time (`apps/larp/build.rs`), the sources not being in
  this repository.

From gamingwithhomie/larp (the larp community repository, github.com/gamingwithhomie/larp, GPL-3.0; branch
`port/larp-homie`): its fixes are cherry-picked with `-x`, keeping each author (translator, crash, saves, storage,
pipeline cache, readback and GPU CPU-overhead fixes; DualSense/DualShock 4 HID, adaptive triggers and PlayStation
prompts, b8c34eb5a). Hand-ported parts, credited in their commits:
- the AMD breakable-glass prepass skip and `LARP_LEAVE_OUT`, HDR10 output (`LARP_HDR`, `crates/larp-gpu/src/hdr.rs`,
  ported there from Darner) and live exposure (`LARP_EXPOSURE`): gamingwithhomie, dfb445b01;
- HDR fixes (GPL-3.0): the HDR10 scene plane as the present's base, Mathi5 (gamingwithhomie/larp 0271a2a76, #1146);
  premultiplied HUD over PQ and PQ-aware frame generation, ZerefDragnee1l (gamingwithhomie/larp 2e9e9fd87);
  `pq_encode`/`pq_word`, their ST 2084 tests and the HDR display pick, after Darner's `host/hdr.rs`
  (d416116ad, 0c5888c9d from Broadside-RT, 45faf75ff #129 by trustno1-coder);
- the DirectStorage and preload tuning switches (`LARP_DSTORAGE_STAGING_MB`, `LARP_DSTORAGE_WORKERS`,
  `LARP_PRELOAD_THREADS`): gamingwithhomie, 6ad6d8778.
- full keyboard and mouse without `bindings.ini` (`LARP_CONTROLS`, the Raw Input mouse look and `controls.ini`,
  `crates/larp-hle/src/modules/gameinput/mouse.rs`): gamingwithhomie, 6ad6d8778.
- the direct 1:1 mouse camera for `controls.ini`'s keyboard and mouse (`LARP_MOUSE_MODE`): the look hook is larp's
  own port of Darner's `mousehook.rs` (TrustNo1, GPL-3.0; `crates/larp-hle/src/mouselook.rs`), the same hook as
  gamingwithhomie's `LARP_MOUSE_CAMERA=direct` (41d8c5f1d by IndianStalker, PR #46); after it, the mouse on the right
  stick while the title has not run the look in 100 ms, and Alt held for the stick (449414335's `right_stick_mouse`,
  greedtv92). The world map's mouse with `controls.ini` (`map_mouse`, `LARP_MAP_MOUSE`; the mouse let go on the map
  and given to it, the switch and its default on) after larpcity/larp's `mapmouse.rs` (release/v1.3.0, f2d29fea,
  GPL-3.0-or-later), which ports the same Darner map hooks (`mousehook.rs` / `gameinput.rs` v2026.12.04.01,
  TrustNo1, GPL-3.0) as `mouselook.rs` and `menumouse.rs` already carry for `bindings.ini`. The puzzle drag
  (`left_stick_drag` / `right_stick_drag`, `stick_drag_range`; `crates/larp-hle/src/modules/gameinput/stickdrag.rs`),
  `walk` / `walk_scale` and the keypad's `NumAdd` / `NumSubtract` key names after larpcity/larp's
  `modules/gameinput/mouse.rs` (release/v1.3.0, f2d29fea, GPL-3.0-or-later), and its Classic PC layout written as
  this reader's sections (`binds/larpcity_classic.txt`). The vehicle camera's auto-centre hold (`LARP_VEHICLE_AUTO_CENTER`, `crates/larp-hle/src/vehicle.rs`):
  reduced from gamingwithhomie's `vehicle.rs` (cb4b72167 by r32601366, the 1.5 s `auto` mode 449414335 by greedtv92),
  itself from Darner.

In-game rebinding, F10 → Controls (#213; `crates/larp-hle/src/settings/controls.rs`,
`crates/larp-hle/src/modules/gameinput/binds/rebind.rs`, the live bindings store in `mouse.rs` and the replaceable
key caps in `crates/larp-game/src/prompts.rs` and `prompts/hook.rs`): after DelusionalWizard/Delusion (DelusionFix
v1.7.2, 5651802, GPL-3.0-or-later), itself from gamingwithhomie/larp and Darner (TrustNo1, GPL-3.0). Taken from it:
the key capture (wait for the confirming key's release, mouse buttons from window messages, Esc cancels, Delete
clears), the atomic save, the revision counter with a per-thread copy of the bindings, and the prompt drawings kept
by their bound keys. Ours: the section-aware writer, combinations, conflict warnings and the resets.

From the community repository gamingwithhomie/larp (GPL-3.0, the public mirror of larp with community PRs):
- PR #432 by Bruno Magalhães (brunofgmag), "Shaders: the tiled shadow programs translate exactly on 32-lane hosts"
  (commit 4f98d8ec0, itself ported from his earlier commit 077f9da): the six `CS_ShadowRenderTiledCascades*` /
  `MiscAlphaPPPC` programs moved from `Rule::LanePairs` to `STRIPPED_GONE`, and in `crates/larp-shader/src/ir.rs` the
  far-jump early-out, scalar phis followed by `without_skips(deep)` and parked pairs in reused lanes (`unspill`), with
  their tests (`ir/tests.rs`), and its `LOOPS_OPEN` list (`emit/by_hash.rs`), which opens the cautious half of
  the stall guard (ported from port/larp-homie) for those programs.
- PR #452 by ZerefDragnee1l, "skip 191ecaed66eea3b1 replacement on NVIDIA 616.x" (commit 3df749625): the NVIDIA driver
  version query (`Host::nvidia_driver_version`) and the skip in `shader_replace::apply`, narrowed to 616.x.
- PR #27 by yyc160, "Index outstanding DirectStorage destinations for pager reuse" (commit 9a25ae90e, merged as
  d5c2908ad; here 25304780c): `crates/larp-hle/src/modules/dstorage/destinations.rs`, the index of the queued reads'
  destinations the streaming pager asks (`destination_in_flight`), and its tests. The commit says it was
  AI-assisted; contributed under the repository's GPL-3.0.

From gamingwithhomie/larp, second port batch (branch `port/homie-fixes-2`; each commit names its upstream commit):
- gamingwithhomie: phone call audio (1250552dd): xapu `DECODE_CONVERT_OPUS`/`CONVERT_PCM` in
  `crates/larp-hle/src/modules/apu.rs`, the XMA2 overlap carry in `crates/larp-formats/src/xma.rs` and
  `modules/audio.rs` (fitted to the XMA rings fix above), `ApuHeapGetState`, the coprocessor table's spare entries.
- susu (860776819): the pipeline bar says "Loading cached pipelines" when the batch comes from the driver's cache
  (01fc8c85c; English only here, larp-dilih has no locales).
- yyc160: the window's picture keeps the run's output size when the UI plane is larger
  (3bde1023c, `crates/larp-gpu/src/output_mode.rs`).
- iws322112: replacement shaders built for both view heap sizes, the wide (2,097,152-view) variants in
  `heap-2097152/` and the larger heap only when every replacement has one (9c0d435c6; Rust and build side only,
  the HLSL is local); gamingwithhomie: no DXIL validator pin (c36328d1a).
- feng: opt-in NVAPI CPU-visible VRAM (`LARP_CVV=1`, F10 "NVAPI CPU-Visible VRAM (CVV)", off by default;
  `crates/larp-gpu/src/nvapi.rs`) for NVIDIA cards with a large BAR where D3D12 has no GPU upload heaps (54064444f).
From gamingwithhomie/larp (GPL-3.0-or-later; branch `port/community-features`), each credited in its commit:
- Monitors that are not 16:9: the letterbox / pillarbox (`planes::aspect_viewport`, `LARP_STRETCH`), c0b99185e by
  gamingwithhomie; the F10 menu and corner panels squeezed to keep their shape (`overlay.rs` `squeeze`), 8c1bd5396 by
  compl3xity1337.
- Native ultrawide output (`apps/larp` hooks `ultrawide_output`, the settings cave, `larp_core::NATIVE_OUTPUT`, the
  dxgi mode, the pillarboxed UI plane and the frontend viewport in `draw.rs`): 8e0097f14 by j, itself Darner's native
  output profile (GPL-3.0-or-later); here for every size wider than 16:9. The swap chain at the native size after
  3bde1023c by yyc160.
- Ultrawide HUD placement and scale (`crates/larp-gpu/src/hud_layout.rs`, the radar viewports in `draw.rs`,
  `hud_placement`, `hud_scale`): 1558f093c by Kassadd (its experimental virtual HUD not ported).
- `LARP_DISPLAY_MODE` (borderless at start): after 6ad6d8778 by gamingwithhomie and bd01a134e.
- First-person view (`crates/larp-hle/src/firstperson.rs`, `first_person`, F7, the camera selector's detour):
  93042a52c by Christopher Helmbold (PR #86 from SheppardX), with gamingwithhomie's merge fix 1d69211c2.
- NVIDIA CPU-visible VRAM (`crates/larp-gpu/src/nvapi.rs`, `LARP_CVV`): 54064444f by feng (PR #104).
- Skipping Bink movies (`crates/larp-hle/src/modules/bink.rs`, `LARP_SKIP_INTRO`, `LARP_SKIP_BINK`): eaf0d1c26 by
  niiniiniintje, from lobomfz/VIctory-xmem (0a4aadf, 25b1a09), written by C-GDev (fork PR 613).
- Mouse buttons bindable in `controls.ini` and the `melee` name: after d2a79dd64 by gamingwithhomie; the one-key Focus
  (`focus`, LS+RS): after c5b085494 by greedtv92.
- The log line naming every `controls.ini` path searched when none is found: 8e294100f by gamingwithhomie.
- From dfb445b01 by gamingwithhomie (HDR10, exposure and the AMD glass skip came earlier, see above; nv-profile is
  CNF's own `nvprofile.rs` here): keyboard key-cap prompts (`LARP_PROMPTS=keys`, fed controls.ini's keys as upstream's
  later `bound_keys` does) and the Z-ROX controller hold (`LARP_TRAINER`, `gameinput.rs` `menu_share`, from Darner /
  Zettrox's `cgbj-controller-hold.patch`).
From other public larp forks (all GPL-3.0; branch `port/other-forks`), each in a commit of its own that names
the fork's commit and keeps its author:
- Bad3r/larp (branch `linux-support`), by Bad3r: the range allocator's `slot_ensure` run under the title's own
  lock and `is_free_node` refusing 0xFFFF (ce57e0e9b, 21809aacd; after VIctory pull request 466 via larp-linux
  94fe1ed, 38dc0ce); 16-bit wave sums over the lanes that run on a 64-lane host (149dc4e1e, after larp-linux
  58d61c9 by Spel0 and f704fb9); a saved frame's rows read only to the last row's texels (86f424933); a released
  piece's queued uploads cancelled before its space rests (the `pieces.rs` part of d541cd53c).
- brunofgmag/larp (gamingwithhomie/larp PR #595), by Bruno Magalhaes (brunofgmag): empty texture heaps kept while
  the card has room (b776ea1bf; `crates/larp-gpu/d3d12ma/` changes marked `larp:`, `cardmem.rs`, `texheap.rs`).
- tomasoft/larp, by Tom Stefanou: 64-bit integer compares dword by dword (1c7f13e89, after
  Victory-Nvidia-optimized), here `LARP_I64_COMPARE_DWORDS`, on by default on AMD cards.
- larpcity/larp pull request #905 (open), by Lakanya, as TrinityForever15/larp-rdna2 carries it (9132ea6d1 port,
  75e58a00f type-safety fix, 69fcca0fd opt-in; by TrinityForever15): `LARP_KEPT_SWEEP`, stale view-heap slots let
  go of released buffers (`crates/larp-gpu/src/descriptor/keptsweep.rs`, `HostHeap::sweep_stale_kept`).
- TrinityForever15/larp-rdna2, by TrinityForever15: no global barrier from a texture access to COMMON
  (56861f089, `Global::global_takes`).
- java1202/larp (gamingwithhomie/larp PR #716), by java1202: oversized indirect dispatches split in four parts
  (780f73ff5, `indirect::SPLIT`).
- Resolutions (`crates/larp-hle/src/settings/resolution.rs`, 1.2.4): the shorthand sizes (`1440p`, `4k`, ...) after
  TrinityForever15/larp-rdna2 4acec1130 (ZerefDragnee1l's 655fba0ff), by TrinityForever15; every size off the title's
  own list made native (`resolution::native`) after tomasoft/larp 0fe7ec18b by Tom Stefanou; the indirect split's
  tests (`indirect.rs` tests) from Testarossa/larp fc92e7d52 (a023e58b1), by Testarossa (larpcity/larp PR #716); the
  back-buffer pool's waste break and 192 MiB floor (`backbuffer_pool`) from Bad3r's aaa6561e2. Lostwhr/larp
  8e0beb4c1 (native 2560x1080, the wider-than-16:9 branch) was here already.
DLSS frame generation (`crates/larp-gpu/src/dlssfg.rs`, `dlss.rs`, `streamline.rs`):
- The NGX path (the feature made and evaluated through NGX's core, `DLSSG.MultiFrameCount`/`MultiFrameIndex` for
  3x and 4x, shown and paced by larp) is CNF's, from larp's first import (f29cc5efb); larp's newer archive replaced
  it with Streamline, gamingwithhomie/larp kept it. It is the default again; NGX's frame generation capability
  is read with DLSS's (`fg_capability`).
- Streamline as an explicit opt-in (`LARP_FG_BACKEND=streamline` or `sl`; nothing of it loaded otherwise) follows
  gamingwithhomie/larp e79b2405e by r32601366 ("Streamline frame generation and Reflex backend, explicit opt-in");
  the Streamline integration itself stays CNF's (`streamline.rs`).
- The pacer's fixes are already here: "Skip superseded intermediate frames when the pacer wakes late" by yyc160
  (gamingwithhomie/larp ffa799bf7; here b86ea3bb8) and "pace shown frames from when the first generated one is
  made" by Oliwier Kulczycki (ba5dd55c0; here 8b9ecc3ed, `LARP_FG_PACE_MADE`).
- More swap chain buffers for 3x and 4x (`swap_chain_buffers`) after DropItLikeItsHot's victory-line commit
  04a98cb3b by dheerajc8073 (#1233, 8 buffers for up to 6x); here one more than the pictures shown per frame.
- The mods loader and MFG Unlocker loading (`apps/larp/src/mods.rs`; `LARP_MFG_UNLOCKER`, `LARP_MFG_UNLOCKER_DLL`,
  `LARP_NO_MODS`) are gamingwithhomie's, from gamingwithhomie/larp dfb445b01; the `winmm.dll` proxy handling (`load_all`,
  `load_winmm`; its delay-load is left out, larp.exe imports nothing of `winmm.dll`) and `LARP_HOST_NAME` (`apps/larp/src/host_name.rs`) are ABDULKADİR ATEŞ's
  (kadiratesdev), fc2b6b3b0. Here: a `winmm.dll` beside larp.exe counts as MFG Unlocker, `LARP_MFG_UNLOCKER=0` leaves it
  unloaded, and NGX's frame generation capability is logged with the unlocker's state. The MFG Unlocker DLL itself is
  a third party's and is not in the repository or the package.
- VISE (VI Script Extender) is letilav0's (github.com/letilav0/VISE, MIT). larp starts its `vise_core.dll` through the
  core's own `vise_core_bootstrap` entry, as VISE's `xinput1_4.dll` proxy does (`apps/larp/src/mods.rs`, `load_vise`),
  and the launcher's VISE button installs its release into `bin\vise\` (`launcher/Vise.cs`). None of VISE's code or
  files is in the repository or the package.
- The colour without the interface for frame generation (`crates/larp-gpu/src/hudless.rs`, its hooks in `draw.rs`
  and `host.rs`, `DLSSG.HUDLess` and FSR's `hudless` in `dlssfg.rs`/`fsrfg.rs`) is SophieTheDoe's, gamingwithhomie/larp
  0739949c2 (itself after the victory line's hudless capture), with `LARP_FG_HUDLESS=0` from gamingwithhomie,
  334be942a. Here it is not taken while Streamline (which tags its own) generates.
- MVFG, the layer's own motion-vector frame generator for any card (`crates/larp-gpu/src/mvfg.rs`, `mvfg.hlsl`, its
  generator in `dlssfg.rs`, `frame_generator=mvfg`), is Yve's (omnicrash), gamingwithhomie/larp 8f9b63f9f (PR #98),
  ported there from the PS5 version's frame generator as `mvfg.hlsl` says; its `interface` pass is Iván's (7bee226a3).
- DittoSR as an upscaler (`LARP_UPSCALER=dittosr`) and frame generator (`frame_generator=ditto`), a second FidelityFX
  runtime beside AMD's (`ffx::Library`; `crates/larp-gpu/src/ffx.rs`, `fsr.rs`, `fsrfg.rs`, `dlss.rs`, `dlssfg.rs`,
  `apps/larp/src/run.rs`), is Iván's (vancete07), gamingwithhomie/larp 7bee226a3 (PR #170); here the upscaler is 4
  (3 is DLSS Ray Reconstruction) and `LARP_FSR_VERSION` applies to AMD's runtime only. DittoSR's DLL is a third
  party's and is not in the repository or the package. cf5e53051 (its i18n catalogs) has no counterpart here.
- Skodar: the Skodar frame generator (`crates/larp-gpu/src/skodar.rs`, DLSS frame generation through NVIDIA
  Streamline; larp-dilih 1.2.2 Skodar build), after Darner's Streamline driver; `skodar/abi.rs` taken from
  Darner (TrustNo1/Darner, GPL-3.0-or-later).
- Skodar: the store's result calls in `crates/larp-hle/src/modules/xstore.rs` (slots 0x110, 0x120, 0x190, 0x1b0,
  0x260) and their test, from the larp-dilih 1.2.2 Skodar build.
- Skodar: the F10 World page's options, from the larp-dilih 1.2.2 Skodar build (GPL-3.0-or-later): weather, season,
  weather lasts, clear weather, time of day and day length (`apps/larp/src/weather_pick.rs`, his `weather.rs`
  picker), field of view (`apps/larp/src/fov.rs`, `larp_gpu::dlssfg::dispatch_fov`), hide cursor
  (`gameinput/mnk.rs`); their state in `crates/larp-hle/src/world.rs`. First person: the game's view kept 2.5 s while
  getting in or out of a vehicle (`firstperson.rs` `settling`, `vehicle.rs` `seat`) and the mouse turning as fast in
  a vehicle as on foot (`mouselook.rs` `first_person_car`).
- ReTerryDavis: the game's hidden menus (`apps/larp/src/graphics_menu.rs`), from ReVIctory
  (github.com/ReTerryDavis/ReVIctory, GPL-3.0, `crates/victory-loader/src/graphics_menu.rs`, commits 36463abfb and
  32ee28981, 2026-12-05): the Graphics and Dev tabs, the text fallback and its English labels, the First-Person settings
  shown, the native FPS / CPU / GPU counter row, First Person in the View cycle and the driver's-head vehicle camera.
  Placed with larp's detours instead of its stubs. Not ported: its Ultimate Edition row (paid content; larp grants
  only owned add-ons), its Enable First Person row and Exit Game hook (larp's F7 and `exit_game` are the ones), and the
  Mouse Sensitivity and HDR unhiding (larp's own are the ones).
- StrangerIX: the F10 DualSense page, from his DualSense work on larp-dilih 1.2.3 (GPL-3.0-or-later; the PS5 handling
  in it is Darner's, TrustNo1/Darner #276): quiet in menus, strength, comfort, the trigger resistance and buzz
  switches, the trigger steps per vehicle class and on foot, the speed limit notch switch, the L2 brake click
  (`gameinput/ps5_trigger.rs` `shaped`, `playstation.rs` `title_triggers`, `motors`, `menu_quiet`,
  `larp_loader::vehicle_notch` `vehicle`, `set_speed_limiter`); the haptics' volume, boost, softening, plane
  turbulence, soft clip and shorter latency (`gameinput/haptics.rs` `Lift`, `Tame`, `Turbulence`, `soft_clip`,
  `latency_frames`); the debug log with F8 marks and the debug pictures (`playstation.rs` `diag_state`,
  `larp_gpu::capture` `snapshot`, `stamp`); the menu state without the look hook (`mouselook.rs` `STATE_BASE`);
  and larpcity #2154's probe guard (`capture.rs` `probeable`) carried in his patch. Merged onto our 1.2.4 DualSense
  work: our settings, the SDL3 path and the connect-later hooks kept; his intensity row is our `ds_trigger_strength`,
  his master switch our `ds_triggers` / `pad_rumble` / `ds_haptics`.
- cnf-extras public package (7 Dec), GPL-3.0-or-later; authors as stated in the package (additions to CNF's larp,
  source drop 67a25de, which is larp-base e2095cb27 here). Ported, each behind the package's own switch and off by
  default: `LARP_HEAP_AHEAD` (`crates/larp-gpu/src/heaps.rs`), `LARP_COPY_SLABS` and `LARP_ONE_MAKER`
  (`copyslab.rs`, its hooks in `shadow.rs`), `LARP_BUFFER_AHEAD` (`bufahead.rs`, its hooks in `descriptor/host.rs`),
  `LARP_CARD_WAIT` (`host/cardwait.rs`), the end-of-run summary lines (`stall.rs` `on_exit`),
  `LARP_VIEW_FINISH_GUARD` (`apps/larp/src/heap_events/view_guard.rs`), `LARP_FEED_ON_STALL`
  (`crates/larp-hle/src/stallfeed.rs`) and `LARP_RECSET_GUARD` (`recguard.rs`, itself from DILIH's, with the
  package's `hookguard.rs` around it). Here the card slabs are placed as our GPU-owned copies are (the
  enhanced-barrier API, a458e2ef9), and the package's report-only hooks (host stall, view hold, bus account, place
  line, RAM manager) are left out.

From larpcity/larp (the main larp project, github.com/larpcity/larp, GPL-3.0-or-later; branch `port/larpcity-123`):
commits after gamingwithhomie's v1.2.0, cherry-picked with `-x` keeping each author, adapted where larp-dilih
differs (noted in each commit): aptenstudio (3782be1c2, the exact wave32 rules for the shadow-mask, probe and
reflection programs), hederbrian (d241fd198), smacket (658645a97), Pavan Rikhi (1e2ebf448, `larp-core`
`switch.rs`), eyyun (56e8ad001, 419f724ad), vanya890 (c8cbcec70, bc426bfc8), Zeref / ZerefDragnee1l (e108d2478,
a9a94f505), ExzoTikStyle (ff772f36e, 297d8852c), P2xe1 (0b83a2186, 4e27c791e).

From CNF's larp source of 2026-12-07 (the owner's `CNF-larp-source-2026-12-07.zip`, GPL-3.0-or-later; branch
`port/cnf-1207`), each in a commit of its own naming its origin as that source credits it:
- the static sampler order on NVIDIA (`crates/larp-gpu/src/pipeline/samplers.rs`): larpcity/larp 3a4c0c782
  (#1858) by Oztürk Yunus, cherry-picked with `-x` (the source carries the same fix from DelusionFix 1.5.2);
- `LARP_SEND_AS_PREPARED` (`crates/larp-gpu/src/host/sendprep.rs`, taken whole, its hooks in `host.rs` and
  `queue.rs`): cnf-extras (`public-package-7dec`) by MackarelGhost, as the source ports it;
- `LARP_SCOPED_COPY_BARRIER`, `LARP_BARRIER_DEDUP` (`crates/larp-gpu/src/barriers.rs`), `LARP_DENORMALS`
  (`crates/larp-hle/src/modules/placement.rs` `console_float_mode`, off by default here) and the swap chain made
  again for a destroyed window (`host.rs`): DelusionFix (DelusionalWizard/DelusionFix 1.5.0 and 1.5.2,
  GPL-3.0-or-later), by DelusionalWizard, as the source ports them;
- `LARP_TILE_ALLOC_PATCH` (`crates/larp-shader/src/tile_alloc.rs`, taken whole, off by default here): DelusionFix
  v1.2.0 (833665428) by DelusionalWizard, as the source carries it.

From DelusionFix v1.6.0 (github.com/DelusionalWizard/DelusionFix, GPL-3.0, by DelusionalWizard; branch
`port/delusionfix-160`), each in a commit of its own, fitted to larp-dilih and off by default here:
`LARP_BYPASS_GAME_TAA` (`crates/larp-hle/src/settings.rs` `bypass_taa`, `crates/larp-gpu/src/dlss.rs`
`external_active`; DelusionFix carries it from CNF's larp source of 2026-12-07, `external_active` from larp 1.1.11
by gamingwithhomie); `LARP_EVEN_PACING` (`crates/larp-gpu/src/frame.rs` `even_pacing`, `even_begin`; from VIda-LARP
by Zelbrad, via larp-frontier and CNF's source); `LARP_KEPT_MAX_MB` (`crates/larp-gpu/src/mips.rs` `kept_cap`;
DelusionFix's budget-based kept-mip cap, which it credits to community larp 1.2).
`LARP_WATER_CLEAR=1` (`apps/larp/src/copyback.rs` `targets_a_clear`, `crates/larp-gpu/src/texevents.rs`
`zeroed`; the shallow-water clear DelusionFix credits to larp-dan; on by default there).

In 1.3, after DelusionalWizard/Delusion (DelusionFix v1.7.2, 5651802, GPL-3.0-or-later; branch
`feat/camera-director`): the camera director read (`crates/larp-hle/src/camdirector.rs`, `LARP_CAMERA_DIRECTOR`;
Delusion's `vehicle.rs` `is_cinematic_camera_active` and its director globals, in a file Delusion ports in part
from gamingwithhomie/larp and Darner by TrustNo1, GPL-3.0; the gameplay director's global also matches ReVIctory's
`graphics_menu.rs`).

From DelusionFix v1.7.2 (e7fcdccd0, GPL-3.0, by DelusionalWizard), in 1.2.4.1: the memory watch trims only past the
card's budget and its notice needs 3 looks in a row (`crates/larp-gpu/src/memwatch.rs`, with its tests). From
larpcity/larp #2544 (BeegSchmooze): `LARP_KEPT_MAX_MB` still caps the kept textures with no card budget reported
(`crates/larp-gpu/src/mips.rs` `kept_cap`).

From LarpCeption (github.com/larpalpatin/LarpCeption, by larpalpatin, GPL-3.0-or-later) and Delusion
(github.com/DelusionalWizard/Delusion, by DelusionalWizard, GPL-3.0-or-later), for 1.3 (branch `fix/mouse-fast-swipe`):
the fast-swipe mouse fix, adapted from LarpCeption d2f1ae8 (larpalpatin, GPL-3.0-or-later), by way of
DelusionalWizard/Delusion d81f6c1 (GPL-3.0-or-later): the engine-tick camera latch and the 350 ms stale window of the
look's hand-out (`crates/larp-hle/src/mouselook.rs` `same_tick`, `Latch`, `TAKE_STALE_US`; the 350 ms there only, the
look-or-stick choice keeps 100 ms) and the raw mouse input thread (`LARP_MOUSE_THREAD`, off by default;
`crates/larp-hle/src/modules/gameinput/rawthread.rs`). Ours: the thread as the only raw mouse registration, its
fan-out to `controls.ini`'s and `bindings.ini`'s mouse and the in-front gate. Not ported: d2f1ae8's anti-judder
(`LARP_MOUSE_SMOOTH`) and smooth look hold. After Delusion's DelusionFix v1.7.2 (5651802): the title's menus and
weapon wheel read once a poll for the raw mouse packets (`mouselook::refresh_ui_state`), written anew.

A community patch via nullpaste.org/rAgI_uV_eEkj (author not known; branch `fix/shadow-blocks`): the whole-wave
rules for the deferred lighting pass and the ray-traced local shadows trace pass, `OPT_PASSES`,
`LARP_SHADER_SAVE_ONLY`, and edits to six local replacement shaders (not in the repository). Its lane-pair rules
for eleven tiled shadow programs are left out: larp-dilih translates those in the stripped form (ef6f8cf13).

- GIMZZY's larp fork v3.0.0 (GPL-3.0-or-later; `COPYRIGHT-GIMZZY.txt` there, parts from Darner, GPL-3.0):
  `LARP_RT_STRUCT_CACHE` (`crates/larp-gpu/src/rt/cache.rs` and its hooks in `rt.rs`), `LARP_SLFG_*` (`dlssfg.rs`),
  `LARP_CARD_WAIT` (`crates/larp-gpu/src/host/cardwait.rs`), `LARP_INTERP_HIGH_HALF`
  (`crates/larp-shader/src/emit/interphigh.rs`; its lowering is Darner's fix, VIctory e29391f, as GIMZZY notes),
  `LARP_F16_NATIVE` (`crates/larp-shader/src/emit/f16native.rs`, `Lower::f16_short`), `LARP_CARD_RESERVE_MB`
  (`cardmem.rs`). Ported in part (report modes left out where noted in the code); no replacement shaders of it are here.

From larpcity/larp v1.2.6-rc.1 (github.com/larpcity/larp, prerelease of 2026-12-08, GPL-3.0-or-later; branch
`port/larpcity-126`, for 1.3), read from its source and ported by hand, adapted where larp-dilih differs:
- the spatial audio fallback (`crates/larp-hle/src/spatial_fallback.rs`, taken whole; its hook in
  `crates/larp-game/src/hooks.rs` `SpatialAudioInit` and `apps/larp/src/hooks.rs` `spatial_audio_init`);
- `LARP_RESIDENCY_PRIORITY` (`crates/larp-gpu/src/residency.rs`, taken whole, off by default here; its calls in
  `host.rs`, `heaps.rs`, `resource.rs`, `dlssfg.rs`, `mvfg.rs`, `sharpen.rs`, and `postfx.rs` as DelusionFix
  50d418533 tags it);
- `LARP_DESCRIPTOR_STRIPES` (`crates/larp-gpu/src/descriptor/host/stripes.rs`, taken whole), which larpcity
  credits to Darner 710852a, based on ReVIctory 74ff043;
- `LARP_TEXTURE_AT_CACHE` (`crates/larp-gpu/src/resource.rs` `texture_at`; keyed here by the description as asked).

From larpcity/larp v1.3.0 (github.com/larpcity/larp, release of 2026-12-09, and main to 2fb7dd361; GPL-3.0-or-later;
branch `port/larpcity-130`, for 1.3), read from its source and ported by hand, adapted where larp-dilih differs:
- #3951 by aptenstudio (Dr.Jumbled): `LARP_DSTORAGE_READERS` (`crates/larp-hle/src/modules/dstorage/readers.rs`, the
  reopened handles and the drive's seek-penalty query, behind a switch here; its tests adapted);
- #432 by Bruno Magalhães (co-author Pavan Rikhi), its last part: `LARP_UNSPILL_FALLBACK`
  (`crates/larp-shader/src/ir.rs` `unspill`, its two tests in `ir/tests.rs`); the rest of #432 was here already
  (VIctory 077f9da);
- #2282: `LARP_RT_INDEX_ALL_BLOCKS` (`crates/larp-gpu/src/bvh.rs` `packed_indices`);
- #3033 by egemego: `FenceRef` (`crates/larp-gpu/src/fence.rs`; `queue.rs` `Held`, `host.rs` `Late::Signal`);
- #3844 (via #4031; adeaab5, fe21e45): `names_the_same`, `sized_for` (`crates/larp-gpu/src/draw.rs`);
- #3546 (fab4a9d): `vertices_fit` (`draw.rs`);
- #3196 by staticman256 (from ReVIctory c8e29fa): `sampler_in_views` (`crates/larp-gpu/src/descriptor/host.rs`);
- #2389: the sync scope rules in `crates/larp-gpu/src/barriers.rs` `side`.

From larpcity/larp's AMD builds (github.com/larpcity/larp, `release/amd-v1.2.4`, GPL-3.0-or-later; branch
`fix/amd-no-live-quads`, for 1.3): `LARP_NO_LIVE_QUADS` and its default for AMD cards under Windows, larpcity/larp
PRs #353 and #430 (`crates/larp-shader/src/emit/mod.rs` `NoLiveQuads`, the effective value in
`crates/larp-gpu/src/shader_cache.rs`'s key, the start line in `vendor.rs`). Found missing here, and ported in a patch
that fixed the crash on an RX 7800 XT, by jacklmfa0 (#286 on RicerBoy/DropItLikeItsHot).

From Nipeno's pull request #289 on the public repository (RicerBoy/DropItLikeItsHot, "Write the fed graphics heap in
place", on 1.2.4.2, head f65b93bdc, GPL-3.0; branch `port/pr289`, for 1.3), read from its commits and ported by hand,
every new switch off by default; README "PR #289 ports" lists them. By Nipeno: the fed heap written in place and its
marks rule (`LARP_HEAP_DIRECT`; `crates/larp-gpu/src/heapfeed/direct.rs`, `heapfeed.rs` `put_direct`,
`host/buffers.rs` `uav_buffer_in_mapped_heap`, `shadow.rs` `fed_copy`), the announcements-in-the-air measurement
(`heapfeed/air.rs`) and the card check, buffer objects written in place (`LARP_OBJECT_DIRECT`;
`shadow/objdirect.rs`), the settings-reader fixes (`LARP_UPSCALER=0`, `LARP_CAPTURE_RUN`), the card marks
(`LARP_CARD_SPLIT`, the title's non-draw work, a list close), `stall::lock`, the list reset zones, the per-draw
counters made cheap, `LARP_CPU_SAMPLE_START` and the input scripts' `warm+` times. Ours: the marks numbered by the
host submission's cut (for 1.3's submit-ahead) with the cut waiting for the bytes of writes decided before it, a
copy's mark pending until a take records its submission (the PR's `started + 1` could read as landed too early), the
`LARP_CARD_MAP` check, the objects' marks in a box of their own, and the tests of the rule.

From sozialamt's pull request #272 on the public repository (RicerBoy/DropItLikeItsHot, "perf 1.2.4.2", GPL-3.0-or-later;
branch `port/pr272`, for 1.3), read from its commits and ported by hand, every switch off by default; README "PR #272
ports" lists them. By sozialamt: the exact DXIL folds and lowering (`LARP_DXIL_EXACT`, `crates/larp-shader/src/emit/
bitcode/opt.rs`, `lower.rs`), the ray-tracing build stats, top batch and barrier trims (`crates/larp-gpu/src/rtbuilds.rs`,
`rt.rs`), `LARP_BARRIER_SUBSUME` (`barriers.rs`), `LARP_SUBMIT_TRIMS` (`host/trims.rs`, `staging.rs`, the retirements),
`LARP_COPY_PARALLEL` (`host/copyrec.rs`), `LARP_DRAW_DEDUP`'s refresh cache (`draw.rs`), `LARP_BIG_CARD_COPIES`,
the pipeline tiers (in 1.3 as PR #261's `LARP_DEFER_UNUSED_COMPUTE`) and `LARP_PSO_CSV` (`pipeline/make.rs`, `apps/larp/src/translate.rs`), and the paired bench
(`scripts/bench-ab.ps1`, `bench-read.ps1`, PowerShell here). The community work it carried, each named in its commit:
- eyyun: #1477 and its saturation fix (`LARP_INDIRECT_CLAMP_FAST`, `indirect.rs`); #1450 (residency priorities) was here
  already (`LARP_RESIDENCY_PRIORITY`); #1526 and #1566 (seqlocks in `regions.rs`, `finals.rs`) are not ported (the
  heap-range checks are lock-free here already with `LARP_HEAP_RANGES_LOCKFREE`); #1602 (heap-feed copies joined) was
  here already as `LARP_HEAPFEED_COALESCE`;
- Logan: #1230 (`LARP_OPT_SKIP_UNTOUCHED_LISTS`, `host.rs`, `query.rs`, `list.rs`, `barriers.rs`);
- vanya890: #2378 (`LARP_UNMAP_AFTER_COPIES`, `host.rs` `tiles_send`); #2389 was here already;
- RussianSanta12: #1952 (`crates/larp-hle/src/modules/files.rs`: the path fixes, `LARP_FILES_FAST_DRIVES`);
- RedactedMule / Bad3r: #1836 (`draw.rs` `forget_heap`, `memory.rs`, `descriptor.rs`);
- HyDRAdmt: #1735 (`descriptor/host.rs` `give_back`);
- SnakeD / staticman256: #3196, here already (`sampler_in_views`);
- Pavan Rikhi: #2537 (`copystat.rs` `realloc`);
- egemego: #3033, here already (`FenceRef`);
- GIMZZY: the exact `f16_short` path (with `LARP_DXIL_EXACT` and `LARP_F16_NATIVE`);
- gamingwithhomie/larp: #1065 (root constants by changed words, `LARP_DRAW_DEDUP`), #1824 (`LARP_DSP_REAL_FFT`,
  `crates/larp-hle/src/modules/dsp.rs`); #1537 (buffer-object bounds) not ported;
- larpcity/larp: #1557 (draw state set once, `LARP_DRAW_DEDUP`; the List7 calls), #1161 (`LARP_EARLY_COPY_SIGNAL`),
  #1716 (macro-tile detile, `LARP_DETILE_LUT`, `crates/larp-formats/src/texture.rs`); #484 (`LARP_HOST_FLOAT`) not
  ported (the PR withdrew it).

From larpcity/larp's open pull requests (github.com/larpcity/larp, GPL-3.0-or-later; branch
`port/upstream-prs-124`, for 1.2.4): read from each PR's diff and ported by hand, one commit per PR naming it and
its author:
- #2120 by scratchyone: `LARP_VRS` (`crates/larp-gpu/src/vrs.rs` and its list slots).
- #2112 by scratchyone: `LARP_BATCH_TRANSITIONS` (`crates/larp-gpu/src/barriers.rs` `title_transitions`).
- #1925 by MoonYueya (after #481 by ZerefDragnee1l): `LARP_WARM_ROOT_SKIP` (`pipeline/blobs.rs`
  `pass_over_if_on_disk`, `pipeline/host.rs` `serialize_root_signature`).
- #2133 by amazedturnip: checked arithmetic in `apps/larp/src/agility.rs` `exported_sdk_version` (and its tests).
- #2161 by amazedturnip: `crates/larp-pipeline/src/cache.rs` `create_tmp`.
- #2096 by egemego: `LARP_W32_DST_READS` (`crates/larp-shader/src/emit/lower.rs` `lane_uniform_with`, the DPP
  write masks; switch in `emit/levers.rs`).
- #2095 by egemego (in part): `LARP_ISA_EXACT` (`crates/larp-shader/src/emit/lower.rs` `src_bits`, the
  `v_mov_b32`/`v_cndmask_b32` and `v_cvt_rpi_i32_f32` paths; switch in `emit/levers.rs`).
- #2073 by RussianSanta12 (after #1017 by Doffi4), in part: `LARP_TEX_BLOCK_MB` (`crates/larp-gpu/src/texheap.rs`
  `block_for`), `LARP_ALIAS_RESIDENCY` (`poolheap.rs` `high_residency`).
- #2136 by 4ledmt and #1122 (merged upstream) by skid: `LARP_STREAM_AUTO` (`crates/larp-gpu/src/pager.rs`
  `auto_stream_budget`, `card_memory`).
- #2004 by egemego: `LARP_RT_SANITIZE` (`crates/larp-gpu/src/rt.rs` `DECODE`/`POSITIONS` guards, `decode_limit`).
- #2010 by egemego, in part: self-copy and zero-flag depth clear guards, `resolve_range_fits`
  (`crates/larp-gpu/src/list.rs`).
- #2035 by egemego: `crates/larp-hle/src/modules/lifecycle.rs` `close_request`.
- #2111 by scratchyone: `LARP_DLSS_CROP_PADDING` (`crates/larp-gpu/src/dlss.rs` `crop_grid_padding`).
- #1774 by AntoanBG3: `crates/larp-gpu/src/copyback/readbacks.rs` `compare_seqlocked`, `begin_land`/`finish_land`/
  `finish_upload` (and its tests).
- #553 by dot-mike: `LARP_TINT_FIX` (`apps/larp/src/tintfix.rs`; its empty-slot test made exact with `vpabsb`).
- #2811 by cafeoh, tests by PoPoGH (#3112): the host's zero added to every user-data row of graphics stages on NVIDIA
  (`crates/larp-shader/src/emit/shader.rs` `USER_ZERO`, `lower.rs` `user_at`, tests in `emit/user_zero_tests.rs`;
  branch `fix/nvidia-user-data`). Adapted: the vendor from `set_host_vendor`, `LARP_NV_USER_ZERO=0` added.
- #3096 by eipastel (head c45ddd142, for 1.3, branch `fix/local-shadows-236`): `LARP_SHADOW_ATLAS_LAYOUT` (the
  ray-traced local shadows' atlas as `value << 2 | class`): the four code rules of the two translated writers
  (`crates/larp-shader/src/emit/by_hash/shadow_atlas.rs`, words and reasoning theirs), the layout change of the seven
  replacements (made locally as `<hash>.compute.atlas.hlsl`, not in the repository) and its test
  (`crates/larp-shader/tests/shadow_atlas.rs`, adapted). The switch, the `.atlas` variants' loading
  (`crates/larp-gpu/src/shader_replace.rs`, `apps/larp/build.rs`) and the 6-bit clamp of the denoisers are ours.
- #3092 by muffincobra (head 852b90639, for 1.3, branch `port/perfstack`): `LARP_TEX_EARLY`, mip handles' textures
  made early on one thread with count and byte caps (`crates/larp-gpu/src/texearly.rs`: `Ahead`, `Early`,
  `Undrained`, `EarlyTrack` and their tests; `crates/larp-gpu/src/texevents.rs` `Hosted::make_texture`,
  `make_early`, `bytes_estimate`). Adapted: behind a switch, in a file of its own, taking the place of
  `LARP_TEX_AHEAD` when both are on.
- #2910 by Jordanmuss99 (head 9bd4f5754, for 1.3): `LARP_ANISO_16` (`crates/larp-gpu/src/aniso16.rs`, the 16x
  static sampler places `TITLE_ANISO16` and `seeded_at` in `crates/larp-gpu/src/pipeline/samplers.rs`). Adapted: the
  switch read by `larp_core::switch`, the promotion in a file of its own.
- #3895 by Akspro2006 (head 8c7ab4e2d, for 1.3): `category_budget` and its test (`crates/larp-gpu/src/pager.rs`).


For 1.2.4 (branch `next/1.2.4`):
- sov87 (PR #209, github.com/sov87/larp-weather-fix): the dynamic weather and season fixes, `LARP_WEATHER_FIX`
  (`apps/larp/src/weather.rs`, `crates/larp-game/src/hooks.rs`).
- Bad3r/larp (branch `linux-support`), commit 631cbf0f1 (from larp-linux 9a1a24e): the back-buffer pool size and the
  removed unused-space break (`apps/larp/src/hooks.rs`, `crates/larp-game/src/hooks.rs` `backbuffer_pool`).

Quality-of-life ports for 1.2.4 (branch `feat/qol-124`), each GPL-3.0-or-later like larp:
- larpcity/larp #1010 by Geckomacabre (head c7b36fd18): photo mode's photos saved (`crates/larp-hle/src/modules/display.rs`
  `take_screenshot`, `crates/larp-gpu/src/capture.rs` `photo`). Adapted: the folder lookup lives in `capture.rs`; a
  photo reads the read-back buffer only to the last row's texels, as saved frames do here.
- larpcity/larp #1871 by reqlay (head 35c5dee85): first-person field of view (`crates/larp-hle/src/firstperson.rs`
  `install_fov`, `crates/larp-game/src/hooks.rs` `FirstPerson::finalize`). Adapted: one value, no vehicle row; the
  option is `Target::Extra(Extra::FirstPersonFov)`.
- larpcity/larp #613 by muhammed-aksoy (head 2f72d3bad): Exit Game (`crates/larp-hle/src/exitgame.rs`, the call in
  `crates/larp-hle/src/modules/dstorage.rs` `unpack`). Adapted: off by default behind `exit_game`, the build hash
  checked, the binding patched only once the slot is ours.
- larpcity/larp #1889 by Anon0ne (head f42c0ba95): stuck mouse buttons let go
  (`crates/larp-hle/src/modules/gameinput/mouse.rs` `release_buttons_let_go`).
- larpcity/larp #1890 by Anon0ne (head 8dac5986f): the cursor clip kept
  (`crates/larp-hle/src/modules/gameinput/mouse.rs` `keep_clipped`). Adapted to this tree's client-area clip.
- larpcity/larp #1538 by vanya890: the cursor hidden in pad-only mode
  (`crates/larp-hle/src/modules/gameinput/mouse.rs` `should_hide_pad_cursor`).
- hawttawtyprincess's larp fork, commits 930b8f00c and e286b5dad (launcher 1.0.6/1.0.7): the idea of checking the game
  folder when it is picked (`launcher/Launcher.cs` `Settings.MissingGameFiles`); written anew for this launcher.
- Bad3r/larp (branch `linux-support`), commit 57242d189 (from larp-linux 8c32f20): `LARP_OWNED_DURABLES`, falling back
  to `LARP_OWNED` and `VICTORY_OWNED_DURABLES`, invalid ids logged and skipped (`crates/larp-hle/src/modules/xstore.rs`
  `owned_source`, `parse_owned`). Adapted: ids must be 12 letters and digits; settings.ini's `owned_addons` last; the
  asked-ids line and the launcher row and F10 About row are ours.
- The default keyboard layout is the owner's own keymap (`crates/larp-hle/src/modules/gameinput/keymap.txt`, from
  another larp build's key mapper, preset 6). The aircraft test (`crates/larp-hle/src/vehicle.rs` `is_aircraft`) and
  the flying and vehicle keys' pad inputs follow larp-frontier v2026.12.07.RC1 (`vehicle.rs`, `mnk.rs` `seat_pad`;
  GPL-3.0-or-later, from gamingwithhomie/larp and Darner by TrustNo1).

Keyboard and mouse in 1.2.4 (branch `feat/kbm`):
- Night6767/native-truekeys (github.com/Night6767/native-truekeys, MIT, (c) 2026 the truekeys contributors: Night6767,
  on FiveNine's truekeys): the native keyboard and mouse engine (`Night6767/src/native_input.rs` as
  `crates/larp-hle/src/native_input.rs`, kept as written with only its glue changed; `Night6767/src/native.rs` as
  `crates/larp-hle/src/native.rs`), the action names and layout of its `native-bindings.ini` (larp's bindings made
  from controls.ini, `binds.rs` `NATIVE`), its in-play finding that headlights are B tapped, and FiveNine's
  extended-key scan codes from its larp patch (`gameinput.rs` `extended_scan`). Its licence text ships in
  the package's `licenses/native-truekeys` (from `crates/larp-hle/native-truekeys-LICENSE.txt`). Its map mouse, menu hover and key-cap images are not taken (larp has its own).
- The pad inputs of the game's actions (holster, objective, detonate, radio and vehicle menu, headlights, duck,
  switch shoulder, scope zoom, the weapon wheel's item steps, the parachute) checked against ShirkNeko1/larp's
  `keymap_default.tsv` (GPL-3.0, with SnakeD, shirkneko, Nicolas Ferreira), larp-frontier's README (cuddlyblanket),
  larpcity's controls (Kadir Ates, #1207 and #1458) and modeape's `LARP_SCROLL_SCOPE_ZOOM` (larp-hybrid, c49199c16).
- The bicycle's vehicle type (8) from the type list of Darner's mousehook by Elijah Rosen (SandBar-developer/
  VIctory-SandBar 2f0b541b5, GPL-3.0).

From cuddlyblanket/larp-frontier (github.com/cuddlyblanket/larp-frontier, GPL-3.0-or-later), for 1.2.4 (branch
`port/frontier`), each ported by hand:
- dddba1532: `LARP_UPSCALER_SCALE` by a mode's name (`crates/larp-hle/src/settings.rs` `choice_named`).
- 9f414d87d, in part: short key taps kept until read (`crates/larp-hle/src/modules/gameinput/taps.rs`), itself from
  gamingwithhomie's larp 1.1.8 (`gameinput/taps.rs`, GPL-3.0).
- 9f414d87d, in part: the cursor hidden while a pad plays (`crates/larp-hle/src/modules/gameinput/padcursor.rs`), from
  CNF's larp 2026-12-06e; here off by default, a settings.ini / F10 option.
- 7cf416bd8: button prompts by the input used last (`crates/larp-game/src/prompts/hook.rs` `Mode::Auto`,
  `larp-core` `pad::note_input`, `larp-hle` `mouselook::moved_lately`); here `button_prompts = auto` (1.3 RC4).
  With 4b46e2e40's rising-edge stick rule (DelusionFix 1.6.0, DelusionalWizard).
- c1a7ca039: the monitor choice (`crates/larp-gpu/src/monitor.rs`, the window's place in `host.rs` `make_window`);
  here a settings.ini / F10 option, the frame cap's use of it left out.
- 2ceb1584b, ba376285f, in part: the RTX 40 multi frame generation unlock (`crates/larp-gpu/src/mfg_unlock.rs`, CNF's
  larp 2026-12-07, after dashdogy/MFG-Unlocker, MIT: its `ngx_mfg_gate.h` branch and `patcher.cpp` maximum); here off by
  default, a settings.ini / F10 option, also on the Skodar path, and left to the MFG Unlocker mod where that is loaded.
- e3236731d, in part: DLSS features of destroyed contexts reused (`crates/larp-gpu/src/dlss.rs` `SPARE`, `spare_fits`);
  here behind `LARP_DLSS_REUSE=1`, the first frame on a reused feature reset.
- 70710131f, 9eda4bcbe, 3e28436d7, b5214a66d: the frame cap and smooth pacing (`crates/larp-gpu/src/framecap.rs`); here
  both off by default, settings.ini / F10 options, the presents always paced (no Reflex limit), the auto cap on the
  monitor of `monitor` (c1a7ca039).
- a2dc2ee10, 4b46e2e40, in part: the HDR tone mapping before the HUD (`crates/larp-gpu/src/tonemap.rs`; the layer's
  constants in `shader_replace.rs`, `pipeline/host.rs`, `draw.rs`; `.hdr` names in `apps/larp/build.rs`), itself after
  sov87/hdr-larp (GPL-3.0-or-later: its PS_Composite tone mapper, grading and PQ shoulder bypass, the shaders kept
  locally, not here) and RenoDX by clshortfuse (MIT: RenoDRT and the grading's conventions); here off by default, read
  from a folder of its own (`replace-hdr`).
- The dark title bar (`crates/larp-hle/src/modules/theme.rs`, as frontier carries it from Darner's `theme.rs`, GPL-3.0-or-later).
- For 1.3 (branch `fix/fg-cap-fixes`), from cuddlyblanket's write-up of frontier's frame generation and frame-rate cap
  fixes: 6a4495c, frame-rate caps above 60 reaching the frame clock (`crates/larp-gpu/src/frame.rs` `ask_frame_rate`,
  the 30-300 `frame_rate` choices); f25442f, the settings file's cap winning over `LARP_FRAME_RATE`
  (`crates/larp-hle/src/settings.rs` `load`); fe826c2, sync interval 1 at default with variable refresh
  (`crates/larp-gpu/src/host.rs` `variable_refresh`, `LARP_NO_TEARING`); and the write-up's item 9, the swap chain's
  resize keeping its buffer count and `LARP_SWAP_BUFFERS` (from larp-amd 4.6.1; `dlssfg.rs` `at_least_buffers`).
- RC1's PS5 controller work, as frontier carries it from larp 1.2.0 (by way of CNF's larp 2026-12-07; first written for
  lobomfz/VIctory-xmem PR #273, GPL-3.0-or-later): the title's trigger effects decoded and encoded for the DualSense
  (`crates/larp-hle/src/modules/gameinput/ps5_trigger.rs`, taken whole), its light bar target and the per-target
  decoding in `playstation.rs` `capture`, the #875 rule against a trigger left at resistance 1, the USB haptics
  (`gameinput/haptics.rs`; here off by default, a settings.ini / F10 option), the R2 vehicle notch
  (`crates/larp-loader/src/vehicle_notch.rs`) and the PS5 rumble curve (`crates/larp-loader/src/ps5_rumble.rs`),
  taken whole, and the release of the triggers on exit (`gameinput.rs` `shutdown`, the console handler). Sending the
  effects through SDL3, the release on focus loss, the trigger strength and `larp pads` are ours.
- The memory speed check of `advisor.rs` (`apps/larp/src/advisor.rs`, its SMBIOS parser and tests).
- `larp zip-logs` (`apps/larp/src/ziplogs.rs`: its zip writer, text decoding and tests; the folders and a redaction in
  any case ours).
- b99a4868a, in part: key-cap prompts from `bindings.ini` (`crates/larp-hle/src/modules/gameinput/mnk.rs` `prompt_keys`).
- bdbfdeb50, in part: the ray-tracing positions pass's transform read once a thread, the structures' map behind a
  read-write lock, the empty structure's and the counts' addresses kept (`crates/larp-gpu/src/rt.rs`, CNF's larp
  2026-12-07).
- bdbfdeb50, in part: `LARP_RT_NARROW_BARRIERS` (`crates/larp-gpu/src/rt.rs` `uav_barrier_for`), here off by default.
- 327d704 (the memory write-up's `cardmem.rs`): the video memory limit (`vram_limit`, `ask_percent`), by cuddlyblanket;
  here one place makes the budget the lowest of the system's, `--card-budget`, the limit and the memory watch's hold
  (`cardmem::bound`).
- 327d704 (the write-up's `kept_texture_cap.rs`): the kept-texture cap on cards of 12 GB or less, on by default, by
  cuddlyblanket after DelusionFix 1.6.0's cap (DelusionalWizard, community larp 1.2); merged with our `LARP_KEPT_MAX_MB`.
- For 1.3 (branch `port/frontier-exp2`), from v2026.12.08-exp1 and -exp2 (tag v2026.12.08-exp2, 4c263b0), each
  ported by hand: `LARP_HAIR_SHADOWS` (`crates/larp-shader/src/emit/by_hash.rs` `HAIR_SHADOWS`, a cache-key tag of
  its own here); the reciprocal rounded where a rounding reads it (`crates/larp-shader/src/emit/lower/rcp.rs`, its
  tests taken whole; LarpCity #3251), here with `LARP_RCP_ROUNDED=0`; `LARP_LEGACY_MUL=fast` (`emit/levers.rs`,
  after Darner #304, TrustNo1, GPL-3.0); software ray tracing, opt-in (`emit/sites.rs`
  `host_ray_queries`, `LARP_SOFTWARE_RT=1`, logged from `crates/larp-gpu/src/hostcaps.rs`; after
  gleb4456's LARP-no-rtx-fix, no code taken); and from larp-amd 4.6.1 (iceboerg00, GPL-3.0-or-later) as frontier
  carries it: the tile mappings behind the copy queue and the span checks (`crates/larp-gpu/src/sparse.rs`,
  `LARP_TILES_AFTER_COPIES`), the driver compiler guard and compile log (`crates/larp-gpu/d3d12ma/seh_guard.cpp`
  taken whole, `src/pipeline/blobs/guard.rs`; here `LARP_COMPILER_GUARD` on by default on AMD and Intel cards, off on NVIDIA),
  `LARP_DSTORAGE_FILE_READS` (`crates/larp-hle/src/modules/dstorage/reads.rs`). From LarpCity 1.2.6-rc.1
  (larpcity/larp, GPL-3.0-or-later) as frontier carries it: the owned copies' shared heaps
  (`crates/larp-gpu/src/ownedslab.rs`, taken whole with its tests; here `LARP_OWNED_SLABS=1`, off by default),
  the shader-cache publish race (`crates/larp-pipeline/src/cache.rs`, #2219), the `LARP_STACKS` clamp
  (`crates/larp-loader/src/stacks.rs`, #3250) and the other replacement folders named (`shader_replace.rs`, #2918).
- For 1.3 (branch `port/frontier-rc7`), from v2026.12.09.RC7 (tag v2026.12.09.RC7, 2c32b54; its fixes in 78119f6,
  "2026.12.09 RC1"), each read from the diff and ported by hand, off by default: the PQ output's rebuilt hash
  `76cf21306691cd0c` and its finding that hdr-larp's shoulder bypass (sov87, GPL-3.0-or-later) never loaded under
  it (`crates/larp-gpu/src/shader_replace.rs` `REBUILT_PQ_OUTPUT`, `LARP_HDR_PQ_REBUILD`; the shader a copy of our
  local `6c948c6e56430fb7.pixel.hdr.hlsl`, kept locally as the others); the HUD mask's Auto, off under FSR frame
  generation (`crates/larp-gpu/src/hudless.rs` `wanted`, `LARP_FG_HUDLESS=auto`; here it follows the generator
  running, not the one chosen at the start); and the Ray Reconstruction retry's log line (`crates/larp-gpu/src/dlss.rs`
  `resetting`, `create_context`, under `LARP_RR_FIXES=reset`). Its other fixes of that list were here already or do
  not apply: the Ultra row's NaN guard and the three Ray Reconstruction fixes came with PR #248 from the same source
  (`LARP_RT_Q3_NAN_GUARD`, `LARP_RR_FIXES`; global illumination Ultra is held at High, so players never reach the
  Ultra row); the local shadows' boot guard (lamp shadows are Medium at least from the first settings apply, never
  off at boot); and the frame-rate-60 file (the launcher writes `frame_rate` at every Play, 60 by default, and
  `launch.ps1` gives `LARP_FRAME_RATE=60` while the file says default).

GPU fixes for 1.3 (branch `fix/gpu-125`), read from each change's diff and ported by hand, one commit each:
- larpcity/larp #1818 by setsumi-vrc (head 891281889, GPL-3.0-or-later; from victory-7900xtx 0c155d3): the 1x1
  mid-grey stand-in for plain 2D texture views that wait for an upload or are unmade (`crates/larp-gpu/src/host/neutral.rs`,
  `crates/larp-gpu/src/descriptor/host.rs` `neutral_for`), instead of null views that read
  as green.
- larpcity/larp #2259 by laranjeirajulianoo (head 8f4524d6c, GPL-3.0-or-later): the copy-source barrier around a
  readback item's copy (`crates/larp-gpu/src/list.rs` `copy_into_block`, `barriers.rs` `resolve_subresource_layout`,
  `host.rs` `layout_of_now`, `resource.rs` `layout_of`).
- funkyraptorzz/funk-larp 13fdf3c31 by finn (github.com/funkyraptorzz/funk-larp, GPL-3.0), that change alone: the full
  UAV barrier before the ray-tracing instance-table pass (`crates/larp-gpu/src/rt.rs` `record_jobs`) with
  `LARP_RT_NARROW_BARRIERS=1`.
For 1.3 (branch `perf/cpu-ports`), each ported by hand:
- DelusionalWizard/DelusionFix (GPL-3.0-or-later, by DelusionalWizard; both after Thanos-Larp 5.5.1's `regions.rs`):
  470320b4d, owned-memory checks without a lock and its randomized test (`crates/larp-gpu/src/regions.rs`
  `OwnedTable`, `OwnedFast`; here `LARP_OWNED_LOCKFREE=1`, off by default); 72d090b27, the heap ranges in an add-only
  set (`regions.rs` `RangeSet`; here `LARP_HEAP_RANGES_LOCKFREE=1`, off by default).
- GIMZZY's guide fixes (2026-12-07, GPL-3.0-or-later): the kept-view sweep over a list (`crates/larp-gpu/src/descriptor/
  stage.rs` `LISTED`; here `LARP_KEPT_LIST_SWEEP=1`, off by default), the packed index header read once and the
  records' buffer reused (`bvh.rs`), the reused `viewed` list (`draw.rs`).
- cuddlyblanket/larp-frontier v2026.12.07.RC1 (GPL-3.0-or-later, by its authors): the hitch log (`crates/larp-gpu/src/
  hitch.rs` and its notes in `pipeline/make.rs`, `dlss.rs`, `dlssfg.rs`, `host/meter.rs`); here 50 ms by default.
  From v2026.12.07.RC6: the buffered file reads (`crates/larp-hle/src/modules/files/opens.rs`, the flag rewrite in
  `modules/files.rs`, DirectStorage's opens left as given in `modules/dstorage.rs`), which frontier took from GIMZZY
  larp V4 (GPL-3.0-or-later); here `LARP_FILES_BUFFERED=1`, off by default. The cursor clip set only when Windows
  dropped it (`crates/larp-hle/src/mouselook.rs` `set_captured`); here `LARP_CLIP_ONCE=1`, off by default.

- From gamingwithhomie/larp v1.2.0 (GPL-3.0-or-later; release 2026-12-06, `main` 05e5f00aa), one commit here per
  upstream commit, each naming it: translator fixes by owsware (R32_UINT shadow and raster classifier tables,
  1903165d2, ca5137864, b7a19c6c7, eae4837ec), c4k3ss (CS_ShadowRenderTiledMiscCB as lane pairs, a813d7904; not kept in 1.3, the stripped form stays),
  viceframe (textureLoad.i32 for integer views, permlane/bitwise typing, 0a53b798e, 8f45a5cdb), Kal0s-design
  (descriptor joins after a per-lane skip, heap-picked buffer atomics, 0d2f75b8c, 214411c55, 0eeeb0867,
  431c053b4, 4e4e0051e), Arno (structure mark for light-record heap slots, d6fd4bfcd, layer half), Logan
  (RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES, 7e0a7f086); bit-exact faster translation by SteamEngineAmur (5ed69ae7a,
  17f7c2f20, 5da094267, 2c7209f45, 841b6702d) and ExzoTikStyle (`emit/lower/perm.rs`, efc9db1f5, b4c4d5921);
  ZOT (swap chain remade for a destroyed window, 95df3387d: here DelusionFix's, already in, is kept and only
  its clearing of the shown window is taken), smacket (queue suspend/resume, e428eb9bd),
  notaxeltv (DualSense trigger release, 0152f1528), Bud-Open (`LARP_TEXTURE_AT_CACHE`, 1b3a83d58;
  `LARP_COPY_MEMO`, 8ea289721), Kal0s-design (switches read trimmed, 39f2d1ae7, 4078af669, 56aa6ab56).
  `emit/lower/valu.rs` is lower.rs's vector ALU part moved out unchanged (ours), for the file size limit.
- From gamingwithhomie/larp v1.1.10 (GPL-3.0), for 1.3 (branch `fix/purple-fringe`): a placed view's slot made
  again at the title's create (a398502ab, #939, by Morphberry), here with `LARP_PLACED_REMAKE=0`.

From cuddlyblanket/larp-frontier v2026.12.07.RC1 (the release's source, GPL-3.0-or-later), for 1.3 (branch
`port/remaining-125`), each ported by hand and off by default here:
- `LARP_VIEW_SHAPES` (`crates/larp-gpu/src/descriptor/setnames.rs`, taken nearly whole, and its hooks in
  `descriptor.rs` and `descriptor/stage.rs` `per_frame`), which frontier ports from cnf-extras by MackarelGhost
  (`public-package-7dec`, GPL-3.0-or-later); `LARP_OWNERLESS_VIEWS` (`descriptor.rs` `entry_kept`,
  `free_ownerless`), frontier's.
- `LARP_BLOB_QUEUE_MB` (`crates/larp-gpu/src/pipeline/blobs.rs` `writer_cap`, `reserve_bytes`), `LARP_UPLOAD_TRIM`
  (`crates/larp-gpu/src/staging.rs` `trim`, `Usage`, with its test; `trim_uploads` in `shadow.rs` and `heapfeed.rs`)
  and `LARP_SNAPSHOT_POOL_CAP` (`shadow.rs` `give_back`, `trim_pool`): as frontier carries them from DelusionFix
  1.4.0 and 1.5.2 (DelusionalWizard, GPL-3.0-or-later), via CNF's larp 2026-12-07.
- `LARP_DYNAMIC_DEPTH_BIAS` (`crates/larp-gpu/src/pipeline/host.rs` `host_raster`, `shadow_pipeline`; `host.rs`
  `enhanced_barriers`, `HostList::list9`; `draw.rs`, the bias set at every draw as frontier fixed it): DelusionFix's,
  via CNF's larp 2026-12-07 and frontier.

From funkyraptorzz/funk-larp (github.com/funkyraptorzz/funk-larp, GPL-3.0-or-later), by finn, for 1.3 (branch
`port/remaining-125`), off by default here: the copy queue's early kick, uploads on the graphics queue and the
high-priority copy queue (`LARP_EARLY_COPY_KICK`, `LARP_DIRECT_COPY_KB`, `LARP_COPY_QUEUE_HIGH_PRIO`;
`crates/larp-gpu/src/host/copykick.rs`, `small_and_heap_send` and `copies_send` in `host.rs`, `perf_flags.rs`), its
13fdf3c, made opt-in in its ae1b13f, fitted to larp-dilih's copy path; the frame clock held to the frame-rate cap
(`LARP_RATE_FLOOR`; `crates/larp-gpu/src/frame.rs`, the apply hook in `crates/larp-hle/src/settings.rs`), its c705f19.

From GIMZZY's guide fixes patch (2026-12-07, GPL-3.0-or-later, made on GIMZZY's larp fork), for 1.3 (branch
`port/remaining-125`), fitted to larp-dilih and off by default here: `LARP_KEPT_BY_HEAP` and `LARP_TEXHEAP_PACK` (the per-heap byte count
and best fit in `crates/larp-gpu/d3d12ma/shim.cpp`, `texheap.rs` `heap_of`/`heap_used`, `mips.rs` `heap_plan`),
`LARP_HEAPFEED_UNLOCKED` (`heapfeed.rs`) and `LARP_GLOBAL_TABLE_LOCKS` (`apps/larp/src/hooks.rs`; the lock-ordering
rule is ours).

From NoneNameDev/SomeRandomGame (github.com/NoneNameDev/SomeRandomGame, GPL-3.0-or-later; `LICENSE` there is the GPL
v3 text, its README says "or later"; by Nikz, a fork of larp with a launcher), reviewed at fe70f62 for 1.3 (branch
`port/srg`), fitted to larp-dilih: the fed graphics heap's lead lines for typed views in its first lines
(`LARP_FED_LEAD`, on; `crates/larp-gpu/src/fedlead.rs`, `shadow.rs` `on_element`/`fed_copy`, `Host::uav_buffer_in_heap`),
and off by default: the base and interface planes in one draw (`LARP_FUSED_COMPOSITE`; `planes.rs` `fused`), the
declared ranges by map (`LARP_SUBMIT_LEAN`; `crates/larp-gpu/src/host/lean.rs`), adjacent fed heap uploads in one copy
(`LARP_HEAPFEED_COALESCE`; `heapfeed.rs` `Feed::queue`, `staging.rs` `try_extend`), unchanged picked slots left in place
(`LARP_PICKS_SAME`; `draw.rs` `Picked::same`), the 75/25 frame generation interval and the sleep-then-spin waits
(`LARP_FG_PACE_SMOOTH`, `LARP_PRECISE_WAIT`; `dlssfg.rs`, `frame.rs`, `perf_flags.rs`), the sweep behind flights
(`LARP_SWEEP_BEHIND`; its 8dbf8b5), the relay and pacer threads above normal (`LARP_RELAY_PRIORITY`; its c96c663), staged
view slots back after the running submissions (`LARP_STAGED_FENCE`; `descriptor/stage.rs`); and, always on, no vector
per list for the submission's backs and writes and no move of the retired list when nothing finished (`host.rs`). Reviewed
again for 1.3 (branch `perf/srg2`), on by default: a finer texture level shown only once its copy ran on the card
(`LARP_LEVELS_AFTER_COPY`; its 82d9a95, `texevents.rs` `publish`/`published`), the water reflections' temporal
resolve skipped (`LARP_SKIP_WATER_RESOLVE`; 82d9a95, `pipeline.rs`), the DirectStorage workers at normal priority
(`LARP_DSTORAGE_PRIORITY`; its c7b0920, `dstorage.rs`); and from its RTX 3060 profile the idea of DLSS's CNN preset
on RTX 20/30 cards (`dlss.rs` `presets`); and, off by default, the loop-invariant code motion and the further
constant identities of its f15bdec (`LARP_DXIL_OPT`; `crates/larp-shader/src/emit/bitcode/opt.rs`), there also moving
buffer reads, here arithmetic only.
per list for the submission's backs and writes and no move of the retired list when nothing finished (`host.rs`).

Picture fixes from other larp forks, for 1.3 (branch `port/forks-gfx`), each read from its source and ported
by hand, one commit each naming it:
- larpcity/larp PR #2998 by geektechniquestudios (head 1205bba, GPL-3.0-or-later): `LARP_FOG_TILE_BOUNDS`, the
  bounds check in the fog tile classifier (`crates/larp-shader/src/emit/by_hash/fog_tile_bounds.rs`,
  `fog_tile_guard.rs`: words and reasoning theirs) and its test (`crates/larp-shader/tests/fog_tile_bounds.rs`,
  taken whole). The switch is ours.
- larpcity/larp PR #3531 by BeegSchmooze (head d0bbeac), carrying #2404 and #2410 by vanya890 (GPL-3.0-or-later):
  `LARP_WATER_LDS_GUARD`, two more programs guarded as `IDLE_LDS_READS` (`by_hash.rs` `WATER_LDS_GUARDS`). The
  switch is ours.
- larpcity/larp PR #3362 by moistman7 (head 7e5a294, GPL-3.0-or-later), the patch found by SASKOMANDO in SAS CNF
  LARP LAUNCHER 1.4.2 (GPL-3.0, its `sas` branch, 3c3ed03): `LARP_TURN_LIMIT` (`crates/larp-game/src/hooks.rs`
  `Hooks::turn_limit` and its test, `apps/larp/src/hooks.rs` `turn_limit`, its call in `run.rs`), taken as it is.
- larpcity/larp PR #2978 by isitrunningonounce (commits by randomguy, head 0c7833f, GPL-3.0-or-later):
  `LARP_EXEC_LOAD_SKIPS`, wave-wide scalar-load skips (`crates/larp-shader/src/ir.rs` `without_scalar_load_skips`,
  `live_values`, the `left` end test; `emit/mod.rs` `exec_load_skips_enabled`, `terrain_producer`; `emit/lower.rs`
  the group dword; `emit/by_hash.rs` `rules_for_program`, `TEST_RULE`; tests in `emit/buffer_tests.rs`), fitted to
  larp-dilih's `strip`.
- larpcity/larp issue #3845 by garlique (the fixed source attached there, on larpcity main a832093, GPL-3.0-or-later):
  `LARP_THICK_SLABS`, thick 3D textures stored as addrlib stores them, every depth slab with the whole mip chain
  (`crates/larp-formats/src/texture.rs` `thick_slabs` and its uses in `tiled`, `offset`, `walk`; the test
  `thick_3d_slabs_repeat_the_chain_at_the_slab_stride` and its expected sizes theirs, fitted to our layout code).
  The switch is ours.
- larpcity/larp PR #2941 by BenjaminEmag (head 4200226, closed upstream because larpcity's main lacks #432, which
  larp-dilih has; GPL-3.0-or-later): `LARP_LOCAL_SHADOW_CLASSIFIER`, the whole-wave rule for
  CS_RTConstantCostShadowsTileClassificationNormalCones (`by_hash.rs` `LOCAL_SHADOW_CLASSIFIER`, its comment theirs).
- `LARP_INTERP_HIGH_HALF` on by default, as larpcity/larp PR #2095 (egemego, its `v_interp_*_f16` modifiers part),
  larpcity commit 7b6f7c77 (carried by toussoul/larp 1e3cd5ff7) and hereweareagain12345-afk/larp 5483ffcd6
  ("blocky smoke/fire/blood/car-window fix") ship the same lowering always on (all GPL-3.0-or-later).
- `LARP_TILED_SHADOWS=pairs` (`by_hash.rs` `TILED_PAIRS`, `pairs_of`): the programs and the lane-pair form of
  larpcity/larp PR #2586 by aptenstudio (head 9cf458c) and #1249 by c4k3ss, as #3121 by shapeaep and clancy-larp
  b5ee4888a by ka1qux (all GPL-3.0) also run them; the switch is ours.
- `LARP_TILED_GUARD=whole` (`crates/larp-shader/src/ir.rs` `tiled_guard_whole`, `by_hash.rs` `loops_open_of`): the
  final form of larpcity/larp PR #432 by brunofgmag (merge 2fb7dd361, GPL-3.0-or-later): every tiled shadow program keeps
  the whole stall guard (no `LOOPS_OPEN`), with its "parked pairs give codes back" (`unspill_fallback`) and its
  far early-out doc. The `LARP_TILED_SHADOWS=pairs` list moved to `by_hash/tiled_pairs.rs` and checked against
  larpcity/larp PR #2586 by aptenstudio (merge d0522978, GPL-3.0); `crates/larp-shader/tests/tiled_shadows.rs` is
  adapted from #2586's test. The switch is ours. Since 1.3-rc4 `LARP_TILED_SHADOWS` lane pairs are on by default
  (`=0` gives the stripped form), as #2586 ships them.
- larpcity/larp PR #3586 by ExzoTikStyle (head 95a6287, GPL-3.0-or-later): `LARP_RT_TMIN_CLAMP`, the clamped t min
  of ray queries (`crates/larp-shader/src/emit/rayquery.rs` `emit_ray_valid`, `emit_trace_ray_inline` and their
  tests, taken whole). The switch is ours.
- larpcity/larp #1937 by deebsy (merged after v1.2.6-rc.1, 58a733c, GPL-3.0-or-later; places and globals from
  ToLIManl/VIctory-Hydra ecbd78be7): the world LOD scale's hold (`crates/larp-hle/src/settings.rs` `lod_scale_once`,
  `lod_hold`, `lod_say`, `live`; `crates/larp-game/src/hooks.rs` `LodScale`; `apps/larp/src/hooks.rs` `lod_scale`).
  `LARP_LOD_HOLD=0` and the test are ours.

- From dsvk/bandaid (github.com/dsvk/bandaid, commit a0dd1ec, GPL-3.0-or-later; itself a modified larp carrying
  larp-dilih 1.2.3), fitted to larp-dilih, all off by default: `LARP_MESH_WARM` (`crates/larp-gpu/src/pipeline/make/meshwarm.rs`,
  its `warm_mesh`), `LARP_TEX_AHEAD` (`mips.rs` `tex_ahead`),
  `LARP_D3D12_BACKGROUND=0` (`background.rs`; bandaid after Darner's `DARNER_D3D12_BACKGROUND`), `LARP_QOS=high` (`crates/larp-hle/src/runtime.rs`),
  `LARP_ARENA_KEEP` (`pager.rs` `keep_pages`, `Kept`; the test is ours),
  `LARP_VIEW_PASS_AHEAD` (bandaid's `LARP_HEAP_AHEAD`, `heapahead.rs`: `viewpass.rs`, `draw.rs` `State::heap_pass`, `queue.rs`
  `submit_own`), `LARP_TRIM` (`heapfeed.rs` `trim`).

- From larpalpatin/LarpCeption (github.com/larpalpatin/LarpCeption, GPL-3.0; a larp fork by REA on larp v1.1.12 with
  larpcity's v1.2.0-v1.2.3 and ports from other forks), branch `port/larpception`, fitted to larp-dilih, all off by
  default: `LARP_SUBRENDER_LPT` and `LARP_LIGHTING_BOOST` (`apps/larp/src/subrender/lpt.rs`; its `lpt_*` in
  `apps/larp/src/subrender.rs`, c884a22 and 5794626, without its lighting split), `LARP_JOIN_WAKE`
  (`crates/larp-hle/src/joinwake.rs`, 274567a, which REA ported from GimzzyLarp V4; the 60 s count line is ours),
  `LARP_WRITEBACK_SKIP` (`apps/larp/src/heap_events.rs` `written_back`, c884a22), `LARP_HEAPFEED_WAIT=block`
  (`crates/larp-gpu/src/heapfeed/takewait.rs`, after c884a22's `wait_in_flight`), `LARP_VIEW_PASS_PRIORITY`
  (`viewpass.rs` `raised`, after 2a03005's pass thread), `LARP_CORES=spread`
  (`crates/larp-hle/src/modules/spreadcores.rs`, dc1fbbe) and `LARP_BCPACK_BC7=fast`
  (`crates/larp-formats/src/bcpack/bc7_fast.rs`, 9b9beb9, which REA took from larp-xmem-gfx1031). The tests are ours.
  Second batch: `LARP_FAST_HEAP_PASS` and `LARP_HEAP_HELD_SNAP` (`crates/larp-gpu/src/heappass.rs`,
  `crates/larp-gpu/src/host/heapspans.rs`; 53abddc `WatchIndex`, `spans_vec`, `refresh_heap_spans` and f4064c7
  `WatchSlots`, `HeapHeldSet`, `refresh_heap_held`, kept beside our `Picks` maps), and from REA's ports of NoxVI
  (f23fa82): `LARP_TEXHEAP_FAST` (`d3d12ma/shim.cpp` `requirements_of`, `larp_d3d12ma_texture_late`; `texheap.rs`),
  `LARP_SRV_EXACT_OFFSET` (`byteviews.rs` `srv_at_bytes`), `LARP_PLACE_ATOMIC` (`cardmem.rs` `place_counted`; an
  atomic step where LarpCeption moved the count under the look's lock), `LARP_SHADER_FLAGS_EXACT`
  (`larp-shader` `emit/shader.rs` `flags_exact`, the `rovs` use in `bitcode/opt.rs`); and `LARP_RT_NULL_GUARD`
  (`rt.rs` `null_guard`, c884a22).

For 1.3 (branch `port/rain-rt-ultra`):
- KetcappDev's Universal Rain Fix (github.com/KetcappDev/Larp-Universal-Rain-Fix, MIT; #249): the rain fix,
  `LARP_RAIN_FIX` (`apps/larp/src/weather.rs` `rain_tick`, `rain_repairs`; `crates/larp-game/src/hooks.rs`
  `Weather::rain_check`, `WeatherGlobals::weather_types_ptr`): which weather types' presets are dry, the rainy
  kinds and the base types whose presets they take, and the force-weather bytes it checks, from its
  `weather-probe.ps1` (`-Fix`). Ported by meaning into the weather fix's step (no code copied); its season and
  longer-rain options are not ported.
- sov87, PR #248 (RicerBoy/DropItLikeItsHot, on 1.2.4.2; reference github.com/sov87/larp-rt-ultra and its
  `docs/IMPLEMENTATION_GUIDE.md`): the RT quality table's addresses and values (`crates/larp-game/src/hooks.rs`
  `RtClarity`, as in the PR), the Ultra QNaN guard, GI High+ and the clarity modes' values
  (`crates/larp-hle/src/rt_clarity.rs`, after the PR's), `bvh_quality = ultra+`, the three DLSS Ray Reconstruction
  fixes (`crates/larp-gpu/src/rrfixes.rs` and their places in `dlss.rs`, `gbuffer.rs`) and the full pool's warning
  (`rt.rs`); the reason global illumination Ultra is held at High. Ours: every part off unless asked, the checks of
  each address before writing, the restore of only what was changed, `gi_high_plus` apart from the clarity mode.
  Not ported: the launcher's Ultra+ preset and rows, the Transformer preset E default (`LARP_DLSS_RR_PRESET=e`
  has it), the 2 GiB default pool, the G-buffer size guard (#214's by-size list does it), the grown guide outputs
  and the `rt_local_shadows` boot guard (lamp shadows are Medium at least, never 0 at boot).
- sov87, PR #282 (RicerBoy/DropItLikeItsHot, "rt_clarity: upgrade 1.3 PR #248 port to Ultra RT 2.0", head
  350e90bf1, GPL-3.0; reference github.com/sov87/larp-rt-ultra v2.0.0): the `sr_frame_update` and `sr_destroy`
  addresses and entries, the Ultra row's roughness, probe and tile addresses, the active GI tier and upscale switch
  (`crates/larp-game/src/hooks.rs` `RtClarity`), the v2.0 clarity values, GI High+ without the roughness cutoff,
  the full Q3 guard, the decoupled Ultra probes and the tile pointer guard (`crates/larp-hle/src/rt_clarity.rs`),
  and the Ultra-only indirect splits (`crates/larp-gpu/src/indirect.rs` `OVER_Q3`). Ours: the register-keeping
  entry thunks for its two new hooks (its forwarders took four integers and dropped float arguments), the frame's
  put-back under a lock it never waits for and only over the build's own values (one atomic access each), the
  exact-value checks of the later writes, `rr_passthrough` on the breaking list, the tile guard only with the Q3
  group verified, and the tests that nothing is placed or written with nothing asked.
- DualSense haptics over Bluetooth (`crates/larp-hle/src/modules/gameinput/bt_haptics.rs`), research only, no
  code copied; the report is written anew from its published description: egormanga (Egor Vorontsov), SAxense
  (https://apps.sdore.me/SAxense, github.com/egormanga/SAxense, MPL-2.0): report 0x32, its packets 0x11 and 0x12,
  3000 Hz signed 8-bit stereo, the CRC seeded with 0xA2, 64 bytes each 10.667 ms. awalol, DS5Dongle
  (github.com/awalol/DS5Dongle, MIT; its audio file MPL-2.0): the 0x11 packet's audio buffer length byte and the
  sequence and counter that rise each report. PadForge (hifihedgehog) notes and vlue-c's measurements there (#314):
  the buffer length's latency, the 48 default, idling after silence, writes as long as Windows' output report.
  hbashton's DS4Windows fork (GPL-3.0) docs: haptics apart from the 0x31 state report on Windows.
- DualSense on larp's own HID reader with SDL3.dll there (`LARP_DS_HID=1`, `playstation.rs` `hid_first`,
  `sdl.rs`): after larpcity/larp, which always drives a DualSense over HID (github.com/larpcity/larp,
  GPL-3.0-or-later; its DualSense work 076ed5ddd, 018661f50, 32fbe2337, bb3ce1de1 is ported from
  lobomfz/VIctory-xmem PR #273, as ours is by way of larp 1.2.0 and larp-frontier, so its output report is the one
  here). No code taken from it in this change. The motors' and haptics' flags left off with the motors still, and
  the first player's light (0x24 at byte 43, flag 0x10), as SDL3's PS5 driver sets them (libsdl-org/SDL
  `SDL_hidapi_ps5.c`, zlib), read for the comparison, no code copied.

For 1.3 (branch `port/nerr-audio`):
- Dan's Nerr fork (github.com/larp-dan/nerr-fork, commit eb8337b "fix: audio crackle when many sounds play at once",
  GPL-3.0-or-later), fitted to larp-dilih's audio and off by default: the audio decoder's worker threads
  (`LARP_APU_WORKERS`; `crates/larp-hle/src/modules/apu/workers.rs`, its batched-commands test), the DSP's convolution
  thread (`LARP_DSP_THREAD`; `crates/larp-hle/src/modules/dsp/thread.rs`), and from larp-dan's `larp-dan-src` 5842903
  and 6f43247 as Dan carries them (the pool after gamingwithhomie's larp PR #763 by DavidDsz) the XMA voice buffer
  pool and the enable rescan (`LARP_XMA_POOL`, `LARP_XMA_RESCAN`; `crates/larp-hle/src/modules/audio/pool.rs`, its
  reuse test). Ours: the switches, the unchanged paths when unset, the queue-full and threaded-reverb tests. Not
  ported: its converter rewrite without per-packet vectors, its hand-over and title-thread cadence counters (the
  minute line's gap counts here cover the latter) and mimalloc (it changed neither the crackle nor the frame times).

For 1.3 (branch `port/nerr-r5`):
- Dan's Nerr fork (github.com/larp-dan/nerr-fork, commit ec2f05e "perf: the index-picked view pass looks up the
  ranges a change meets", GPL-3.0-or-later), as carried in Nerr 4.0 r5 (a community integration of CNF's larp,
  GPL-3.0-or-later), with Nerr's refinement that names a range once when it meets several changes:
  `LARP_WATCH_INDEX`, the ordered index of the heap buffer pass's watched ranges (`crates/larp-gpu/src/draw/watches.rs`
  `Watches`, its two tests taken from there and run with the switch off and on). The switch, the unchanged path when
  it is unset and the test of changes that only touch a range are ours.
For 1.3 (branch `port/pr261`):
- sozialamt, PR #261 (RicerBoy/DropItLikeItsHot, on 1.2.4.2, commit 844a85043): the listed pipelines compiled
  compute first and largest first (`crates/larp-gpu/src/pipeline/make.rs` `listed`), one pipeline worker per logical
  processor and its measurements (`crates/larp-gpu/src/cpus.rs` `Pool::MenuPipelines`), the background tier for
  compute pipelines no run dispatched with (`make.rs` `BACKGROUND`, `background`, `background_makers`), and the
  `larp translate` CSV and processor-time lines (`apps/larp/src/translate.rs`, `LARP_PSO_CSV`). Ours: the extra
  workers only while the game is held at its menu (`active_workers`), the background tier off unless
  `LARP_DEFER_UNUSED_COMPUTE=1` (the PR had it on, `LARP_HOLD_UNUSED_COMPUTE=1` off) with its counts and drop lines,
  and `LARP_DXIL_SALT` for the PR's salted cold-compile bench (the bench's salt was not in the PR).

For 1.3 (branch `port/fork-cpu`), each behind a switch that is off by default (all GPL-3.0-or-later):
- luannzin's port-gellhorn (github.com/luannzin/port-gellhorn), 0.8.4 `44c001c58` "buffer objects send their changed
  pages" and its research entry "Buffer objects' pages read under their own lock" (as of `31e352bb6`), with the same
  idea in molodayamama's larpcity #3900 (head 6c92a28c11): the 256-bit page fingerprint and the changed pages as runs
  copied into their place (`LARP_PAGE_SENDS`; `crates/larp-gpu/src/shadow/pagesend.rs`, `shadow.rs` `page_upload`).
  Ours: the class check (only objects the CPU alone writes), whole sends when most pages changed, the arena's count
  per run, the 5 s counts and the tests.
- DriifterSelf, larpcity #2697 (head 5a96916775): the per-thread direct-mapped caches and 64 sharded maps of the
  recording threads' record cells and shadow views, and the address mix (`LARP_CELL_CACHE`;
  `apps/larp/src/subrender.rs`).
- ExzoTikStyle, larpcity #1447 (merged as 0bc14e6fd): the flight's touch made when first asked (`FlightTouch`), the
  no-flights checks (`flies_above`, `compute_lists_no_flights`) and the declared ranges gathered once by a map
  (`LARP_LAZY_TOUCH`; `crates/larp-gpu/src/host/lazytouch.rs`). Not ported: its `plan_card_order` and fused per-list loops
  (ours has the latter already).
- larping-clanker, larpcity #3740 (head 80b85a3fc6): the pipeline workers held to two in play, here a third tier of
  `active_workers` once the world is in (`LARP_PLAY_COMPILERS`; `crates/larp-gpu/src/pipeline/make.rs`).
- ninjsi, larpcity #2505 (head 4e21fb7cf0): the overlay's panels rasterized on a thread of its own, one job per place
  waiting at most, the present taking the last finished picture (`LARP_OVERLAY_THREAD`;
  `crates/larp-gpu/src/overlay/thread.rs`). Ours: the top panels too, a picture taken only for the panel shown now.
- JiaTonyL33t, larpcity #4396 (head 8afbbacdd6): a remembered writable region kept until its slot is taken, and why
  that is safe (`LARP_REGION_KEEP`; `crates/larp-loader/src/console_insn.rs`).
- callmejaf, larpcity #3135 (merged as 69cb4e3f3): live button prompts, the AVM2 bytecode writer
  (`crates/larp-formats/src/abc.rs`), the sprite copier (`gfx.rs` `Movie::with_sprite_copies`), the served icon movie
  carrying every look (`crates/larp-game/src/prompts.rs` `with_alternates`) and the hook on the UI runtime's class
  lookup (`prompts/hook.rs` `class_lookup`), with their tests (`LARP_PROMPTS_LIVE`, on by default, 1.3.1). Ours: the
  key-cap look is our drawing of the bound keys of the keyboard's situation, the device used last is our own
  (`gameinput/lastused.rs`; its `LastInput` and mouse plumbing not ported).
- larp-local, larpcity #5518 (head e9e1b80dff, open): the fault ring's place computed in the block of the lanes that
  store a fault, not on every title memory access, and its test (`LARP_FAULT_COLD`; `crates/larp-shader/src/emit/lower.rs`
  `memory`; the test's record reader after larpcity's `dxil_records`).
- NoneNameDev, SomeRandomGame 4f515f8 (GPL-3.0-or-later): a class compare with a constant mask alike for both signs as
  one compare of the magnitude with infinity (`LARP_CLASS_SHORT`; `levers.rs` `class_by_magnitude`, `lower/valu.rs`),
  and the wave-alike analysis for every console wave64 compute program of one wave a group with four first-lane reads,
  from VIKit (`LARP_AUTO_ALIKE`; `lower.rs` `use_alike`). Ours: the mask taken from any constant operand, the model
  test over every f16 and a stride of the f32 bits.
- xinsys, larpcity #5478 (merged as 36a6c68): a raw view's shift packed into bits 28..29 of its word in a table's list
  and read from there (`LARP_SHIFT_PACKED`; `crates/larp-gpu/src/draw.rs` `pack_table_word` and its uses,
  `descriptor/host.rs` `shift_of`, `shader_replace.rs` t253 for replacements, `crates/larp-shader/src/emit/shader.rs`
  `pack_table_word`, `lower.rs` `listed`, `in_heap`, `listed_shift`). Only that part of the pull request; ours: the
  host packs only with the switch on.
- BeegSchmooze, larpcity #5449 (head 5a5ba4452d and its follow-up, open), after Bud-Open's #773: a mesh shader of
  64-128 lanes that never meet run as one wave of 32 in passes, and `v_mbcnt` of the all-ones mask in a mesh shader as
  the lane, with their tests (`LARP_MESH_FOLD`; `bitcode.rs` `fold_mesh_wave32`, `shader.rs` `try_fold_mesh_wave32`,
  `lower/valu.rs`, `buffer_tests.rs`).
- GIMZZY's larp fork V4.6 and V4.7 (git.gtahub.st/gimzzy/GimzzyLarp, tags `V4.7` 159e75fc49 and the V4.6 merge
  57f059ed9d, GPL-3.0-or-later), fitted to larp-dilih (branch `cand/estabilidad`): the pipeline workers' memory guard
  at the menu (`LARP_PIPELINE_COMMIT_GUARD`; `pipeline/make.rs` `wait_for_memory`), which GIMZZY took from
  skuza-oss/vodka 5120b1b (#129) and vodka 0.5.4 (#239); a panic in a pipeline make caught (`LARP_MAKE_PANIC_GUARD`;
  `pipeline/make.rs` `make_on_worker`, GIMZZY's `make_guarded` after Legend 9439cdb); the driver's disk cache opened
  at the menu (`LARP_DRIVER_CACHE_OPEN`; `pipeline/blobs.rs` `open_driver_cache`, ours only before the world is in);
  the lists' indirect budget placed in a standing heap (`LARP_SMALL_BUFFERS_PLACED`; `host.rs` `make_card_budget`,
  GIMZZY's `Host::uav_piece` after Nerr 5.2 / koolaid); DLSS-G's out-of-memory warning taken as done
  (`LARP_DLSSG_VRAM_WARN_TAKEN`; `streamline.rs` `options_taken`, GIMZZY's `done`); the geometry pool's chunk size
  (`LARP_GEOMETRY_CHUNK_MB`, off here; `pieces.rs` `chunk`, GIMZZY's after Nerr's measure).

From larpcity/larp `v1.3.1` (release of 2026-12-11) and `v1.3.1-rc.4` (2026-12-10) (github.com/larpcity/larp,
GPL-3.0-or-later; branch `cand/larpcity131`), read from their pull requests and fitted by hand to larp-dilih:
- aptenstudio, larpcity #4434 (merged as 1243a7b09f): the pipeline workers stop compiling the same new shader twice,
  the queued lane taken out of order past a shader another worker compiles first, with its test
  (`LARP_PIPELINE_SHADER_ONCE`; `pipeline/make.rs` `Queue::pop_queued`, `Pending::stage_keys`). Ours: only the
  queued lane (the chunks' lanes and the background one in order), the workers' marks cleared at their next ask.
- SteamEngineAmur, larpcity #2335 (merged as ad2639f9eb): the ray-tracing counts buffer in the card's memory in builds
  that never read it on the CPU (`LARP_RT_COUNTS_VRAM`; `rt.rs` `make_ready`, `counts_on_card`, with its test).

From cuddlyblanket/larp-frontier v2026.12.12.RC11.2 (github.com/cuddlyblanket/larp-frontier, commit 4c38f7e,
GPL-3.0-or-later; branch `cand/visual`), each read from the diff and ported by hand, one commit each:
- 6d88d32 (mythical; itself from a fork of larp 6c72989 by way of larp-xmem 255065e) and 7fef5b8 (RC11): the console
  sampler's secondary LOD bias, where the title puts its upscaler's bias, reaching the host, eased by the upscaler's
  mode as RC11's auto does (`crates/larp-gpu/src/sampler.rs` `level_bias`, `auto_offset`, its registry of the
  upscaler's samplers made again when the render size changes; `LARP_TEXTURE_BIAS` = auto, off or 0-2; no F10 row
  here).
- 7fef5b8's `floor` (and its earlier one): global illumination Ultra chosen runs as High, after sov87's larp-rt-ultra
  guide (`crates/larp-hle/src/settings.rs` `held`, `LARP_RT_GI_ULTRA=1` lets it run; frontier's full-res Q3 check
  is not here).
- 7fef5b8 (RC11): light through thin surfaces (`alpha_transmission`) no higher than the title's own, Ultra having
  filled faces with green and magenta noise (an RTX 5080 report, reproduced on an RTX 5090) (`settings.rs` `held`,
  `LARP_THIN_LIGHT_ABOVE_RETAIL=1` lets it run).
- `apps/larp/src/hair.rs` at 4c38f7e, taken whole (frontier issue #12): hair in the sun's hair tile shadows at the
  title's own `rt_local_shadows` (bit 28 of the hair's draw flags set at +0x3b10a5, the title's bytes checked first),
  so hair lit by the sun from behind no longer glows (`LARP_HAIR_TILE_SHADOWS=off` leaves it out).

From dilih-stable 1.4.1 (RicerBoy/DropItLikeItsHot, tag v1.4.1, e8a552a; GPL-3.0-or-later; branch `cand/n141c`),
read from its diff against 1.4 and ported by hand, one commit each:
- `LARP_PIPELINES_CAP` (off; Nipeno's, from dilih-stable's 1.4 shader cache and pipelines work):
  `crates/larp-gpu/src/pipeline/chunks/cap.rs` taken whole, `make::held_for_draws`, and its hooks in
  `pipeline/chunks.rs` (the pass beside the pressure release, the memory watch's note, and a pipeline asked for
  again after five idle minutes not made general while the cap is on). `LARP_PIPELINES_REASK` is not taken.
- The menu hover guards of 1.4.1's fix for the crash opening the pause menu, Options or F10 with
  `LARP_MENU_POINTER=hover` (`crates/larp-hle/src/native_input.rs`: `obj_ok`, `hobj_calls`, `f10_quiet`,
  `hover_sig`, `screen_shape`, the checks around the walk, and their tests). The launcher's part of the fix (no
  longer turning hover on) does not apply here: nothing sets it.
- The drive bench (`LARP_DRIVE_BENCH`, off): `crates/larp-hle/src/benchfly.rs`, `benchfly/titlecalls.rs`,
  `crates/larp-gpu/src/abplace.rs` and `docs/DRIVE-BENCH.md` taken whole (from the drive-bench patch, upstream larp
  67a25de, with the frame record, by WhoTookCiips), hooked in `apps/larp/src/run.rs`, `modules/gameinput.rs`,
  `host/meter.rs` and `larp-gpu`'s `lib.rs` as in 1.4.1. Its scorer `drive_score.py` is not taken.
From dilih-stable 1.4.1 (github.com/RicerBoy/DropItLikeItsHot, tag v1.4.1, commit e8a552a, release of 2026-12-13,
GPL-3.0-or-later; branch `cand/n141a`), read from the 1.4 -> 1.4.1 diff and fitted by hand to larp-dilih, one commit
each, with 1.4.1's switches and defaults (`docs/SWITCHES.md`, "dilih-stable 1.4.1 ports"):
- LarpCeption (github.com/larpalpatin/LarpCeption, by larpalpatin, GPL-3.0-or-later) a521335
  (`rt_post_global(is_compute_list)`), as written anew for 1.4.1: `LARP_RT_POST_BUILD_SYNC`, the post-build
  barrier's sync scopes (`crates/larp-gpu/src/rt.rs` `post_build_syncs`), with 1.4.1's tests.
- LarpCeption 7dbdce8 (`LARP_OPT_RT_LIVE_LEAN`) and a521335 (`LARP_RT_TRANSIENT_POOL`), as written anew for 1.4.1:
  `LARP_RT_LEAN`, the one-pass bottom-level table and the pool of the builds' transient buffers
  (`crates/larp-gpu/src/rt.rs` `live_lean`, `transient`), with 1.4.1's tests.
- The Atlas package's Loom C46 (after VIKit d50d6df8 by jaylikesbunda, GPL-3.0) and C51A/C51B (ciips/ATLAS,
  GPL-3.0-or-later, its section 7(b) notice kept), ported onto 1.4 by WhoTookCiips (branch `1.4-atlas`) and merged
  onto 1.4.1: `LARP_DEEP_BARRIERS` (`crates/larp-gpu/src/barriers/deep.rs` whole, its hooks in `barriers/loom.rs`
  and `barriers.rs` `title_groups`).
- The Atlas package's Loom C50A, C65A, C66 and C67A (`LARP_RT_PARALLEL_BLAS` there), by way of WhoTookCiips'
  `1.4-atlas` and 1.4.1: `LARP_RT_PARALLEL_BUILDS` (`crates/larp-gpu/src/barriers/rtpar.rs` whole, its hooks in
  `barriers/loom.rs` and `list.rs` `with_recording`, the call's choice and ranges in `rt.rs`).
- 1.2's Loom C24 and C51C (the Atlas package), as 1.4.1 has them: `LARP_NARROW_INDIRECT` and
  `LARP_CLAMP_WAIT_NARROW` (`crates/larp-gpu/src/barriers/clampwait.rs`, without 1.4.1's `LARP_SYNC_AFTER_COPY`;
  `Wait::ClampBefore` in `barriers.rs` and its use in `indirect.rs` `clamp_into_at`).
- The Atlas package's Loom C63, narrowed as in 1.4.1: `LARP_WDDM_BATCH` (`crates/larp-gpu/src/host/preludes.rs`
  whole and its use in `host.rs` `texture_send`, `texture_drain`, `mips_send`).
- LarpCeption 57fa115 (which names LarpCity #4270 and #4283), as written anew for 1.4.1:
  `LARP_PIPELINE_BUDGET_FIX` (`crates/larp-gpu/src/pipeline/make.rs` `budget_take_newest`,
  `run_with_newest_frame_budget`, `run_in_budget`), with 1.4.1's tests.
- LarpCeption 35bfab6 and a521335 (`lpt_worker_lock_and_pick`, `LARP_LPT_HOIST_DEP=cap6`, `lpt_ema_*`), as written
  anew for 1.4.1 with GIMZZY's window and chunk reserve: `LARP_LPT_DYNAMIC_POP` (off here unless `=1`) and
  `LARP_SUBRENDER_GANTT` (`apps/larp/src/subrender/lpt.rs` as in 1.4.1, `lpt/dynpop.rs` and `lpt/gantt.rs` whole).
From dilih-stable 1.4.1 (github.com/RicerBoy/DropItLikeItsHot, tag `v1.4.1`, e8a552a, GPL-3.0-or-later; branch
`cand/n141b`), VODKA's translation as 1.4.1 ported it from skuza-oss/vodka 0.6.1 (a3afc7a, GPL-3.0-or-later), fitted
by hand to larp-dilih, one commit each:
- vodka's clean-up passes (`LARP_VODKA_PASSES`): `crates/larp-shader/src/emit/bitcode/opt/vodka.rs`, `vodka/lanes.rs`,
  `vodka/scan.rs` and `vodka/tests.rs` taken from 1.4.1 (its pass bits moved by one, past this fork's table passes),
  with the hooks in `opt.rs` (`optimise_in`, the dominator tree's immediate dominators and depths), `mod.rs`
  (`shader_opt`, `on_by_default`) and `shader.rs`.
- vodka's mesh counts (`LARP_MESH_EXACT`): `crates/larp-shader/src/emit/meshexact.rs` from 1.4.1, with its hooks in
  `lower.rs` and its test in `buffer_tests.rs`.
- vodka's fast float lowering (`LARP_FAST_FP`): `crates/larp-shader/src/emit/bitcode/fastfp.rs` and
  `fastfp_tests.rs` from 1.4.1 (without 1.4's `LARP_FMA_SPLIT` pair, which this fork does not have), with the forms
  in `lower.rs`, the writer's flags in `bitcode.rs` and the strict outputs in `shader.rs`.
- VODKA's compute replacements (`LARP_VODKA_SHADERS`): the reading of `<hash>.compute.vodka.dxil` in
  `crates/larp-gpu/src/shader_replace.rs` after 1.4.1's, ours kept where the folder has a replacement of ours.
From skuza-oss/vodka 0.6.2-0.7.1 (github.com/skuza-oss/vodka, GPL-3.0-or-later; release commits bc10254, ad61e45
and 0585b40; branch `cand/vodka`), fitted by hand to larp-dilih, one commit each:
- `LARP_PAIR_HAZARDS` (0.7.1: "keep particle emitters matched to their own textures on 32-lane GPUs" and "avoid a
  possible GPU hang when two halves of a compute wave reach different numbers of barriers in a loop", which VODKA
  credits to brunofgmag (larpcity #4326), lysergia25 and christopear (larpcity #6131) and Yahiake (larpcity #6509)):
  `crates/larp-shader/src/emit/bitcode/pairs.rs` whole as in 0.7.1 (group memory of one console wave carried lane
  by lane, its barriers kept, and its tests), `Shader::pair_lanes`, `lower.rs` (`own_loop_blocks`, the
  `loop_barriers` and `split_lds_atomics` of `Lowered`, lane numbers through the pairing) and `mod.rs`
  (`emit_forms` checking the form that stands, `paired_or_refused`, `kept_text`); the form's hazards are looked up
  by its DXIL's digest instead of VODKA's `Form` carried through every form.
- `LARP_SHADOW_RAYS_LDS_GUARD` (0.7.0: "a cause of grainy columns and square blocks in local ray-traced shadows",
  which VODKA credits to megafist-dragon, vodka #468, and tequila 94e3ef88): the program's hash in
  `crates/larp-shader/src/emit/by_hash.rs` (`SHADOW_RAYS_LDS_GUARD`, read by `idle_lds_reads_of`).
- `LARP_SHADER_CACHE_KEEP` (0.7.1: "keep translated shaders in memory if disk writes fail", after Whiskey v0.1.1 by
  @frizzynero): `crates/larp-gpu/src/shader_cache.rs` (`cached_keep`, `store_failures`), the store split out of
  `get_or_convert` in `crates/larp-pipeline/src/cache.rs` (`store`), the count in `heartbeat.rs` and
  `pipeline/precompile.rs`. VODKA's resumed pipeline workers and low-RAM cold-blob floors are not ported: this fork
  has no such floors and its workers already poll memory every 100 ms.
- `LARP_VOLUME_MIP_DEPTH`, `LARP_THICK_SLABS` on by default and `LARP_TEX_KEEP_WHOLE` (0.7.1: "keep the previous
  complete 2D/3D texture when a partial or in-place update fails" and "fix the 3D texture depth layout", the latter
  with oVolkra, vodka PR #991): `placed_desc_from` in `crates/larp-gpu/src/resource.rs` and VODKA's three placed-mip
  tests, the default of `thick_slabs` in `crates/larp-formats/src/texture.rs`, and the guard of `complete` in
  `crates/larp-gpu/src/mips.rs` (`keeps_the_shown`); VODKA's widened volume reads (`level_delta`, `read_levels`)
  and its asynchronous allocation confirmations are not ported.
- `LARP_RR_RESET_GUIDES` (0.7.0: Ray Reconstruction drops stale inputs on camera resets): `usable_within`,
  `RESET_FRESH_FRAMES` and `guides(render, reset)` in `crates/larp-gpu/src/gbuffer.rs`, and the reset passed through
  `rr_inputs` and past `hold_frame` in `dlss.rs`, fitted to this fork's ray reconstruction (DropItLikeItsHot's
  `gbuffer.rs`, not VODKA's `rr.rs`); VODKA's complete-target checks (Altroo, vodka #695) are not ported.

From skuza-oss/vodka 0.6.2 (github.com/skuza-oss/vodka, release commit bc10254, GPL-3.0-or-later; branch
`cand/vodka-f1`), its zoom/aim hitch fix, read from the release's diff and fitted by hand to larp-dilih, one commit
each. VODKA's changelog credits its texture streaming work to s3lverd (larpcity #4910), qwe4559999 (larpcity #5400)
and MrHumanRebel (larpcity #5698):
- The decoded zlib working set (`LARP_INFLATE_CACHE_MB`, `LARP_INFLATE_STATS`):
  `crates/larp-hle/src/modules/dstorage/inflate_cache.rs` from 0.6.2 with its four tests, its hook in `dstorage.rs`
  (`File`'s open number, `reused` in `compressed`) ours: the set keeps the raw inflated bytes and the pause menu fix
  is applied to each copy, and a source that does not inflate goes to the uncached path (0.6.2 failed it from the
  set; 0.7.1's own fix for that is not ported).
- Mip handle exchanges kept out of the buffer changes' history (`LARP_MIP_VERSIONS`), as 0.6.2 has them (its
  batched publication from MrHumanRebel's larpcity #5698): in `crates/larp-gpu/src/descriptor/stage.rs` the striped
  versions, `mips_changed`, `Ranged::meeting_mips`, `met_while_made` (the making's version read beside its stamp) and
  `clear_answer`/`mark_met` taken out of `changed`; in `texevents.rs` `told`, `handles_sent`, `handle_sent_in` and
  `distinct_handles`; `mips::sent` over a batch and its call in `host.rs` `mips_send`; with three of its tests. Its
  other 0.6.2 changes in those files (registry maps, slot re-show, a drain's duplicate remakes, the longer change
  log) are not ported.

From skuza-oss/vodka 0.7.1 (release commit 0585b40, tag `v0.7.1`, GPL-3.0-or-later; branch `cand/vodka-f7`), its
input recovery after F10 and a focus loss (CHANGELOG #7), written anew for larp-dilih, one commit:
- The F10 close hold (`LARP_MENU_CLOSE_GRACE_MS`; `crates/larp-hle/src/settings/menu.rs` `CloseHold`, `close_with`,
  `poll`): the closing press held back until let go, anything else for at most 2 s, after VODKA's `SWALLOW_MAX` and
  its tests, from oVolkra's #1118 and chooranBaba's #1078. Without VODKA's per-pad Back sources.
- Focus lost and back between polls (`LARP_MNK_FOCUS_RESET`; `crates/larp-hle/src/modules/gameinput/mnk.rs`
  `FOCUS_LOST`, `Mouse::sync_window`, `gameinput/taps.rs` `Taps::reset`), after VODKA's `sync_window` and `lose_focus`.
- Missed button-ups (`LARP_MNK_BUTTON_RECONCILE`; `mnk.rs` `reconcile_latched`, `buttons_down`, `gameinput/mouse.rs`
  `physical_button_vk`), after VODKA's `poll_pad`, from Kal0s-design's #1125; the swapped buttons ours (larpcity #1889's
  mapping).
## larp-x3d (this fork's public release, 13-Dec-2026)

larp-x3d is this branch published: larp-dilih 1.3.2 with the dilih-stable 1.4 and 1.4.1 ports above and this fork's
own work (by 90zimara, with Claude as coding assistant). What its release zip carries besides `larp.exe`, and from
whom (none of it is in this repository: `docs/asset-policy.md`):
- `bin\shader-replace`: the compiled replacement shaders of the larp-dilih 1.3 tester package (larp's
  translations of the title's programs, by CNF and larp's contributors, with the HDR, no-vignette and shadow atlas variants: eipastel, #3096); six
  ray-tracing replacements rebuilt without their diagnostic counters after larpcity #5475 (xinsys); and four
  compute programs this fork rewrote from its own translation (`be6ce5d849d51127`, `5dc3b25986622949`,
  `2dc364df5d3278b8`, `940c2635dc1312f4`, each with its `.direct`), checked against the translation's outputs.
- The runtime files of the upstream releases, unchanged: Agility SDK D3D12Core, DLSS, Streamline, FSR, SDL3, the
  Visual C++ runtime and the overlay's fonts (their licences in `licenses\`).
- `play.cmd` and `bin\play.ps1` are this fork's, after CNF's `bin\launch.ps1`; `configure.cmd` and
  `bin\configure.ps1` are CNF's (`package/`).

Studied and measured for this release but not in it: SFL-Larp 1.0.0 by Skodar (`LARP_ROOT_SIG_DEDUP`,
`LARP_BYTEVIEW_PLAIN`, `LARP_TEX_BATCH`, `LARP_COPY_ON_GRAPHICS`: no measurable gain here), zeldapkmn's larp-RT lamp
shadow fixes as dilih-stable 1.4 ships them (`LARP_LAMP_SHADOW_FIX`, on a branch of its own), sov87's larp-rt-ultra
and larp-frontier RC11.2 as a whole (-30 % here).

### Release 2 (x3d-8)

Release 2 adds to the zip's `bin\shader-replace` (compiled with this fork's settings: `cs_6_6`, `-HV 2021 -O3
-Qstrip_reflect`, 1,000,000-slot view heap, `[WaveSize(32)]`):
- **VIBox** (git.gtahub.st/VIBox/VIBox, GPL-3.0-or-later), commit `5c75052e14c63738fe2da34cea2666afe56f7d6d`
  ("hoisted SM 6.6 replacements for Gather_Classified 2 & 3"): `8bbcbda6008eaa37.compute` and
  `915ed81ea580a276.compute`, decompiled from VIBox's translation with the dispatch-uniform raymarch loads hoisted
  into group-shared memory. Their HLSL is at that commit, `shaders/replace/`. As its README asks (GPL-3.0 section
  7(b)), VIBox's own acknowledgements are kept: larpcity/larp, freaky-larp, PengVIn, ATLAS, VIKit, VIctory-xmem,
  CNF-Larp-Nvidia-Linux, VODKA, DropItLikeItsHot, Darner, ReVIctory, MiniVI, Viking, Nerr and mandy.
- **larpcity/larp** #5603 (the structured `-O3` form of `CS_ShadowRenderTiledCascades`) with #6313, at commit
  `c90812f2106993040d5bc8d33df65aab1de544f6`: `191ecaed66eea3b1.compute`, in place of release 1's. Off by default
  (the layer leaves this program's replacement out unless `LARP_NVIDIA_SHADOW_REPLACE=1` with `LARP_DEV=1`).
The code of release 2 adds this fork's fix for a DLSS mode changed in play (`LARP_FG_RELEASE_FIRST`,
`FreeMemOnReleaseFeature` on the frame generation feature, `LARP_RESET_TRIM`) and the sampler fix that lets Skodar
be chosen when `settings.ini` names an upscaler mode other than the default.
