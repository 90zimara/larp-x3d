//! A barrier piece of 1.2's Loom that 1.4's has no counterpart for, behind its own switch
//! (read once; on by default), from dilih-stable 1.4.1:
//!
//! - `LARP_NARROW_INDIRECT` (1.2's C24, C15 G1; `0` turns it off): the title's barriers that
//!   order execute-indirect keep their own scopes (`Read::widen` is skipped).
//!   Widened, SyncAfter COMPUTE_SHADING makes every compute dispatch after
//!   such a barrier wait for it too, though the clamp it is for runs only for
//!   some executions; the clamp then orders its own read of the record with
//!   [`Wait::ClampBefore`](super::Wait::ClampBefore) (`crate::indirect`), which waits
//!   for all work before it.
//!
//! 1.4.1's third piece here, `LARP_SYNC_AFTER_COPY` (C67B, off there), is not ported.

use super::{ACCESS_COMMON, Global, SYNC_ALL, SYNC_COMPUTE_SHADING};

/// `LARP_NARROW_INDIRECT` (C24): on unless `0` or `off`.
pub(crate) fn narrow_indirect() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on_by_default("LARP_NARROW_INDIRECT");
        if on {
            tracing::info!(
                "barriers: execute-indirect barriers keep their scopes; the clamp waits for its own read (LARP_NARROW_INDIRECT, on by default)"
            );
        }
        on
    })
}

/// [`Wait::ClampBefore`](super::Wait::ClampBefore)'s barrier: all work before the clamp's
/// compute read.
pub(super) fn clamp_before() -> Global {
    Global { sync: [SYNC_ALL, SYNC_COMPUTE_SHADING], access: [ACCESS_COMMON, ACCESS_COMMON] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clamp_wait_orders_its_compute_read() {
        let g = clamp_before();
        assert_ne!(g.sync[1] & SYNC_COMPUTE_SHADING, 0);
        assert_ne!(g.sync[0], 0);
    }
}
