//! The tiled shadow programs' forms by switch, read from the data files as `emit::by_hash` reads
//! them (`include!`), and its `LOOPS_OPEN` list from the text of `emit/by_hash.rs`. After
//! larpcity/larp PR #2586's test (aptenstudio), adapted to larp-dilih, where both forms go by a
//! switch: `LARP_TILED_SHADOWS` (#2586's lane pairs; on by default, `0` gives the stripped form)
//! and `LARP_TILED_GUARD=whole` (PR #432's final form, brunofgmag; off by default).
//!
//! Here, not in `src/emit/by_hash.rs`: that file is among the translator's sources
//! (`larp_shader::sources`), and a test added to it would change the key of every kept
//! translation. The data files are not. (What each switch does to a program is tested beside
//! the code, in `by_hash.rs`.)

use std::path::Path;

/// The names the entries of `WHOLE` give their rule by (`by_hash::Rule`, which is the
/// crate's own).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    WaveWide,
    LanePairs,
    ConsoleBranches,
    WaveWideMade,
    LocalWaves,
}

const WHOLE: &[(u64, Rule)] = include!("../src/emit/by_hash/whole.rs");
const STRIPPED_GONE: &[u64] = include!("../src/emit/by_hash/stripped_gone.rs");
const TILED_PAIRS: &[u64] = include!("../src/emit/by_hash/tiled_pairs.rs");

/// The tiled shadow variants with no code that moves values between lanes, #2586's ten beside
/// MiscCB: lane pairs by `LARP_TILED_SHADOWS` (`TILED_PAIRS`, on by default), and no `WHOLE`
/// rule, for a `WHOLE` rule would make them lane pairs with the switch at `0` too. Each also stays
/// in `STRIPPED_GONE`: with the switch at `0` they take the stripped form, which keeps its marks
/// only for the programs that list names, and `emit_forms` goes on to it when lane pairs refuse
/// a program.
#[test]
fn tiled_shadows_without_cross_lane_code_are_lane_pairs() {
    let programs: [(u64, &str); 11] = [
        (0x804b342cb4b9d1e9, "CS_ShadowRenderTiledMiscCB"),
        (0x65de113e23fa4fdd, "CS_ShadowRenderTiledMisc"),
        (0x466ec41d3f9d24c0, "CS_ShadowRenderTiledMiscPPPC"),
        (0x56f3bf2d9388e5a7, "CS_ShadowRenderTiledMiscCBPPPC"),
        (0x31d703207b51549a, "CS_ShadowRenderTiledMiscAlpha"),
        (0x240cb516c1af0bc3, "CS_ShadowRenderTiledMiscHair"),
        (0x1d44a723bdebbf27, "CS_ShadowRenderTiledMiscHairAlpha"),
        (0xb4b0427232707598, "CS_ShadowRenderTiledMiscHairPPPC"),
        (0xabd7a22106898c66, "CS_ShadowRenderTiledMiscHairAlphaPPPC"),
        (0xab5455fc6abb804f, "CS_ShadowRenderTiledCascadesAlpha"),
        (0xd7db57731ada919b, "CS_ShadowRenderTiledCascadesAlphaPPPC"),
    ];
    assert_eq!(TILED_PAIRS.len(), programs.len());
    for (hash, name) in programs {
        assert!(TILED_PAIRS.contains(&hash), "{name} ({hash:016x}): not lane pairs by the switch");
        let rule = WHOLE.iter().find(|e| e.0 == hash).map(|e| e.1);
        assert_eq!(rule, None, "{name} ({hash:016x}): a rule whatever the switch says");
        assert!(
            STRIPPED_GONE.contains(&hash),
            "{name} ({hash:016x}): its stripped form would lose its marks"
        );
    }
}

/// The entries of `by_hash::LOOPS_OPEN`, from the text of `by_hash.rs`: the hex numbers up to the
/// list's `];`, comments left aside.
fn loops_open() -> Vec<u64> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/emit/by_hash.rs");
    let text = std::fs::read_to_string(path).unwrap();
    let list = text.split("const LOOPS_OPEN: &[u64] = &[").nth(1).expect("LOOPS_OPEN");
    let list = list.split("];").next().unwrap();
    list.lines()
        .map(|l| l.split("//").next().unwrap().trim().trim_end_matches(','))
        .filter(|w| !w.is_empty())
        .map(|w| u64::from_str_radix(&w.trim_start_matches("0x").replace('_', ""), 16).unwrap())
        .collect()
}

/// The nine tiled shadow programs whose stripped forms leave the stall guard's cautious half out
/// by default (`LOOPS_OPEN`, #432's early form) and keep it under `LARP_TILED_GUARD=whole`
/// (#432's final form). All are stripped with marks (`STRIPPED_GONE`); the six #432 took off lane
/// pairs have no other form by switch, and the switch is among the ones every kept translation
/// is keyed on (its other half, the unspill fallback, reaches every program).
#[test]
fn the_tiled_guard_names_the_nine_shadow_programs() {
    let nine: [(u64, &str); 9] = [
        (0xd7db57731ada919b, "CS_ShadowRenderTiledCascadesAlphaPPPC"),
        (0xb4b0427232707598, "CS_ShadowRenderTiledMiscHairPPPC"),
        (0xabd7a22106898c66, "CS_ShadowRenderTiledMiscHairAlphaPPPC"),
        (0xf133e35efed2a48a, "CS_ShadowRenderTiledCascadesAlphaCBPPPC"),
        (0x20b78ee12ecdb57d, "CS_ShadowRenderTiledCascadesCBPPPC"),
        (0xce79e9eba7ae0348, "CS_ShadowRenderTiledCascadesPPPC"),
        (0xfa0bd10a35bfef3c, "CS_ShadowRenderTiledMiscAlphaPPPC"),
        (0x922e1d0ee1e19a85, "CS_ShadowRenderTiledCascadesAlphaCB"),
        (0xbe6ce5d849d51127, "CS_ShadowRenderTiledCascadesCB"),
    ];
    let mut listed = loops_open();
    listed.sort_unstable();
    let mut want: Vec<u64> = nine.iter().map(|p| p.0).collect();
    want.sort_unstable();
    assert_eq!(listed, want, "LOOPS_OPEN");
    for (hash, name) in nine {
        assert!(STRIPPED_GONE.contains(&hash), "{name} ({hash:016x})");
        assert!(!WHOLE.iter().any(|e| e.0 == hash), "{name} ({hash:016x})");
    }
    for (hash, name) in &nine[3..] {
        assert!(!TILED_PAIRS.contains(hash), "{name} ({hash:016x})");
    }
    assert!(larp_shader::SWITCHES.contains(&"LARP_TILED_GUARD"));
}
