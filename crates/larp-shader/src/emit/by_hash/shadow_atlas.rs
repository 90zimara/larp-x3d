// The entries of `by_hash::SHADOW_ATLAS` (`LARP_SHADOW_ATLAS_LAYOUT=1`): data only, read by the code
// there; not part of the translator's identity (`crate::sources`): each program's cache key takes
// what applies to it (`crate::emit::rules_for`), and only with the switch on.
//
// The shadow-mask atlas of the ray-traced local shadows above Low (the constant-cost path): 8 x 8
// tiles of bytes that the tiled lighting (TL_PS_*) reads as a plain visibility, byte / 255, and that
// the passes of that path write as `min(class, 3) << 6 | round(63 sqrt(v))` (class: the pixel's
// history length, 0..3) and read back the same way. A fully shadowed pixel with a settled history
// (0xC0) is then lit at 192/255, so in tiles with an atlas block the shadow is lost and only the
// tiles whose table entry is 0 stay dark (the 16 x 16 blocks), and a pixel whose history restarted
// (class 0) reads at most 63/255 (dark trails behind moving casters). With the switch every writer
// and reader of the atlas takes `round(63 sqrt(v)) << 2 | min(class, 3)`, which the lighting reads
// to within 3/255 of sqrt(v): the seven replacements of the path (their `<hash>.compute.atlas.hlsl`
// variants, `larp_gpu::shader_replace`) and the two translated writers below, which also store
// `round(63 sqrt(v))` alone, class 0. The words and the reasoning for them are larpcity/larp PR
// #3096's (eipastel, GPL-3.0), which found them in the title's code; not checked here against it.
//
// eb9a057a81d18c42, CS_TraceShadowRays_ScreenSpaceOnlyFullRes: it binds the atlas at table 1 +0x160
// and its twin at +0x140 and stores into both, at 0x6404 and 0x6410, `v[5:8]`: v5 = `v_cvt_u32_f32`
// of `v_fma_f32 v5, 63.0, sqrt, 0.5` (0x60d0-0x60ec), copied to v6..v8 and not written in between;
// class 0, which in the new layout is that value << 2. The stretch 0x60d8..0x60f0 makes room for the
// shift: of its two `s_mov_b64 .., exec` (0x60d8 into s[36:37], 0x60dc into s[6:7]), which save the
// same exec, the second goes, and its one read, `s_mov_b64 exec, s[6:7]` at 0x6318, reads s[36:37],
// which nothing writes after 0x60d8. Every path to the stores runs 0x60d8..0x60f0, and nothing
// branches into it. (The program also has a whole-wave rule, `whole.rs`: that is how it is
// translated; these words are what is translated.)
//
// e6ac855a4cddb16d, CS_TraceShadowRays_ScreenSpaceOnlyCheckerboard (it reads the atlas nowhere): it
// stores two values into the atlas and its twin, one for each pixel of a checkerboard pair: the
// lane's own, v5 = `v_cvt_u32_f32` of `v_fma_f32 v9, 63.0, sqrt, 0.5` (0x6ccc-0x6cec), class 0; and
// the other pixel's, either a neighbour's v5 or `min(class, 3) << 6 | value` made at 0x6f94. v5 is
// shifted where it is made, so its copies are too, and the store at 0x6f94 puts the value above the
// class. Room for the shift: the title's `s_and_b32 s0, s80, exec_lo` (0x6cd4), `s_mov_b32 s36,
// exec_lo` (0x6cd8) and `s_and_b32 s39, exec_lo, s0` (0x6cdc): s39 = exec_lo & (s80 & exec_lo) =
// s80 & exec_lo, and SCC the same; s0 is read nowhere else before it is written again, so the two
// `s_and_b32` become one.
&[
    Code {
        len: 29632,
        fnv: 0x40c3_10aa_bce1_82f4,
        from: 0x60d8,
        to: 0x60f0,
        every_host: true,
        words: &[
            0xBEA4_047E, // 60d8 s_mov_b64 s[36:37], exec (the title's)
            0xD54B_0005, // 60dc v_fma_f32 v5, 63.0, v5, 0.5 (the title's at 0x60e0)
            0x03C2_0AFF,
            0x427C_0000,
            0x7E0A_0F05, // 60e8 v_cvt_u32_f32 v5, v5 (0x60ec)
            0x340A_0A82, // 60ec v_lshlrev_b32 v5, 2, v5: the new layout, class 0
        ],
    },
    Code {
        len: 29632,
        fnv: 0x40c3_10aa_bce1_82f4,
        from: 0x6318,
        to: 0x631c,
        every_host: true,
        words: &[
            0xBEFE_0424, // 6318 s_mov_b64 exec, s[36:37] (s[6:7] in the title's code)
        ],
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6cd4,
        to: 0x6cf0,
        every_host: true,
        words: &[
            0x8727_7E50, // 6cd4 s_and_b32 s39, s80, exec_lo (0x6cd4 and 0x6cdc)
            0xBEA4_037E, // 6cd8 s_mov_b32 s36, exec_lo (the title's)
            0xD54B_0009, // 6cdc v_fma_f32 v9, 63.0, v9, 0.5 (the title's at 0x6ce0)
            0x03C2_12FF,
            0x427C_0000,
            0x7E0A_0F09, // 6ce8 v_cvt_u32_f32 v5, v9 (0x6cec)
            0x340A_0A82, // 6cec v_lshlrev_b32 v5, 2, v5: the new layout, class 0
        ],
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6f94,
        to: 0x6f9c,
        every_host: true,
        words: &[
            0xD76F_0006, // 6f94 v_lshl_or_b32 v6, v6, 2, v7 (v6, v7, 6, v6)
            0x041D_0506,
        ],
    },
]
