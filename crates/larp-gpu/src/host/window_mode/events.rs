//! The window's state changes in the log (1.3: one player log explains a
//! bug), for the window the picture is shown in: minimized, restored or
//! maximized; its size after a resize; the monitor it is on (its name, mode,
//! refresh and whether Windows has it in HDR) when it first shows and when it
//! moves to another; and the display's mode changes (a resolution, refresh
//! or HDR switch in Windows). Each is said once per change; focus is the
//! input's (`larp_hle`'s gameinput), Alt+Enter's switch is [`super::switch`]'s.

use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, WM_DISPLAYCHANGE, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_SIZE, WM_WINDOWPOSCHANGED,
};

/// What was last said.
struct Seen {
    /// `WM_SIZE`'s kind: 0 restored, 1 minimized, 2 maximized.
    state: usize,
    size: (i32, i32),
    monitor: usize,
    /// Inside a drag of the window's edge or title bar.
    moving: bool,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen { state: 0, size: (0, 0), monitor: 0, moving: false });

/// A message to the window the picture is shown in.
pub(super) fn message(hwnd: HWND, message: u32, wparam: usize) {
    if !matches!(message, WM_SIZE | WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE | WM_WINDOWPOSCHANGED | WM_DISPLAYCHANGE) {
        return;
    }
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    match message {
        WM_ENTERSIZEMOVE => seen.moving = true,
        WM_SIZE if wparam <= 2 => {
            let size = client(hwnd);
            if wparam != seen.state {
                seen.state = wparam;
                match wparam {
                    1 => tracing::info!("window: minimized"),
                    2 => tracing::info!("window: maximized, {}x{}", size.0, size.1),
                    _ => tracing::info!("window: restored, {}x{}", size.0, size.1),
                }
                seen.size = size;
            } else if wparam != 1 && !seen.moving && size != seen.size {
                seen.size = size;
                tracing::info!("window: now {}x{}", size.0, size.1);
            }
        }
        WM_EXITSIZEMOVE => {
            seen.moving = false;
            let size = client(hwnd);
            if size != seen.size && seen.state != 1 {
                seen.size = size;
                tracing::info!("window: resized to {}x{}", size.0, size.1);
            }
        }
        WM_DISPLAYCHANGE => {
            // SAFETY: a plain query of our window.
            let m = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            seen.monitor = m.0 as usize;
            tracing::info!("display: Windows changed the display's mode: {}", describe(m));
        }
        _ => {}
    }
    if message == WM_WINDOWPOSCHANGED || seen.monitor == 0 {
        // SAFETY: a plain query of our window.
        let m = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if m.0 as usize != seen.monitor {
            let first = seen.monitor == 0;
            seen.monitor = m.0 as usize;
            tracing::info!("window: {} {}", if first { "on" } else { "moved to" }, describe(m));
        }
    }
}

/// The window's inner size.
fn client(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    // SAFETY: our window and a rectangle to fill.
    let _ = unsafe { GetClientRect(hwnd, &mut r) };
    (r.right - r.left, r.bottom - r.top)
}

/// "\\.\DISPLAY1 2560x1440 at 165 Hz, HDR on" for a monitor.
fn describe(m: HMONITOR) -> String {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: a structure of the size it names.
    if !unsafe { GetMonitorInfoW(m, std::ptr::from_mut(&mut info).cast::<MONITORINFO>()) }.as_bool() {
        return "a monitor Windows does not describe".to_owned();
    }
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: the NUL-ended device name GetMonitorInfoW gave, and a structure of the size it names.
    let read = unsafe { EnumDisplaySettingsW(windows::core::PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool();
    let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
    format!(
        "{}{} {}x{} at {} Hz, HDR {}",
        String::from_utf16_lossy(&info.szDevice[..len]),
        if info.monitorInfo.dwFlags & 1 != 0 { " (main)" } else { "" },
        if read { mode.dmPelsWidth } else { 0 },
        if read { mode.dmPelsHeight } else { 0 },
        if read { mode.dmDisplayFrequency } else { 0 },
        match hdr(m) {
            Some(true) => "on",
            Some(false) => "off",
            None => "not known",
        }
    )
}

/// Whether Windows has monitor `m` in HDR (its DXGI output's colour space is PQ).
fn hdr(m: HMONITOR) -> Option<bool> {
    use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
    use windows::core::Interface;
    // SAFETY: DXGI calls on interfaces we own.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else { break };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                if let Some(d) = output.cast::<IDXGIOutput6>().ok().and_then(|o6| o6.GetDesc1().ok())
                    && d.Monitor == m
                {
                    return Some(d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020);
                }
            }
        }
    }
    None
}
