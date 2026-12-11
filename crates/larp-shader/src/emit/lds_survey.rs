//! How many group barriers the LDS accesses of console wave64 compute programs split in two host
//! waves of 32 get (`lower::Lower::split_lds`), with the reduced placement of
//! `LARP_SPLIT_LDS_FAST` and without it. Ignored: run with
//! `LARP_SURVEY_CONTAINERS=<created-shaders.bin or a file of containers>` and
//! `cargo test -p larp-shader --lib lds_survey -- --ignored --nocapture`. With
//! `LARP_SURVEY_DIR=<folder outside the repository>` each split program's console code
//! (`<hash>.txt`) and both translations (`<hash>.slow.dxil`, `<hash>.fast.dxil`) are written there.

use super::{lower, translate, translated_program};
use crate::dxbc::Container;
use crate::native::{HwStage, StageIo};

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
fn lds_survey() {
    let path = std::env::var("LARP_SURVEY_CONTAINERS").expect("LARP_SURVEY_CONTAINERS");
    let dir = std::env::var_os("LARP_SURVEY_DIR").map(std::path::PathBuf::from);
    if let Some(d) = &dir {
        std::fs::create_dir_all(d).unwrap();
    }
    let data = std::fs::read(path).unwrap();
    let was = lower::TEST_HOST_WAVE32.replace(Some(true));
    let mut seen = std::collections::HashSet::new();
    let (mut programs, mut slow, mut fast) = (0u32, [0u32; 2], [0u32; 2]);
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
        let run = |on: bool| {
            let before = lower::TEST_SPLIT_LDS_FAST.replace(Some(on));
            let r = translate(raw);
            lower::TEST_SPLIT_LDS_FAST.set(before);
            r
        };
        let (Ok(a), Ok(b)) = (run(false), run(true)) else { continue };
        if let Some(d) = &dir {
            // every wave64 program's translation, for counting its barriers
            std::fs::write(d.join(format!("{h:016x}.w64.dxil")), &b.dxil).unwrap();
        }
        println!("W64 {h:016x} {}", name(raw));
        if a.lds_meetings == [0, 0] && b.lds_meetings == [0, 0] {
            continue;
        }
        programs += 1;
        for k in 0..2 {
            slow[k] += a.lds_meetings[k];
            fast[k] += b.lds_meetings[k];
        }
        let threads = match &native.io {
            StageIo::Cs(cs) => cs.threads,
            _ => [0; 3],
        };
        println!(
            "LDS {h:016x} {} threads {threads:?} made {} left {} -> made {} left {}",
            name(raw),
            a.lds_meetings[0],
            a.lds_meetings[1],
            b.lds_meetings[0],
            b.lds_meetings[1]
        );
        if let Some(d) = &dir {
            let text: Vec<String> = crate::gfx10::decode(&native.code)
                .map(|insts| {
                    insts.iter().map(|i| format!("{:06x}: {}", i.offset, i.text(native.wave64))).collect()
                })
                .unwrap_or_default();
            std::fs::write(d.join(format!("{h:016x}.txt")), text.join("\n")).unwrap();
            std::fs::write(d.join(format!("{h:016x}.slow.dxil")), &a.dxil).unwrap();
            std::fs::write(d.join(format!("{h:016x}.fast.dxil")), &b.dxil).unwrap();
        }
    }
    println!(
        "LDS TOTAL programs {programs} made {} left {} -> made {} left {}",
        slow[0], slow[1], fast[0], fast[1]
    );
    lower::TEST_HOST_WAVE32.set(was);
}
