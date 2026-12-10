//! The title's `Sleep`, passed to the host with the call's place in the
//! title noted for the frame's waits (`larp_gpu::framewaits`): its
//! polls sleep where its render thread ends a frame and where one of its
//! pools has run out, and only the place tells those apart.
//!
//! `LARP_RENDER_FENCE_WAIT` (on; `=0` off, for A/B with the same exe; build
//! 1.0.2.1 only): the title's wait for a fence value (its function at
//! 0x144fb0ad0) reads the fence's memory in a loop with `Sleep(0)` between
//! the reads, and its render thread stands there at the end of each frame:
//! about 8,000 calls and 4.75 ms of a processor a frame at priority 15
//! (measured 10 Dec 2026, `LARP_CARD_TIMES`). That `Sleep(0)`, known by its
//! return address (0x144fb0c27) and only that one, parks the thread
//! (`larp_gpu::fencewait`) until the layer moves a fence or writes title
//! memory, at most [`FENCE_PARK_MS`]; the title's loop then reads its fence
//! again, as after its `Sleep(0)`. The loop keeps the fence's address in
//! `rdi` and the value it waits for in `rsi` across the call; the parked
//! thread does not park when the value is already there. All three code
//! sites are compared byte for byte before the title runs; on another build,
//! or when one differs, every `Sleep(0)` stays as it was. A
//! `render fence wait:` line every 10 s counts the parked waits, those woken
//! and those that timed out.
//!
//! The optional `LARP_WAIT_SPIN_US` setting lets all title-imported non-alertable single-object waits poll briefly
//! before blocking; it has no caller-RVA filter. It is off by default; see the FAQ before enabling it.
#![allow(non_snake_case)]

use std::hint::spin_loop;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use larp_gpu::fencewait::{self, Parked};

use windows_sys::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    WaitForSingleObject as host_wait_for_single_object,
    WaitForSingleObjectEx as host_wait_for_single_object_ex,
};

use crate::{HleModule, hle_export, runtime};

/// `Sleep(ms)`: the return address is the place, and it is on the stack
/// only here, before any frame of ours. The caller's `rdi` and `rsi`
/// (nonvolatile, untouched until here) go along: at the fence poll they are
/// the fence's address and the value waited for.
#[unsafe(naked)]
extern "system" fn Sleep(_ms: u32) {
    core::arch::naked_asm!(
        "mov rdx, [rsp]",
        "mov r8, rdi",
        "mov r9, rsi",
        "jmp {from}",
        from = sym sleep_from
    )
}

/// `Sleep(ms)` called from `caller`, with the caller's `rdi` and `rsi`.
extern "system" fn sleep_from(ms: u32, caller: usize, rdi: usize, rsi: u64) {
    // An offset past the image's end is a caller above the title, and
    // reads as one.
    let place = runtime::main_image()
        .and_then(|base| caller.checked_sub(base))
        .unwrap_or(0);
    if ms == 0 && place == FENCE_POLL_SLEEP && FENCE_WAIT_ARMED.load(Relaxed) && rdi != 0 && rdi.is_multiple_of(8) {
        larp_gpu::framewaits::title_sleep(place, ms, || fence_poll_park(rdi, rsi));
        return;
    }
    // SAFETY: plain wait.
    larp_gpu::framewaits::title_sleep(place, ms, || unsafe {
        windows_sys::Win32::System::Threading::Sleep(ms)
    });
}

/// The return address of the `Sleep(0)` in the title's fence poll (build
/// 1.0.2.1), as an offset in its image.
const FENCE_POLL_SLEEP: usize = 0x4fb0c27;

/// The poll's setup (0x144fb0ae0): `rdi` = the fence's `GetGPUAddress`
/// (vtable slot 0x60: where its value lives), `rsi` = the value.
const FENCE_POLL_SETUP: usize = 0x4fb0ae0;
const FENCE_POLL_SETUP_BYTES: [u8; 35] = [
    0x48, 0x8b, 0x01, 0x44, 0x89, 0xcb, 0x4d, 0x89, 0xc7, 0x48, 0x89, 0xd6, 0xff, 0x50, 0x60, 0x4d,
    0x8b, 0x37, 0x4d, 0x8b, 0x67, 0x08, 0x48, 0x8d, 0x4c, 0x24, 0x20, 0x48, 0x89, 0xc7, 0xe8, 0x9d,
    0x97, 0x15, 0xfb,
];
/// The loop (0x144fb0bd0): `monitorx` on `[rdi]`, the test, `mwaitx`, the
/// test, `Sleep(0)` through the stub below, a call, back. Its test: the
/// value read minus `rsi` with bit 55 clear (or the value all ones) ends it.
const FENCE_POLL_LOOP: usize = 0x4fb0bd0;
const FENCE_POLL_LOOP_BYTES: [u8; 97] = [
    0x48, 0x89, 0xf8, 0x31, 0xc9, 0x31, 0xd2, 0x0f, 0x01, 0xfa, 0x48, 0x8b, 0x17, 0x48, 0x83, 0xfa,
    0xff, 0x74, 0x4e, 0x4d, 0x85, 0xf6, 0x75, 0x5f, 0x49, 0x39, 0xec, 0x75, 0x6c, 0x48, 0x29, 0xf2,
    0x4c, 0x85, 0xea, 0x0f, 0x84, 0x42, 0xff, 0xff, 0xff, 0xb9, 0x02, 0x00, 0x00, 0x00, 0x31, 0xc0,
    0x0f, 0x01, 0xfb, 0x48, 0x8b, 0x17, 0x48, 0x83, 0xfa, 0xff, 0x74, 0x58, 0x4d, 0x85, 0xf6, 0x75,
    0x69, 0x49, 0x39, 0xec, 0x75, 0x76, 0x48, 0x29, 0xf2, 0x4c, 0x85, 0xea, 0x0f, 0x84, 0x19, 0xff,
    0xff, 0xff, 0xe8, 0x69, 0x02, 0x00, 0x00, 0x4c, 0x89, 0xf9, 0xe8, 0x91, 0x94, 0x15, 0xfb, 0xeb,
    0x9f,
];
/// The stub the loop calls (0x144fb0e90): `xor ecx, ecx` and a jump
/// through the `Sleep` import; `rdi` and `rsi` reach us untouched.
const FENCE_POLL_STUB: usize = 0x4fb0e90;
const FENCE_POLL_STUB_BYTES: [u8; 9] = [0x31, 0xc9, 0x48, 0xff, 0x25, 0xff, 0x2c, 0x7e, 0x01];

/// The longest park: the net under a move that wakes nobody (the title's
/// own CPU store into the memory).
const FENCE_PARK_MS: u32 = 1;

/// Whether the fence poll's `Sleep(0)` parks ([`install_render_fence_wait`]).
static FENCE_WAIT_ARMED: AtomicBool = AtomicBool::new(false);

/// Since the last report: parks woken, parks timed out, polls that found the
/// value there already, nanoseconds parked, and of the timed out those after
/// which the value was there (a move that woke nobody: late by the park).
static FENCE_PARKS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// When the last report was made, in milliseconds since the first park.
static FENCE_REPORTED_MS: AtomicU64 = AtomicU64::new(0);
/// The reports' spacing.
const FENCE_REPORT_MS: u64 = 10_000;

/// The title's fence poll's test: the value read `value` ends the wait for
/// `wanted` (as the loop's `sub`, `test` with bit 55, or all ones: the
/// device lost).
fn fence_reached(value: u64, wanted: u64) -> bool {
    value == u64::MAX || value.wrapping_sub(wanted) & (1 << 55) == 0
}

/// The fence poll's `Sleep(0)`: parks until something moves, unless the
/// value at `at` is already there.
fn fence_poll_park(at: usize, wanted: u64) {
    // SAFETY: `at` is the fence's value the title's loop just read (8-byte
    // aligned, checked by the caller); the fence lives while its wait runs.
    let word = unsafe { &*(at as *const std::sync::atomic::AtomicU64) };
    let there = || fence_reached(word.load(std::sync::atomic::Ordering::SeqCst), wanted);
    let began = Instant::now();
    let how = fencewait::park_unless(there, FENCE_PARK_MS);
    let index = match how {
        Parked::Woken => 0,
        Parked::TimedOut => 1,
        Parked::Ready => 2,
    };
    FENCE_PARKS[index].fetch_add(1, Relaxed);
    if how == Parked::TimedOut && there() {
        FENCE_PARKS[4].fetch_add(1, Relaxed);
    }
    FENCE_PARKS[3].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    fence_report();
}

/// Milliseconds since the first look here.
fn fence_clock_ms() -> u64 {
    static FIRST: OnceLock<Instant> = OnceLock::new();
    FIRST.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// The `render fence wait:` line, every [`FENCE_REPORT_MS`] at most.
fn fence_report() {
    let now = fence_clock_ms();
    let last = FENCE_REPORTED_MS.load(Relaxed);
    if now.saturating_sub(last) < FENCE_REPORT_MS
        || FENCE_REPORTED_MS.compare_exchange(last, now, Relaxed, Relaxed).is_err()
    {
        return;
    }
    let [woken, timed_out, ready, ns, missed] = FENCE_PARKS.each_ref().map(|c| c.swap(0, Relaxed));
    let secs = (now - last).max(1) as f64 / 1e3;
    tracing::info!(
        "render fence wait: over {secs:.1} s, {} parked waits ({:.0} a second): {woken} woken, {timed_out} timed out at {FENCE_PARK_MS} ms \
         ({missed} of them with the fence there: a move that woke nobody); {ready} found the fence there already; \
         {:.1} ms parked a second",
        woken + timed_out,
        (woken + timed_out) as f64 / secs,
        ns as f64 / 1e6 / secs,
    );
}

/// Whether `LARP_RENDER_FENCE_WAIT` leaves the wait on: on unless `0`,
/// `off` or `false`.
fn render_fence_wait_wanted(raw: Option<&str>) -> bool {
    !raw.map(str::trim)
        .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false"))
}

/// Whether the three code sites of the fence poll read as `code(offset,
/// len)` gives them.
fn fence_poll_matches(code: impl Fn(usize, usize) -> Vec<u8>) -> Result<(), &'static str> {
    let sites: [(&str, usize, &[u8]); 3] = [
        ("its setup", FENCE_POLL_SETUP, &FENCE_POLL_SETUP_BYTES),
        ("its loop", FENCE_POLL_LOOP, &FENCE_POLL_LOOP_BYTES),
        ("its Sleep(0) stub", FENCE_POLL_STUB, &FENCE_POLL_STUB_BYTES),
    ];
    for (what, at, want) in sites {
        if code(at, want.len()) != want {
            return Err(what);
        }
    }
    Ok(())
}

/// Arms the fence poll's park (`LARP_RENDER_FENCE_WAIT`, on unless `0`) on
/// build 1.0.2.1 when its code sites match; says in the log either way.
///
/// # Safety
/// `base` is the mapped title image; no title thread runs yet.
pub unsafe fn install_render_fence_wait(blake3_hex: &str, base: usize) {
    if !render_fence_wait_wanted(std::env::var("LARP_RENDER_FENCE_WAIT").ok().as_deref()) {
        tracing::info!("render fence wait: off (LARP_RENDER_FENCE_WAIT=0); the title's fence poll spins with Sleep(0)");
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(crate::mouselook::BUILD) {
        tracing::info!("render fence wait: game build 1.0.2.1 only; off, the title's Sleep(0) as it was");
        return;
    }
    // SAFETY: the caller's promise; the sites lie inside this build's image.
    let read = |at: usize, len: usize| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len).to_vec() };
    if let Err(what) = fence_poll_matches(read) {
        tracing::warn!("render fence wait: the title's fence poll ({what}) did not match; off, the title's Sleep(0) as it was");
        return;
    }
    FENCE_WAIT_ARMED.store(true, Relaxed);
    tracing::info!(
        "render fence wait: on (LARP_RENDER_FENCE_WAIT=0 turns it off): the Sleep(0) at {:#x} parks until a fence or \
         title memory moves, {FENCE_PARK_MS} ms at most",
        0x1_4000_0000usize + FENCE_POLL_SLEEP
    );
}

/// Maximum spin window accepted from the environment. Longer windows
/// have already shown diminishing returns and can steal time from workers.
const MAX_WAIT_SPIN_US: u32 = 200;

/// Poll cadence while the title's wait is in its short spin window.
const WAIT_POLL_INTERVAL: Duration = Duration::from_micros(1);

/// Parse the opt-in spin window, keeping malformed values and unset values off.
fn parse_wait_spin_us(raw: Option<&str>) -> u32 {
    raw.and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(0)
        .min(MAX_WAIT_SPIN_US)
}

/// The spin window is fixed at module initialization, before title imports are resolved.
fn wait_spin_us() -> u32 {
    static SPIN_US: OnceLock<u32> = OnceLock::new();
    *SPIN_US.get_or_init(|| {
        let raw = std::env::var("LARP_WAIT_SPIN_US").ok();
        let requested = raw
            .as_deref()
            .and_then(|value| value.trim().parse::<u32>().ok());
        let spin_us = parse_wait_spin_us(raw.as_deref());

        if let Some(requested) = requested {
            if requested > MAX_WAIT_SPIN_US {
                tracing::warn!(
                    requested_us = requested,
                    max_us = MAX_WAIT_SPIN_US,
                    "LARP_WAIT_SPIN_US was clamped"
                );
            }
        } else if raw.is_some() {
            tracing::warn!("invalid LARP_WAIT_SPIN_US; wait polling remains disabled");
        }

        if spin_us != 0 {
            tracing::info!(
                spin_us,
                "opt-in title wait polling enabled (non-alertable single-object waits)"
            );
        }
        spin_us
    })
}

/// Poll a waitable object briefly before making the requested blocking wait.
///
/// A zero-timeout wait is not a peek: if the object is signaled, the call
/// performs the normal acquisition/auto-reset and that result belongs to
/// the caller. Only WAIT_TIMEOUT is safe to retry. If the object is signaled
/// after the last poll, it remains signaled for the final blocking wait.
///
/// A finite timeout can be extended by the spin window plus one in-flight poll;
/// INFINITE remains infinite because internal WAIT_TIMEOUT results are never returned.
#[inline]
fn wait_with_spin(timeout_ms: u32, spin_us: u32, mut wait: impl FnMut(u32) -> u32) -> u32 {
    if timeout_ms == 0 || spin_us == 0 {
        return wait(timeout_ms);
    }

    let deadline = Instant::now() + Duration::from_micros(u64::from(spin_us));
    let mut first_poll = true;
    loop {
        if !first_poll && Instant::now() >= deadline {
            break;
        }
        first_poll = false;

        let result = wait(0);
        if result != WAIT_TIMEOUT {
            return result;
        }

        let now = Instant::now();
        if now >= deadline {
            break;
        }

        let next_poll = now + WAIT_POLL_INTERVAL;
        while {
            let now = Instant::now();
            now < next_poll && now < deadline
        } {
            spin_loop();
        }
    }

    wait(timeout_ms)
}

/// Alertable waits are passed straight through so APC delivery remains exactly
/// the host API's responsibility.
#[inline]
fn wait_ex_with_spin(
    timeout_ms: u32,
    spin_us: u32,
    alertable: i32,
    mut wait: impl FnMut(u32, i32) -> u32,
) -> u32 {
    if alertable != 0 {
        return wait(timeout_ms, alertable);
    }

    wait_with_spin(timeout_ms, spin_us, |timeout| wait(timeout, alertable))
}

/// The title's WaitForSingleObject, with the optional poll-before-block path.
extern "system" fn WaitForSingleObject(handle: HANDLE, timeout_ms: u32) -> u32 {
    wait_with_spin(timeout_ms, wait_spin_us(), |timeout| unsafe {
        host_wait_for_single_object(handle, timeout)
    })
}

/// The title's WaitForSingleObjectEx; alertable waits are never polled.
extern "system" fn WaitForSingleObjectEx(handle: HANDLE, timeout_ms: u32, alertable: i32) -> u32 {
    wait_ex_with_spin(
        timeout_ms,
        wait_spin_us(),
        alertable,
        |timeout, alertable| unsafe { host_wait_for_single_object_ex(handle, timeout, alertable) },
    )
}

pub(crate) fn module() -> HleModule {
    let mut exports = vec![hle_export!(Sleep)];
    // Do not install wait hooks at all unless explicitly enabled. The default
    // path therefore adds no per-wait branch or atomic read.
    if wait_spin_us() != 0 {
        exports.push(hle_export!(WaitForSingleObject));
        exports.push(hle_export!(WaitForSingleObjectEx));
    }

    HleModule {
        name: "waits",
        dlls: &["kernel32.dll", "kernelbase.dll", "api-ms-win-core-synch-*"],
        exports,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, ReleaseMutex, SetEvent,
    };

    #[test]
    fn render_fence_wait_is_on_unless_turned_off() {
        assert!(render_fence_wait_wanted(None));
        assert!(render_fence_wait_wanted(Some("1")));
        assert!(render_fence_wait_wanted(Some("")));
        assert!(!render_fence_wait_wanted(Some("0")));
        assert!(!render_fence_wait_wanted(Some(" off ")));
        assert!(!render_fence_wait_wanted(Some("FALSE")));
    }

    #[test]
    fn fence_test_is_the_titles() {
        // At or past the value: done; short of it: not.
        assert!(fence_reached(10, 10));
        assert!(fence_reached(11, 10));
        assert!(!fence_reached(9, 10));
        assert!(!fence_reached(0, 1));
        // All ones (device lost) ends the wait.
        assert!(fence_reached(u64::MAX, 5));
        // Only bit 55 of the difference counts (the title masks values to 56 bits).
        assert!(!fence_reached(0, 1 << 54));
        assert!(fence_reached(1 << 54, 0));
    }

    #[test]
    fn fence_poll_sites_are_compared_byte_for_byte() {
        // A fake image holding the expected bytes at their offsets.
        let end = FENCE_POLL_STUB + FENCE_POLL_STUB_BYTES.len();
        let mut image = vec![0xccu8; end - FENCE_POLL_SETUP];
        let mut put = |at: usize, bytes: &[u8]| {
            image[at - FENCE_POLL_SETUP..at - FENCE_POLL_SETUP + bytes.len()].copy_from_slice(bytes)
        };
        put(FENCE_POLL_SETUP, &FENCE_POLL_SETUP_BYTES);
        put(FENCE_POLL_LOOP, &FENCE_POLL_LOOP_BYTES);
        put(FENCE_POLL_STUB, &FENCE_POLL_STUB_BYTES);
        let read = |image: &Vec<u8>| {
            let image = image.clone();
            move |at: usize, len: usize| image[at - FENCE_POLL_SETUP..at - FENCE_POLL_SETUP + len].to_vec()
        };
        assert_eq!(fence_poll_matches(read(&image)), Ok(()));
        // The Sleep(0)'s return address is right after the call to the stub.
        let call = FENCE_POLL_SLEEP - 5 - FENCE_POLL_LOOP;
        assert_eq!(FENCE_POLL_LOOP_BYTES[call], 0xe8);
        let rel = i32::from_le_bytes(FENCE_POLL_LOOP_BYTES[call + 1..call + 5].try_into().unwrap());
        assert_eq!((FENCE_POLL_SLEEP as i64 + i64::from(rel)) as usize, FENCE_POLL_STUB);
        // One byte off in any site: off.
        for (at, what) in [
            (FENCE_POLL_SETUP + 14, "its setup"),
            (FENCE_POLL_LOOP + 40, "its loop"),
            (FENCE_POLL_STUB, "its Sleep(0) stub"),
        ] {
            let mut bad = image.clone();
            bad[at - FENCE_POLL_SETUP] ^= 1;
            assert_eq!(fence_poll_matches(read(&bad)), Err(what));
        }
    }

    #[test]
    fn spin_setting_is_off_by_default_and_bounded() {
        assert_eq!(parse_wait_spin_us(None), 0);
        assert_eq!(parse_wait_spin_us(Some("0")), 0);
        assert_eq!(parse_wait_spin_us(Some(" 50 ")), 50);
        assert_eq!(parse_wait_spin_us(Some("200")), 200);
        assert_eq!(parse_wait_spin_us(Some("201")), MAX_WAIT_SPIN_US);
        assert_eq!(parse_wait_spin_us(Some("not-a-number")), 0);
    }

    #[test]
    fn signaled_poll_result_is_returned_without_a_second_wait() {
        let mut calls = Vec::new();
        let result = wait_with_spin(100, 50, |timeout| {
            calls.push(timeout);
            WAIT_OBJECT_0
        });

        assert_eq!(result, WAIT_OBJECT_0);
        assert_eq!(calls, [0]);
    }

    #[test]
    fn zero_timeout_is_not_extended_by_the_spin_window() {
        let mut calls = Vec::new();
        let result = wait_with_spin(0, 50, |timeout| {
            calls.push(timeout);
            WAIT_TIMEOUT
        });

        assert_eq!(result, WAIT_TIMEOUT);
        assert_eq!(calls, [0]);
    }

    #[test]
    fn disabled_spin_uses_the_original_timeout_once() {
        let mut calls = Vec::new();
        let result = wait_with_spin(17, 0, |timeout| {
            calls.push(timeout);
            WAIT_TIMEOUT
        });

        assert_eq!(result, WAIT_TIMEOUT);
        assert_eq!(calls, [17]);
    }

    #[test]
    fn final_wait_keeps_the_callers_original_timeout() {
        for original_timeout in [17, u32::MAX] {
            let mut calls = Vec::new();
            let result = wait_with_spin(original_timeout, 1, |timeout| {
                calls.push(timeout);
                if timeout == 0 {
                    WAIT_TIMEOUT
                } else {
                    WAIT_OBJECT_0
                }
            });

            assert_eq!(result, WAIT_OBJECT_0);
            assert_eq!(calls.first(), Some(&0));
            assert_eq!(calls.last(), Some(&original_timeout));
        }
    }

    #[test]
    fn non_timeout_statuses_are_returned_without_retrying() {
        for status in [0x80, u32::MAX] {
            let mut calls = 0;
            let result = wait_with_spin(17, 50, |_| {
                calls += 1;
                status
            });

            assert_eq!(result, status);
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn alertable_waits_bypass_polling() {
        let mut calls = Vec::new();
        let result = wait_ex_with_spin(17, 50, 1, |timeout, alertable| {
            calls.push((timeout, alertable));
            WAIT_TIMEOUT
        });

        assert_eq!(result, WAIT_TIMEOUT);
        assert_eq!(calls, [(17, 1)]);
    }

    #[test]
    fn auto_reset_event_poll_consumes_the_signal_exactly_once() {
        // SAFETY: create and close an event owned by this test.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        assert!(!event.is_null());
        // SAFETY: event is valid and owned by this test.
        assert_ne!(unsafe { SetEvent(event) }, 0);

        let result = wait_ex_with_spin(u32::MAX, 50, 0, |timeout, alertable| unsafe {
            host_wait_for_single_object_ex(event, timeout, alertable)
        });
        assert_eq!(result, WAIT_OBJECT_0);

        // The successful poll was the caller's wait and consumed the auto-reset
        // signal; it must not be consumed a second time.
        // SAFETY: event remains valid until CloseHandle below.
        assert_eq!(
            unsafe { host_wait_for_single_object(event, 0) },
            WAIT_TIMEOUT
        );
        // SAFETY: close the handle created above.
        assert_ne!(unsafe { CloseHandle(event) }, 0);
    }

    #[test]
    fn abandoned_mutex_result_is_returned_and_ownership_is_granted_once() {
        // SAFETY: create and close a mutex owned by this test.
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, std::ptr::null()) };
        assert!(!mutex.is_null());

        let mutex_handle = mutex as usize;
        let owner = std::thread::spawn(move || {
            // SAFETY: the parent keeps the mutex handle open until this thread joins.
            assert_eq!(
                unsafe { host_wait_for_single_object(mutex_handle as HANDLE, u32::MAX) },
                WAIT_OBJECT_0
            );
            // Exiting while owning the mutex deliberately makes it abandoned.
        });
        owner.join().expect("mutex owner thread");

        let mut calls = Vec::new();
        let result = wait_ex_with_spin(1_000, 50, 0, |timeout, alertable| {
            calls.push(timeout);
            // SAFETY: the mutex remains valid and is not owned by another thread.
            unsafe { host_wait_for_single_object_ex(mutex, timeout, alertable) }
        });

        assert_eq!(result, 0x80); // WAIT_ABANDONED_0
        assert_eq!(calls, [0]);
        // SAFETY: WAIT_ABANDONED granted ownership to this thread.
        assert_ne!(unsafe { ReleaseMutex(mutex) }, 0);
        // SAFETY: close the mutex created above.
        assert_ne!(unsafe { CloseHandle(mutex) }, 0);
    }

    #[test]
    fn signal_after_the_spin_window_is_seen_by_the_final_wait() {
        // SAFETY: create an event shared with the signaling test thread.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        assert!(!event.is_null());

        let signal_handle = event as usize;
        let signaler = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            // SAFETY: the parent keeps the event alive until this thread joins.
            assert_ne!(unsafe { SetEvent(signal_handle as HANDLE) }, 0);
        });

        let result = wait_ex_with_spin(1_000, 50, 0, |timeout, alertable| unsafe {
            host_wait_for_single_object_ex(event, timeout, alertable)
        });
        assert_eq!(result, WAIT_OBJECT_0);
        signaler.join().expect("event signaler thread");

        // SAFETY: close the handle created above after the signaler has joined.
        assert_ne!(unsafe { CloseHandle(event) }, 0);
    }
}
