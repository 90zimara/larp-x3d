//! Which programs store NaNs (`LARP_NAN_COUNT=1`, off by default; read once).
//!
//! With the switch, translated programs count the colour exports and image stores of floats
//! that hold a NaN (`larp_shader::emit` `lower/nancount.rs`) into a buffer of ours in the PC's
//! memory, bound at their root UAV `SLOT_NAN_COUNTS`: each program adds to two dwords, one in
//! each of two tables, picked by two separate parts of its hash. A program's count is the
//! smaller of its two: another program that shares one of them adds only to that one, so the
//! count names the program that stored (two programs sharing both are said as such). Every 5 s
//! of play a line names the programs with the most NaN stores a frame, by the hash a program is
//! known by, its stage and its name in the container, and says the `LARP_NAN_SCRUB=` value that
//! scrubs them. A port of the earlier DILIH runtime's `DILIH_NAN_METER`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use larp_shader::emit::{NAN_TABLE, nan_count_on, nan_slots};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

struct Counts {
    _buffer: ID3D12Resource,
    gpu: u64,
    data: *const u32,
}
// SAFETY: a mapped buffer that lives as long as the process; read with volatile loads.
unsafe impl Send for Counts {}
// SAFETY: as above.
unsafe impl Sync for Counts {}

const DWORDS: usize = 2 * NAN_TABLE as usize;

fn counts() -> Option<&'static Counts> {
    static MADE: OnceLock<Option<Counts>> = OnceLock::new();
    MADE.get_or_init(|| {
        if !nan_count_on() {
            return None;
        }
        let host = crate::host::host()?;
        let (buffer, data) = host.shared_buffer(crate::hostmem::Pool::Diagnostics, DWORDS as u64 * 4)?;
        // SAFETY: the mapping of a buffer of that many bytes.
        unsafe { std::ptr::write_bytes(data, 0, DWORDS * 4) };
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        tracing::info!(
            "NaN count on (LARP_NAN_COUNT=1): colour exports and image stores of NaNs counted per program; a line every 5 s"
        );
        Some(Counts { _buffer: buffer, gpu, data: data.cast() })
    })
    .as_ref()
}

/// The counts' address for a program's root UAV; `None` (the dispatch or draw is dropped) when
/// the buffer could not be made.
pub(crate) fn gpu() -> Option<u64> {
    counts().map(|c| c.gpu)
}

/// A program seen: its hash (as logged), stage, name in its container, and its two dwords.
struct Program {
    hash: String,
    stage: &'static str,
    name: Option<String>,
    slots: [u32; 2],
}

static SEEN: Mutex<Vec<Program>> = Mutex::new(Vec::new());

/// The program's name in its container: the first `CS_`, `PS_`, `VS_`, `GS_`, `HS_`, `DS_`,
/// `MS_` or `AS_` (not inside a longer word) followed by at least four name characters,
/// `_Wrapped` left off. Pure, for testing.
fn name_in(container: &[u8]) -> Option<String> {
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut i = 0;
    while i + 3 < container.len() {
        let w = &container[i..i + 3];
        let start = matches!(w[0], b'C' | b'P' | b'V' | b'G' | b'H' | b'D' | b'M' | b'A')
            && w[1] == b'S'
            && w[2] == b'_'
            && (i == 0 || !word(container[i - 1]));
        if start {
            let end = container[i..].iter().position(|&b| !word(b)).map_or(container.len(), |n| i + n);
            if end - i > 6 {
                let mut name = String::from_utf8_lossy(&container[i..end]).into_owned();
                if name.ends_with("_Wrapped") {
                    name.truncate(name.len() - "_Wrapped".len());
                }
                return Some(name);
            }
            i = end;
        }
        i += 1;
    }
    None
}

/// A program's container was seen (`crate::pipeline`): noted for the names, with the switch on.
pub(crate) fn seen(hash: &str, stage: &'static str, container: &[u8]) {
    if !nan_count_on() {
        return;
    }
    let Ok(h) = u64::from_str_radix(hash, 16) else { return };
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.push(Program { hash: hash.to_owned(), stage, name: name_in(container), slots: nan_slots(h) });
}

/// Each program's stores since the last report, `(index, stores, those sharing both its dwords)`,
/// the most first, at most `n`: the smaller of what its two dwords gained. Pure, for testing.
fn ranked(slots: &[[u32; 2]], gained: impl Fn(u32) -> u32, n: usize) -> Vec<(usize, u32, Vec<usize>)> {
    let mut out: Vec<(usize, u32, Vec<usize>)> = slots
        .iter()
        .enumerate()
        .filter_map(|(k, s)| {
            let d = gained(s[0]).min(gained(s[1]));
            (d > 0).then(|| (k, d, slots.iter().enumerate().filter(|&(j, t)| j != k && t == s).map(|(j, _)| j).collect()))
        })
        .collect();
    out.sort_by_key(|t| std::cmp::Reverse(t.1));
    out.truncate(n);
    out
}

/// The last report's time and frame, and each counted dword's value then.
type Last = Option<(std::time::Instant, u64, HashMap<u32, u32>)>;

/// Counts a presented frame; every 5 s, the line.
pub(crate) fn presented() {
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    static LAST: Mutex<Last> = Mutex::new(None);
    let Some(c) = counts() else { return };
    let frames = FRAMES.fetch_add(1, Relaxed) + 1;
    let now = std::time::Instant::now();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: the mapping holds DWORDS dwords; the card adds to them meanwhile.
    let read = |k: u32| unsafe { c.data.add((k as usize).min(DWORDS - 1)).read_volatile() };
    let Some((since, at_frame, before)) = last.as_ref() else {
        *last = Some((now, frames, HashMap::new()));
        return;
    };
    if now.duration_since(*since).as_secs_f32() < 5.0 {
        return;
    }
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let slots: Vec<[u32; 2]> = seen.iter().map(|p| p.slots).collect();
    let values: HashMap<u32, u32> = slots.iter().flatten().map(|&k| (k, read(k))).collect();
    let gained = |k: u32| values.get(&k).copied().unwrap_or(0).wrapping_sub(before.get(&k).copied().unwrap_or(0));
    let span = (frames - *at_frame).max(1);
    let top = ranked(&slots, gained, 12);
    if top.is_empty() {
        tracing::info!("NaN count: no NaN stored in the last {span} frames");
    } else {
        let named: Vec<String> = top
            .iter()
            .map(|(k, stores, twins)| {
                let p = &seen[*k];
                let mut who = format!("{} ({}{})", p.hash, p.stage, p.name.as_deref().map(|n| format!(" {n}")).unwrap_or_default());
                if !twins.is_empty() {
                    let others: Vec<&str> = twins.iter().map(|&j| seen[j].hash.as_str()).collect();
                    who += &format!(" [shares both counters with {}]", others.join(", "));
                }
                format!("{who}: {:.1}", f64::from(*stores) / span as f64)
            })
            .collect();
        let hashes: Vec<&str> = top.iter().map(|(k, _, _)| seen[*k].hash.as_str()).collect();
        tracing::info!(
            "NaN count (stores of NaNs a frame, the most first, over {span} frames): {}; to scrub them: LARP_NAN_SCRUB={}",
            named.join("; "),
            hashes.join(",")
        );
    }
    drop(seen);
    *last = Some((now, frames, values));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_counts_the_smaller_of_its_two() {
        // 0 and 1 share their first dword; only 0 stored (its second gained too).
        let slots = [[5, 100], [5, 200], [7, 300]];
        let gained = |k: u32| match k {
            5 | 100 => 60,
            7 => 3,
            300 => 2,
            _ => 0,
        };
        let top = ranked(&slots, gained, 5);
        assert_eq!(top.iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), vec![(0, 60), (2, 2)]);
        assert!(top.iter().all(|t| t.2.is_empty()));
        // Two programs on the same two dwords are said as such.
        let both = ranked(&[[1, 9], [1, 9]], |k| u32::from(k == 1 || k == 9), 5);
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].2, vec![1]);
        assert!(ranked(&slots, |_| 0, 5).is_empty());
    }

    #[test]
    fn names_from_the_container() {
        assert_eq!(
            name_in(b"\0\x01CS_ScreenSpaceBentConesCheckerboard_d66945e6_Wrapped\0more"),
            Some("CS_ScreenSpaceBentConesCheckerboard_d66945e6".to_owned())
        );
        assert_eq!(name_in(b"xx PS_Trail_Static_Geo_1f38d2c5\0"), Some("PS_Trail_Static_Geo_1f38d2c5".to_owned()));
        assert_eq!(name_in(b"ABCS_no CS_ab"), None);
        assert_eq!(name_in(b""), None);
    }
}
