//! Our implementation of the Xbox system API surface.
//!
//! A title imports from three kinds of DLLs, and each gets its own policy:
//!
//! | kind | examples | handled by |
//! |------|----------|------------|
//! | Windows API sets the console shares with PC | `api-ms-win-core-synch-*`, `ws2_32.dll` | host pass-through, overridden here where console behaviour differs (paths, memory) |
//! | console-only system APIs | `xgameruntime.dll`, `xmem.dll`, `d3d12_xs.dll` | implemented here, in [`modules`] |
//! | anything else | | an unimplemented-import stub from the loader |
//!
//! Resolution order for every import: an implementation in [`modules`],
//! then the host if [`HostPolicy`] allows that DLL, then `Missing`.

/// Asserts a struct's size and field offsets against the Xbox console ABI.
#[cfg(test)]
macro_rules! assert_layout {
    ($t:ty, $size:expr, { $($field:ident: $offset:expr),* $(,)? }) => {{
        assert_eq!(::core::mem::size_of::<$t>(), $size, "size of {}", stringify!($t));
        $(
            assert_eq!(
                ::core::mem::offset_of!($t, $field),
                $offset,
                "{}.{}",
                stringify!($t),
                stringify!($field)
            );
        )*
    }};
}

/// The default sound output device in the log (1.3).
pub mod audio_watch;
/// `LARP_DRIVE_BENCH=1`: the unattended teleport + noclip benchmark route (off by default).
pub mod benchfly;
/// Which camera director the title renders through (`LARP_CAMERA_DIRECTOR`; after Delusion).
pub mod camdirector;
pub mod exitgame;
pub mod firstperson;
mod host;
/// Panic catch around our part of a hook (cnf-extras; used by `recguard`).
pub mod hookguard;
pub mod joinwake;
/// `LARP_KEEP_AWAKE=1`: the screen on and the PC awake while the game runs (DILIH port, 1.3).
pub mod keepawake;
pub mod modules;
/// `LARP_MOUSE_DIAG=1`: how the mouse's counts reach the look, a line every 5 s.
pub mod mousediag;
pub mod mouselook;
pub mod native;
pub mod native_input;
mod registry;
pub mod rainrange;
/// `LARP_RECSET_GUARD=report|1` (cnf-extras): the record-set 16-bit overflow guard.
pub mod recguard;
/// PR #248's and PR #282's (sov87) ray-tracing tuning, each part off unless asked (`rt_clarity`,
/// `gi_high_plus`, `LARP_RT_Q3_NAN_GUARD`, `LARP_GI_ULTRA_PROBES`).
pub mod rt_clarity;
pub mod runtime;
pub mod settings;
pub mod spatial_fallback;
/// `LARP_FEED_ON_STALL=report|1` (cnf-extras): the title's watchdog fed while a wait of ours is open.
pub mod stallfeed;
pub mod vehicle;
pub mod world;

pub use host::HostPolicy;
pub use registry::{HleExport, HleModule, registry};
pub use larp_gpu::bvh;
pub use larp_gpu::cardmem;
pub use larp_gpu::cardzones;
pub use larp_gpu::dlss;
pub use larp_gpu::dlssfg;
pub use larp_gpu::ffx;
pub use larp_gpu::fsr;
pub use larp_gpu::sharpen;
pub use larp_gpu::console;
pub use larp_gpu::cpus;
pub use larp_gpu::copyback;
pub use larp_gpu::descriptor::translate_as_host;
pub use larp_gpu::reflex;
pub use larp_gpu::nvprofile;
pub use larp_gpu::background;
pub use larp_gpu::frame::draws_per_frame as frame_draws;
pub use larp_gpu::vendor;
pub use modules::xmem::alias_pool_pages;
pub use larp_gpu::title_wc_heap;
pub use larp_gpu::wcdemand;
pub use larp_gpu::descriptor::view_slot_freed;
pub use larp_gpu::descriptor::view_slot_freeing;
pub use larp_gpu::heapfeed;
pub use larp_gpu::mips;
pub use larp_gpu::slotfree;
#[cfg(feature = "diagnostics")]
pub use larp_gpu::tableslots;
pub use larp_gpu::rootsize;
pub use larp_gpu::pager;
pub use larp_gpu::pieces;
pub use larp_gpu::streamed;
pub use larp_gpu::tablefill;
pub use larp_gpu::texevents;
pub use larp_gpu::wcheap;

use larp_loader::{ImportResolver, Provenance, Resolution};
use larp_pe::ImportSymbol;

/// Resolves a title's imports against our runtime and the host.
#[derive(Debug, Default)]
pub struct HleResolver {
    pub host: HostPolicy,
}

impl HleResolver {
    pub fn new(host: HostPolicy) -> Self {
        HleResolver { host }
    }

    /// Where an import would come from, without binding anything.
    pub fn classify(&self, dll: &str, symbol: &ImportSymbol) -> Option<Provenance> {
        match self.resolve(dll, symbol) {
            Resolution::Found { provenance, .. } => Some(provenance),
            Resolution::Missing => None,
        }
    }
}

impl ImportResolver for HleResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        // Ordinal imports look up `#n`.
        if let Some(address) = registry::lookup(dll, &symbol.to_string()) {
            return Resolution::Found {
                address,
                provenance: Provenance::Hle,
            };
        }
        match self.host.resolve(dll, symbol) {
            Some(address) => Resolution::Found {
                address,
                provenance: Provenance::Host,
            },
            None => Resolution::Missing,
        }
    }
}
