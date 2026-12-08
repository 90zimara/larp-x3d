//! Output sizes: what the `resolution` option takes (settings.ini, the F10 menu,
//! `LARP_RESOLUTION`), the display's own modes, and how a size given is made one the
//! title and the upscalers can use. One place for the parsing, the checks and the list:
//! the settings (`super`), `apps/larp` (which sizes need a native display mode) and a
//! settings guard call these.
//!
//! - `auto`: the main display's desktop size (2560x1440 where it cannot be read).
//! - `WxH` (`3440x1440`, `3440 X 1440`), or a shorthand: `720p`, `936p`, `1080p`,
//!   `1200p`, `1440p`, `1600p`, `4k`/`2160p`, `5k`, `8k`.
//! - Narrower than 16:10 (4:3, 5:4): the 16:9 size of the same width, shown with black
//!   bars above and below (the title is drawn for 16:9 and wider).
//! - Each side down to a multiple of 8, as every one of the title's own modes is.
//! - At least 1280x720, at most 8K's pixels (7680x4320) and 16384 wide.
//!
//! The title's own five modes run as they are; every other size is made the title's
//! display mode (`apps/larp` `ultrawide_output`).

use std::sync::OnceLock;

use larp_game::settings::{Choice, Setting, Target, size};

/// A width and a height in pixels.
pub type Size = (u32, u32);

/// The title's own fixed mode list (`video.resolutionFullscreen`): no native mode needed.
pub const TITLE_MODES: [Size; 5] = [(3840, 2160), (2560, 1440), (1920, 1080), (1664, 936), (1280, 720)];
/// `auto` where the display's size cannot be read: larp's own default output.
pub const FALLBACK: Size = (2560, 1440);
/// The smallest output.
pub const LEAST: Size = (1280, 720);
/// The most pixels of an output: 8K's.
pub const MOST_PIXELS: u64 = 7680 * 4320;
/// The widest output: the largest texture side.
pub const MOST_SIDE: u32 = 16384;
/// Every side a multiple of this: the title's own modes all are (1664x936), and its
/// half- and quarter-size targets stay whole pixels.
pub const STEP: u32 = 8;

/// `text` as a size before any check: `auto` (as `auto`), `WxH` or a shorthand.
pub fn parse_with(text: &str, auto: Size) -> Result<Size, String> {
    let t = text.trim().to_ascii_lowercase();
    let short = match t.as_str() {
        "auto" | "default" | "" => Some(auto),
        "720p" | "hd" => Some((1280, 720)),
        "936p" => Some((1664, 936)),
        "1080p" | "fhd" => Some((1920, 1080)),
        "1200p" => Some((1920, 1200)),
        "1440p" | "qhd" => Some((2560, 1440)),
        "1600p" => Some((2560, 1600)),
        "4k" | "2160p" | "uhd" => Some((3840, 2160)),
        "5k" => Some((5120, 2880)),
        "8k" => Some((7680, 4320)),
        _ => None,
    };
    if let Some(s) = short {
        return Ok(s);
    }
    let (w, h) = t.split_once(['x', '*', '\u{d7}']).ok_or_else(|| format!("`{}` is not WxH, auto or a shorthand like 1440p", text.trim()))?;
    match (w.trim().parse::<u32>(), h.trim().parse::<u32>()) {
        (Ok(w), Ok(h)) if w > 0 && h > 0 => Ok((w, h)),
        _ => Err(format!("`{}` is not WxH, auto or a shorthand like 1440p", text.trim())),
    }
}

/// `size` made one the title can use, and what was changed (for the log); an error for
/// one too small or too large.
pub fn fit((mut w, mut h): Size) -> Result<(Size, Option<String>), String> {
    let given = (w, h);
    let mut notes = Vec::new();
    if u64::from(w) * 10 < u64::from(h) * 16 {
        h = (u64::from(w) * 9 / 16) as u32;
        notes.push(format!("{} is drawn as 16:9 ({w}x{h} before rounding) with black bars above and below", aspect(given)));
    }
    let rounded = (w / STEP * STEP, h / STEP * STEP);
    if rounded != (w, h) {
        notes.push(format!("each side down to a multiple of {STEP}"));
    }
    (w, h) = rounded;
    if w < LEAST.0 || h < LEAST.1 {
        return Err(format!("{}x{} is under {}x{}", given.0, given.1, LEAST.0, LEAST.1));
    }
    if w > MOST_SIDE || u64::from(w) * u64::from(h) > MOST_PIXELS {
        return Err(format!("{}x{} is over 8K's pixels (7680x4320) or {MOST_SIDE} wide", given.0, given.1));
    }
    Ok(((w, h), (!notes.is_empty()).then(|| format!("{}x{} given: {}", given.0, given.1, notes.join(", ")))))
}

/// `text` as a usable size, `auto` the display's.
pub fn resolve(text: &str) -> Result<(Size, Option<String>), String> {
    fit(parse_with(text, auto())?)
}

/// The size's shape, for the log and the lists.
pub fn aspect((w, h): Size) -> &'static str {
    let r = f64::from(w) / f64::from(h.max(1));
    [(5.0 / 4.0, "5:4"), (4.0 / 3.0, "4:3"), (16.0 / 10.0, "16:10"), (16.0 / 9.0, "16:9"), (21.5 / 9.0, "21:9"), (32.0 / 9.0, "32:9"), (48.0 / 9.0, "48:9")]
        .iter()
        .find(|(a, _)| (r - a).abs() / a < 0.03)
        .map_or("other", |&(_, name)| name)
}

/// Whether the size needs a native display mode: it is not one of the title's own.
pub fn native(size: Size) -> bool {
    !TITLE_MODES.contains(&size)
}

/// The main display's desktop size, read once.
pub fn desktop() -> Option<Size> {
    static DESKTOP: OnceLock<Option<Size>> = OnceLock::new();
    *DESKTOP.get_or_init(|| mode(windows_sys::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS))
}

/// What `auto` is: the desktop's size as [`fit`] makes it, else [`FALLBACK`].
pub fn auto() -> Size {
    desktop().and_then(|d| fit(d).ok()).map_or(FALLBACK, |(s, _)| s)
}

/// Whether `size` fits on the main display (`true` when its size is not known).
pub fn fits_display(size: Size) -> bool {
    desktop().is_none_or(|(w, h)| size.0 <= w && size.1 <= h)
}

/// The main display's modes as [`listed`] gives them, read once.
pub fn display_modes() -> &'static [Size] {
    static MODES: OnceLock<Vec<Size>> = OnceLock::new();
    MODES.get_or_init(|| listed((0..).map_while(mode)))
}

/// Mode `n` of the main display (or `ENUM_CURRENT_SETTINGS`).
fn mode(n: u32) -> Option<Size> {
    use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, EnumDisplaySettingsW};
    // SAFETY: a zeroed DEVMODEW with its size set, filled by the call; a null device is the main display.
    unsafe {
        let mut m: DEVMODEW = std::mem::zeroed();
        m.dmSize = size_of::<DEVMODEW>() as u16;
        (EnumDisplaySettingsW(std::ptr::null(), n, &mut m) != 0).then_some((m.dmPelsWidth, m.dmPelsHeight))
    }
}

/// `sizes` as [`fit`] makes them, the unusable left out, each once, largest first.
pub fn listed(sizes: impl IntoIterator<Item = Size>) -> Vec<Size> {
    let mut out: Vec<Size> = sizes.into_iter().filter_map(|s| fit(s).ok()).map(|(s, _)| s).collect();
    out.sort_unstable_by_key(|&(w, h)| std::cmp::Reverse((u64::from(w) * u64::from(h), w)));
    out.dedup();
    out
}

/// The option `def` with its choices for this run, if it is the output size: `auto`
/// (this display's size), then the table's sizes, the display's modes and `extra` (the
/// file's own value), largest first. Made once a run (the strings are kept for it).
pub fn setting(def: &'static Setting, extra: Option<&str>) -> &'static Setting {
    if !matches!(def.target, Target::OutputSize { .. }) {
        return def;
    }
    let table = def.choices.iter().filter_map(|c| parse_with(c.text, auto()).ok().filter(|_| c.text != "auto"));
    let extra = extra.and_then(|t| resolve(t).ok()).map(|(s, _)| s);
    let sizes = listed(table.chain(display_modes().iter().copied()).chain(extra));
    let mut choices = vec![Choice { text: "auto", value: size(auto().0, auto().1) }];
    choices.extend(sizes.into_iter().map(|(w, h)| Choice { text: Box::leak(format!("{w}x{h}").into_boxed_str()), value: size(w, h) }));
    Box::leak(Box::new(Setting { choices: Box::leak(choices.into_boxed_slice()), ..*def }))
}

/// The run's output size, said once: what was given and where, what it became and why.
pub fn report(given: &str, from: &str, size: Option<Size>) {
    let Some(s) = size else {
        println!("resolution     the title's output size this run: the title's own, its saved setting");
        return;
    };
    let note = parse_with(given, auto()).ok().and_then(|g| fit(g).ok()).and_then(|(_, n)| n);
    let desk = desktop().map_or_else(|| "not read".to_owned(), |(w, h)| format!("{w}x{h}"));
    println!(
        "resolution     the title's output size this run: {}x{} ({}, {}) from {from} `{}`{}; the display {desk}{}",
        s.0,
        s.1,
        aspect(s),
        if native(s) { "a native display mode" } else { "the title's own mode" },
        given.trim(),
        note.map_or_else(String::new, |n| format!(" ({n})")),
        if fits_display(s) { "" } else { ", smaller: the picture is scaled down to it" },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTO: Size = (2560, 1440);
    fn get(t: &str) -> Result<Size, String> {
        fit(parse_with(t, AUTO)?).map(|(s, _)| s)
    }

    #[test]
    fn sizes_and_shorthands_parse() {
        assert_eq!(get("3440x1440"), Ok((3440, 1440)));
        assert_eq!(get(" 5120 X 1440 "), Ok((5120, 1440)));
        assert_eq!(get("3840*1600"), Ok((3840, 1600)));
        assert_eq!(get("auto"), Ok(AUTO));
        assert_eq!(get("1440P"), Ok((2560, 1440)));
        assert_eq!(get("4k"), Ok((3840, 2160)));
        assert_eq!(get("2160p"), Ok((3840, 2160)));
        assert_eq!(get("936p"), Ok((1664, 936)));
        assert_eq!(get("720p"), Ok((1280, 720)));
        assert_eq!(get("5k"), Ok((5120, 2880)));
        assert_eq!(get("8k"), Ok((7680, 4320)));
        for bad in ["3440x", "x1440", "banana", "-1x5", "0x0"] {
            assert!(get(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_aspect_the_brief_names_fits_as_it_is() {
        for s in [
            (1920, 1080), (2560, 1440), (3840, 2160), (5120, 2880), (7680, 4320), // 16:9
            (1920, 1200), (2560, 1600), (3840, 2400), // 16:10
            (2560, 1080), (3440, 1440), (3840, 1600), (5120, 2160), // 21:9
            (3840, 1080), (5120, 1440), (7680, 2160), // 32:9
        ] {
            assert_eq!(fit(s), Ok((s, None)), "{s:?}");
        }
        assert_eq!(aspect((1920, 1200)), "16:10");
        assert_eq!(aspect((3440, 1440)), "21:9");
        assert_eq!(aspect((2560, 1080)), "21:9");
        assert_eq!(aspect((5120, 1440)), "32:9");
        assert_eq!(aspect((1600, 1200)), "4:3");
        assert_eq!(aspect((1280, 1024)), "5:4");
        assert_eq!(aspect((5760, 1080)), "48:9");
    }

    #[test]
    fn odd_sizes_round_down_and_say_so() {
        let (s, note) = fit((1366, 768)).unwrap();
        assert_eq!(s, (1360, 768));
        assert!(note.unwrap().contains("multiple of 8"));
        assert_eq!(fit((1600, 900)).unwrap().0, (1600, 896));
        assert_eq!(fit((3441, 1441)).unwrap().0, (3440, 1440));
    }

    #[test]
    fn narrow_shapes_become_16_9_with_bars() {
        let (s, note) = fit((1600, 1200)).unwrap();
        assert_eq!(s, (1600, 896));
        assert!(note.unwrap().contains("4:3 is drawn as 16:9"));
        assert_eq!(fit((2560, 2048)).unwrap().0, (2560, 1440)); // 5:4
        assert_eq!(fit((1280, 1024)).unwrap().0, (1280, 720));
        assert!(fit((1024, 768)).is_err(), "1024x576 is under 1280x720");
    }

    #[test]
    fn too_small_or_too_large_is_refused() {
        assert!(fit((1024, 600)).is_err());
        assert!(fit((15360, 4320)).is_err(), "over 8K's pixels");
        assert!(fit((20000, 1440)).is_err());
        assert!(fit((16384, 1024)).is_ok());
        assert!(fit((8192, 4320)).is_err());
    }

    #[test]
    fn the_mode_list_is_fitted_deduplicated_and_sorted() {
        let modes = [(1920, 1080), (1920, 1080), (800, 600), (2560, 1440), (1366, 768), (1360, 768), (3840, 2160), (1280, 1024), (1280, 720)];
        assert_eq!(listed(modes), vec![(3840, 2160), (2560, 1440), (1920, 1080), (1360, 768), (1280, 720)]);
    }

    #[test]
    fn only_sizes_off_the_titles_list_need_a_native_mode() {
        assert!(!native((2560, 1440)) && !native((3840, 2160)) && !native((1664, 936)));
        assert!(native((3440, 1440)) && native((1920, 1200)) && native((3200, 1800)) && native((7680, 4320)));
    }

    #[test]
    fn the_settings_row_offers_auto_then_the_tables_sizes() {
        let def = larp_game::settings::SETTINGS.iter().find(|s| matches!(s.target, Target::OutputSize { .. })).unwrap();
        let row = setting(def, Some("3200x1800"));
        assert_eq!(row.choices[0].text, "auto");
        let texts: Vec<&str> = row.choices.iter().map(|c| c.text).collect();
        for t in ["7680x4320", "5120x2880", "3840x2400", "3440x1440", "3200x1800", "2560x1080", "1280x720"] {
            assert!(texts.contains(&t), "{t} in {texts:?}");
        }
        assert_eq!(texts.iter().filter(|t| **t == "2560x1440").count(), 1);
    }
}
