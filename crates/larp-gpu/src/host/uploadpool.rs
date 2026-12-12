//! `LARP_UPLOAD_POOL` (on by default as in dilih-stable 1.3.3 and 1.4, `=0` turns it off; from
//! Atlas v1.9, its C54 and C60,
//! ciips/ATLAS 95d8677 and 13d4c4c, GPL-3.0-or-later): mapped upload
//! buffers of 64 KiB to 32 MiB are kept when let go and given to the next
//! ask of the same size class (powers of two), instead of one made and
//! freed for every list upload, texture-event arena, pieces arena, buffer of
//! its own and mip upload.
//!
//! A buffer comes back only once nothing can read it any more: a list's
//! uploads when the list is reset (its last submission finished,
//! `Deferred::clear`), the arenas and buffers of their own when the last
//! [`PooledUpload`] drops, which is after the retirement of every
//! submission that copies from them. A list dropped instead of reset lets
//! its uploads go as before.
//!
//! At most 256 MiB are kept (16 a class); above 128 MiB, buffers kept 600
//! frames without use are let go (looked at once a second). The
//! scratch memory of lists (in the card's memory where it can be) is not
//! pooled. Off: every buffer is made at its asked size and let go as before.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::hostmem::Pool;

/// The smallest and largest class.
const MIN: u64 = 64 << 10;
const MAX: u64 = 32 << 20;
/// Classes, 64 KiB to 32 MiB.
const CLASSES: usize = 10;
/// The most bytes kept.
const CAP: u64 = 256 << 20;
/// Above this, buffers unused for [`IDLE_FRAMES`] are let go.
const SOFT: u64 = 128 << 20;
/// The most buffers kept in one class.
const PER_CLASS: usize = 16;
const IDLE_FRAMES: u64 = 600;

/// `LARP_UPLOAD_POOL` (read once): on by default, `=0` turns it off. A
/// buffer remembers whether it came from the pool.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_from(std::env::var_os("LARP_UPLOAD_POOL").as_deref());
        if on {
            tracing::info!(
                "LARP_UPLOAD_POOL (on by default, =0 turns it off): upload buffers of 64 KiB to 32 MiB kept for reuse \
                 (at most 256 MiB, idle ones let go above 128 MiB; Atlas v1.9 C54/C60); a line every 60 s"
            );
        }
        on
    })
}

/// [`on`] from the variable's value (`None`: unset).
fn on_from(value: Option<&std::ffi::OsStr>) -> bool {
    larp_core::switch::value_on_by_default("LARP_UPLOAD_POOL", value)
}

/// The class of a buffer of `size` bytes: its index and its bytes.
fn class(size: u64) -> Option<(usize, u64)> {
    if size == 0 || size > MAX {
        return None;
    }
    let bytes = size.max(MIN).next_power_of_two();
    let index = (bytes.trailing_zeros() - MIN.trailing_zeros()) as usize;
    (index < CLASSES).then_some((index, bytes))
}

struct Entry<T> {
    item: T,
    bytes: u64,
    /// The frame it was given back in.
    frame: u64,
}

/// What is kept, by class.
struct Shelves<T> {
    classes: [Mutex<Vec<Entry<T>>>; CLASSES],
    bytes: AtomicU64,
}

impl<T> Shelves<T> {
    const fn new() -> Self {
        Shelves {
            classes: [const { Mutex::new(Vec::new()) }; CLASSES],
            bytes: AtomicU64::new(0),
        }
    }

    /// One kept of the class of `size`, and its bytes.
    fn take(&self, size: u64) -> Option<(T, u64)> {
        let (index, _) = class(size)?;
        let entry = self.classes[index]
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop()?;
        self.bytes.fetch_sub(entry.bytes, Relaxed);
        Some((entry.item, entry.bytes))
    }

    /// Keeps `item` of `bytes` (a class's own bytes), or hands it back when
    /// the class or the pool is full.
    fn give(&self, item: T, bytes: u64, frame: u64) -> Result<(), T> {
        let Some((index, class_bytes)) = class(bytes) else {
            return Err(item);
        };
        if class_bytes != bytes || self.bytes.load(Relaxed).saturating_add(bytes) > CAP {
            return Err(item);
        }
        let mut shelf = self.classes[index]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if shelf.len() >= PER_CLASS {
            return Err(item);
        }
        if self.bytes.fetch_add(bytes, Relaxed).saturating_add(bytes) > CAP {
            self.bytes.fetch_sub(bytes, Relaxed);
            return Err(item);
        }
        shelf.push(Entry { item, bytes, frame });
        Ok(())
    }

    /// Above [`SOFT`]: takes out what was not used for [`IDLE_FRAMES`]
    /// (the largest classes first) until at most [`SOFT`] is kept.
    fn trim(&self, now: u64) -> Vec<T> {
        let mut out = Vec::new();
        for shelf in self.classes.iter().rev() {
            if self.bytes.load(Relaxed) <= SOFT {
                break;
            }
            let mut shelf = shelf.lock().unwrap_or_else(|e| e.into_inner());
            let mut i = 0;
            while i < shelf.len() && self.bytes.load(Relaxed) > SOFT {
                if now.saturating_sub(shelf[i].frame) >= IDLE_FRAMES {
                    let entry = shelf.swap_remove(i);
                    self.bytes.fetch_sub(entry.bytes, Relaxed);
                    out.push(entry.item);
                } else {
                    i += 1;
                }
            }
        }
        out
    }

    /// Takes out everything kept.
    fn drain(&self) -> Vec<T> {
        let mut out = Vec::new();
        for shelf in &self.classes {
            let mut shelf = shelf.lock().unwrap_or_else(|e| e.into_inner());
            for entry in shelf.drain(..) {
                self.bytes.fetch_sub(entry.bytes, Relaxed);
                out.push(entry.item);
            }
        }
        out
    }
}

/// A kept buffer and its mapping.
struct Kept {
    buffer: ID3D12Resource,
    data: usize,
}
// SAFETY: D3D12 resources are free-threaded; the mapping lives as long as
// the buffer and is written only by whoever took it.
unsafe impl Send for Kept {}

static SHELVES: Shelves<Kept> = Shelves::new();
/// Taken from the pool, made new, given back, let go idle (since the last
/// line).
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
const HITS: usize = 0;
const MADE: usize = 1;
const BACK: usize = 2;
const TRIMMED: usize = 3;

/// A mapped upload buffer of at least `size` bytes: one kept, or one made
/// at its class's size (with the pool on and `size` in a class), else made
/// at `size`. The buffer, its mapping, its bytes, and whether it may be
/// given back ([`give_back`]).
pub(crate) fn take(host: &super::Host, size: u64) -> Option<(ID3D12Resource, *mut u8, u64, bool)> {
    if on()
        && let Some((_, bytes)) = class(size)
    {
        if let Some((kept, bytes)) = SHELVES.take(size) {
            COUNTS[HITS].fetch_add(1, Relaxed);
            return Some((kept.buffer, kept.data as *mut u8, bytes, true));
        }
        COUNTS[MADE].fetch_add(1, Relaxed);
        let (buffer, data) = host.upload_buffer(Pool::Upload, bytes)?;
        return Some((buffer, data, bytes, true));
    }
    let (buffer, data) = host.upload_buffer(Pool::Upload, size)?;
    Some((buffer, data, size, false))
}

/// Keeps `buffer` (from [`take`], `bytes` of it mapped at `data`), which
/// nothing reads any more, for the next ask; let go when the pool is full.
pub(crate) fn give_back(buffer: ID3D12Resource, data: *mut u8, bytes: u64) {
    if !on() || data.is_null() {
        return;
    }
    let kept = Kept {
        buffer,
        data: data as usize,
    };
    if SHELVES.give(kept, bytes, crate::frame::current()).is_ok() {
        COUNTS[BACK].fetch_add(1, Relaxed);
    }
}

/// Once a second (`super::meter`): lets go of idle buffers above 128 MiB,
/// and every 60 s says what the pool did.
pub(crate) fn second() {
    if !on() {
        // Off: nothing is kept (and anything kept is let go).
        if SHELVES.bytes.load(Relaxed) > 0 {
            let gone = SHELVES.drain();
            tracing::info!("upload pool (LARP_UPLOAD_POOL) off: {} kept buffers let go", gone.len());
        }
        return;
    }
    let gone = SHELVES.trim(crate::frame::current());
    COUNTS[TRIMMED].fetch_add(gone.len() as u64, Relaxed);
    drop(gone);
    static SECONDS: AtomicU64 = AtomicU64::new(0);
    if SECONDS.fetch_add(1, Relaxed) % 60 != 59 {
        return;
    }
    let [hits, made, back, trimmed] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    tracing::info!(
        "upload pool (LARP_UPLOAD_POOL), last 60 s: {hits} taken from the pool, {made} made, {back} given back, \
         {trimmed} let go idle; {:.0} MB kept",
        SHELVES.bytes.load(Relaxed) as f64 / f64::from(1 << 20)
    );
}

/// Upload memory held by several owners (an arena and the uploads cut from
/// it): back to the pool when the last owner drops it ([`give_back`]).
/// Every owner a submission copies from is retired behind that submission,
/// so the last drop comes after the card's last read.
pub(crate) struct PooledUpload {
    buffer: Option<ID3D12Resource>,
    data: usize,
    bytes: u64,
    /// Given back when dropped (from [`take`] with the pool on).
    pooled: bool,
    /// Let go instead of given back ([`PooledUpload::let_go_at_drop`]).
    not_back: AtomicBool,
}
// SAFETY: D3D12 resources are free-threaded; `data` is the buffer's mapping
// for its life, written only by whoever cut the bytes.
unsafe impl Send for PooledUpload {}
// SAFETY: as above; the struct gives out only the resource and the pointer.
unsafe impl Sync for PooledUpload {}

impl PooledUpload {
    /// Upload memory of at least `size` bytes ([`take`]), named `label`
    /// when made new.
    pub(crate) fn take(
        host: &super::Host,
        size: u64,
        label: &'static str,
    ) -> Option<Arc<PooledUpload>> {
        let (buffer, data, bytes, pooled) = take(host, size)?;
        if !label.is_empty() {
            super::name(&buffer, || label.into());
        }
        Some(Arc::new(PooledUpload {
            buffer: Some(buffer),
            data: data as usize,
            bytes,
            pooled,
            not_back: AtomicBool::new(false),
        }))
    }

    /// Wraps a buffer that is never given back (tests).
    #[cfg(test)]
    pub(crate) fn unpooled(buffer: ID3D12Resource) -> Arc<PooledUpload> {
        Arc::new(PooledUpload {
            buffer: Some(buffer),
            data: 0,
            bytes: 0,
            pooled: false,
            not_back: AtomicBool::new(false),
        })
    }

    pub(crate) fn resource(&self) -> &ID3D12Resource {
        self.buffer
            .as_ref()
            .expect("a pooled upload's buffer lives until its drop")
    }

    /// The mapping's start.
    pub(crate) fn data(&self) -> *mut u8 {
        self.data as *mut u8
    }

    /// Its bytes (at least those asked for).
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Its last drop lets the buffer go instead of giving it back (a list
    /// dropped without its reset).
    pub(crate) fn let_go_at_drop(&self) {
        self.not_back.store(true, Relaxed);
    }
}

impl Drop for PooledUpload {
    fn drop(&mut self) {
        if let Some(buffer) = self.buffer.take()
            && self.pooled
            && !self.not_back.load(Relaxed)
        {
            give_back(buffer, self.data as *mut u8, self.bytes);
        }
    }
}

/// `uploads` once each (by pointer), for one retirement.
pub(crate) fn once_each(
    uploads: impl IntoIterator<Item = Arc<PooledUpload>>,
) -> Vec<Arc<PooledUpload>> {
    let mut out: Vec<Arc<PooledUpload>> = Vec::new();
    for u in uploads {
        if !out.iter().any(|e| Arc::ptr_eq(e, &u)) {
            out.push(u);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{CAP, IDLE_FRAMES, MAX, MIN, PER_CLASS, SOFT, Shelves, class, on_from};

    #[test]
    fn on_by_default_and_zero_turns_it_off() {
        use std::ffi::OsStr;
        assert!(on_from(None));
        assert!(on_from(Some(OsStr::new("1"))));
        assert!(!on_from(Some(OsStr::new("0"))));
        assert!(!on_from(Some(OsStr::new("off"))));
    }

    #[test]
    fn sizes_go_to_power_of_two_classes_from_64_kib_to_32_mib() {
        assert_eq!(class(0), None);
        assert_eq!(class(1), Some((0, MIN)));
        assert_eq!(class(MIN), Some((0, MIN)));
        assert_eq!(class(MIN + 1), Some((1, 2 * MIN)));
        assert_eq!(class(3 << 20), Some((6, 4 << 20)));
        assert_eq!(class(MAX), Some((9, MAX)));
        assert_eq!(class(MAX + 1), None);
    }

    #[test]
    fn turned_off_mid_run_the_pool_lets_go_of_everything_kept() {
        let s: Shelves<u32> = Shelves::new();
        assert!(s.give(1, MIN, 0).is_ok());
        assert!(s.give(2, MAX, 0).is_ok());
        let mut gone = s.drain();
        gone.sort_unstable();
        assert_eq!(gone, [1, 2]);
        assert_eq!(s.bytes.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert!(s.take(MIN).is_none());
    }

    #[test]
    fn a_buffer_given_back_is_taken_by_the_next_ask_of_its_class() {
        let s: Shelves<u32> = Shelves::new();
        assert!(s.take(100).is_none());
        assert!(s.give(7, 1 << 20, 0).is_ok());
        assert_eq!(s.take(300 << 10), None, "another class");
        assert_eq!(s.take((1 << 20) - 5), Some((7, 1 << 20)));
        assert!(s.take(1 << 20).is_none());
        assert_eq!(s.bytes.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert_eq!(s.give(8, 3 << 20, 0), Err(8), "not a class's own size");
        assert_eq!(s.give(9, MAX * 2, 0), Err(9), "over the largest class");
    }

    #[test]
    fn the_pool_keeps_at_most_256_mib_and_16_a_class() {
        let s: Shelves<u32> = Shelves::new();
        for i in 0..PER_CLASS as u32 {
            assert!(s.give(i, MIN, 0).is_ok());
        }
        assert_eq!(s.give(99, MIN, 0), Err(99));
        let s: Shelves<u32> = Shelves::new();
        let mut kept = 0;
        for i in 0..20 {
            if s.give(i, MAX, 0).is_ok() {
                kept += 1;
            }
        }
        assert_eq!(kept as u64, CAP / MAX);
    }

    #[test]
    fn idle_buffers_go_only_above_128_mib_and_down_to_it() {
        let s: Shelves<u32> = Shelves::new();
        for i in 0..4 {
            assert!(s.give(i, MAX, 0).is_ok());
        }
        assert!(
            s.trim(10_000).is_empty(),
            "128 MiB is not above the soft bound"
        );
        for i in 4..8 {
            assert!(s.give(i, MAX, 100).is_ok());
        }
        assert!(
            s.trim(100 + IDLE_FRAMES - 1).len() == 4,
            "the four of frame 0 are idle"
        );
        assert_eq!(s.bytes.load(std::sync::atomic::Ordering::Relaxed), SOFT);
        assert!(s.trim(100_000).is_empty());
    }
}
