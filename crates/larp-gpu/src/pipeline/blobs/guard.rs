//! The guard around the driver's pipeline compiler (`LARP_COMPILER_GUARD`: on by default on AMD
//! and Intel cards, off on NVIDIA and others; `=1`/`=0` force it) and the compile log
//! (`LARP_LOG_PIPELINE_COMPILE`), from larp-amd 4.6.1 (iceboerg00, GPL-3.0-or-later), via
//! larp-frontier v2026.12.08-exp2 (`d3d12ma/seh_guard.cpp`, built as C).
//!
//! With the guard, a fault in the driver's shader compiler while a host pipeline is created (an
//! access violation, an illegal instruction, a C++ exception leaving the driver: Intel Arc's
//! `igc-default64.dll`, AMD's `amdxc64`) ends that creation with `E_FAIL` instead of the game;
//! the pipeline is then left out as any the host refuses. What the fault leaves of the driver's
//! state is not known: it is said, with the pipeline, so a crash that follows can be put down
//! to it. A compiler that ends the process itself (a fail-fast) is not caught, and neither is a
//! fault the driver catches itself and answers with a removed device.
//!
//! On by default on AMD and Intel since #296: AMD's `amdxc64.dll` dereferenced null while an
//! RX 9070 XT built a pipeline at boot, and the game closed. The guard costs one SEH frame
//! (table-based on x64: nothing on entry), a closure call and a once-read flag per creation,
//! against the milliseconds to seconds of the compile itself.

use std::io::Write;
use std::sync::{Mutex, OnceLock};

#[repr(C)]
#[derive(Default)]
struct SehFault {
    code: u32,
    access_kind: u32,
    address: u64,
    access_address: u64,
}

unsafe extern "C" {
    fn larp_seh_call(
        f: unsafe extern "C-unwind" fn(*mut std::ffi::c_void),
        ctx: *mut std::ffi::c_void,
        fault: *mut SehFault,
    ) -> i32;
}

/// What `LARP_COMPILER_GUARD` asks: on for `1`/`on`, off for `0`/`off`, the card's default
/// (`None`) unset, empty or anything else.
fn asked(value: Option<&str>) -> Option<bool> {
    let v = value?.trim();
    if v == "1" || v.eq_ignore_ascii_case("on") {
        Some(true)
    } else if v == "0" || v.eq_ignore_ascii_case("off") {
        Some(false)
    } else {
        None
    }
}

/// Whether the guard is on for a card of PCI vendor `vendor` with `LARP_COMPILER_GUARD` set to
/// `value`, and why (for the log line): the switch forces it either way; else on for AMD and Intel
/// cards, whose compilers have faulted building the game's pipelines (#296), and off for NVIDIA
/// and any other or unknown card.
fn guard_for(vendor: u32, value: Option<&str>) -> (bool, &'static str) {
    use crate::vendor::{AMD, INTEL};
    match asked(value) {
        Some(on) => (on, "forced by LARP_COMPILER_GUARD"),
        None => (matches!(vendor, AMD | INTEL), crate::vendor::name(vendor)),
    }
}

/// `LARP_COMPILER_GUARD` and the host card's maker (read once, said once: [`say`] at the
/// device, before any pipeline is made).
fn guard_on() -> bool {
    #[cfg(test)]
    if FORCED_FOR_TEST.get() {
        return true;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let (on, why) = guard_for(
            crate::vendor::vendor(),
            std::env::var("LARP_COMPILER_GUARD").ok().as_deref(),
        );
        tracing::info!(
            "compiler guard: {} ({why}): a fault in the driver's shader compiler {}",
            if on { "on" } else { "off" },
            if on {
                "leaves that pipeline out, named in the log, and the game goes on"
            } else {
                "closes the game (LARP_COMPILER_GUARD=1 catches it)"
            }
        );
        on
    })
}

/// Says the guard's line ([`guard_on`]) once the host card is known.
pub(crate) fn say() {
    guard_on();
}

#[cfg(test)]
thread_local! {
    /// The guard on for this test thread, whatever the card and the switch.
    static FORCED_FOR_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with the guard on for this thread (tests).
#[cfg(test)]
pub(super) fn guarded_for_test<R>(f: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            FORCED_FOR_TEST.set(false);
        }
    }
    FORCED_FOR_TEST.set(true);
    let _reset = Reset;
    f()
}

enum CompileLog {
    Off,
    Stderr,
    File(Mutex<std::fs::File>),
}

/// `LARP_LOG_PIPELINE_COMPILE`: `1`/`stderr` or a file's path: a line with the pipeline's
/// blob name and shaders written and flushed before every host pipeline creation, so that a
/// crash the guard does not catch still names the pipeline it was compiling.
fn compile_log() -> &'static CompileLog {
    static LOG: OnceLock<CompileLog> = OnceLock::new();
    LOG.get_or_init(|| {
        let Ok(raw) = std::env::var("LARP_LOG_PIPELINE_COMPILE") else {
            return CompileLog::Off;
        };
        let v = raw.trim();
        if v.is_empty() || v == "0" || v.eq_ignore_ascii_case("off") {
            return CompileLog::Off;
        }
        if v == "1" || v.eq_ignore_ascii_case("stderr") {
            tracing::info!("pipelines: each creation said before it is made, on stderr (LARP_LOG_PIPELINE_COMPILE)");
            return CompileLog::Stderr;
        }
        match std::fs::OpenOptions::new().create(true).append(true).open(v) {
            Ok(f) => {
                tracing::info!(path = v, "pipelines: each creation said before it is made (LARP_LOG_PIPELINE_COMPILE)");
                CompileLog::File(Mutex::new(f))
            }
            Err(e) => {
                tracing::warn!(path = v, error = %e, "pipelines: LARP_LOG_PIPELINE_COMPILE not opened, on stderr");
                CompileLog::Stderr
            }
        }
    })
}

fn flush_line(line: &str) {
    match compile_log() {
        CompileLog::Off => {}
        CompileLog::Stderr => {
            let mut err = std::io::stderr().lock();
            let _ = writeln!(err, "{line}");
            let _ = err.flush();
        }
        CompileLog::File(file) => {
            let mut f = file.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }
}

/// `module+offset` of a code address, or the address alone.
fn located(address: usize) -> String {
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
        GetModuleHandleExW,
    };
    let mut module: HMODULE = std::ptr::null_mut();
    // SAFETY: looks up the module holding `address`, its count unchanged.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        )
    };
    if found == 0 {
        return format!("{address:#x}");
    }
    let mut path = [0u16; 260];
    // SAFETY: a loaded module and the buffer's length.
    let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) };
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let name = path.rsplit('\\').next().unwrap_or(&path);
    format!("{name}+{:#x}", address.saturating_sub(module as usize))
}

/// Runs `create` (a host `Create*PipelineState` for the blob `name`, of `kind`, `mode` "load"
/// or "make"), said first with `LARP_LOG_PIPELINE_COMPILE` and guarded when [`guard_on`];
/// `shaders` names its shaders (stage and hash each) for those lines. A caught fault is said
/// once, at error, with the blob, the shaders and the faulting module+offset, and ends in
/// `E_FAIL`: the maker keeps "no host pipeline" as that pipeline's answer for the run
/// (`super::super::make`), so it is not made again.
pub(super) fn create<T, F: FnOnce() -> windows::core::Result<T>>(
    name: &str,
    kind: &str,
    mode: &str,
    shaders: impl Fn() -> String,
    create: F,
) -> windows::core::Result<T> {
    let logging = !matches!(compile_log(), CompileLog::Off);
    if logging {
        flush_line(&format!(
            "pipeline-compile tid={} mode={mode} kind={kind} blob={name} shaders={}",
            crate::host::thread_id(),
            shaders()
        ));
    }
    if !guard_on() {
        return create();
    }
    struct Ctx<F, T> {
        func: Option<F>,
        result: Option<windows::core::Result<T>>,
    }
    // "C-unwind": the guard's handler unwinds through this frame; a plain "C" one would
    // abort the process there instead.
    unsafe extern "C-unwind" fn trampoline<F: FnOnce() -> windows::core::Result<T>, T>(raw: *mut std::ffi::c_void) {
        // SAFETY: `raw` is the `Ctx<F, T>` on `create`'s stack.
        let ctx = unsafe { &mut *raw.cast::<Ctx<F, T>>() };
        if let Some(func) = ctx.func.take() {
            ctx.result = Some(func());
        }
    }
    let mut ctx = Ctx { func: Some(create), result: None };
    let mut fault = SehFault::default();
    // SAFETY: `trampoline` runs at once inside `larp_seh_call`'s `__try`, with a pointer to
    // `ctx`, which outlives the call.
    let ok = unsafe { larp_seh_call(trampoline::<F, T>, (&raw mut ctx).cast(), &raw mut fault) };
    if ok != 0 {
        return ctx.result.unwrap_or_else(|| Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL)));
    }
    // The closure's result was never made: forget what is left of it (the driver's, mid-call).
    std::mem::forget(ctx);
    let at = located(fault.address as usize);
    let access = if fault.code == 0xC000_0005 {
        let op = match fault.access_kind {
            0 => "read",
            1 => "write",
            _ => "execute",
        };
        format!(" ({op} {:#x})", fault.access_address)
    } else {
        String::new()
    };
    tracing::error!(
        thread = crate::host::thread_id(),
        mode,
        kind,
        blob = name,
        shaders = %shaders(),
        exception = %format_args!("{:#010x}", fault.code),
        at = %format!("{at}{access}"),
        "host pipeline: the driver's shader compiler faulted, caught (LARP_COMPILER_GUARD): this pipeline is left out; \
         if the game ends soon after, the fault may have left the driver broken"
    );
    if logging {
        flush_line(&format!(
            "pipeline-compile-CRASH tid={} mode={mode} kind={kind} blob={name} shaders={} code={:#010x} at={at}{access}",
            crate::host::thread_id(),
            shaders(),
            fault.code
        ));
    }
    Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::vendor::{AMD, INTEL, NVIDIA};

    /// Unset: on for AMD and Intel (#296), off for NVIDIA, other and unknown cards.
    #[test]
    fn on_by_default_on_amd_and_intel_only() {
        assert_eq!(guard_for(AMD, None), (true, "AMD"));
        assert_eq!(guard_for(INTEL, None), (true, "Intel"));
        assert_eq!(guard_for(NVIDIA, None), (false, "NVIDIA"));
        assert_eq!(guard_for(0x1414, None), (false, "Microsoft (software)"));
        assert_eq!(guard_for(0, None), (false, "unknown"));
        // Empty or not a value it knows: the card's default.
        assert_eq!(guard_for(AMD, Some("")), (true, "AMD"));
        assert_eq!(guard_for(NVIDIA, Some("maybe")), (false, "NVIDIA"));
    }

    /// `LARP_COMPILER_GUARD=1`/`=0` (and on/off) force it on any card.
    #[test]
    fn the_switch_forces_it_either_way() {
        let forced = "forced by LARP_COMPILER_GUARD";
        for vendor in [AMD, INTEL, NVIDIA, 0] {
            for on in ["1", " 1 ", "on", "ON"] {
                assert_eq!(guard_for(vendor, Some(on)), (true, forced), "{vendor:#x} {on:?}");
            }
            for off in ["0", "off", " Off "] {
                assert_eq!(guard_for(vendor, Some(off)), (false, forced), "{vendor:#x} {off:?}");
            }
        }
    }

    /// A fault inside the guard becomes `E_FAIL` and the call returns; a normal call passes its
    /// result through. (The guard reads `LARP_COMPILER_GUARD` once: this calls the C side
    /// directly.)
    #[test]
    fn a_fault_is_caught_and_a_result_passes() {
        unsafe extern "C-unwind" fn faults(_: *mut std::ffi::c_void) {
            // SAFETY: not safe: reads address 8 on purpose, for the guard to catch.
            unsafe { std::ptr::read_volatile(std::ptr::without_provenance::<u32>(8)) };
        }
        unsafe extern "C-unwind" fn sets(raw: *mut std::ffi::c_void) {
            // SAFETY: a `u32` on the test's stack.
            unsafe { *raw.cast::<u32>() = 7 };
        }
        let mut fault = SehFault::default();
        // SAFETY: the fault is caught by the guard.
        let ok = unsafe { larp_seh_call(faults, std::ptr::null_mut(), &raw mut fault) };
        assert_eq!((ok, fault.code, fault.access_kind, fault.access_address), (0, 0xC000_0005, 0, 8));
        let mut v = 0u32;
        // SAFETY: as above, with no fault.
        let ok = unsafe { larp_seh_call(sets, (&raw mut v).cast(), &raw mut fault) };
        assert_eq!((ok, v), (1, 7));
    }
}
