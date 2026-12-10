//! Which console wave64 compute programs a host of 32-lane waves gets in an approximate form
//! ([`super::last_approximate`]), and which rule by hash would make each exact. Ignored: run with
//! `LARP_SURVEY_CONTAINERS=<created-shaders.bin or a file of containers>` and
//! `cargo test -p larp-shader --lib approx_survey -- --ignored --nocapture`.

use super::by_hash::{Rule, TEST_RULE};
use super::{last_approximate, lower, translate, translated_program};
use crate::dxbc::Container;
use crate::native::HwStage;

/// The containers in `data`: length-prefixed after `VICPSHD1` (the layer's list), else every
/// `DXBC` found.
fn containers(data: &[u8]) -> Vec<&[u8]> {
    if let Some(mut rest) = data.strip_prefix(b"VICPSHD1") {
        let mut out = Vec::new();
        while rest.len() >= 4 {
            let n = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize;
            let Some(c) = rest.get(4..4 + n) else { break };
            out.push(c);
            rest = &rest[4 + n..];
        }
        return out;
    }
    (0..data.len().saturating_sub(4))
        .filter(|&i| &data[i..i + 4] == b"DXBC")
        .filter_map(|i| Some(&data[i..i + Container::parse(&data[i..]).ok()?.size]))
        .collect()
}

/// The program's name as the title's containers carry it (`<name>_Wrapped`), if any.
fn name(raw: &[u8]) -> String {
    let Some(end) = raw.windows(8).position(|w| w == b"_Wrapped") else { return "?".into() };
    let start = raw[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        .map_or(0, |i| i + 1);
    String::from_utf8_lossy(&raw[start..end]).into_owned()
}

#[test]
#[ignore = "reads LARP_SURVEY_CONTAINERS"]
fn approx_survey() {
    let path = std::env::var("LARP_SURVEY_CONTAINERS").expect("LARP_SURVEY_CONTAINERS");
    let data = std::fs::read(path).unwrap();
    let was = lower::TEST_HOST_WAVE32.replace(Some(true));
    let mut seen = std::collections::HashSet::new();
    for raw in containers(&data) {
        let Ok(c) = Container::parse(raw) else { continue };
        let h = super::by_hash::hash(&c);
        if !seen.insert(h) {
            continue;
        }
        let Ok(native) = translated_program(&c) else { continue };
        if native.stage != HwStage::Cs || !native.wave64 {
            continue;
        }
        let first = translate(raw);
        if first.is_ok() && !last_approximate() {
            continue;
        }
        let what = match &first {
            Ok(_) => "APPROXIMATE".to_string(),
            Err(e) => format!("refused: {e}"),
        };
        // Each rule tried in turn: which gives an exact translation.
        let exact: Vec<String> = [Rule::WaveWide, Rule::WaveWideMade, Rule::ConsoleBranches, Rule::LanePairs]
            .into_iter()
            .filter(|&rule| {
                let previous = TEST_RULE.replace(Some(rule));
                let ok = translate(raw).is_ok() && !last_approximate();
                TEST_RULE.set(previous);
                ok
            })
            .map(|rule| format!("{rule:?}"))
            .collect();
        println!("SURVEY {h:016x} {} {what}; exact with {exact:?}", name(raw));
    }
    lower::TEST_HOST_WAVE32.set(was);
}
