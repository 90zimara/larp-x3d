//! `LARP_RT_REHYDRATE_SLIM` (off by default; `compact`, `positions`, or `1` for both): less
//! card memory for the host's ray-tracing structures, for cards of 6-12 GB.
//!
//! Why (the parlour logs, larp-dilih 1.3, `larp-research/parlour-vram.md` 1.2): entering one
//! interior the title rehydrated about 14,000 bottom levels in 15 s on a 5080 (`rehydrates
//! 40.82 (106615 prims, 5.60 MB)` per frame at 14:00:54) and about 900 on a 3070, which went
//! past its budget. Each rehydrate is a full host build ([`super::rehydrated`]) into a slab
//! range of the prebuild's `ResultDataMaxSizeInBytes`, never compacted (the console's blob is
//! compact already, so the title asks for no compaction copy), and beside it a copy of its
//! triangles' positions, 36 bytes a triangle, in the positions' pool: 3.8 MB of copies a frame
//! on top of the 5.6 MB of structures there.
//!
//! - `compact`: a rehydrated bottom level the title did not ask to update (no `ALLOW_UPDATE`:
//!   an update writes in place and needs its full-size range, and the title updates no prebuilt
//!   structure anyway) is built with `ALLOW_COMPACTION` ([`compact_at_build`]), its compacted
//!   size written by the card into the build's post-build qword as for the title's own
//!   compactions. Once that qword is written (its build has run) and the structure has stood
//!   [`MIN_AGE`] frames unchanged ([`verdict`]), a later frame's first build call records a
//!   compacting copy into a new slab range of that size ([`compact_waiting`]); the layer's
//!   record of the structure is pointed at the new range only when the submission holding the
//!   copy has finished on the card ([`Swap`], `crate::host::retire`), and only if the record is
//!   still the very build that was copied (same slab range and post-build qword: a rehydrate
//!   again in place, a release of its memory or the structure cache taking it abandons the
//!   swap, counted). The old range goes back through the slabs' own path ([`super::Lease`]):
//!   once no top level built while it was mapped, and no list that used it, holds it. At most
//!   [`MOST_A_FRAME`] copies a frame, no CPU wait: nothing is read back but a qword the card
//!   already wrote.
//! - `positions`: no bottom level's copy of positions is written while no replacement shader
//!   in use reads the copies (`crate::shader_replace::positions_read`: none of the replacements
//!   read at the start binds the pool, `u254 space1`, e.g. `LARP_SHADER_REPLACE=0`). They are
//!   read by nothing else (the pool is bound only for a replacement whose `.views` declares
//!   `positions`). With the shipped replacements this saves nothing: the reflections' V-buffer
//!   traces (six programs) read them for every hit, so the copies are kept and the line says
//!   so. The top levels' instance arrays (4 bytes an instance) are kept either way.
//!
//! **Picture risk.** A mapping moved early (before the copy has run) would have top levels
//! built over a range that holds no structure yet; one moved to a copy of the wrong build would
//! name other geometry. Either shows as ray-traced shadows or reflections missing, flickering
//! or garbled on the props of an interior just entered, and at worst a card fault (a
//! structure address with no structure behind it). The swap is made only after the card has
//! finished the copy's submission and only for the build that was copied, so the expected
//! cost is none; what to look at: the `LARP_RT_REHYDRATE_SLIM` line's "abandoned" counts (a
//! high "rebuilt or ended before the swap" means the title rehydrates the same names again
//! quickly: work spent for nothing, not a picture fault) and screenshots of reflections and
//! shadows on props right after entering an interior, against a run without the switch. With
//! `positions` and the copies wrongly left out, reflections would lose the hit triangle's
//! facing (the replacements' `rt_counts` "lanes with positions" fall to 0); the line says
//! whether a replacement in use reads them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;

use super::{Lease, PostBuild, Structure};
use crate::host::HostList;

/// The switch's two parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Slim {
    /// Rehydrated bottom levels compacted ([`compact_waiting`]).
    pub(super) compact: bool,
    /// Bottom levels' copies of positions left out while nothing reads them.
    pub(super) positions: bool,
}

/// `LARP_RT_REHYDRATE_SLIM`'s value: unset, empty, `0` or `off` none; `1`, `on` or `both`
/// both; else the words `compact` and `positions`, one or both (joined by `,` or `+`).
fn parse(text: Option<&str>) -> Result<Slim, String> {
    let text = text.map(str::trim).unwrap_or_default();
    match text {
        "" | "0" | "off" => return Ok(Slim::default()),
        "1" | "on" | "both" => return Ok(Slim { compact: true, positions: true }),
        _ => {}
    }
    let mut slim = Slim::default();
    for word in text.split([',', '+']).map(str::trim) {
        match word {
            "compact" => slim.compact = true,
            "positions" => slim.positions = true,
            _ => return Err(text.to_owned()),
        }
    }
    Ok(slim)
}

/// The switch, read once (said once; its exit line registered when on).
pub(super) fn slim() -> Slim {
    static SLIM: OnceLock<Slim> = OnceLock::new();
    *SLIM.get_or_init(|| {
        let text = std::env::var("LARP_RT_REHYDRATE_SLIM").ok();
        let slim = parse(text.as_deref()).unwrap_or_else(|bad| {
            tracing::warn!("LARP_RT_REHYDRATE_SLIM={bad} is not 0, compact, positions or 1; off");
            Slim::default()
        });
        if slim != Slim::default() {
            tracing::info!(
                compact = slim.compact,
                positions = slim.positions,
                "LARP_RT_REHYDRATE_SLIM: rehydrated bottom levels compacted once built (compact), copies of positions \
                 left out while no replacement in use reads them (positions)"
            );
            crate::stall::on_exit(at_exit);
        }
        slim
    })
}

/// The title's `ALLOW_UPDATE` and `PERFORM_UPDATE` build flags.
const ALLOW_UPDATE: u32 = 0x1;
const PERFORM_UPDATE: u32 = 0x20;

/// Whether a rehydrate's structure (`top`, the title's build `flags`) is built with
/// `ALLOW_COMPACTION` to be compacted later: with `compact` on, a bottom level the title did
/// not build to be updated (an update needs its full-size range; a compacted structure is
/// smaller).
pub(super) fn compact_at_build(compact: bool, top: bool, flags: u32) -> bool {
    compact && !top && flags & (ALLOW_UPDATE | PERFORM_UPDATE) == 0
}

/// Frames a rehydrated structure stands unchanged before it is compacted: one the title
/// rehydrates again at once (its bursts repeat names within a few frames) is not copied for
/// nothing. Also covers the frames its build takes to run.
const MIN_AGE: u64 = 30;
/// Frames after which a structure whose compacted size the card never wrote (its list did not
/// run) stops being waited for.
const GIVE_UP: u64 = 3600;
/// Compaction copies recorded a frame, the most (a burst of 40 rehydrates a frame is caught
/// up with shortly after it ends).
const MOST_A_FRAME: usize = 128;
/// Structures waiting, the most; past it the oldest go uncompacted (counted).
const MOST_WAITING: usize = 1 << 16;
/// A compaction must save this many bytes and an eighth of the structure's range.
const MIN_SAVED: u64 = 1024;

/// What to do with a waiting structure.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    /// Not [`MIN_AGE`] frames old: wait.
    Young,
    /// Its compacted size is not written yet: wait.
    Unread,
    /// Waited [`GIVE_UP`] frames for its compacted size: go.
    GiveUp,
    /// The compacted range would not save enough ([`MIN_SAVED`]), or the size is not credible.
    NotWorth,
    /// Compact into a range of this many bytes.
    Compact(u64),
}

/// The verdict on a structure `age` frames after its build, of a range of `size` bytes, whose
/// compacted size the card wrote as `written` (0: not yet).
fn verdict(age: u64, size: u64, written: u64) -> Verdict {
    if age < MIN_AGE {
        return Verdict::Young;
    }
    if written == 0 {
        return if age > GIVE_UP { Verdict::GiveUp } else { Verdict::Unread };
    }
    let len = written.next_multiple_of(256);
    let saved = size.saturating_sub(len);
    if written > size || saved < MIN_SAVED || saved * 8 < size { Verdict::NotWorth } else { Verdict::Compact(len) }
}

/// A rehydrated structure waiting to be compacted: its name, and the build it was (its slab
/// range and post-build qword; weak, so that waiting keeps neither, and the addresses stay
/// unique while waiting).
struct Waiting {
    name: u64,
    lease: Weak<Lease>,
    post: Weak<PostBuild>,
    slot: u32,
    /// The frame of its build's recording.
    at: u64,
}

/// In build order (so in frame order).
static WAITING: Mutex<VecDeque<Waiting>> = Mutex::new(VecDeque::new());

/// The frame [`compact_waiting`] last looked at the waiting ones.
static LOOKED: AtomicU64 = AtomicU64::new(u64::MAX);

/// Counts since the line ([`S`]) and since the start ([`T`]).
const S_COMPACTED: usize = 0;
const S_FROM: usize = 1;
const S_TO: usize = 2;
/// Swaps abandoned: the record was rebuilt, ended or cached before the copy had run.
const S_CHANGED: usize = 3;
/// Swaps abandoned: the list holding the copy was let go without running.
const S_UNRUN: usize = 4;
/// Waiting ones whose compacted size was never written ([`GIVE_UP`]).
const S_UNREAD: usize = 5;
/// Copies not recorded: no slab range for the compacted size.
const S_NO_RANGE: usize = 6;
const S_NOT_WORTH: usize = 7;
/// Waiting ones that ended or were rebuilt before their copy (nothing was spent on them).
const S_ENDED: usize = 8;
/// Waiting ones let go past [`MOST_WAITING`].
const S_OVERFLOW: usize = 9;
const S_POSITIONS: usize = 10;
const S_POSITION_BYTES: usize = 11;
const COUNTS: usize = 12;
static S: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static T: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
/// Copies recorded whose swap has not been made or abandoned yet.
static IN_FLIGHT: AtomicU64 = AtomicU64::new(0);

fn add(at: usize, n: u64) {
    S[at].fetch_add(n, Ordering::Relaxed);
    T[at].fetch_add(n, Ordering::Relaxed);
}

/// Whether the record `s` is still the build of slab range `lease` whose compacted size is in
/// qword `slot` of `post`, and the structure cache does not keep its range (other names may
/// map it).
fn same(s: &Structure, lease: &Arc<Lease>, post: &Arc<PostBuild>, slot: u32) -> bool {
    !s.top
        && s.lease.as_ref().is_some_and(|l| Arc::ptr_eq(l, lease))
        && s.compacted.as_ref().is_some_and(|c| Arc::ptr_eq(&c.0, post) && c.1 == slot)
        && !lease.cached.load(Ordering::Relaxed)
}

/// The rehydrate at `name` was recorded into the slab range `lease`, built with
/// `ALLOW_COMPACTION`, its compacted size to come in `post`: it waits to be compacted.
/// (Called under [`super::MAP`]'s lock: [`WAITING`]'s is taken after it, never before.)
pub(super) fn wait(name: u64, lease: &Arc<Lease>, post: &(Arc<PostBuild>, u32)) {
    let w = Waiting {
        name,
        lease: Arc::downgrade(lease),
        post: Arc::downgrade(&post.0),
        slot: post.1,
        at: crate::frame::current(),
    };
    let gone = {
        let mut q = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        q.push_back(w);
        (q.len() > MOST_WAITING).then(|| q.pop_front()).flatten()
    };
    if gone.is_some() {
        add(S_OVERFLOW, 1);
    }
}

/// A compaction to record: the name, the build copied (its range, post-build buffer and qword,
/// card address and buffer) and the compacted size.
struct Job {
    name: u64,
    lease: Arc<Lease>,
    post: Arc<PostBuild>,
    slot: u32,
    from_gpu: u64,
    from_size: u64,
    written: u64,
}

/// At a build call's recording on `l`, once a frame: the waiting structures old enough whose
/// compacted size the card has written get a compacting copy into a new range of that size,
/// recorded on `l` ([`MOST_A_FRAME`] at most; the rest wait). Each copy's [`Swap`] is armed
/// when `l` is submitted and made when that submission has finished.
pub(super) fn compact_waiting(l: &HostList) {
    let now = crate::frame::current();
    if LOOKED.swap(now, Ordering::Relaxed) == now {
        return;
    }
    // The old enough, from the front (the queue is in frame order).
    let taken: Vec<Waiting> = {
        let mut q = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        let n = q.iter().take_while(|w| now.saturating_sub(w.at) >= MIN_AGE).count();
        q.drain(..n).collect()
    };
    if taken.is_empty() {
        return;
    }
    let mut back = Vec::new();
    let mut jobs = Vec::new();
    let mut held = Vec::new();
    {
        let m = super::map_read();
        for w in taken {
            let (Some(lease), Some(post)) = (w.lease.upgrade(), w.post.upgrade()) else {
                add(S_ENDED, 1);
                continue;
            };
            let Some(s) = m.as_ref().and_then(|m| m.get(&w.name)).filter(|s| same(s, &lease, &post, w.slot)) else {
                add(S_ENDED, 1);
                // (dropped after the map's lock: it may be the range's last holder)
                held.push(lease);
                continue;
            };
            if jobs.len() >= MOST_A_FRAME {
                back.push(w);
                continue;
            }
            let written = s.compacted.as_ref().map_or(0, Structure::qword);
            match verdict(now.saturating_sub(w.at), s.size, written) {
                Verdict::Young | Verdict::Unread => back.push(w),
                Verdict::GiveUp => add(S_UNREAD, 1),
                Verdict::NotWorth => add(S_NOT_WORTH, 1),
                Verdict::Compact(_) => jobs.push(Job {
                    name: w.name,
                    lease,
                    post,
                    slot: w.slot,
                    from_gpu: s.gpu,
                    from_size: s.size,
                    written,
                }),
            }
        }
    }
    drop(held);
    if !back.is_empty() {
        let mut q = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        for w in back.into_iter().rev() {
            q.push_front(w);
        }
    }
    if jobs.is_empty() {
        return;
    }
    // The new ranges (no lock of this module held: a slab may be made).
    let jobs: Vec<(Job, Arc<Lease>)> = jobs
        .into_iter()
        .filter_map(|j| match Lease::take(j.written) {
            Some(new) => Some((j, Arc::new(new))),
            None => {
                add(S_NO_RANGE, 1);
                None
            }
        })
        .collect();
    if jobs.is_empty() {
        return;
    }
    l.uses_structures();
    crate::cardzones::own(l, "layer: ray-tracing rehydrate compactions (LARP_RT_REHYDRATE_SLIM)");
    l.noted_barrier();
    // SAFETY: an open list. One barrier before the copies: their sources were built in
    // submissions that have finished (the card wrote their compacted sizes) and their
    // destinations are ranges no list holds, so none is needed for them; it orders them after
    // anything of this list's before, should a driver read it otherwise.
    unsafe { l.list7.ResourceBarrier(&[super::uav_barrier()]) };
    for (job, new) in jobs {
        // SAFETY: an open list; both ranges' buffers live while the list holds them (below).
        unsafe {
            l.list7.CopyRaytracingAccelerationStructure(
                new.gpu,
                job.from_gpu,
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT,
            );
        }
        // The source's range and the new one stay theirs until the list is reset, should the
        // structure end or the swap be abandoned first.
        l.keep(&job.lease.resource);
        l.keep(&new.resource);
        l.hold(Box::new(job.lease.clone()));
        l.hold(Box::new(new.clone()));
        IN_FLIGHT.fetch_add(1, Ordering::Relaxed);
        let swap = Swap {
            name: job.name,
            old: job.lease,
            post: job.post,
            slot: job.slot,
            from: job.from_size,
            new: Some(new),
            armed: false,
        };
        // Armed at the list's submission; made when that submission has finished. A list let go
        // without running drops it unarmed: abandoned.
        let swap = Mutex::new(Some(swap));
        l.defer_host(move || {
            if let Some(mut s) = swap.lock().unwrap_or_else(|e| e.into_inner()).take() {
                s.armed = true;
                crate::host::retire(s);
            }
        });
    }
}

/// A compaction copy recorded: dropped armed once the submission holding it has finished (the
/// copy has run), it points the record at `name` to the new range when the record is still the
/// build that was copied; else (or dropped unarmed: the list did not run) abandoned, and the
/// new range goes back when the list that wrote it is reset.
struct Swap {
    name: u64,
    old: Arc<Lease>,
    post: Arc<PostBuild>,
    slot: u32,
    /// The old range's bytes.
    from: u64,
    new: Option<Arc<Lease>>,
    armed: bool,
}

impl Drop for Swap {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
        let Some(new) = self.new.take() else { return };
        if !self.armed {
            add(S_UNRUN, 1);
            return;
        }
        let to = new.len;
        let old = {
            let mut m = super::map();
            let Some(s) =
                m.as_mut().and_then(|m| m.get_mut(&self.name)).filter(|s| same(s, &self.old, &self.post, self.slot))
            else {
                add(S_CHANGED, 1);
                return;
            };
            s.resource = new.resource.clone();
            s.gpu = new.gpu;
            s.size = to;
            // (compacted: not compacted again; its compacted size is its size)
            s.compactable = false;
            s.compacted = None;
            s.updated = None;
            let old = s.lease.replace(new);
            // The top levels built from now on name the new range ([`super::live`]).
            super::BOTTOMS.fetch_add(1, Ordering::Relaxed);
            crate::rtbuilds::bottom_changed();
            old
        };
        add(S_COMPACTED, 1);
        add(S_FROM, self.from);
        add(S_TO, to);
        // (the old range goes when its last holder does: the top levels built over it, the
        // lists that used it)
        drop(old);
    }
}

/// A bottom level's copy of positions was not written ([`slim`] `positions`): `bytes` saved.
pub(super) fn positions_skipped(bytes: u64) {
    add(S_POSITIONS, 1);
    add(S_POSITION_BYTES, bytes);
}

/// Whether bottom levels' copies of positions are left out: `positions` on and no replacement
/// in use reads them.
pub(super) fn skip_positions() -> bool {
    slim().positions && !crate::shader_replace::positions_read()
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}

/// The counts `c` as the line says them.
fn text(c: &[u64; COUNTS], slim: Slim, read: bool) -> String {
    let compact = if slim.compact {
        format!(
            "rehydrates compacted {} ({:.1} MB -> {:.1} MB, {:.1} MB saved), not worth it {}, ended or rebuilt before \
             their copy {}, abandoned {} (rebuilt or ended before the swap {}, list not run {}, compacted size never \
             written {}, no range {}, waiting past the cap {})",
            c[S_COMPACTED],
            mb(c[S_FROM]),
            mb(c[S_TO]),
            mb(c[S_FROM].saturating_sub(c[S_TO])),
            c[S_NOT_WORTH],
            c[S_ENDED],
            c[S_CHANGED] + c[S_UNRUN] + c[S_UNREAD] + c[S_NO_RANGE] + c[S_OVERFLOW],
            c[S_CHANGED],
            c[S_UNRUN],
            c[S_UNREAD],
            c[S_NO_RANGE],
            c[S_OVERFLOW],
        )
    } else {
        "compaction off".to_owned()
    };
    let positions = match (slim.positions, read) {
        (false, _) => "copies of positions: written (positions off)".to_owned(),
        (true, true) => "copies of positions: kept (a replacement in use reads them)".to_owned(),
        (true, false) => format!(
            "copies of positions not written {} ({:.1} MB saved)",
            c[S_POSITIONS],
            mb(c[S_POSITION_BYTES])
        ),
    };
    format!("{compact}; {positions}")
}

/// The switch's value as the line names it.
fn named(slim: Slim) -> &'static str {
    match (slim.compact, slim.positions) {
        (true, true) => "1",
        (true, false) => "compact",
        _ => "positions",
    }
}

/// The 5 s line (info; only with the switch on): the counts since the last line, what waits
/// and is in flight now, and the run's compacted MB saved so far.
pub(super) fn log() {
    let c = S.each_ref().map(|v| v.swap(0, Ordering::Relaxed));
    let slim = slim();
    if slim == Slim::default() {
        return;
    }
    let waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner()).len();
    let total = |i: usize| T[i].load(Ordering::Relaxed);
    tracing::info!(
        "LARP_RT_REHYDRATE_SLIM={} in the last 5 s: {}; waiting {waiting}, copies in flight {}; so far {:.1} MB of \
         structures and {:.1} MB of copies of positions saved",
        named(slim),
        text(&c, slim, crate::shader_replace::positions_read()),
        IN_FLIGHT.load(Ordering::Relaxed),
        mb(total(S_FROM).saturating_sub(total(S_TO))),
        mb(total(S_POSITION_BYTES)),
    );
}

/// The run's totals, at its end.
fn at_exit() {
    let c = T.each_ref().map(|v| v.load(Ordering::Relaxed));
    let slim = slim();
    tracing::info!(
        "LARP_RT_REHYDRATE_SLIM={} (at exit, the whole run): {}",
        named(slim),
        text(&c, slim, crate::shader_replace::positions_read())
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_its_values() {
        let both = Slim { compact: true, positions: true };
        assert_eq!(parse(None), Ok(Slim::default()));
        for off in ["", "0", "off", " 0 "] {
            assert_eq!(parse(Some(off)), Ok(Slim::default()), "{off:?}");
        }
        for on in ["1", "on", "both", "compact,positions", "positions+compact", " compact , positions "] {
            assert_eq!(parse(Some(on)), Ok(both), "{on:?}");
        }
        assert_eq!(parse(Some("compact")), Ok(Slim { compact: true, positions: false }));
        assert_eq!(parse(Some("positions")), Ok(Slim { compact: false, positions: true }));
        assert_eq!(parse(Some("2")), Err("2".to_owned()));
        assert_eq!(parse(Some("compact,shadows")), Err("compact,shadows".to_owned()));
    }

    #[test]
    fn only_bottom_levels_without_updates_are_built_to_compact() {
        const PREFER_FAST_TRACE: u32 = 0x4;
        assert!(compact_at_build(true, false, 0));
        assert!(compact_at_build(true, false, PREFER_FAST_TRACE));
        assert!(!compact_at_build(false, false, 0), "switch off");
        assert!(!compact_at_build(true, true, 0), "a top level");
        assert!(!compact_at_build(true, false, ALLOW_UPDATE), "updatable");
        assert!(!compact_at_build(true, false, PERFORM_UPDATE | ALLOW_UPDATE), "an update");
        assert!(!compact_at_build(true, false, PERFORM_UPDATE), "an update");
    }

    #[test]
    fn the_verdict_waits_then_compacts_what_saves_enough() {
        let size = 64 << 10;
        assert_eq!(verdict(MIN_AGE - 1, size, 20_000), Verdict::Young);
        assert_eq!(verdict(MIN_AGE, size, 0), Verdict::Unread);
        assert_eq!(verdict(GIVE_UP, size, 0), Verdict::Unread);
        assert_eq!(verdict(GIVE_UP + 1, size, 0), Verdict::GiveUp);
        // on 256 bytes
        assert_eq!(verdict(MIN_AGE, size, 20_000), Verdict::Compact(20_224));
        // an eighth of the range at least
        assert_eq!(verdict(MIN_AGE, size, size - size / 8), Verdict::Compact(size - size / 8));
        assert_eq!(verdict(MIN_AGE, size, size - size / 8 + 1), Verdict::NotWorth);
        // a small range: MIN_SAVED bytes at least
        assert_eq!(verdict(MIN_AGE, 2048, 1024), Verdict::Compact(1024));
        assert_eq!(verdict(MIN_AGE, 2048, 1280), Verdict::NotWorth);
        // a size larger than the range is not credible
        assert_eq!(verdict(MIN_AGE, size, size + 1), Verdict::NotWorth);
        assert_eq!(verdict(MIN_AGE, size, size), Verdict::NotWorth);
    }

    #[test]
    fn the_line_says_what_was_saved() {
        let mut c = [0u64; COUNTS];
        c[S_COMPACTED] = 3;
        c[S_FROM] = 3 << 20;
        c[S_TO] = 1 << 20;
        c[S_CHANGED] = 1;
        c[S_UNRUN] = 2;
        c[S_POSITIONS] = 4;
        c[S_POSITION_BYTES] = 5 << 19;
        let both = Slim { compact: true, positions: true };
        let t = text(&c, both, false);
        assert!(t.starts_with("rehydrates compacted 3 (3.0 MB -> 1.0 MB, 2.0 MB saved)"), "{t}");
        assert!(t.contains("abandoned 3 (rebuilt or ended before the swap 1, list not run 2,"), "{t}");
        assert!(t.ends_with("copies of positions not written 4 (2.5 MB saved)"), "{t}");
        assert!(text(&c, both, true).ends_with("kept (a replacement in use reads them)"));
        let t = text(&c, Slim { compact: false, positions: true }, false);
        assert!(t.starts_with("compaction off; "), "{t}");
        assert_eq!(named(both), "1");
        assert_eq!(named(Slim { compact: true, positions: false }), "compact");
        assert_eq!(named(Slim { compact: false, positions: true }), "positions");
    }
}
