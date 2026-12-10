//! HDR tone mapping and grading before the interface, natively: the
//! replacements of the game's final composite (`PS_Composite*`,
//! `shaders/replace/7c649c422f6208e4.pixel.hlsl`) and of its PQ output's
//! highlight shoulder (`6c948c6e56430fb7.pixel.hlsl`) read their settings
//! from the layer's constants, `b13 space50`, 16 dwords
//! ([`LAYER_CONSTANTS_REGISTER`]): what sov87/hdr-larp (GPL-3.0-or-later;
//! RenoDX's RenoDRT by clshortfuse, MIT) gives them through a ReShade
//! add-on, here a root parameter the layer adds to the pipelines of
//! replacements that bind it (`crate::pipeline::host`) and fills at each
//! draw (`crate::draw`).
//!
//! Off by default (larp-dilih): only where HDR is on (`LARP_HDR=1`) and a
//! tone mapper is asked for at the start (`hdr_tonemap` in settings.ini or
//! F10's Display page, `LARP_HDR_TONEMAP`) are the replacements read at all
//! (`crate::shader_replace`, `<hash>.pixel.hdr.dxil`, built from the local
//! shaders' `replace-hdr` folder). It sits on top of the layer's HDR10
//! output (`crate::hdr`: the HDR10 plane as the base, the HUD at paper
//! white): it changes only the game's own scene before its HUD.
//!
//! The settings: `LARP_HDR_TONEMAP` (`off` default, `renodrt`, `aces`, `dice`,
//! `reinhard`, `game`: the game's own curve with the grading), `LARP_HDR_PEAK_NITS` (0 or unset: the display's
//! peak as Windows reports it, `LARP_HDR_MAX_NITS` where set), and the grading
//! (`LARP_HDR_EXPOSURE`, `_HIGHLIGHTS`, `_SHADOWS`, `_CONTRAST`,
//! `_SATURATION`, `_HIGHLIGHT_SATURATION`, `_BLOWOUT`, `_FLARE`,
//! `_HUE_CORRECTION`, `_GRADE_STRENGTH`, `_VIGNETTE`), and the scene's paper
//! white `LARP_HDR_GAME_NITS` (203; the HUD's is `LARP_HDR_PAPER_WHITE`). They change
//! at any time ([`set`], the F10 menu); the shaders read them at their next
//! draw. Only where the game draws in HDR do they do anything: the shaders
//! test its HDR flag, and with the flags dword 0 they are the game's own.
//!
//! From cuddlyblanket/larp-frontier (a2dc2ee10, 4b46e2e40), after
//! sov87/hdr-larp (GPL-3.0-or-later) and RenoDX by clshortfuse (MIT).

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The register and space of the layer's constants in a replacement.
pub(crate) const LAYER_CONSTANTS_REGISTER: u32 = 13;
pub(crate) const LAYER_CONSTANTS_SPACE: u32 = 50;
/// Their size in dwords.
pub(crate) const LAYER_CONSTANTS_DWORDS: u32 = 16;

/// The dwords, as the shaders' `RenoDXConfig` lays them out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Field {
    /// 0 the game's own curve, 1 RenoDRT, 2 ACES, 3 DICE, 4 Reinhard.
    ToneMapper = 0,
    PeakNits = 1,
    GameNits = 2,
    /// The view heap's slot for a list word with bit 31 set (the layer's
    /// heap view, as the translation names it).
    HeapViewSlot = 3,
    Exposure = 4,
    Highlights = 5,
    Shadows = 6,
    Contrast = 7,
    Saturation = 8,
    HighlightSaturation = 9,
    Blowout = 10,
    Flare = 11,
    HueCorrection = 12,
    GradeStrength = 13,
    Vignette = 14,
    /// Above 0.5: on.
    Flags = 15,
}

/// The heap view's slot the translation names for a list word with bit 31
/// set (`shaders/replace/7c649c422f6208e4.pixel.hlsl`, "Bounds").
const HEAP_VIEW_SLOT: u32 = 606_783;

static VALUES: [AtomicU32; LAYER_CONSTANTS_DWORDS as usize] = [const { AtomicU32::new(0) }; LAYER_CONSTANTS_DWORDS as usize];
/// The values the start gave (the variables'), for a setting put back to its default.
static DEFAULTS: [AtomicU32; LAYER_CONSTANTS_DWORDS as usize] = [const { AtomicU32::new(0) }; LAYER_CONSTANTS_DWORDS as usize];
static PEAK_GIVEN_AT_START: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The peak was given (not the display's).
static PEAK_GIVEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STARTED: std::sync::Once = std::sync::Once::new();
/// The settings file asked for a tone mapper (not off) at its load (`ask`, before [`wanted`]).
static FILE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn env_f32(name: &str) -> Option<f32> {
    std::env::var(name).ok().and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite())
}

/// The tone mapper's number for a name (`renodrt`, `aces`, `dice`,
/// `reinhard`, `vanilla`); `off` and unknown names: `None` with `off` true.
pub fn tone_mapper_of(name: &str) -> Option<f32> {
    match name.trim().to_ascii_lowercase().as_str() {
        "vanilla" | "native" | "game" => Some(0.0),
        "renodrt" | "reference" | "default" => Some(1.0),
        "aces" => Some(2.0),
        "dice" | "neutral" => Some(3.0),
        "reinhard" => Some(4.0),
        _ => None,
    }
}

fn put(field: Field, value: f32) {
    VALUES[field as usize].store(value.to_bits(), Relaxed);
}

fn get(field: Field) -> f32 {
    f32::from_bits(VALUES[field as usize].load(Relaxed))
}

/// The settings from the variables, once (hdr-larp's "Reference (RenoDRT)"
/// preset where none is given).
fn start() {
    STARTED.call_once(|| {
        let mapper = std::env::var("LARP_HDR_TONEMAP").unwrap_or_default();
        let off = tone_mapper_of(&mapper).is_none();
        put(Field::ToneMapper, tone_mapper_of(&mapper).unwrap_or(1.0));
        let peak = env_f32("LARP_HDR_PEAK_NITS").filter(|&n| n > 0.0);
        PEAK_GIVEN.store(peak.is_some(), Relaxed);
        put(Field::PeakNits, peak.unwrap_or(1000.0).clamp(200.0, 4000.0));
        put(Field::GameNits, env_f32("LARP_HDR_GAME_NITS").unwrap_or(203.0).clamp(80.0, 500.0));
        VALUES[Field::HeapViewSlot as usize].store(HEAP_VIEW_SLOT, Relaxed);
        for (field, name, default, lo, hi) in [
            (Field::Exposure, "LARP_HDR_EXPOSURE", 1.0, 0.1, 4.0),
            (Field::Highlights, "LARP_HDR_HIGHLIGHTS", 1.0, 0.0, 2.0),
            (Field::Shadows, "LARP_HDR_SHADOWS", 1.0, 0.0, 2.0),
            (Field::Contrast, "LARP_HDR_CONTRAST", 1.0, 0.0, 2.0),
            (Field::Saturation, "LARP_HDR_SATURATION", 1.0, 0.0, 2.0),
            (Field::HighlightSaturation, "LARP_HDR_HIGHLIGHT_SATURATION", 1.0, 0.0, 2.0),
            (Field::Blowout, "LARP_HDR_BLOWOUT", 0.0, 0.0, 1.0),
            (Field::Flare, "LARP_HDR_FLARE", 0.0, 0.0, 1.0),
            (Field::HueCorrection, "LARP_HDR_HUE_CORRECTION", 0.5, 0.0, 1.0),
            (Field::GradeStrength, "LARP_HDR_GRADE_STRENGTH", 1.0, 0.0, 1.0),
            (Field::Vignette, "LARP_HDR_VIGNETTE", 0.0, 0.0, 1.0),
        ] {
            put(field, env_f32(name).unwrap_or(default).clamp(lo, hi));
        }
        put(Field::Flags, if off { 0.0 } else { 1.0 });
        for (d, v) in DEFAULTS.iter().zip(&VALUES) {
            d.store(v.load(Relaxed), Relaxed);
        }
        PEAK_GIVEN_AT_START.store(peak.is_some(), Relaxed);
        tracing::info!(
            on = !off,
            tone_mapper = get(Field::ToneMapper),
            peak_nits = if peak.is_some() { format!("{}", get(Field::PeakNits)) } else { "the display's".to_owned() },
            "HDR tone mapping before the interface (hdr-larp / RenoDX, native): settings"
        );
    });
}

/// [`wanted`], once decided.
static WANTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Whether the run loads the tone mapping's replacements (`<hash>.<stage>.hdr.dxil`,
/// `crate::shader_replace`): HDR asked for (`LARP_HDR=1`) and a tone mapper asked for at the
/// start (`LARP_HDR_TONEMAP`, else settings.ini's `hdr_tonemap`). Read once, before any program
/// is translated; the settings change at any time after, but a tone mapper turned on from off
/// in a run without them takes effect at the next start ([`shaders_read`]).
pub(crate) fn wanted() -> bool {
    *WANTED.get_or_init(|| {
        let asked = match std::env::var("LARP_HDR_TONEMAP") {
            Ok(v) => tone_mapper_of(&v).is_some(),
            Err(_) => FILE_ON.load(Relaxed),
        };
        let on = crate::hdr::hdr_enabled() && asked;
        if asked {
            tracing::info!(on, "HDR tone mapping before the interface: asked for; on only with HDR (LARP_HDR=1)");
        }
        on
    })
}

/// Whether this run read the tone mapping's replacements ([`wanted`], decided when the
/// replacement shaders' folder was read at the start; false where it was not read). Only then
/// does a tone mapper chosen in F10 take effect at once: loading them in a running game would
/// mean translating their programs again and making every pipeline that uses them anew, under
/// another root signature (the layer's constants), so F10 marks the choice for the next start
/// (`larp_hle::settings`).
pub fn shaders_read() -> bool {
    WANTED.get().copied().unwrap_or(false)
}

/// Whether the settings file asked for a tone mapper (not off) so far
/// ([`ask`]); for `larp_hle::settings::early_hdr`'s test.
pub fn asked_in_file() -> bool {
    FILE_ON.load(Relaxed)
}

/// The constants for a draw of a replacement that binds them.
pub(crate) fn constants() -> [u32; LAYER_CONSTANTS_DWORDS as usize] {
    start();
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| tracing::info!("HDR tone mapping: a replacement draws with the layer's constants (b13 space50)"));
    let mut values = VALUES.each_ref().map(|v| v.load(Relaxed));
    // The display's peak as Windows reports it (with `LARP_HDR_MAX_NITS`),
    // unless one was given.
    if !PEAK_GIVEN.load(Relaxed)
        && let Some([_, max, _]) = crate::hdr::display_info()
    {
        values[Field::PeakNits as usize] = max.clamp(200.0, 4000.0).to_bits();
    }
    values
}

/// Changes one setting (the F10 menu); taken at the next draw.
pub fn set(field: Field, value: f32) {
    start();
    match field {
        Field::HeapViewSlot => {}
        Field::PeakNits => {
            PEAK_GIVEN.store(value > 0.0, Relaxed);
            if value > 0.0 {
                put(field, value.clamp(200.0, 4000.0));
            }
        }
        _ => put(field, value),
    }
}

/// The F10 menu's setting `field` ([`Field`]'s number): `value`, or the
/// start's where `None`. The tone mapper's -1 is off (the game's picture).
pub fn ask(field: u8, value: Option<f64>) {
    start();
    let i = usize::from(field);
    if i >= LAYER_CONSTANTS_DWORDS as usize || i == Field::HeapViewSlot as usize {
        return;
    }
    if i == Field::ToneMapper as usize && value.is_some_and(|v| v >= 0.0) {
        FILE_ON.store(true, Relaxed);
    }
    let Some(v) = value.map(|v| v as f32).filter(|v| v.is_finite()) else {
        VALUES[i].store(DEFAULTS[i].load(Relaxed), Relaxed);
        if i == Field::ToneMapper as usize {
            VALUES[Field::Flags as usize].store(DEFAULTS[Field::Flags as usize].load(Relaxed), Relaxed);
        }
        if i == Field::PeakNits as usize {
            PEAK_GIVEN.store(PEAK_GIVEN_AT_START.load(Relaxed), Relaxed);
        }
        return;
    };
    if i == Field::ToneMapper as usize {
        put(Field::Flags, if v < 0.0 { 0.0 } else { 1.0 });
        put(Field::ToneMapper, v.clamp(0.0, 4.0));
        return;
    }
    if i == Field::PeakNits as usize {
        PEAK_GIVEN.store(v > 0.0, Relaxed);
        if v > 0.0 {
            put(Field::PeakNits, v.clamp(200.0, 4000.0));
        }
        return;
    }
    VALUES[i].store(v.to_bits(), Relaxed);
}

/// For the F10 menu: whether the tone mapping runs in this run, and with what.
pub fn status() -> String {
    if !crate::hdr::hdr_enabled() {
        return "Not in this run: it needs HDR on (the launcher's HDR, LARP_HDR=1).".to_owned();
    }
    if !wanted() {
        return "Not in this run: a tone mapper chosen now takes effect at the next start (its shaders are read once, at start)."
            .to_owned();
    }
    let draws = DRAWS.load(Relaxed);
    let values = constants();
    let peak = f32::from_bits(values[Field::PeakNits as usize]);
    let mapper = ["the game's curve", "RenoDRT", "ACES", "DICE", "Reinhard"]
        .get(get(Field::ToneMapper).round() as usize)
        .copied()
        .unwrap_or("?");
    if get(Field::Flags) < 0.5 {
        return "Off: the game's own picture.".to_owned();
    }
    if draws == 0 {
        return format!("{mapper} to {peak:.0} nits, waiting for the game's HDR picture.");
    }
    format!("{mapper} to {peak:.0} nits, paper white {:.0}.", f32::from_bits(values[Field::GameNits as usize]))
}

/// One setting as it stands (the F10 menu); the peak 0 while it is the display's.
pub fn value(field: Field) -> f32 {
    start();
    if field == Field::PeakNits && !PEAK_GIVEN.load(Relaxed) {
        return 0.0;
    }
    get(field)
}

/// Whether a replacement was given the constants yet (0 or 1; the F10 menu).
pub(crate) static DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_dwords_in_the_shaders_order() {
        assert_eq!(Field::Flags as usize + 1, LAYER_CONSTANTS_DWORDS as usize);
        assert_eq!(Field::HeapViewSlot as usize, 3);
        assert_eq!(tone_mapper_of("RenoDRT"), Some(1.0));
        assert_eq!(tone_mapper_of("off"), None);
    }
}
