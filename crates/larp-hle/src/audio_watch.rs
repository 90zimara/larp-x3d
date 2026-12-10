//! The sound output in the log (1.3: one player log explains a bug): the
//! default output device at the start, and when Windows switches it (a
//! headset plugged in, a device picked in the sound settings) or there is
//! none (unplugged or disabled). The title plays through WASAPI on the
//! host's COM, which no wrapper of ours sees, so a thread of ours asks
//! Windows every [`EVERY`] for the default device's id; a change is said once.

use std::time::Duration;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::core::GUID;

/// Time between asks.
const EVERY: Duration = Duration::from_secs(5);

/// `PKEY_Device_FriendlyName`.
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

/// Starts the thread once.
pub fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("larp-audio-watch".into()).spawn(watch);
    });
}

fn watch() {
    // SAFETY: this thread's COM, once.
    if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
        tracing::warn!(%e, "audio: the output device is not watched (COM)");
        return;
    }
    // SAFETY: a plain COM object.
    let enumerator: IMMDeviceEnumerator = match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(%e, "audio: the output device is not watched (no device enumerator)");
            return;
        }
    };
    // The last device's id (inner `None`: there was none); `None` before the first ask.
    let mut last: Option<Option<String>> = None;
    loop {
        let now = default_device(&enumerator);
        let id = now.as_ref().map(|(id, _)| id.clone());
        if last.as_ref() != Some(&id) {
            match now {
                Some((_, name)) if last.is_none() => tracing::info!("audio: output device: {name}"),
                Some((_, name)) => tracing::info!("audio: the default output device changed to {name}"),
                None => tracing::warn!("audio: no default output device (unplugged or disabled): no sound until one is back"),
            }
            last = Some(id);
        }
        std::thread::sleep(EVERY);
    }
}

/// The default output device's id and name; `None` when there is none.
fn default_device(enumerator: &IMMDeviceEnumerator) -> Option<(String, String)> {
    // SAFETY: COM calls on interfaces we own; GetId's string is freed once, the property cleared.
    unsafe {
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let raw = device.GetId().ok()?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as *const _));
        let mut name = None;
        if let Ok(store) = device.OpenPropertyStore(STGM_READ)
            && let Ok(mut v) = store.GetValue(&FRIENDLY_NAME)
        {
            let inner = &v.Anonymous.Anonymous;
            if inner.vt == VT_LPWSTR && !inner.Anonymous.pwszVal.is_null() {
                name = inner.Anonymous.pwszVal.to_string().ok();
            }
            let _ = PropVariantClear(&mut v);
        }
        Some((id.clone(), name.unwrap_or(id)))
    }
}
