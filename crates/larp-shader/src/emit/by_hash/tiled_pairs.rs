// The entries of `by_hash::TILED_PAIRS` (`LARP_TILED_SHADOWS=pairs`): data only, read by the code
// there (which says what an entry means); not part of the translator's identity
// (`crate::sources`): each program's cache key takes what applies to it (`crate::emit::rules_for`,
// the rule of lane pairs while the switch is on). Also read by `tests/tiled_shadows.rs`.
//
// The ten of larpcity/larp PR #2586 (aptenstudio), `CS_ShadowRenderTiledMisc*` and
// `CS_ShadowRenderTiledCascadesAlpha*`, beside MiscCB, whose kind they are: two or four console
// waves to a group, no LDS, no `s_barrier`, and no code that moves values between lanes (no DPP
// rows, no `v_permlanex16_b32`, `v_readlane_b32` or `v_writelane_b32`). Their wave-wide values
// are the first lane's tile word and `s_bcnt1_i32_b64` counts of the wave's lanes, which lane
// pairs count over both halves of a console wave.
&[
    0x65de113e23fa4fdd, // CS_ShadowRenderTiledMisc
    0x466ec41d3f9d24c0, // CS_ShadowRenderTiledMiscPPPC
    0x56f3bf2d9388e5a7, // CS_ShadowRenderTiledMiscCBPPPC
    0x31d703207b51549a, // CS_ShadowRenderTiledMiscAlpha
    0x240cb516c1af0bc3, // CS_ShadowRenderTiledMiscHair
    0x1d44a723bdebbf27, // CS_ShadowRenderTiledMiscHairAlpha
    0xb4b0427232707598, // CS_ShadowRenderTiledMiscHairPPPC
    0xabd7a22106898c66, // CS_ShadowRenderTiledMiscHairAlphaPPPC
    0xab5455fc6abb804f, // CS_ShadowRenderTiledCascadesAlpha
    0xd7db57731ada919b, // CS_ShadowRenderTiledCascadesAlphaPPPC
    0x804b342cb4b9d1e9, // CS_ShadowRenderTiledMiscCB (lane pairs on larpcity's main, #1249)
]
