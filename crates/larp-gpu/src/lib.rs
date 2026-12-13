//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

mod submitahead;
mod submitzones;
mod hitch;
/// The drive bench's place and frame record (`LARP_DRIVE_BENCH`, `larp_hle::benchfly`).
pub mod abplace;
/// The heartbeat line every 5 minutes and the shader cache's counts (1.3).
pub mod heartbeat;
pub mod framewaits;
pub mod monitor;
pub mod mfg_unlock;
pub mod framecap;
pub mod tonemap;
#[cfg(feature = "aftermath")]
mod aftermath;
mod allocators;
mod asynccompute;
/// `LARP_NAN_COUNT`: which programs store NaNs (DILIH port, 1.3; off by default).
mod nancount;
/// `LARP_AMBIENT_BAND`: the bounce light band (DILIH port, 1.3; off by default).
mod ambient;
mod gametaa;
mod askwhy;
mod texheap;
mod barriers;
mod byteviews;
pub mod nvprofile;
mod pix;
mod posfetch;
mod made;
mod heaps;
mod sparse;
pub mod cardmem;
mod hostmem;
mod drivercache;
mod memline;
mod memguard;
mod memwatch;
#[cfg(not(feature = "diagnostics"))]
mod heapcount;
mod poolheap;
// Host copies of memory the GPU owns placed in shared heaps (`LARP_OWNED_SLABS`; LarpCity 1.2.6-rc.1).
mod ownedslab;
pub mod heapfeed;
/// What ends the host's render passes, counted.
#[cfg(feature = "diagnostics")]
mod passes;
pub mod pager;
mod periodic_reset;
pub mod pieces;
/// Streamed mip levels on the card, under handles (in the title's memory's place).
pub mod mips;
/// Kept mip textures asked for again soon after their drop keep their place (`LARP_KEPT_AGAIN`, 1.4).
mod keptagain;
/// The Atlas mid-layer: `LARP_TEX_LINKS=1` (streamed textures handed out),
/// `LARP_MIDLAYER_BUDGET=1` (kept textures leave by place), and the shared
/// place service they read the player's position from.
mod texlinks;
mod texplaces;
mod texatlas;
mod place;
mod bufobj;
/// The title's freed view slots, held back from its pool while lists in flight can name them.
pub mod slotfree;
/// Diagnostics: what each host descriptor shows, and those that show a destroyed object.
mod shows;
/// Diagnostics: the slots a material's texture-index table names, by what each names.
#[cfg(feature = "diagnostics")]
pub mod tableslots;
pub mod bvh;
/// `LARP_D3D12_BACKGROUND`: the runtime's background shader work off unless `=1` (since 1.3 RC4).
pub mod background;
/// `LARP_D3D_BG_IDLE` (dilih-stable 1.4): the driver's background compile threads at idle priority when the runtime refused to stop them.
mod bgidle;
/// `LARP_VIEW_PASS_AHEAD` (on unless `=0`): the view heap's buffer-view pass made ahead of the frame.
mod viewpass;
pub mod dlss;
pub mod dlssfg;
mod fgresume;
mod gbuffer;
mod rrdecode;
mod rrhold;
mod rrfixes;
mod rrspec;
pub mod ffx;
pub mod fsr;
mod fsrfg;
pub mod capture;
pub mod console;
pub mod cpus;
pub mod copyback;
#[cfg(feature = "diagnostics")]
mod constcheck;
#[cfg(feature = "diagnostics")]
pub mod passrec;
#[cfg(feature = "diagnostics")]
mod copystat;
mod cpusample;
pub mod descriptor;
pub mod device;
mod bindfast;
mod listnames;
mod draw;
mod perf_flags;
pub mod dxgi;
pub mod fence;
pub mod fencewait;
mod fedlead;
pub mod frame;
mod finals;
pub mod cardzones;
mod gpuprof;
// cnf-extras (GPL-3.0-or-later): `LARP_COPY_SLABS=0|report|verify|1` (on by default),
// `LARP_ONE_MAKER=0|report|1` (on by default) (small host copies from standing heaps; one maker
// per new copy), `LARP_BUFFER_AHEAD=report|1` (buffer host copies made by a
// worker at the title's view write), and the thread roles they count by.
mod copyslab;
mod bufahead;
mod hoststall;
mod fillclose;
mod formatviews;
mod halves;
pub mod hdr;
mod host;
pub(crate) mod hudless;
mod mvfg;
mod hostcaps;
pub mod nvapi;
mod indirect;
mod indirect_runs;

/// Enables or disables indirect dispatch splitting for GI Ultra (Q3) full-res
/// stochastic reflection and ScreenProbes shaders (`indirect::OVER_Q3`). Off by
/// default so Q0-Q2 incurs zero extra indirect clamps or GPU barriers.
pub fn set_q3_indirect_split(on: bool) {
    indirect::set_q3_split(on);
}

/// Whether [`set_q3_indirect_split`] armed the split (for the log and tests).
pub fn q3_indirect_split() -> bool {
    indirect::q3_split()
}
pub mod list;
#[cfg(feature = "diagnostics")]
mod loopreport;
pub mod object;
pub mod overlay;
mod output_mode;
pub mod pipeline;
mod primitive;
mod raytiles; // the sort of the volumetric ray tiles (CS_SortRayTiles)
pub mod query;
pub mod queue;
mod queues;
pub mod reflex;
pub mod skodar;
pub mod streamline;
pub mod vendor;
pub mod regions;
mod residency;
pub mod resource;
pub mod root;
pub mod rootsize;
mod rt;
mod rtbuilds;
mod sampler;
pub mod shader_cache;
/// Cleaning the cache folder at the start of a run (`LARP_CACHE_PRUNE`, `LARP_CACHE_MAX_GB`).
pub mod cache_prune;
pub mod shader_replace;
pub mod sharpen;
mod postfx;
mod memory;
mod shadow;
mod safecopy;
mod staging;
#[cfg(feature = "diagnostics")]
mod nullviews;
#[cfg(feature = "diagnostics")]
mod skinstat;
pub mod signature;
pub mod texevents;
mod texearly;
mod aniso16;
/// The title's culling chain waits for its pipelines (`LARP_CULL_FIRST`, DILIH's port).
mod cullfirst;
#[cfg(feature = "diagnostics")]
mod pickwatch;
#[cfg(feature = "diagnostics")]
mod texlevels;
mod tdr;
mod texture;
mod titleviews;
mod vrs;
pub mod planes;
mod stall;
pub mod streamed;
pub mod tablefill;
mod vmcalls;
mod watch;
mod watermask;
pub mod wcheap;
pub mod wcdemand;
#[cfg(feature = "diagnostics")]
mod writers;

pub use stall::our_wait_open;
pub use host::{alt_enter, on_every_report, on_failure, on_frame_thread, on_report, on_window_input, variable_refresh, window_input};
pub use output_mode::set_present_size;
/// Draws run on the host so far (the moving benchmark's "world reached" test, `larp_hle::benchfly`).
pub fn draws_so_far() -> u64 {
    draw::drawn()
}
pub use hostmem::title_wc_heap;
pub use titleviews::title_memory_view;
/// For the runtime's changes of mapping (`larp-hle` xmem): `f`, a call
/// that maps (`unmap` false) or takes away (true) a view of title memory,
/// timed with our own memory-map calls in diagnostics builds.
pub fn mapping_call<T>(unmap: bool, f: impl FnOnce() -> T) -> T {
    let _zone = if unmap {
        larp_tracy::zone!("title memory: unmap a view")
    } else {
        larp_tracy::zone!("title memory: map a view")
    };
    vmcalls::timed(f, |_| if unmap { vmcalls::Vm::Unmap } else { vmcalls::Vm::Map })
}
/// The runtime's memory-map calls other than mapping a view into a
/// placeholder and taking one away ([`mapping_call`]).
#[derive(Clone, Copy)]
pub enum MappingCall {
    /// Splitting a placeholder around a range before mapping a view there,
    /// or joining the placeholders a range lies over.
    Split,
}
/// For the runtime's other memory-map calls: `f`, a call of kind `kind`,
/// timed with our own memory-map calls in diagnostics builds; `ok` says
/// whether it did what it was asked (a split that failed is counted apart).
pub fn mapping_call_of<T>(kind: MappingCall, f: impl FnOnce() -> T, ok: impl FnOnce(&T) -> bool) -> T {
    let _zone = match kind {
        MappingCall::Split => larp_tracy::zone!("title memory: split a placeholder"),
    };
    vmcalls::timed(f, |r| match kind {
        MappingCall::Split if ok(r) => vmcalls::Vm::Split,
        MappingCall::Split => vmcalls::Vm::SplitFailed,
    })
}
/// Diagnostics, for the runtime's changes of mapping: counts `n` under
/// `what` (0 scattered mappings, 1 their pages, 2 their runs of addresses
/// that follow one another, 3 pages mapped where they are shown already,
/// 4 placeholder splits not made as the range was known to be one
/// placeholder, 5 of those mappings failing all the same).
pub fn mapping_note(what: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_note(what, n);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (what, n);
}
/// Where a change of title memory's mapping comes from ([`mapping_change`]).
#[derive(Clone, Copy)]
pub enum MappingOrigin {
    /// `XMemMapPhysicalPages` called by `XMemMapPhysicalPagesScatter`, page
    /// by page.
    Scatter,
    /// `XMemMapPhysicalPages` called by the title, returning to `at`; the
    /// title's image is at `image` (0 unknown).
    Title { at: usize, image: usize },
}
/// Diagnostics: one change of title memory's mapping from `origin`, mapping
/// (`map`) or clearing `pages` pages.
pub fn mapping_change(origin: MappingOrigin, map: bool, pages: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_change(origin, map, pages);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (origin, map, pages);
}
pub use watch::{
    ViewShort, kernel_write_begins, kernel_wrote, title_memory_reading, title_memory_remapped,
    title_memory_remapping,
    title_memory_view_again, title_memory_view_call, title_memory_view_cut, title_memory_view_short,
};

/// A switch that is on unless its variable is `0` (the DILIH ports' `LARP_*`
/// switches, on by default).
pub(crate) fn switch_on(name: &str) -> bool {
    std::env::var(name).map_or(true, |v| v.trim() != "0")
}

pub mod hud_layout;
