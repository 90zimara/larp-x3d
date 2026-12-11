//! Settings that contradict each other (`larp_core::sense`, owner 2026-12-07: "never ever allow the
//! game to run on settings that dont make sense"), from whatever entry point: settings.ini, F10,
//! the launcher or the environment. At the load and at every change in F10.
//!
//! What needs the card (DLSS on an RTX card; DLSS frame generation where NGX says it is there: RTX
//! 40/50, or RTX 20/30 with the MFG Unlocker; Skodar where Streamline takes the card; Reflex on an
//! NVIDIA card) is held where the card is known: `larp_gpu::dlss`, `dlssfg` and `reflex` fall back with
//! one line each (DLSS to FSR upscaling, DLSS or Skodar frame generation to the Automatic generator's),
//! and the menu does not offer those values on another card ([`offered`]). Nothing else limits frame
//! generation here (1.4): how many frames each generator makes is the card's and the generator's
//! (`larp_gpu::dlssfg`).

/// What the layer's options that depend on each other ask, as numbers (`None`: default).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Asked {
    pub upscaler: Option<f64>,
    pub scale: Option<f64>,
    pub frames: Option<f64>,
    pub generator: Option<f64>,
}

/// The upscaler's "off": the title's own, its temporal anti-aliasing at the render scale for it
/// (`scaling_mode`; 1/1 native). Frame generation and sharpening take their inputs from that pass
/// then (`larp_gpu::gametaa`), as from DLSS's or FSR's dispatch otherwise.
const UPSCALER_OFF: f64 = 0.0;

/// `asked` made coherent, with a line for each contradiction ([`larp_core::sense::fixed`]). A
/// generator chosen with frame generation off, or an upscaler quality with the upscaler off, change
/// nothing: said only. Frame generation runs with the upscaler off too (larp-dilih 1.3: "native,
/// framegen, and the game's TAA").
pub(super) fn coherent(asked: Asked) -> Asked {
    use larp_core::sense::fixed;
    let runs = asked;
    let upscaler_off = asked.upscaler == Some(UPSCALER_OFF);
    if let Some(g) = asked.generator
        && runs.frames.is_none_or(|f| f <= 0.0)
    {
        fixed("frame_generator", g, "frame generation is off: nothing is generated", "it once frame generation is on");
    }
    if let Some(s) = asked.scale
        && upscaler_off
    {
        fixed(
            "upscaler_mode",
            s,
            "upscaler is off: the game's own TAA renders at Render scale (upscaler off), scaling_mode",
            "that size",
        );
    }
    runs
}

/// Why an option can do nothing as the other options stand: a few words for its row and the line
/// under the menu's description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Idle {
    /// Beside the row's label, as "needs an upscaler".
    pub short: &'static str,
    /// The whole reason.
    pub why: &'static str,
}

const fn idle_as(short: &'static str, why: &'static str) -> Option<Idle> {
    Some(Idle { short, why })
}

/// What this run's HDR output and tone mapping are, both fixed at its start: HDR10 output asked for
/// (`larp_gpu::hdr::hdr_enabled`, the launcher's HDR, `LARP_HDR=1`), and the tone mapping's shaders
/// read (`larp_gpu::tonemap::shaders_read`: only with a tone mapper chosen at the start).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Hdr {
    pub on: bool,
    pub tone_mapping: bool,
}

impl Hdr {
    /// This run's. Read after the replacement shaders' folder was (`settings::load`).
    pub fn of_run() -> Hdr {
        Hdr { on: larp_gpu::hdr::hdr_enabled(), tone_mapping: larp_gpu::tonemap::shaders_read() }
    }
}

/// Why the HDR tone mapper's change waits for the next start in a run that did not read its
/// shaders (`super::Opt::when`): with HDR on, and with HDR off (the row stays editable, its choice
/// written for a start with HDR on).
pub(super) const TONE_MAPPER_RESTART: &str = "its shaders are read once, at start";
pub(super) const TONE_MAPPER_NEEDS_HDR: &str = "it needs HDR on, and its shaders are read once, at start";

/// The rows of the tone mapper's peak and grading (`larp_gpu::tonemap`): only with a tone mapper.
const TONE_MAPPER_ROWS: [&str; 8] =
    ["hdr_peak_nits", "hdr_game_nits", "hdr_black_floor", "hdr_highlights", "hdr_shadows", "hdr_contrast", "hdr_saturation", "hdr_vignette"];

/// Whether option `key` can have any effect with the other options as `asked` gives them (by key:
/// the environment's value, else the file's, else the title's own; `None`: the default) and this
/// run's HDR as `hdr` says: `Some` where it cannot. The menu shows such a row greyed out and leaves
/// its value alone, so it never asks the title for a frame reset that changes nothing, and the value
/// chosen is there again once the option it needs is (larp-dilih 1.3: Upscaler mode with the
/// upscaler off flashed the screen).
pub(super) fn idle(key: &str, asked: &dyn Fn(&str) -> Option<f64>, hdr: Hdr) -> Option<Idle> {
    let upscaler_off = asked("upscaler") == Some(UPSCALER_OFF);
    let off = |k: &str| asked(k) == Some(0.0);
    let tone_mapper_row = TONE_MAPPER_ROWS.contains(&key);
    match key {
        // The tone mapping works on the HDR10 output alone (`larp_gpu::tonemap::wanted`). The tone
        // mapper itself stays editable (owner, 1.3): its choice waits for a start with HDR on.
        _ if tone_mapper_row && !hdr.on => {
            idle_as("needs HDR on", "Needs HDR on: HDR is off in this run (the launcher's HDR, LARP_HDR=1).")
        }
        _ if tone_mapper_row && asked("hdr_tonemap").is_none_or(|t| t < 0.0) => {
            idle_as("needs a tone mapper", "Needs an HDR tone mapper: HDR tone mapper is off.")
        }
        // A tone mapper chosen in this run, which started without one: no shader reads these yet.
        _ if tone_mapper_row && !hdr.tone_mapping => idle_as(
            "restart to apply",
            "Restart to apply: the HDR tone mapper was turned on in this run, and its shaders are read once, at start.",
        ),
        // Frame generation and sharpening work with the upscaler off (the game's TAA): only the
        // render size of DLSS or FSR waits for one.
        "upscaler_mode" if upscaler_off => idle_as(
            "needs an upscaler",
            "Needs an upscaler: Upscaler is off, and the game's TAA renders at Render scale (upscaler off).",
        ),
        "frame_generator" if asked("frame_generation").is_none_or(|f| f <= 0.0) => {
            idle_as("needs frame generation", "Needs frame generation: Frame generation is off.")
        }
        "scaling_mode" if !upscaler_off => idle_as(
            "only with upscaler off",
            "Only with Upscaler off: while DLSS or FSR upscales, Upscaler mode sets the render size.",
        ),
        "motion_blur_limit" | "motion_blur_scale" if off("motion_blur") => idle_as("needs motion blur", "Needs Motion blur on."),
        "first_person_fov" if asked("first_person") != Some(1.0) => {
            idle_as("needs first person", "Needs First-person view on (F7 switches it).")
        }
        "gi_high_plus" if asked("global_illumination_quality").is_some_and(|g| g != 2.0) => {
            idle_as("needs GI at high", "Needs Global illumination quality at High.")
        }
        "season" | "weather_hold" if asked("weather").is_none_or(|w| w < 1.0) => {
            idle_as("needs a weather", "Needs a Weather chosen: with the game's own weather it changes nothing.")
        }
        "ds_bt_haptics" | "ds_haptics_volume" | "ds_haptics_boost" | "ds_haptics_softening" | "ds_turbulence"
            if off("ds_haptics") =>
        {
            idle_as("needs haptics", "Needs Haptics on.")
        }
        "ds_motor_rumble" | "ds_rumble_boost" if off("pad_rumble") => idle_as("needs rumble", "Needs Rumble on."),
        "ds_trigger_strength" | "ds_trigger_resistance" | "ds_trigger_buzz" | "ds_triggers_cars" | "ds_triggers_motorbikes"
        | "ds_triggers_boats" | "ds_triggers_planes" | "ds_triggers_bicycles" | "ds_triggers_on_foot" | "ds_speed_limiter"
        | "ds_brake_click"
            if off("ds_triggers") =>
        {
            idle_as("needs triggers", "Needs Adaptive triggers on.")
        }
        "ds_debug_pictures" if asked("ds_debug_log") != Some(1.0) => idle_as("needs debug log", "Needs Debug log on."),
        _ => None,
    }
}

/// What the card runs, for [`offered`] (`larp_gpu::vendor`).
#[derive(Clone, Copy)]
pub(super) struct Card {
    /// Reflex: an NVIDIA card.
    pub nvidia: bool,
    /// DLSS and DLSS Ray Reconstruction: an RTX card.
    pub dlss: bool,
    /// DLSS frame generation: NGX says it is there (RTX 40/50; RTX 20/30 with the MFG Unlocker).
    pub dlss_fg: bool,
    /// Skodar: Streamline takes the card (RTX 40/50).
    pub skodar: bool,
    /// The layer's own DLSS 3x and 4x unlock (`dlss_mfg_unlock`): an RTX 40 card, the only one it changes.
    pub rtx_40: bool,
}

/// Whether the menu offers `value` of option `key`: not what the card cannot run (`card`). Frame
/// generation is offered with the upscaler off too (the game's TAA gives it its inputs).
pub(super) fn offered(key: &str, value: f64, card: Card) -> bool {
    match key {
        // DLSS 1, dlss-rr 3.
        "upscaler" => card.dlss || !(value == 1.0 || value == 3.0),
        // DLSS 1, Skodar 5.
        "frame_generator" if value == 1.0 => card.dlss_fg,
        "frame_generator" if value == 5.0 => card.skodar,
        // RTX 50 makes 3x and 4x already; RTX 20/30 make 2x at most; others have no DLSS.
        "dlss_mfg_unlock" => card.rtx_40 || value == 0.0,
        "reflex" => card.nvidia || value == 0.0,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_generation_runs_with_the_upscaler_off_too() {
        // Upscaler off: the game's TAA gives frame generation its inputs (larp-dilih 1.3).
        let asked = Asked { upscaler: Some(0.0), frames: Some(1.0), ..Asked::default() };
        assert_eq!(coherent(asked), asked);
        let asked = Asked { upscaler: Some(0.0), frames: Some(3.0), generator: Some(1.0), ..Asked::default() };
        assert_eq!(coherent(asked), asked);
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

    /// A run with HDR on and the tone mapping's shaders read.
    const HDR_TONE_MAPPED: Hdr = Hdr { on: true, tone_mapping: true };

    /// `idle` with the options as `pairs` give them (any other: default), in [`HDR_TONE_MAPPED`].
    fn idle_with(key: &str, pairs: &[(&str, f64)]) -> Option<&'static str> {
        idle_in(HDR_TONE_MAPPED, key, pairs)
    }

    /// [`idle_with`] in a run whose HDR is as `hdr` says.
    fn idle_in(hdr: Hdr, key: &str, pairs: &[(&str, f64)]) -> Option<&'static str> {
        let asked = |k: &str| pairs.iter().find(|(p, _)| *p == k).map(|p| p.1);
        idle(key, &asked, hdr).map(|i| i.short)
    }

    #[test]
    fn the_tone_mappers_rows_say_what_they_wait_for() {
        let loaded = HDR_TONE_MAPPED;
        let not_loaded = Hdr { on: true, tone_mapping: false };
        let hdr_off = Hdr { on: false, tone_mapping: false };
        for key in TONE_MAPPER_ROWS {
            // Off: a tone mapper first, whether the shaders were read or not.
            for hdr in [loaded, not_loaded] {
                assert_eq!(idle_in(hdr, key, &[]), Some("needs a tone mapper"), "{key}");
                assert_eq!(idle_in(hdr, key, &[("hdr_tonemap", -1.0)]), Some("needs a tone mapper"), "{key}");
            }
            // Picked, the shaders read at the start: they change at once.
            assert_eq!(idle_in(loaded, key, &[("hdr_tonemap", 1.0)]), None, "{key}");
            assert_eq!(idle_in(loaded, key, &[("hdr_tonemap", 0.0)]), None, "{key}");
            // Picked in a run that read none: nothing reads them until the next start.
            assert_eq!(idle_in(not_loaded, key, &[("hdr_tonemap", 1.0)]), Some("restart to apply"), "{key}");
            assert_eq!(idle_in(not_loaded, key, &[("hdr_tonemap", 0.0)]), Some("restart to apply"), "{key}");
            // HDR off: HDR first, the tone mapper picked or not.
            for pairs in [&[][..], &[("hdr_tonemap", -1.0)][..], &[("hdr_tonemap", 2.0)][..]] {
                assert_eq!(idle_in(hdr_off, key, pairs), Some("needs HDR on"), "{key} {pairs:?}");
            }
        }
        // The tone mapper itself never waits: with HDR off too it can be chosen for a later start.
        for hdr in [loaded, not_loaded, hdr_off] {
            assert_eq!(idle_in(hdr, "hdr_tonemap", &[]), None);
            assert_eq!(idle_in(hdr, "hdr_tonemap", &[("hdr_tonemap", 3.0)]), None);
        }
        // The other rows do not look at HDR.
        assert_eq!(idle_in(hdr_off, "upscaler", &[]), None);
        assert_eq!(idle_in(hdr_off, "frame_generator", &[("frame_generation", 2.0)]), None);
    }

    #[test]
    fn only_upscaler_mode_needs_an_upscaler_and_the_titles_scale_needs_none() {
        assert_eq!(idle_with("upscaler_mode", &[("upscaler", 0.0)]), Some("needs an upscaler"));
        // Frame generation, its generator and sharpening work with the upscaler off (the game's
        // TAA): native + the game's TAA + frame generation (+ sharpening) is a combination.
        for key in ["upscaler_sharpening", "frame_generation", "frame_generator"] {
            assert_eq!(idle_with(key, &[("upscaler", 0.0), ("frame_generation", 1.0)]), None, "{key}");
        }
        for key in ["upscaler_mode", "upscaler_sharpening", "frame_generation", "frame_generator"] {
            // DLSS, FSR, dlss-rr, DittoSR and the default (DLSS or FSR) leave them working.
            for upscaler in [1.0, 2.0, 3.0, 4.0] {
                assert_eq!(idle_with(key, &[("upscaler", upscaler), ("frame_generation", 1.0)]), None, "{key} {upscaler}");
            }
            assert_eq!(idle_with(key, &[("frame_generation", 2.0)]), None, "{key}");
        }
        // The frame generator still waits for frame generation, upscaler or not.
        assert_eq!(idle_with("frame_generator", &[("upscaler", 0.0)]), Some("needs frame generation"));
        assert_eq!(idle_with("scaling_mode", &[("upscaler", 0.0)]), None);
        assert_eq!(idle_with("scaling_mode", &[("upscaler", 1.0)]), Some("only with upscaler off"));
        assert_eq!(idle_with("scaling_mode", &[]), Some("only with upscaler off"));
        // The upscaler itself never waits on anything.
        assert_eq!(idle_with("upscaler", &[("upscaler", 0.0)]), None);
    }

    #[test]
    fn the_frame_generator_needs_frame_generation_on() {
        assert_eq!(idle_with("frame_generator", &[]), Some("needs frame generation"));
        assert_eq!(idle_with("frame_generator", &[("frame_generation", 0.0)]), Some("needs frame generation"));
        assert_eq!(idle_with("frame_generator", &[("frame_generation", 3.0)]), None);
    }

    #[test]
    fn rows_that_follow_another_row_wait_for_it() {
        // (The tone mapper's rows: `the_tone_mappers_rows_say_what_they_wait_for`.)
        assert_eq!(idle_with("motion_blur_scale", &[("motion_blur", 0.0)]), Some("needs motion blur"));
        assert_eq!(idle_with("motion_blur_limit", &[("motion_blur", 1.0)]), None);
        assert_eq!(idle_with("motion_blur_limit", &[]), None, "the title's own unknown: left alone");
        assert_eq!(idle_with("first_person_fov", &[]), Some("needs first person"));
        assert_eq!(idle_with("first_person_fov", &[("first_person", 1.0)]), None);
        assert_eq!(idle_with("gi_high_plus", &[("global_illumination_quality", 1.0)]), Some("needs GI at high"));
        assert_eq!(idle_with("gi_high_plus", &[("global_illumination_quality", 2.0)]), None);
        for key in ["season", "weather_hold"] {
            assert_eq!(idle_with(key, &[]), Some("needs a weather"), "{key}");
            assert_eq!(idle_with(key, &[("weather", 0.0)]), Some("needs a weather"), "{key}");
            assert_eq!(idle_with(key, &[("weather", 3.0)]), None, "{key}");
        }
        assert_eq!(idle_with("ds_haptics_volume", &[("ds_haptics", 0.0)]), Some("needs haptics"));
        assert_eq!(idle_with("ds_bt_haptics", &[]), None, "haptics on by default");
        assert_eq!(idle_with("ds_motor_rumble", &[("pad_rumble", 0.0)]), Some("needs rumble"));
        assert_eq!(idle_with("ds_rumble_boost", &[("pad_rumble", 1.0)]), None);
        assert_eq!(idle_with("ds_triggers_cars", &[("ds_triggers", 0.0)]), Some("needs triggers"));
        assert_eq!(idle_with("ds_brake_click", &[]), None, "triggers follow the DualSense by default");
        assert_eq!(idle_with("ds_debug_pictures", &[]), Some("needs debug log"));
        assert_eq!(idle_with("ds_debug_pictures", &[("ds_debug_log", 1.0)]), None);
    }

    #[test]
    fn every_key_a_rule_names_is_an_option() {
        use larp_game::settings::SETTINGS;
        // Every rule's row and the row it waits on are options of the table, so a renamed key
        // cannot leave a rule that never fires.
        let keys: Vec<&str> = SETTINGS.iter().map(|s| s.key).collect();
        let mut named = std::cell::RefCell::new(Vec::<String>::new());
        let asked = |k: &str| -> Option<f64> {
            named.borrow_mut().push(k.to_owned());
            None
        };
        let mut idle_rows = 0;
        for key in &keys {
            for hdr in [HDR_TONE_MAPPED, Hdr { on: true, tone_mapping: false }, Hdr { on: false, tone_mapping: false }] {
                idle_rows += usize::from(idle(key, &asked, hdr).is_some());
            }
        }
        assert!(idle_rows >= 30, "the defaults leave rows waiting: {idle_rows}");
        for k in named.get_mut().iter() {
            assert!(keys.contains(&k.as_str()), "{k} is not an option");
        }
        for key in [
            "upscaler_mode", "upscaler_sharpening", "frame_generation", "frame_generator", "scaling_mode", "hdr_peak_nits",
            "hdr_vignette", "motion_blur_limit", "motion_blur_scale", "first_person_fov", "gi_high_plus", "season",
            "weather_hold", "ds_bt_haptics", "ds_turbulence", "ds_motor_rumble", "ds_rumble_boost", "ds_trigger_strength",
            "ds_triggers_on_foot", "ds_speed_limiter", "ds_brake_click", "ds_debug_pictures", "hdr_tonemap",
        ]
        .into_iter()
        .chain(TONE_MAPPER_ROWS)
        {
            assert!(keys.contains(&key), "{key} is not an option");
        }
    }

    #[test]
    fn the_menu_offers_only_what_the_card_runs() {
        let rtx_40_50 = Card { nvidia: true, dlss: true, dlss_fg: true, skodar: true, rtx_40: true };
        let rtx_20_30 = Card { dlss_fg: false, skodar: false, rtx_40: false, ..rtx_40_50 };
        // RTX 20/30 with the MFG Unlocker: NGX says DLSS frame generation is there; Streamline still
        // refuses Skodar (#247), and the layer's 3x/4x unlock is not for it.
        let unlocked_20_30 = Card { dlss_fg: true, ..rtx_20_30 };
        assert!(offered("frame_generator", 1.0, unlocked_20_30));
        assert!(!offered("frame_generator", 5.0, unlocked_20_30));
        assert!(!offered("dlss_mfg_unlock", 1.0, unlocked_20_30));
        assert!(offered("dlss_mfg_unlock", 0.0, unlocked_20_30));
        assert!(offered("dlss_mfg_unlock", 1.0, rtx_40_50));
        let rtx_50 = Card { rtx_40: false, ..rtx_40_50 };
        assert!(!offered("dlss_mfg_unlock", 1.0, rtx_50));
        let gtx = Card { dlss: false, ..rtx_20_30 };
        let amd = Card { nvidia: false, ..gtx };
        assert!(offered("upscaler", 1.0, rtx_40_50));
        assert!(offered("upscaler", 3.0, rtx_20_30));
        assert!(!offered("upscaler", 1.0, gtx));
        assert!(!offered("upscaler", 3.0, gtx));
        assert!(!offered("upscaler", 1.0, amd));
        assert!(offered("upscaler", 2.0, amd));
        assert!(offered("frame_generator", 1.0, rtx_40_50));
        assert!(offered("frame_generator", 5.0, rtx_40_50));
        for card in [rtx_20_30, gtx, amd] {
            assert!(!offered("frame_generator", 1.0, card));
            assert!(!offered("frame_generator", 5.0, card));
            assert!(offered("frame_generator", 2.0, card));
            assert!(offered("frame_generator", 3.0, card));
        }
        assert!(offered("reflex", 2.0, gtx));
        assert!(!offered("reflex", 2.0, amd));
        assert!(offered("reflex", 0.0, amd));
        // Upscaler off or not, frame generation is offered, every count on every card (MVFG makes up to
        // 4x anywhere; what a generator cannot make, the menu's line says).
        for card in [rtx_40_50, rtx_20_30, gtx, amd] {
            for count in [0.0, 1.0, 2.0, 3.0] {
                assert!(offered("frame_generation", count, card));
            }
        }
        assert!(offered("taa", 1.0, amd));
    }
}
