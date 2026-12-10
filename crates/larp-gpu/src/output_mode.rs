//! The output mode and the sizes of the display planes composited into it
//! are independent. In particular a 1080p scene can carry a 4K UI plane.
use std::sync::OnceLock;

type Size = (u32, u32);
static SELECTED: OnceLock<Size> = OnceLock::new();

/// Set at launch only; the title's resolution setting requires a restart.
pub fn set_present_size(width: u32, height: u32) {
    if width != 0 && height != 0 {
        let _ = SELECTED.set((width, height));
    }
}

pub(crate) fn for_planes(scene: Size, overlays: impl Iterator<Item = Size>) -> Size {
    resolve(SELECTED.get().copied(), scene, overlays)
}

fn resolve(selected: Option<Size>, scene: Size, overlays: impl Iterator<Item = Size>) -> Size {
    selected.unwrap_or_else(|| overlays.fold(scene, |(w, h), (x, y)| (w.max(x), h.max(y))))
}

/// One line each time the sizes of a present change: the title's picture, its other
/// planes, the window's picture and the last DLSS dispatch's render and output size
/// (where a picture is resampled, and by how much, at an output the console has no
/// mode for: the 1440p blur reports).
pub(crate) fn note(picture: Size, planes: &[Size], window: Size, whole: bool) {
    type Seen = (Size, Vec<Size>, Size, [u32; 4]);
    static LAST: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
    let now = (picture, planes.to_vec(), window, crate::dlss::last_sizes());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref() != Some(&now) {
        tracing::info!("{}", line(picture, planes, window, whole, now.3, crate::planes::area_filter() != 0));
        *last = Some(now);
    }
}

fn line(picture: Size, planes: &[Size], window: Size, whole: bool, dlss: [u32; 4], filter: bool) -> String {
    let wh = |(w, h): Size| format!("{w}x{h}");
    let per = |(w, _): Size| f64::from(w) / f64::from(window.0.max(1));
    let over = if planes.is_empty() {
        "none".to_owned()
    } else {
        planes.iter().map(|&p| format!("{} ({:.2} texels a pixel)", wh(p), per(p))).collect::<Vec<_>>().join(", ")
    };
    let how = if filter { "footprint-averaged" } else { "one bilinear tap" };
    let upscaler = if dlss[0] == 0 {
        "no DLSS dispatch yet".to_owned()
    } else {
        format!(
            "DLSS render {}x{} for {}x{} (render aspect {:.4}, output's {:.4})",
            dlss[0],
            dlss[1],
            dlss[2],
            dlss[3],
            f64::from(dlss[0]) / f64::from(dlss[1].max(1)),
            f64::from(dlss[2]) / f64::from(dlss[3].max(1))
        )
    };
    format!(
        "present sizes: the title's picture {} ({}), its other planes {over} (drawn {how} where larger), the window {}; {upscaler}",
        wh(picture),
        if whole { "copied whole" } else { "drawn stretched" },
        wh(window)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sizes_line_names_each_resample() {
        let l = line((2560, 1440), &[(3840, 2160)], (2560, 1440), true, [1712, 960, 2560, 1440], true);
        assert!(l.contains("picture 2560x1440 (copied whole)"), "{l}");
        assert!(l.contains("3840x2160 (1.50 texels a pixel)"), "{l}");
        assert!(l.contains("footprint-averaged"), "{l}");
        assert!(l.contains("DLSS render 1712x960 for 2560x1440 (render aspect 1.7833, output's 1.7778)"), "{l}");
        let l = line((3840, 2160), &[], (3840, 2160), true, [0; 4], false);
        assert!(l.contains("other planes none") && l.contains("no DLSS dispatch yet"), "{l}");
    }

    #[test]
    fn menus_gameplay_and_hud_toggles_do_not_resize_an_explicit_output() {
        let hd = (1920, 1080);
        let uhd = (3840, 2160);
        for output in [hd, (2560, 1440), uhd] {
            for (scene, planes) in [(uhd, &[][..]), (hd, &[uhd][..]), (hd, &[][..])] {
                assert_eq!(resolve(Some(output), scene, planes.iter().copied()), output);
            }
        }
    }

    #[test]
    fn without_a_mode_the_title_still_sizes_the_display_with_all_its_planes() {
        assert_eq!(resolve(None, (1280, 720), [].into_iter()), (1280, 720));
        assert_eq!(resolve(None, (1920, 1080), [(3840, 2160)].into_iter()), (3840, 2160));
        assert_eq!(resolve(None, (1920, 1200), [(2560, 1080)].into_iter()), (2560, 1200));
    }
}
