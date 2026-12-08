//! The monitor the game's window opens on (`monitor` in settings.ini, F10's
//! Display page; `LARP_MONITOR`): `primary` (the default: where Windows
//! puts it), a number in Windows' order (1, 2, ...), or with the variable a
//! device name (`\\.\DISPLAY2`). The window opens in that monitor's middle;
//! Alt+Enter's borderless window then covers it.
//!
//! From cuddlyblanket/larp-frontier (c1a7ca039).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::core::BOOL;

/// A monitor: its device name and its area on the desktop.
#[derive(Clone, Debug)]
struct Monitor {
    device: String,
    area: RECT,
    primary: bool,
}

/// The settings file's choice (`crate`'s users: `larp_hle::settings`): 0
/// primary, else a number in Windows' order. `LARP_MONITOR` wins.
static ASKED: AtomicU32 = AtomicU32::new(0);

/// The settings file's choice, at its load (before the window is made).
pub fn ask(number: u32) {
    ASKED.store(number, Relaxed);
}

/// Every monitor, in Windows' order.
fn all() -> Vec<Monitor> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the Vec passed below, alive for the call.
        let list = unsafe { &mut *(list.0 as *mut Vec<Monitor>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: a structure of the size it names.
        if unsafe { GetMonitorInfoW(monitor, std::ptr::from_mut(&mut info).cast::<MONITORINFO>()) }.as_bool() {
            let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
            list.push(Monitor {
                device: String::from_utf16_lossy(&info.szDevice[..len]),
                area: info.monitorInfo.rcMonitor,
                primary: info.monitorInfo.dwFlags & 1 != 0,
            });
        }
        BOOL(1)
    }
    let mut list: Vec<Monitor> = Vec::new();
    // SAFETY: the callback writes only into `list`, which outlives the call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(std::ptr::from_mut(&mut list) as isize));
    }
    list
}

/// Which of `devices` (Windows' order) `asked` names: a number from 1, or a
/// device name; `None` for the primary one (`primary`, empty, `0`).
fn pick(asked: &str, devices: &[&str]) -> Option<Option<usize>> {
    let asked = asked.trim();
    if asked.is_empty() || asked == "0" || asked.eq_ignore_ascii_case("primary") {
        return Some(None);
    }
    match asked.parse::<usize>() {
        Ok(n) => (1..=devices.len()).contains(&n).then_some(Some(n - 1)),
        Err(_) => devices.iter().position(|d| d.eq_ignore_ascii_case(asked)).map(Some),
    }
}

/// The monitor asked for; `None`: the primary one (or one asked for that is
/// not there, said once).
fn chosen() -> Option<&'static Monitor> {
    static CHOSEN: OnceLock<Option<Monitor>> = OnceLock::new();
    CHOSEN
        .get_or_init(|| {
            let asked = std::env::var("LARP_MONITOR").unwrap_or_else(|_| ASKED.load(Relaxed).to_string());
            let monitors = all();
            let devices: Vec<&str> = monitors.iter().map(|m| m.device.as_str()).collect();
            match pick(&asked, &devices) {
                Some(None) => None,
                Some(Some(i)) => {
                    let m = &monitors[i];
                    tracing::info!(
                        asked = asked.trim(),
                        device = %m.device,
                        area = format_args!("{}x{} at {},{}", m.area.right - m.area.left, m.area.bottom - m.area.top, m.area.left, m.area.top),
                        primary = m.primary,
                        "monitor: the game's window opens on this one (settings monitor, LARP_MONITOR)"
                    );
                    Some(m.clone())
                }
                None => {
                    tracing::warn!(asked = asked.trim(), there = ?devices, "monitor: no such monitor; the primary one is used");
                    None
                }
            }
        })
        .as_ref()
}

/// The chosen monitor's device name (`\\.\DISPLAY2`); `None`: the primary one.
pub(crate) fn chosen_device() -> Option<&'static str> {
    chosen().map(|m| m.device.as_str())
}

/// Where a window of `width` x `height` (its outer size) goes so that it is
/// in the middle of the chosen monitor; `None`: where Windows puts it.
pub(crate) fn window_origin(width: i32, height: i32) -> Option<(i32, i32)> {
    let m = chosen()?;
    let (w, h) = (m.area.right - m.area.left, m.area.bottom - m.area.top);
    Some((m.area.left + ((w - width) / 2).max(0), m.area.top + ((h - height) / 2).max(0)))
}

#[cfg(test)]
mod tests {
    use super::pick;

    #[test]
    fn a_monitor_by_number_or_name() {
        let d = [r"\\.\DISPLAY1", r"\\.\DISPLAY2"];
        assert_eq!(pick("primary", &d), Some(None));
        assert_eq!(pick("0", &d), Some(None));
        assert_eq!(pick("", &d), Some(None));
        assert_eq!(pick("2", &d), Some(Some(1)));
        assert_eq!(pick(r" \\.\display2 ", &d), Some(Some(1)));
        assert_eq!(pick("3", &d), None);
        assert_eq!(pick(r"\\.\DISPLAY9", &d), None);
    }
}
