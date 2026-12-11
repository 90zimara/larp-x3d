//! `LARP_ASYNC_COMPUTE=1` (off by default): the title's compute queues run
//! in parallel with its graphics queue on the card.
//!
//! Off, the host queue the title's compute queues' submissions run on
//! (`crate::queues::COMPUTE`) is a second DIRECT queue, and with more than
//! five recording threads the title's own async compute is switched off
//! (`apps/larp` `subrender.rs`), so its compute work is recorded into its
//! graphics lists and runs in series with them. On:
//!
//! - the title keeps its async compute (the recording threads stay at the
//!   title's five unless `LARP_SUBRENDER_WORKERS` asks for more; see
//!   `apps/larp` `subrender.rs` for why more than five turn it off);
//! - host queue [`crate::queues::COMPUTE`] is made of type
//!   `D3D12_COMMAND_LIST_TYPE_COMPUTE`, which the card can run beside the
//!   graphics queue;
//! - the host lists of the title's compute lists, their preludes, their
//!   lists behind and the layer's lists that run in the same submissions
//!   (a title list's wait for earlier work recorded again, the compare of
//!   copies in the card's memory) are compute lists, on allocators of that
//!   type (`crate::allocators::COMPUTE`);
//! - every barrier recorded into a compute list is made fit for it
//!   ([`fit_pair`]): sync scopes of the graphics stages become ALL, accesses
//!   of the graphics stages are left out (an access left empty becomes any,
//!   COMMON, on both sides). A texture layout a compute queue cannot hold
//!   (target, depth, resolve, the direct queue's own) is recorded as it is
//!   and counted ([`BAD_LAYOUT`]): it cannot be moved without changing the
//!   order of the title's work;
//! - work of the layer's own that only a graphics list can record (the
//!   copies between a depth texture and its colour twin, the pass that
//!   draws a twin into a depth plane) is left out of a compute list and
//!   counted ([`SKIPPED`]);
//! - a list whose type is not its queue's is left out of the
//!   `ExecuteCommandLists` call and counted ([`MISMATCH`]): D3D12 refuses
//!   the whole call otherwise.
//!
//! The waits between the two host queues are the ones the layer already
//! places (`crate::queues`, `crate::host::Host::order`): fence waits, which
//! a compute queue takes as a direct one does. The layer's sends ahead of a
//! submission go to the graphics queue as before, and the compute queue
//! waits for them.
//!
//! Needs the submissions sent ahead (`crate::host::late`, i.e. no
//! `LARP_GPU_TIMING`) and two host queues (no `LARP_ONE_QUEUE=1`): with
//! either missing it stays off (said at the start).
//!
//! The counters [`BAD_LAYOUT`], [`SKIPPED`] and [`MISMATCH`] must stay 0;
//! the line every 5 s says them ([`report`]).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

// D3D12_BARRIER_SYNC bits a compute list cannot name: DRAW, INDEX_INPUT,
// VERTEX_SHADING, PIXEL_SHADING, DEPTH_STENCIL, RENDER_TARGET, RESOLVE
// (DirectX-Specs `D3D12EnhancedBarriers.md`, "Command Queue Sync
// Compatibility"; PREDICATION shares its bit with EXECUTE_INDIRECT, which a
// compute list has).
pub(crate) const GRAPHICS_SYNC: u32 = 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x400;
// D3D12_BARRIER_ACCESS bits a compute list cannot name: VERTEX_BUFFER,
// INDEX_BUFFER, RENDER_TARGET, DEPTH_STENCIL_WRITE, DEPTH_STENCIL_READ,
// STREAM_OUTPUT, RESOLVE_DEST, RESOLVE_SOURCE, SHADING_RATE_SOURCE and the
// video ones ("Command Queue Access Compatibility").
pub(crate) const GRAPHICS_ACCESS: u32 = 0x1
    | 0x4
    | 0x8
    | 0x20
    | 0x40
    | 0x100
    | 0x1000
    | 0x2000
    | 0x1_0000
    | 0x2_0000
    | 0x4_0000
    | 0x8_0000
    | 0x10_0000
    | 0x20_0000
    | 0x40_0000;
const SYNC_NONE: u32 = 0;
const SYNC_ALL: u32 = 0x1;
const ACCESS_COMMON: u32 = 0;
const NO_ACCESS: u32 = 0x8000_0000;

/// Whether async compute is on (`LARP_ASYNC_COMPUTE=1`, with the
/// submissions sent ahead and two host queues). Read once; the first read
/// says the state in the log (the host's making reads it).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var_os("LARP_ASYNC_COMPUTE").is_some_and(|v| v == "1");
        if !asked {
            tracing::info!(
                "async compute: off (LARP_ASYNC_COMPUTE unset): the host queue of the title's compute queues is a \
                 direct queue, as before"
            );
            return false;
        }
        if std::env::var_os("LARP_ONE_QUEUE").is_some_and(|v| v == "1") {
            tracing::warn!("async compute: off: LARP_ASYNC_COMPUTE=1 needs two host queues, and LARP_ONE_QUEUE=1 is set");
            return false;
        }
        if !crate::host::late() {
            tracing::warn!(
                "async compute: off: LARP_ASYNC_COMPUTE=1 needs the submissions sent ahead, and LARP_GPU_TIMING is set"
            );
            return false;
        }
        tracing::info!(
            "async compute: on (LARP_ASYNC_COMPUTE=1): the title's compute queues run on a host queue of type COMPUTE, \
             beside the graphics queue; their host lists are compute lists. Every 5 s a line counts what went there; \
             its last three counts must stay 0"
        );
        true
    })
}

/// The allocator kind (`crate::allocators`) of the host lists of a title
/// list of D3D12 type `kind` (2: compute).
pub(crate) fn title_list_kind(kind: u32) -> usize {
    if kind == 2 && on() { crate::allocators::COMPUTE } else { crate::allocators::DIRECT }
}

/// The allocator kind of the lists of the layer's own that run on host
/// queue `queue` with a submission's lists.
pub(crate) fn queue_list_kind(queue: usize) -> usize {
    if queue == crate::queues::COMPUTE && on() { crate::allocators::COMPUTE } else { crate::allocators::DIRECT }
}

/// The allocator kind of an aside part (`crate::list::record_aside`) of a
/// title list of type `kind`: it runs on the other host queue.
pub(crate) fn aside_kind(kind: u32) -> usize {
    let queue = crate::queues::other(crate::queues::for_kind(kind));
    queue_list_kind(queue)
}

/// One side of a barrier (sync, access) made fit for a compute list, and
/// whether its access had to become any (COMMON) for want of the graphics
/// accesses it named alone.
fn fit_side(sync: u32, access: u32) -> (u32, u32, bool) {
    let sync = if sync & GRAPHICS_SYNC != 0 { SYNC_ALL } else { sync };
    if access == NO_ACCESS || access == ACCESS_COMMON {
        return (sync, access, false);
    }
    let kept = access & !GRAPHICS_ACCESS;
    if kept == 0 {
        // (any access: what the graphics stages did is a compute queue's to wait for only as "anything")
        (if sync == SYNC_NONE { SYNC_ALL } else { sync }, ACCESS_COMMON, true)
    } else {
        (sync, kept, false)
    }
}

/// A barrier's sync scopes and accesses (before, after) made fit for a
/// compute list ([`GRAPHICS_SYNC`], [`GRAPHICS_ACCESS`]); `None` if they fit
/// already. An access left empty becomes any (COMMON), and then so does the
/// other side's (D3D12 takes a global barrier whose access before is any
/// only with any after).
pub(crate) fn fit_pair(sync: [u32; 2], access: [u32; 2]) -> Option<([u32; 2], [u32; 2])> {
    let (s0, a0, w0) = fit_side(sync[0], access[0]);
    let (s1, a1, w1) = fit_side(sync[1], access[1]);
    let mut out = ([s0, s1], [a0, a1]);
    if w0 || w1 {
        for side in 0..2 {
            if out.1[side] != NO_ACCESS {
                out.1[side] = ACCESS_COMMON;
            }
        }
    }
    (out != (sync, access)).then_some(out)
}

/// Whether a compute list may take a texture to or from `layout`
/// ("Command Queue Layout Compatibility"): COMMON, GENERIC_READ,
/// UNORDERED_ACCESS, SHADER_RESOURCE, COPY_SOURCE, COPY_DEST, the compute
/// queue's own, and UNDEFINED (a discard, before). (The newer
/// DIRECT_QUEUE_GENERIC_READ_COMPUTE_QUEUE_ACCESSIBLE is not in the SDK the
/// layer builds against: counted, as a layout the title would not name.)
pub(crate) fn layout_fits(layout: u32) -> bool {
    matches!(layout, 0 | 1 | 3 | 6 | 7 | 8 | 24..=29 | u32::MAX)
}

// Legacy D3D12_RESOURCE_STATES a compute list cannot move a resource to
// or from: INDEX_BUFFER, RENDER_TARGET, DEPTH_WRITE, DEPTH_READ,
// PIXEL_SHADER_RESOURCE, STREAM_OUT, RESOLVE_DEST, RESOLVE_SOURCE,
// SHADING_RATE_SOURCE (so GENERIC_READ too, which holds two of them).
pub(crate) const GRAPHICS_STATES: u32 = 0x2 | 0x4 | 0x10 | 0x20 | 0x80 | 0x100 | 0x1000 | 0x2000 | 0x100_0000;

/// A legacy transition between `from` and `to` of the layer's own is about
/// to be recorded into a list, `compute` or not: counted with the layouts a
/// compute queue cannot hold ([`BAD_LAYOUT`]) where a compute list cannot
/// record it. Kept as it is: the texture is in that state.
pub(crate) fn legacy_transition(compute: bool, from: u32, to: u32) {
    if compute && (from | to) & GRAPHICS_STATES != 0 {
        fitted(0, 1);
    }
}

/// Since the last line: lists sent to the compute host queue and its
/// `ExecuteCommandLists` calls.
static SENT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Since the last line: barrier entries recorded into compute lists that
/// had to be made fit ([`fit_pair`]).
static FITTED: AtomicU64 = AtomicU64::new(0);
/// Since the start: texture barriers recorded into compute lists with a
/// layout a compute queue cannot hold ([`layout_fits`]). Must stay 0.
pub(crate) static BAD_LAYOUT: AtomicU64 = AtomicU64::new(0);
/// Since the start: work of the layer's own left out of a compute list as
/// only a graphics list can record it. Must stay 0.
pub(crate) static SKIPPED: AtomicU64 = AtomicU64::new(0);
/// Since the start: lists left out of an `ExecuteCommandLists` call as
/// their type is not their queue's. Must stay 0.
pub(crate) static MISMATCH: AtomicU64 = AtomicU64::new(0);
/// Since the last line, microseconds, per host queue: with work of ours
/// sent and not run (the card's clock, `crate::host`); of that, standing at
/// a wait for the other queue; and both queues with work and neither
/// standing at a wait.
pub(crate) static QUEUED_US: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
pub(crate) static HELD_US: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
pub(crate) static BOTH_US: AtomicU64 = AtomicU64::new(0);

/// `lists` lists went to the compute host queue in one call.
pub(crate) fn sent(lists: usize) {
    SENT[0].fetch_add(lists as u64, Relaxed);
    SENT[1].fetch_add(1, Relaxed);
}

/// `n` barrier entries of a compute list were made fit, `bad` of them with
/// a layout a compute queue cannot hold.
pub(crate) fn fitted(n: u64, bad: u64) {
    FITTED.fetch_add(n, Relaxed);
    if bad > 0 && BAD_LAYOUT.fetch_add(bad, Relaxed) == 0 {
        tracing::warn!(
            "async compute: a barrier in a compute list takes a texture to or from a layout or state a compute queue \
             cannot hold; recorded as it is (said once; counted on the 5 s line)"
        );
    }
}

/// Work of the layer's own (`what`) left out of a compute list.
pub(crate) fn skipped(what: &'static str) {
    if SKIPPED.fetch_add(1, Relaxed) == 0 {
        tracing::warn!("async compute: {what} left out of a compute list, which cannot record it (said once; counted on the 5 s line)");
    }
}

/// A list of the wrong type for host queue `queue` was left out of its call.
pub(crate) fn mismatched(queue: usize) {
    if MISMATCH.fetch_add(1, Relaxed) == 0 {
        tracing::warn!(
            queue = crate::queues::name(queue),
            "async compute: a list whose type is not its queue's left out of the call (said once; counted on the 5 s line)"
        );
    }
}

/// Which of `lists` may go to host queue `queue` (type
/// `queue_type`): the rest are counted ([`mismatched`]). `None` if all may.
pub(crate) fn matching(
    queue: usize,
    lists: &[Option<windows::Win32::Graphics::Direct3D12::ID3D12CommandList>],
) -> Option<Vec<Option<windows::Win32::Graphics::Direct3D12::ID3D12CommandList>>> {
    use windows::Win32::Graphics::Direct3D12::{D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_DIRECT};
    let want = if queue == crate::queues::COMPUTE { D3D12_COMMAND_LIST_TYPE_COMPUTE } else { D3D12_COMMAND_LIST_TYPE_DIRECT };
    // SAFETY: plain queries of live lists.
    let fits = |l: &Option<windows::Win32::Graphics::Direct3D12::ID3D12CommandList>| {
        l.as_ref().is_none_or(|l| unsafe { l.GetType() } == want)
    };
    if lists.iter().all(fits) {
        return None;
    }
    Some(
        lists
            .iter()
            .filter(|l| {
                let ok = fits(l);
                if !ok {
                    mismatched(queue);
                }
                ok
            })
            .cloned()
            .collect(),
    )
}

/// The line every 5 s (with it on), per frame over `frames` frames.
pub(crate) fn report(frames: f64) {
    if !on() {
        return;
    }
    let f = frames.max(1.0);
    let [lists, calls] = SENT.each_ref().map(|c| c.swap(0, Relaxed) as f64 / f);
    let ms = |c: &AtomicU64| c.swap(0, Relaxed) as f64 / 1000.0 / f;
    let queued = ms(&QUEUED_US[crate::queues::COMPUTE]);
    let held = ms(&HELD_US[crate::queues::COMPUTE]);
    let queued_graphics = ms(&QUEUED_US[crate::queues::GRAPHICS]);
    let held_graphics = ms(&HELD_US[crate::queues::GRAPHICS]);
    let both = ms(&BOTH_US);
    tracing::info!(
        "async compute per frame: {lists:.1} lists to the compute queue in {calls:.1} calls; the compute queue had work \
         of ours queued {queued:.2} ms ({held:.2} of them standing at a wait for the graphics queue), the graphics queue \
         {queued_graphics:.2} ms ({held_graphics:.2} standing at a wait for the compute queue); both had work and neither \
         stood waiting {both:.2} ms; barrier entries of compute lists made fit {:.1}; so far (must be 0): layouts a \
         compute queue cannot hold {}, the layer's graphics-only work left out of compute lists {}, lists of the wrong \
         type left out {}",
        FITTED.swap(0, Relaxed) as f64 / f,
        BAD_LAYOUT.load(Relaxed),
        SKIPPED.load(Relaxed),
        MISMATCH.load(Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::*;

    #[test]
    fn graphics_bits_are_the_d3d12_constants() {
        let sync = [
            D3D12_BARRIER_SYNC_DRAW,
            D3D12_BARRIER_SYNC_INDEX_INPUT,
            D3D12_BARRIER_SYNC_VERTEX_SHADING,
            D3D12_BARRIER_SYNC_PIXEL_SHADING,
            D3D12_BARRIER_SYNC_DEPTH_STENCIL,
            D3D12_BARRIER_SYNC_RENDER_TARGET,
            D3D12_BARRIER_SYNC_RESOLVE,
        ]
        .iter()
        .fold(0, |m, s| m | s.0 as u32);
        assert_eq!(sync, GRAPHICS_SYNC);
        for ok in [
            D3D12_BARRIER_SYNC_ALL,
            D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            D3D12_BARRIER_SYNC_RAYTRACING,
            D3D12_BARRIER_SYNC_COPY,
            D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
            D3D12_BARRIER_SYNC_ALL_SHADING,
            D3D12_BARRIER_SYNC_NON_PIXEL_SHADING,
            D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW,
            D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE,
            D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE,
        ] {
            assert_eq!(ok.0 as u32 & GRAPHICS_SYNC, 0, "{ok:?}");
        }
        let access = [
            D3D12_BARRIER_ACCESS_VERTEX_BUFFER,
            D3D12_BARRIER_ACCESS_INDEX_BUFFER,
            D3D12_BARRIER_ACCESS_RENDER_TARGET,
            D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE,
            D3D12_BARRIER_ACCESS_DEPTH_STENCIL_READ,
            D3D12_BARRIER_ACCESS_STREAM_OUTPUT,
            D3D12_BARRIER_ACCESS_RESOLVE_DEST,
            D3D12_BARRIER_ACCESS_RESOLVE_SOURCE,
            D3D12_BARRIER_ACCESS_SHADING_RATE_SOURCE,
            D3D12_BARRIER_ACCESS_VIDEO_DECODE_READ,
            D3D12_BARRIER_ACCESS_VIDEO_DECODE_WRITE,
            D3D12_BARRIER_ACCESS_VIDEO_PROCESS_READ,
            D3D12_BARRIER_ACCESS_VIDEO_PROCESS_WRITE,
            D3D12_BARRIER_ACCESS_VIDEO_ENCODE_READ,
            D3D12_BARRIER_ACCESS_VIDEO_ENCODE_WRITE,
        ]
        .iter()
        .fold(0, |m, a| m | a.0 as u32);
        assert_eq!(access, GRAPHICS_ACCESS);
        for ok in [
            D3D12_BARRIER_ACCESS_CONSTANT_BUFFER,
            D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            D3D12_BARRIER_ACCESS_SHADER_RESOURCE,
            D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
            D3D12_BARRIER_ACCESS_COPY_DEST,
            D3D12_BARRIER_ACCESS_COPY_SOURCE,
            D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ,
            D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE,
        ] {
            assert_eq!(ok.0 as u32 & GRAPHICS_ACCESS, 0, "{ok:?}");
        }
        assert_eq!(D3D12_BARRIER_ACCESS_NO_ACCESS.0 as u32, NO_ACCESS);
    }

    #[test]
    fn compute_barriers_pass_unchanged() {
        let uav = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 as u32;
        let cs = D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32;
        assert_eq!(fit_pair([cs, cs], [uav, uav]), None);
        assert_eq!(fit_pair([SYNC_ALL, SYNC_ALL], [ACCESS_COMMON, ACCESS_COMMON]), None);
        assert_eq!(fit_pair([SYNC_NONE, cs], [NO_ACCESS, uav]), None);
    }

    #[test]
    fn graphics_scopes_become_all_and_graphics_accesses_go() {
        let ps = D3D12_BARRIER_SYNC_PIXEL_SHADING.0 as u32;
        let cs = D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32;
        let srv = D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0 as u32;
        let rt = D3D12_BARRIER_ACCESS_RENDER_TARGET.0 as u32;
        let uav = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 as u32;
        // pixel reads before, compute writes after: the scope widens, the access stays
        assert_eq!(fit_pair([ps | cs, cs], [srv, uav]), Some(([SYNC_ALL, cs], [srv, uav])));
        // a render-target write before: nothing a compute list names is left, so any, both sides
        let (s, a) = fit_pair([D3D12_BARRIER_SYNC_RENDER_TARGET.0 as u32, cs], [rt, uav]).unwrap();
        assert_eq!(s, [SYNC_ALL, cs]);
        assert_eq!(a, [ACCESS_COMMON, ACCESS_COMMON]);
        // a mixed access keeps its compute part
        let (_, a) = fit_pair([SYNC_ALL, cs], [rt | srv, uav]).unwrap();
        assert_eq!(a, [srv, uav]);
        // the scoped buffer wait of the layer's (`crate::barriers` `Wait::BufferCopyBefore`)
        let copy = D3D12_BARRIER_SYNC_COPY.0 as u32;
        let index = D3D12_BARRIER_SYNC_INDEX_INPUT.0 as u32;
        let vb = D3D12_BARRIER_ACCESS_VERTEX_BUFFER.0 as u32;
        let ib = D3D12_BARRIER_ACCESS_INDEX_BUFFER.0 as u32;
        let (s, a) = fit_pair([cs | copy | index, copy], [vb | ib | uav, uav]).unwrap();
        assert_eq!(s, [SYNC_ALL, copy]);
        assert_eq!(a, [uav, uav]);
        // whatever comes out names nothing a compute list cannot
        assert!(s.iter().all(|s| s & GRAPHICS_SYNC == 0));
        assert!(a.iter().all(|a| a & GRAPHICS_ACCESS == 0));
    }

    #[test]
    fn no_access_stays_and_sync_none_is_not_made() {
        let ps = D3D12_BARRIER_SYNC_PIXEL_SHADING.0 as u32;
        let rt = D3D12_BARRIER_ACCESS_RENDER_TARGET.0 as u32;
        // a discard after graphics work: NO_ACCESS after stays NO_ACCESS
        let (s, a) = fit_pair([ps, SYNC_NONE], [rt, NO_ACCESS]).unwrap();
        assert_eq!(s, [SYNC_ALL, SYNC_NONE]);
        assert_eq!(a, [ACCESS_COMMON, NO_ACCESS]);
        // an access that becomes any never sits beside a NONE scope of its own
        let (s, a) = fit_pair([SYNC_NONE, ps], [NO_ACCESS, rt]).unwrap();
        assert_eq!(s, [SYNC_NONE, SYNC_ALL]);
        assert_eq!(a, [NO_ACCESS, ACCESS_COMMON]);
    }

    #[test]
    fn graphics_states_are_the_d3d12_constants() {
        let states = [
            D3D12_RESOURCE_STATE_INDEX_BUFFER,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            D3D12_RESOURCE_STATE_DEPTH_READ,
            D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            D3D12_RESOURCE_STATE_STREAM_OUT,
            D3D12_RESOURCE_STATE_RESOLVE_DEST,
            D3D12_RESOURCE_STATE_RESOLVE_SOURCE,
            D3D12_RESOURCE_STATE_SHADING_RATE_SOURCE,
        ]
        .iter()
        .fold(0, |m, s| m | s.0 as u32);
        assert_eq!(states, GRAPHICS_STATES);
        assert_ne!(D3D12_RESOURCE_STATE_GENERIC_READ.0 as u32 & GRAPHICS_STATES, 0);
        for ok in [
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        ] {
            assert_eq!(ok.0 as u32 & GRAPHICS_STATES, 0, "{ok:?}");
        }
        let before = BAD_LAYOUT.load(Relaxed);
        legacy_transition(false, 0x80, 0x8);
        legacy_transition(true, 0x40, 0x8);
        assert_eq!(BAD_LAYOUT.load(Relaxed), before);
        legacy_transition(true, 0xC0, 0x8);
        assert!(BAD_LAYOUT.load(Relaxed) > before);
    }

    #[test]
    fn compute_queue_layouts() {
        for ok in [
            D3D12_BARRIER_LAYOUT_COMMON,
            D3D12_BARRIER_LAYOUT_GENERIC_READ,
            D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
            D3D12_BARRIER_LAYOUT_SHADER_RESOURCE,
            D3D12_BARRIER_LAYOUT_COPY_SOURCE,
            D3D12_BARRIER_LAYOUT_COPY_DEST,
            D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COMMON,
            D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_GENERIC_READ,
            D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_UNORDERED_ACCESS,
            D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_SHADER_RESOURCE,
            D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COPY_SOURCE,
            D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COPY_DEST,
            D3D12_BARRIER_LAYOUT_UNDEFINED,
        ] {
            assert!(layout_fits(ok.0 as u32), "{ok:?}");
        }
        for bad in [
            D3D12_BARRIER_LAYOUT_RENDER_TARGET,
            D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE,
            D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_READ,
            D3D12_BARRIER_LAYOUT_RESOLVE_SOURCE,
            D3D12_BARRIER_LAYOUT_RESOLVE_DEST,
            D3D12_BARRIER_LAYOUT_SHADING_RATE_SOURCE,
            D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON,
            D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_GENERIC_READ,
            D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_UNORDERED_ACCESS,
            D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_SHADER_RESOURCE,
            D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COPY_SOURCE,
            D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COPY_DEST,
            D3D12_BARRIER_LAYOUT_VIDEO_QUEUE_COMMON,
        ] {
            assert!(!layout_fits(bad.0 as u32), "{bad:?}");
        }
    }

    #[test]
    fn list_kinds_follow_the_queue() {
        // (the switch is read once per process; with it unset here, everything stays direct)
        if !on() {
            assert_eq!(title_list_kind(2), crate::allocators::DIRECT);
            assert_eq!(queue_list_kind(crate::queues::COMPUTE), crate::allocators::DIRECT);
            assert_eq!(aside_kind(0), crate::allocators::DIRECT);
        }
        assert_eq!(title_list_kind(0), crate::allocators::DIRECT);
        assert_eq!(title_list_kind(3), crate::allocators::DIRECT);
        assert_eq!(queue_list_kind(crate::queues::GRAPHICS), crate::allocators::DIRECT);
        assert_eq!(aside_kind(2), crate::allocators::DIRECT);
    }
}
