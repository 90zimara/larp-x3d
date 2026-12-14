//! (`LARP_INFLATE_CACHE_MB`) Short-lived working set for ordinary zlib
//! requests. Changing the camera (a zoom to aim, binoculars) can request the
//! same compressed blocks again and again, even when the file data is already
//! in the OS cache. BCPack uses the separate persistent store.
//!
//! From skuza-oss/vodka 0.6.2 (bc10254, GPL-3.0-or-later), fitted here: the
//! set holds the raw inflated bytes and the caller ([`super::compressed`])
//! applies the title fixes after each copy, and a source that cannot be read
//! or inflated is not served from here (the uncached path runs it, with the
//! same partial write and result as without the set).
use super::{MEMORY_SOURCE, Request, ZLIB};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

const SHARDS: usize = 16;
const MIB: usize = 1 << 20;
const MAX_ENTRIES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Source {
    File {
        generation: u64,
        offset: u64,
        bytes: u32,
    },
    Memory([u8; 32]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    source: Source,
    size: u32,
}

#[derive(Default)]
struct Shard {
    used: usize,
    order: VecDeque<Key>,
    data: HashMap<Key, (Arc<Vec<u8>>, bool)>,
}

impl Shard {
    fn get(&mut self, key: &Key) -> Option<Arc<Vec<u8>>> {
        let (value, used) = self.data.get_mut(key)?;
        *used = true;
        Some(value.clone())
    }

    // Second chance for frequently zoomed assets. A scan of unrelated world
    // data should evict cold entries first. One order entry per live key.
    fn insert(&mut self, key: Key, value: Arc<Vec<u8>>, budget: usize) {
        let cost = value.capacity();
        if cost > budget || self.data.contains_key(&key) {
            return;
        }
        while self.used + cost > budget || self.order.len() >= MAX_ENTRIES {
            let Some(old) = self.order.pop_front() else {
                return;
            };
            if let Some((_, referenced)) = self.data.get_mut(&old)
                && std::mem::take(referenced)
            {
                self.order.push_back(old);
                continue;
            }
            if let Some((old, _)) = self.data.remove(&old) {
                self.used -= old.capacity();
            }
        }
        self.order.push_back(key);
        self.used += cost;
        self.data.insert(key, (value, false));
    }
}

fn budget_mb(ram: Option<u64>) -> usize {
    match ram {
        Some(48..) => 768,
        Some(24..) => 512,
        Some(15..) => 192,
        _ => 0,
    }
}

/// Bytes each shard may hold (read once): `LARP_INFLATE_CACHE_MB` (at most
/// 2048; `0` turns the set off), else by installed RAM.
pub(super) fn budget() -> usize {
    static BYTES: OnceLock<usize> = OnceLock::new();
    *BYTES.get_or_init(|| {
        let set = std::env::var("LARP_INFLATE_CACHE_MB")
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok());
        let mb = set.unwrap_or_else(|| budget_mb(super::total_ram_gib())).min(2048);
        tracing::info!(mb, set = set.is_some(), "dstorage: decoded zlib working set (LARP_INFLATE_CACHE_MB)");
        mb * MIB / SHARDS
    })
}

fn shard(key: &Key) -> &'static Mutex<Shard> {
    static CACHE: OnceLock<[Mutex<Shard>; SHARDS]> = OnceLock::new();
    let shards = CACHE.get_or_init(|| std::array::from_fn(|_| Mutex::default()));
    let seed = match key.source {
        Source::File {
            generation, offset, ..
        } => offset ^ generation.wrapping_mul(0x9e3779b97f4a7c15),
        Source::Memory(bytes) => u64::from_le_bytes(bytes[..8].try_into().unwrap()),
    };
    &shards[(seed.wrapping_mul(0x9e3779b97f4a7c15) >> 60) as usize]
}

fn count(hit: bool, size: usize, memory: bool) {
    static REPORT: OnceLock<bool> = OnceLock::new();
    if !*REPORT.get_or_init(|| std::env::var("LARP_INFLATE_STATS").is_ok_and(|v| v.trim() == "1")) {
        return;
    }
    static REQUESTS: AtomicU64 = AtomicU64::new(0);
    static MEMORY: AtomicU64 = AtomicU64::new(0);
    static HITS: AtomicU64 = AtomicU64::new(0);
    static BYTES: AtomicU64 = AtomicU64::new(0);
    if hit {
        HITS.fetch_add(1, Relaxed);
        BYTES.fetch_add(size as u64, Relaxed);
    }
    if memory {
        MEMORY.fetch_add(1, Relaxed);
    }
    let requests = REQUESTS.fetch_add(1, Relaxed) + 1;
    if requests.is_multiple_of(1024) {
        tracing::info!(
            requests,
            memory = MEMORY.load(Relaxed),
            hits = HITS.load(Relaxed),
            reused_mb = BYTES.load(Relaxed) >> 20,
            "dstorage: zlib reuse (LARP_INFLATE_STATS)"
        );
    }
}

/// The raw inflated bytes of a plain zlib request (file or memory source,
/// output of 4 KiB to 4 MiB), from the set or decoded and kept; `None`
/// when the request is not one the set takes or its source could not be
/// read or inflated (nothing said: the uncached path runs it and says why).
///
/// File reads are stable for the life of the open, read-only, FILE_SHARE_READ
/// handle. A new open always receives a fresh generation, even at the same
/// path and object address. Memory sources can be overwritten between reads:
/// they are known by the BLAKE3 hash of their bytes.
pub(super) fn serve_with_limit(request: &Request, limit: usize) -> Option<Arc<Vec<u8>>> {
    if request.options != ZLIB && request.options != (ZLIB | MEMORY_SOURCE) {
        return None;
    }
    let size = request.destination_size;
    if !(4096..=4 * 1024 * 1024).contains(&size)
        || size as usize > limit
        || request.source_size == 0
        || request.source.is_null()
    {
        return None;
    }
    let memory = request.options & MEMORY_SOURCE != 0;
    let source = if memory {
        // SAFETY: the title's source holds `source_size` bytes until
        // completion (as in `read_source`).
        let bytes = unsafe { std::slice::from_raw_parts(request.source.cast::<u8>(), request.source_size as usize) };
        Source::Memory(*blake3::hash(bytes).as_bytes())
    } else {
        // SAFETY: a file object we created; the request holds it until it
        // has run (as in `file_id`).
        let file = unsafe { &*request.source.cast::<super::Instance<super::File>>() };
        Source::File {
            generation: file.state.generation,
            offset: request.offset,
            bytes: request.source_size,
        }
    };
    let key = Key { source, size };
    let bucket = shard(&key);
    let hit = bucket.lock().unwrap_or_else(|e| e.into_inner()).get(&key);
    count(hit.is_some(), size as usize, memory);
    if hit.is_some() {
        return hit;
    }
    // No lock held during I/O, decoding or copying to the title. Keep only
    // successful results, and never remember uninitialised destination tails.
    let compressed = super::read_source(request).ok()?;
    let mut data = vec![0; size as usize];
    let n = super::inflate(&compressed, &mut data).ok()?;
    data.truncate(n);
    let decoded = Arc::new(data);
    bucket
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, decoded.clone(), limit);
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(i: u64) -> Key {
        Key {
            source: Source::File {
                generation: i,
                offset: 0,
                bytes: 4,
            },
            size: 8,
        }
    }

    fn memory_request(src: &[u8], destination_size: u32) -> Request {
        Request {
            options: ZLIB | MEMORY_SOURCE,
            source: src.as_ptr().cast(),
            offset: 0,
            source_size: src.len() as u32,
            destination_size,
            intermediate_size: 0,
            destination: std::ptr::null_mut(),
            _page_offset: 0,
            tag: 0,
            name: std::ptr::null(),
        }
    }

    #[test]
    fn clock_keeps_hot_entries_and_active_copies_survive_eviction() {
        let mut cache = Shard::default();
        for i in 0..2 {
            cache.insert(key(i), Arc::new(vec![i as u8; 8]), 16);
        }
        let hold = cache.get(&key(0)).unwrap();
        cache.insert(key(2), Arc::new(vec![2; 8]), 16);
        assert!(cache.get(&key(1)).is_none());
        assert!(cache.get(&key(0)).is_some());
        for i in 3..9 {
            cache.insert(key(i), Arc::new(vec![i as u8; 8]), 16);
        }
        assert_eq!(hold.as_slice(), &[0; 8]);
        assert_eq!(cache.used, 16);
    }

    #[test]
    fn concurrent_misses_cannot_double_charge_or_override_a_value() {
        let mut cache = Shard::default();
        for _ in 0..4 {
            cache.insert(key(1), Arc::new(vec![3; 8]), 8);
        }
        assert_eq!((cache.used, cache.order.len()), (8, 1));
        assert!(cache.get(&key(2)).is_none());
        assert!(cache.get(&Key { size: 7, ..key(1) }).is_none());
        cache.insert(key(3), Arc::new(vec![0; 9]), 8);
        assert!(cache.get(&key(1)).is_some());
        assert_eq!(budget_mb(Some(8)), 0);
    }

    #[test]
    fn repeated_decode_matches_bytes_and_never_reuses_a_mutated_memory_source() {
        // Two equal-size compressed streams at the same address, shorter than
        // the destination. A cache hit must not change either written length.
        let mut src: [u8; 28] = [
            120, 156, 237, 193, 1, 13, 0, 0, 0, 194, 160, 108, 239, 95, 202, 30, 14, 40, 0, 0, 0, 160, 115, 3, 255,
            173, 16, 61,
        ];
        let mut req = memory_request(&src, 8192);
        assert!(serve_with_limit(&req, 0).is_none());
        let first = serve_with_limit(&req, MIB).unwrap();
        let again = serve_with_limit(&req, MIB).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(first.as_slice(), &[0x41; 4096]);
        src.copy_from_slice(&[
            120, 156, 237, 193, 1, 13, 0, 0, 0, 194, 160, 110, 239, 31, 202, 30, 14, 40, 0, 0, 0, 160, 115, 3, 15, 60,
            32, 61,
        ]);
        req.source = src.as_ptr().cast();
        let changed = serve_with_limit(&req, MIB).unwrap();
        assert_eq!(changed.as_slice(), &[0x42; 4096]);
        req.options |= super::super::BCPACK;
        assert!(serve_with_limit(&req, MIB).is_none());
    }

    #[test]
    fn source_ranges_and_output_limits_distinguish_entries() {
        let original = key(1);
        let mut other = original;
        if let Source::File { ref mut offset, .. } = other.source {
            *offset = 65536;
        }
        assert_ne!(original, other);
        if let Source::File {
            ref mut offset,
            ref mut bytes,
            ..
        } = other.source
        {
            *offset = 0;
            *bytes += 1;
        }
        assert_ne!(original, other);
        assert_ne!(original, key(2));
    }

    /// A stream that does not inflate is not served nor kept: every ask
    /// goes back to the uncached path (which says why and fails as before).
    #[test]
    fn a_source_that_does_not_inflate_is_never_served_nor_kept() {
        let mut src = [
            120, 156, 237, 193, 1, 13, 0, 0, 0, 194, 160, 108, 239, 95, 202, 30, 14, 40, 0, 0, 0, 160, 115, 3, 255, 173,
            16, 61,
        ];
        src[27] ^= 0xff; // the Adler-32 no longer matches
        let req = memory_request(&src, 8192);
        for _ in 0..2 {
            assert!(serve_with_limit(&req, MIB).is_none());
        }
        // A stream cut short.
        let req = memory_request(&src[..20], 4096);
        assert!(serve_with_limit(&req, MIB).is_none());
    }
}
