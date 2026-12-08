//! Settings that contradict each other (`larp_core::sense`, owner 2026-12-07: "never ever allow the
//! game to run on settings that dont make sense"), from whatever entry point: settings.ini, F10,
//! the launcher or the environment. At the load and at every change in F10.
//!
//! What needs the card (DLSS on an RTX card, DLSS frame generation and Skodar on an RTX 40/50 card,
//! Reflex on an NVIDIA card) is held where the card is known: `larp_gpu::dlss`, `dlssfg` and `reflex`
//! fall back with one line each (DLSS to FSR upscaling, DLSS or Skodar frame generation to FSR's), and
//! the menu does not offer those values on another card ([`offered`]).

/// What the layer's options that depend on each other ask, as numbers (`None`: default).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Asked {
    pub upscaler: Option<f64>,
    pub scale: Option<f64>,
    pub frames: Option<f64>,
    pub generator: Option<f64>,
}

/// The upscaler's "off": the title's own, through which no frame is generated.
const UPSCALER_OFF: f64 = 0.0;

/// `asked` made coherent, with a line for each contradiction ([`larp_core::sense::fixed`]): frame
/// generation needs the layer's upscaler, so it is off with the upscaler off. A generator chosen with
/// frame generation off, or an upscaler quality with the upscaler off, change nothing: said only.
pub(super) fn coherent(asked: Asked) -> Asked {
    use larp_core::sense::fixed;
    let mut runs = asked;
    let upscaler_off = asked.upscaler == Some(UPSCALER_OFF);
    if upscaler_off && asked.frames.is_some_and(|f| f > 0.0) {
        fixed(
            "frame_generation",
            frames_text(asked.frames),
            "it needs the layer's upscaler (DLSS or FSR), and upscaler is off",
            "off",
        );
        runs.frames = Some(0.0);
    }
    if let Some(g) = asked.generator
        && runs.frames.is_none_or(|f| f <= 0.0)
    {
        fixed("frame_generator", g, "frame generation is off: nothing is generated", "it once frame generation is on");
    }
    if let Some(s) = asked.scale
        && upscaler_off
    {
        fixed("upscaler_mode", s, "upscaler is off: the title's own renders at two thirds of the size", "the title's own size");
    }
    runs
}

fn frames_text(frames: Option<f64>) -> String {
    format!("{}x", frames.unwrap_or(0.0) as u32 + 1)
}

/// What the card runs, for [`offered`] (`larp_gpu::vendor`).
#[derive(Clone, Copy)]
pub(super) struct Card {
    /// Reflex: an NVIDIA card.
    pub nvidia: bool,
    /// DLSS and DLSS Ray Reconstruction: an RTX card.
    pub dlss: bool,
    /// DLSS frame generation and Skodar: an RTX 40/50 card.
    pub dlss_fg: bool,
}

/// Whether the menu offers `value` of option `key`: not what the card cannot run (`card`), nor
/// frame generation with the upscaler off (`upscaler_off`).
pub(super) fn offered(key: &str, value: f64, card: Card, upscaler_off: bool) -> bool {
    match key {
        // DLSS 1, dlss-rr 3.
        "upscaler" => card.dlss || !(value == 1.0 || value == 3.0),
        // DLSS 1, Skodar 5.
        "frame_generator" => card.dlss_fg || !(value == 1.0 || value == 5.0),
        "reflex" => card.nvidia || value == 0.0,
        "frame_generation" => !upscaler_off || value == 0.0,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_generation_goes_off_with_the_upscaler_off() {
        let asked = Asked { upscaler: Some(0.0), frames: Some(1.0), ..Asked::default() };
        assert_eq!(coherent(asked), Asked { frames: Some(0.0), ..asked });
        // The default upscaler, DLSS and FSR keep it.
        for upscaler in [None, Some(1.0), Some(2.0), Some(3.0)] {
            let asked = Asked { upscaler, frames: Some(2.0), ..Asked::default() };
            assert_eq!(coherent(asked), asked);
        }
    }

    #[test]
    fn what_changes_nothing_is_kept() {
        let asked = Asked { upscaler: Some(0.0), scale: Some(0.5), frames: None, generator: Some(3.0) };
        assert_eq!(coherent(asked), asked);
        let asked = Asked { generator: Some(1.0), frames: Some(0.0), ..Asked::default() };
        assert_eq!(coherent(asked), asked);
    }

    #[test]
    fn the_menu_offers_only_what_the_card_runs() {
        let rtx_40_50 = Card { nvidia: true, dlss: true, dlss_fg: true };
        let rtx_20_30 = Card { dlss_fg: false, ..rtx_40_50 };
        let gtx = Card { dlss: false, ..rtx_20_30 };
        let amd = Card { nvidia: false, ..gtx };
        assert!(offered("upscaler", 1.0, rtx_40_50, false));
        assert!(offered("upscaler", 3.0, rtx_20_30, false));
        assert!(!offered("upscaler", 1.0, gtx, false));
        assert!(!offered("upscaler", 3.0, gtx, false));
        assert!(!offered("upscaler", 1.0, amd, false));
        assert!(offered("upscaler", 2.0, amd, false));
        assert!(offered("frame_generator", 1.0, rtx_40_50, false));
        assert!(offered("frame_generator", 5.0, rtx_40_50, false));
        for card in [rtx_20_30, gtx, amd] {
            assert!(!offered("frame_generator", 1.0, card, false));
            assert!(!offered("frame_generator", 5.0, card, false));
            assert!(offered("frame_generator", 2.0, card, false));
            assert!(offered("frame_generator", 3.0, card, false));
        }
        assert!(offered("reflex", 2.0, gtx, false));
        assert!(!offered("reflex", 2.0, amd, false));
        assert!(offered("reflex", 0.0, amd, false));
        assert!(!offered("frame_generation", 1.0, rtx_40_50, true));
        assert!(offered("frame_generation", 0.0, rtx_40_50, true));
        assert!(offered("frame_generation", 3.0, rtx_40_50, false));
        assert!(offered("taa", 1.0, amd, true));
    }
}
