//! `LARP_LATEZ=ps` (off by default; agent «latez», 15-dic-2026): a depth-only title
//! pipeline without a pixel stage (the shadow cascades' casters, `MS_VS_CascadeShadows_*`,
//! D16, depth clip off, slope bias) gets an empty pixel stage declared
//! ForceEarlyDepthStencil (`larp_shader::emit::early_depth_ps`).
//!
//! Why: in a GPU Trace of the installed build (atlas4) every pixel of the cascades went
//! through ZROP as late-Z (0 early against 42.4 M late; GTA V's own cascades 18.7 M early,
//! 15.5 M late), while pipelines with a pixel stage tested early. With no pixel stage the
//! driver picks the mode; the host's background shader work, which the layer switches off
//! (`crate::background`), is supposed to be what recompiles such pipelines into their
//! early form (a harness run with fresh pipelines tested late, later runs early). The
//! empty stage asks for early tests in the pipeline itself.
//!
//! What it draws is the same: the stage reads only the position, writes no target, no
//! depth and no coverage, and the pipeline has no render target; depth and stencil are
//! tested and written as before, only before the (empty) stage.

use std::sync::{Arc, OnceLock};

use super::host::GraphicsState;
use super::{Shader, Translated};

/// Whether `LARP_LATEZ=ps` is set (read once).
pub(crate) fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_LATEZ").is_ok_and(|v| v.trim().eq_ignore_ascii_case("ps"));
        if on {
            tracing::info!("LARP_LATEZ=ps: depth-only pipelines without a pixel stage get an empty one tested early");
        }
        on
    })
}

/// Whether a pipeline with graphics state `g` and no pixel stage gets the empty one.
pub(crate) fn applies(g: &GraphicsState) -> bool {
    wanted() && g.depth_only()
}

/// The empty early-tested pixel stage for first stage `first`, or none (said once) when it
/// cannot be made: the pipeline is then made as the title gives it.
pub(crate) fn stage(first: &Shader) -> Option<Arc<Shader>> {
    let host = match larp_shader::emit::early_depth_ps(&first.translated()?.host.dxil) {
        Ok(host) => host,
        Err(e) => {
            static SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SEEN.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tracing::warn!(first = %first.hash, error = %e, "LARP_LATEZ: no empty pixel stage made, left without one");
            }
            return None;
        }
    };
    let translated = OnceLock::new();
    let _ = translated.set(Some(Translated {
        host,
        used: Vec::new(),
        stores: false,
        stores_by_address: false,
        stores_images: false,
        threads: None,
        replaced: false,
    }));
    Some(Arc::new(Shader {
        stage: "pixel",
        // (not a program's hash: nothing is found by it)
        hash: format!("{}-latez", first.hash),
        container: Vec::new(),
        translated,
        quad: OnceLock::new(),
        lists: OnceLock::new(),
        cull: first.cull,
        composite: first.composite,
        ambient: None,
        taa2: false,
        skipped: false,
    }))
}
