//! `LARP_SHADOW_ATLAS_LAYOUT=1`: the ray-traced local shadows' atlas written and read as
//! `round(63 sqrt(v)) << 2 | min(class, 3)` by every program of it (`emit/by_hash/shadow_atlas.rs`
//! and the replacements' `.atlas` variants). After larpcity/larp PR #3096's test (eipastel).
//!
//! Here, not in `src/`: `emit/by_hash.rs` is among `larp_shader::sources`, and a test there would
//! change the key of every kept translation. The rules are read from the text of the data file:
//! each rule starts at `Code {`, has its `fnv: 0x..,` on one line and its `words: &[` list closed
//! by `]` outside comments; a reflow that breaks this fails the test without a regression.

use std::path::Path;

/// The words of every rule of `shadow_atlas.rs` whose `fnv` is `fnv`, in table order.
fn rule_words(fnv: &str) -> Vec<u32> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/emit/by_hash/shadow_atlas.rs");
    let text = std::fs::read_to_string(path).unwrap();
    let mut words = Vec::new();
    for rule in text.split("Code {").skip(1) {
        if !rule.contains(&format!("fnv: {fnv},")) {
            continue;
        }
        let list = rule.split("words: &[").nth(1).unwrap();
        // Up to the list's `]`, past the comments (which name registers as `s[36:37]`).
        for line in list.lines().map(|l| l.split("//").next().unwrap().trim()) {
            let (line, end) = match line.split_once(']') {
                Some((line, _)) => (line, true),
                None => (line, false),
            };
            for word in line.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                words.push(u32::from_str_radix(&word.trim_start_matches("0x").replace('_', ""), 16).unwrap());
            }
            if end {
                break;
            }
        }
    }
    assert!(!words.is_empty(), "no rule with fnv {fnv}");
    words
}

/// `words` in SP3 syntax.
fn text(words: &[u32]) -> Vec<String> {
    let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    bytes.extend(0xBF81_0000u32.to_le_bytes()); // s_endpgm, so the decoder ends there
    let insts = larp_shader::gfx10::decode(&bytes).unwrap();
    insts[..insts.len() - 1].iter().map(|i| i.text(false)).collect()
}

#[test]
fn translated_writers_keep_the_visibility_in_the_high_bits() {
    // e6ac855a4cddb16d (ScreenSpaceOnlyCheckerboard): the value it stores with class 0 shifted, and
    // the value above the class in the one it encodes.
    assert_eq!(
        text(&rule_words("0x342a_9848_c7dc_1377")),
        [
            "s_and_b32 s39, s80, exec_lo",
            "s_mov_b32 s36, exec_lo",
            "v_fma_f32 v9, lit(0x427c0000), v9, 0.5",
            "v_cvt_u32_f32 v5, v9",
            "v_lshlrev_b32 v5, 2, v5",
            "v_lshl_or_b32 v6, v6, 2, v7",
        ]
    );
    // The two `s_and_b32` it merges: s0 = s80 & exec_lo, then s39 = exec_lo & s0 = s80 & exec_lo.
    assert_eq!(
        text(&[0x8700_7E50, 0xBEA4_037E, 0x8727_007E]),
        ["s_and_b32 s0, s80, exec_lo", "s_mov_b32 s36, exec_lo", "s_and_b32 s39, exec_lo, s0"]
    );
    // eb9a057a81d18c42 (ScreenSpaceOnlyFullRes): the value it stores with class 0 shifted, the exec
    // save it drops read from the one it keeps.
    assert_eq!(
        text(&rule_words("0x40c3_10aa_bce1_82f4")),
        [
            "s_mov_b64 s[36:37], exec",
            "v_fma_f32 v5, lit(0x427c0000), v5, 0.5",
            "v_cvt_u32_f32 v5, v5",
            "v_lshlrev_b32 v5, 2, v5",
            "s_mov_b64 exec, s[36:37]",
        ]
    );
}

/// The replacements' variants are local (`LARP_SHADERS_DIR`, not in the repository): checked when
/// that names a copy that has them.
#[test]
fn replacement_variants_keep_the_visibility_in_the_high_bits() {
    let Some(dir) = std::env::var_os("LARP_SHADERS_DIR").map(|d| Path::new(&d).join("replace-atlas")) else {
        return;
    };
    if !dir.is_dir() {
        return;
    }
    for hash in [
        "96ccb14ef981fd85",
        "0e64f14fae060d04",
        "002e93a6cc2aa355",
        "07c93bfb77fecebb",
        "dbdbf36298727135",
        "b1eb5db361c10621",
        "c07823591d4c66c0",
    ] {
        let text = std::fs::read_to_string(dir.join(format!("{hash}.compute.atlas.hlsl"))).unwrap();
        let code: Vec<&str> = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        let stores = code.iter().filter(|l| l.contains("mad(63.0f")).count();
        let ours = code.iter().filter(|l| l.contains("mad(63.0f") && l.contains("<< 2u) |")).count();
        assert!(stores > 0 && stores == ours, "{hash}: {ours} of {stores} stores in the new layout");
        assert!(!code.iter().any(|l| l.contains(">> 6u) & 3u")), "{hash} reads the class at bit 6");
        assert!(!code.iter().any(|l| l.contains("mad(255.0f")), "{hash} still stores plain visibility");
    }
}
