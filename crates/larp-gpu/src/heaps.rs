//! Host buffers cut from heaps of ours, for the buffers a frame makes and
//! lets go.
//!
//! A committed buffer is an allocation of the graphics kernel's on
//! Microsoft's runtime (`crate::made`): made and freed every frame by the
//! hundred, they keep the card at paging work. A placed buffer is a piece of
//! a heap that stays: making one maps nothing, and letting it go gives its
//! piece back for the next. vkd3d-proton cuts its buffers so by itself.
//!
//! A piece is whole multiples of 64 KiB, the alignment D3D12 places a
//! buffer on; it is given back when the host destroys the buffer, by a
//! private-data object of the buffer's that the host releases then (as
//! `crate::host`'s `Gone`). The layer lets a buffer go only once the
//! submissions that name it have finished (`crate::host::retire`, a list's
//! reset), so a piece is never taken again while the card may use it.
//!
//! What a piece holds when it is taken again is what the buffer before it
//! held: a committed buffer starts zeroed, a placed one does not. So only
//! buffers whose taker writes every byte it reads later are cut here: upload
//! memory the CPU fills, read-back buffers a copy fills, ray tracing's
//! structures, scratch, decoded inputs, instance arrays and compacted sizes
//! (zeroed by their maker), and a list's indirect arguments. Host copies of
//! title memory, which are read where nothing was written, stay committed
//! (the fed graphics heap's is placed over a heap of its own, new and
//! zeroed: `Host::uav_buffer_in_heap`).
//!
//! A piece may also be taken with no buffer in it ([`Tiles`]): the memory
//! that tiles of a reserved buffer are mapped to, ray tracing's structure
//! memory and positions' pool (`crate::sparse`), whose takers write every
//! byte before it is read too.
//!
//! **Heaps go back.** A piece is taken from the fullest heap that has room
//! for it, so that pieces gather in few heaps and the others empty. A heap
//! with every piece free is released, but for one spare of each kind kept
//! empty for the next buffers: made and let go every frame, they would
//! otherwise make and release a heap at the boundary, also while the card's
//! use is past the layer's target, where it stays on a small card. So
//! memory the reserved buffers give back is the card's again, but for one
//! heap. A heap's number stays its own while it lives (pieces name it); a released
//! one's number is taken by the next heap made. Releasing is safe once every
//! piece is free: a buffer's piece is given back when the host destroys the
//! buffer, and a [`Tiles`] only once no tile is mapped to it and no
//! submission may use it.
//!
//! **Given back near the card's budget** (`LARP_HEAPS_GIVE_BACK`, on; `=0`
//! as before). While the card's use is near or over its budget
//! (`crate::cardmem::pressed`: 90% of it, or past the target) the card kind
//! keeps no empty heap (one while it made a heap in the last
//! [`GRACE_MS`], so that a buffer made and let go each frame does not make
//! and release one in turn), makes none ahead, and the worker `larp-heap-ahead`
//! releases the empty ones past that within its 100 ms look ([`sweep`]); the
//! memory watch's trim does the same at once. The release is off the frame:
//! [`put_back`] keeps its rule. Under the budget nothing changes but the
//! choice of piece. A piece is cut from the fullest heap with room
//! and, in it, from the smallest free piece that is long enough, so heaps
//! empty and go. Free space inside a heap that still holds a piece stays: a
//! piece is never moved. A heap the take cannot do without is still made
//! (a draw never fails for it), counted, and said at most once a minute.
//!
//! **The lock.** `POOLS` protects the table of heaps and their free pieces.
//! The driver call that makes a heap is made with no lock held; the heap is
//! installed under the lock afterwards, its number looked for again there
//! ([`take`]). A heap is released after the lock is let go ([`put_back`]).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// A heap's size, and the largest buffer cut from one (larger ones are
/// committed, as before).
const HEAP: u64 = 128 << 20;
const MOST: u64 = 32 << 20;
/// What a buffer is placed on (`D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT`).
const STEP: u64 = 64 << 10;

/// Where a buffer's memory is and how it is reached.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Kind {
    /// The card's memory; shaders may write it.
    Card = 0,
    /// Upload memory, mapped for writing.
    Upload = 1,
    /// Read-back memory.
    ReadBack = 2,
    /// System memory the CPU maps (write-back) and shaders read and write
    /// (`Host::shared_buffer`'s).
    Shared = 3,
}

impl Kind {
    /// Where its heaps lie, for `crate::hostmem`.
    fn place(self) -> crate::hostmem::Place {
        if self == Kind::Card { crate::hostmem::Place::Card } else { crate::hostmem::Place::Pc }
    }

    /// Its heaps' residency tier (`LARP_RESIDENCY_PRIORITY`).
    fn residency(self) -> crate::residency::Priority {
        if self == Kind::Card { crate::residency::Priority::Critical } else { crate::residency::Priority::Low }
    }
}

struct Heap {
    heap: ID3D12Heap,
    /// Free pieces: offset to length, none touching another.
    free: BTreeMap<u64, u64>,
    /// Their bytes.
    free_bytes: u64,
    /// Its size: [`HEAP`], or [`SMALL_HEAP`] for a card heap made past the
    /// budget with `LARP_HEAPS_BUDGET=1`.
    size: u64,
}

impl Heap {
    fn empty(&self) -> bool {
        self.free_bytes == self.size
    }
}

#[derive(Default)]
struct Pool {
    /// By number; `None`: released, the number free for the next heap made.
    heaps: Vec<Option<Heap>>,
    /// Said once: no more heaps of this kind can be made.
    refused: bool,
}
// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Pool {}

static POOLS: Mutex<[Pool; 4]> = Mutex::new([
    Pool { heaps: Vec::new(), refused: false },
    Pool { heaps: Vec::new(), refused: false },
    Pool { heaps: Vec::new(), refused: false },
    Pool { heaps: Vec::new(), refused: false },
]);

/// Buffers placed, buffers given back, pieces lost (a buffer that took no
/// private data), heaps released.
static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn pools() -> std::sync::MutexGuard<'static, [Pool; 4]> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A piece of `len` bytes of a heap of `kind`: the heap, its number and the
/// offset. Taken from the fullest heap with a free piece that long (module
/// comment, "Heaps go back"), first fit within it; a heap is made when none
/// has room.
///
/// `POOLS` protects the table only: the heap is made with no lock held, so
/// that a creation (a driver call of 128 MiB) never holds up the buffers the
/// host gives back ([`put_back`]) or another take that finds room. The made
/// heap is then installed under the lock, in a free number looked for again
/// (one may have been released meanwhile), with its first piece cut from it.
/// A heap is in `POOLS` only once installed, so nothing cuts from it or
/// releases it before. Two takes short of room at once make a heap each; one
/// that empties goes by the rule for empty heaps, as any other.
#[track_caller]
fn take(device: &ID3D12Device, kind: Kind, len: u64) -> Option<(ID3D12Heap, usize, u64)> {
    if ahead_mode() == 2 || give_back() || free_ranges() {
        ahead_start();
    }
    match cut(kind, len) {
        Cut::Got(got) => return Some(got),
        Cut::Refused => return None,
        Cut::Short => {}
    }
    // `LARP_HEAP_AHEAD=1`: one making of a kind's heap at a time. A take
    // short of room while another thread (or the worker) makes one waits
    // for it and cuts from it (F8: five storage threads made five upload
    // heaps at once, 70-342 ms each, at the load).
    let _making = if ahead_mode() == 2 {
        match making_turn(kind) {
            Some(guard) => Some(guard),
            None => return take(device, kind, len),
        }
    } else {
        None
    };
    // Near the card's budget: one more look at the heaps before a new one
    // (pieces may have come back while this waited for the making), then
    // made all the same: what the title needs is never refused.
    let past = kind == Kind::Card && crate::cardmem::pressed();
    if past && give_back() {
        match cut(kind, len) {
            Cut::Got(got) => {
                gb_add(GB_RETRIED, 1);
                return Some(got);
            }
            Cut::Refused => return None,
            Cut::Short => {}
        }
    }
    // `LARP_HEAPS_BUDGET=1`: a card heap that would take the use past the
    // target ([`budget_size`]).
    let size = match if kind == Kind::Card && heaps_budget() { budget_size(kind, len) } else { Ok(HEAP) } {
        Ok(size) => size,
        Err(got) => return Some(got),
    };
    if ahead_mode() == 2 {
        CUT[kind as usize].fetch_add(len, Ordering::Relaxed);
    }
    note_grown(kind);
    let desc = heap_desc(kind, size);
    let mut heap: Option<ID3D12Heap> = None;
    let began = (ahead_mode() != 0).then(|| (std::time::Instant::now(), crate::frame::current()));
    // SAFETY: plain creation.
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    if let Some((began, frame)) = began {
        ahead_made_on_demand(kind, began.elapsed().as_nanos() as u64);
        make_span(kind, frame);
    }
    let Some(heap) = made.ok().and(heap) else {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        if !pool.refused {
            pool.refused = true;
            tracing::warn!(kind = kind as usize, "no heap for placed buffers: buffers of this kind are committed from now on");
        }
        return None;
    };
    if past {
        made_past_budget(kind);
    }
    crate::made::at("heap of placed buffers", size);
    crate::hostmem::heap_of_pieces(kind.place(), size);
    crate::residency::set_heap(device, &heap, kind.residency());
    crate::host::name(&heap, || "a heap of placed buffers".into());
    let mut free = BTreeMap::new();
    if size > len {
        free.insert(len, size - len);
    }
    let made = Heap { heap: heap.clone(), free, free_bytes: size - len, size };
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    let number = match pool.heaps.iter().position(Option::is_none) {
        Some(i) => {
            pool.heaps[i] = Some(made);
            i
        }
        None => {
            pool.heaps.push(Some(made));
            pool.heaps.len() - 1
        }
    };
    note_held(pool, kind);
    Some((heap, number, 0))
}

/// What a look at a kind's heaps for a piece found.
enum Cut {
    /// The piece: the heap, its number, the offset.
    Got((ID3D12Heap, usize, u64)),
    /// No heap has a free piece that long.
    Short,
    /// No heap has room, and no more heaps of the kind can be made.
    Refused,
}

/// A piece of `len` cut from a heap of `kind` there is ([`pick`]), under the
/// lock.
fn cut(kind: Kind, len: u64) -> Cut {
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    let heaps = pool.heaps.iter().enumerate().filter_map(|(i, h)| h.as_ref().map(|h| (i, h.free_bytes, &h.free)));
    let Some((i, at, n)) = pick(heaps, len, give_back()) else {
        return if pool.refused { Cut::Refused } else { Cut::Short };
    };
    let Some(h) = pool.heaps[i].as_mut() else { return Cut::Short };
    h.free.remove(&at);
    if n > len {
        h.free.insert(at + len, n - len);
    }
    h.free_bytes -= len;
    let got = (h.heap.clone(), i, at);
    // `LARP_HEAP_AHEAD=1`: room under the kind's line and fewer
    // empty heaps than its spares: the next heap is made ahead, on
    // the worker.
    let low = ahead_mode() == 2 && {
        CUT[kind as usize].fetch_add(len, Ordering::Relaxed);
        short_of_room(pool, kind)
    };
    drop(pools);
    if low {
        ahead_want(kind);
    }
    Cut::Got(got)
}

/// Where a piece of `len` is cut, of `heaps` (number, free bytes, free
/// pieces by offset): the fullest heap with a free piece that long, and in
/// it the first such piece, or with `best` the shortest (the first of
/// equals); its number, offset and the free piece's length. `None`: no room.
fn pick<'a>(
    heaps: impl Iterator<Item = (usize, u64, &'a BTreeMap<u64, u64>)>,
    len: u64,
    best: bool,
) -> Option<(usize, u64, u64)> {
    let (i, _, free) = heaps
        .filter(|(_, _, free)| free.values().any(|&n| n >= len))
        .min_by_key(|&(i, free_bytes, _)| (free_bytes, i))?;
    let mut fits = free.iter().filter(|&(_, &n)| n >= len);
    let (&at, &n) = if best { fits.min_by_key(|&(&at, &n)| (n, at))? } else { fits.next()? };
    Some((i, at, n))
}

/// The description of a heap of `kind`, `size` long ([`HEAP`], or
/// [`SMALL_HEAP`]).
fn heap_desc(kind: Kind, size: u64) -> D3D12_HEAP_DESC {
    D3D12_HEAP_DESC {
        SizeInBytes: size,
        Properties: match kind {
            Kind::Card => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Kind::Upload => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() },
            Kind::ReadBack => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
            Kind::Shared => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    }
}

/// Gives a placed buffer's piece back ([`put_back`]), counted.
fn give(kind: usize, heap: usize, at: u64, len: u64) {
    put_back(kind, heap, at, len);
    COUNT[1].fetch_add(1, Ordering::Relaxed);
}

/// A piece free again: joined with the free pieces beside it. A heap it
/// leaves empty is released unless it is its kind's spare (module comment,
/// "Heaps go back").
fn put_back(kind: usize, heap: usize, mut at: u64, mut len: u64) {
    let released = {
        let mut pools = pools();
        let pool = &mut pools[kind];
        let Some(Some(h)) = pool.heaps.get_mut(heap) else { return };
        let size = h.size;
        h.free_bytes += len;
        if let Some((&before, &n)) = h.free.range(..at).next_back()
            && before + n == at
        {
            h.free.remove(&before);
            at = before;
            len += n;
        }
        if let Some(&n) = h.free.get(&(at + len)) {
            h.free.remove(&(at + len));
            len += n;
        }
        h.free.insert(at, len);
        // Spares kept: one, or (`LARP_HEAP_AHEAD=1`) two for a kind that grew
        // twice in a minute ([`spares`]).
        let keep = if ahead_mode() == 2 { spares(kind) } else { 1 };
        // `LARP_HEAP_AHEAD=1`: the upload kind keeps every heap it made while
        // they hold no more than its bound (F15: upload heaps released empty
        // and made again 21 times in the laps, each make 70-90 ms against
        // the frame).
        let keep = if ahead_mode() == 2 && kind == Kind::Upload as usize && held_bytes(pool) <= upload_bound() {
            usize::MAX
        } else {
            keep
        };
        let other_empty =
            || pool.heaps.iter().enumerate().filter(|&(i, h)| i != heap && h.as_ref().is_some_and(Heap::empty)).count() >= keep;
        if pool.heaps[heap].as_ref().is_some_and(Heap::empty) && other_empty() {
            pool.heaps[heap].take().map(|h| (h, size))
        } else {
            None
        }
    };
    // Dropped outside the lock: the host's release of the heap.
    if let Some((h, size)) = released {
        let place = if kind == Kind::Card as usize { crate::hostmem::Place::Card } else { crate::hostmem::Place::Pc };
        crate::hostmem::heap_of_pieces_gone(place, size);
        COUNT[3].fetch_add(1, Ordering::Relaxed);
        drop(h);
    }
}

/// The piece a placed buffer lies in, given back when the host destroys the
/// buffer: private data of the buffer, a minimal COM object (its first
/// field the table of `IUnknown`'s three methods). Its bytes are counted in
/// `pool` (`crate::hostmem`) while it is taken.
#[repr(C)]
struct Piece {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: crate::hostmem::Pool,
    kind: Kind,
    heap: usize,
    at: u64,
    len: u64,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods { query: Piece::query, add_ref: Piece::add_ref, release: Piece::release };

/// The key of a [`Piece`] in a buffer's private data.
const KEY: GUID = GUID::from_u128(0x8f3a_2c51_6d0b_4e7a_9c14_5b2e_71d8_a6f3);

impl Piece {
    unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        // SAFETY: the caller's pointers; `this` is a live `Piece`.
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Piece::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        unsafe { &*this.cast::<Piece>() }.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        let left = unsafe { &*this.cast::<Piece>() }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            // SAFETY: the last reference: made by `Box::into_raw` in `buffer`.
            let piece = unsafe { Box::from_raw(this.cast::<Piece>()) };
            crate::hostmem::piece_back(piece.pool, piece.kind.place(), piece.len);
            give(piece.kind as usize, piece.heap, piece.at, piece.len);
        }
        left
    }
}

/// A buffer of `size` bytes of `kind` for `pool`, placed in a heap of ours,
/// starting in `state` with `flags`; `None` where it is too large for one
/// or no heap can be made (the caller makes a committed one, as before).
/// Its bytes are not zeroed.
#[track_caller]
pub(crate) fn buffer(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Option<ID3D12Resource> {
    let len = size.max(1).next_multiple_of(STEP);
    if len > MOST {
        return None;
    }
    let (heap, number, at) = take(device, kind, len)?;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a heap of ours and a piece of it nothing else lies in.
    let placed = unsafe { device.CreatePlacedResource(&heap, at, &desc, state, None, &mut made) };
    let Some(buffer) = placed.as_ref().ok().and(made) else {
        give(kind as usize, number, at, len);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                error = ?placed.err(),
                size,
                kind = kind as usize,
                "a buffer could not be placed in a heap of ours: committed instead (said once)"
            );
        });
        return None;
    };
    let piece = Box::into_raw(Box::new(Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind,
        heap: number,
        at,
        len,
    }));
    // SAFETY: a COM object of ours, its first field its method table; the
    // `IUnknown` made here owns the reference it was made with.
    let unknown = unsafe { IUnknown::from_raw(piece.cast()) };
    // SAFETY: a plain call on a live buffer; the host takes a reference of
    // its own, and releases it when it destroys the buffer.
    if unsafe { buffer.SetPrivateDataInterface(&KEY, &unknown) }.is_err() {
        // The piece is given back when `unknown` goes, right here: keep it
        // out of the heap instead, so that nothing else is placed in it
        // while this buffer lives.
        std::mem::forget(unknown);
        COUNT[2].fetch_add(1, Ordering::Relaxed);
    }
    // Counted while taken; a lost piece stays counted, as it stays taken.
    crate::hostmem::piece(pool, kind.place(), len);
    COUNT[0].fetch_add(1, Ordering::Relaxed);
    Some(buffer)
}

/// A piece of a heap of ours with no buffer placed in it: memory that tiles of a reserved
/// resource are mapped to (`crate::sparse`). Counted in its pool (`crate::hostmem`) while it is
/// held, and given back when it is dropped: its holder drops it only once no tile is mapped to
/// it and no submission that may use it is running, so a piece is never another buffer's while
/// the card may reach it through a mapping.
/// A piece that was one buffer's is another's only in a later submission: D3D12 needs no
/// aliasing barrier there ("the synchronization definition of ExecuteCommandLists is equivalent
/// to an aliasing barrier", `CreatePlacedResource`), and a buffer needs no initialization.
pub(crate) struct Tiles {
    heap: ID3D12Heap,
    number: usize,
    at: u64,
    len: u64,
    kind: Kind,
    pool: crate::hostmem::Pool,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Tiles {}
// SAFETY: as above.
unsafe impl Sync for Tiles {}

impl Tiles {
    /// The heap it lies in.
    pub(crate) fn heap(&self) -> &ID3D12Heap {
        &self.heap
    }

    /// Its offset in the heap, in bytes (on 64 KiB, a tile's size).
    pub(crate) fn at(&self) -> u64 {
        self.at
    }
}

impl Drop for Tiles {
    fn drop(&mut self) {
        crate::hostmem::piece_back(self.pool, self.kind.place(), self.len);
        put_back(self.kind as usize, self.number, self.at, self.len);
    }
}

/// A piece of `len` bytes (whole 64 KiB tiles, at most the largest piece a buffer is cut from)
/// of a heap of `kind` for `pool`, with no buffer in it; `None` where it is larger or no heap
/// has room and none can be made.
pub(crate) fn tiles(device: &ID3D12Device, kind: Kind, pool: crate::hostmem::Pool, len: u64) -> Option<Tiles> {
    if len == 0 || !len.is_multiple_of(STEP) || len > MOST {
        return None;
    }
    let (heap, number, at) = take(device, kind, len)?;
    crate::hostmem::piece(pool, kind.place(), len);
    Some(Tiles { heap, number, at, len, kind, pool })
}

/// For the line of `crate::made`: buffers placed and given back since the
/// start, pieces lost, heaps held, heaps released since the start.
pub(crate) fn counts() -> [u64; 5] {
    let heaps = pools().iter().map(|p| p.heaps.iter().flatten().count() as u64).sum();
    [
        COUNT[0].load(Ordering::Relaxed),
        COUNT[1].load(Ordering::Relaxed),
        COUNT[2].load(Ordering::Relaxed),
        heaps,
        COUNT[3].load(Ordering::Relaxed),
    ]
}

// ------------------------------------------------------------ heap ahead

// `LARP_HEAP_AHEAD=0|report|1` (1, on, by default since 1.2.4; `0`, one
// cached load at a heap's making and at a cut that finds room).
//
// F1-stall-bus-alias: 35 of the 56 host calls of 20 ms+ were makes of a
// 128 MiB heap here (`take`'s slow path), 33 of them on the title's
// storage-read worker threads (24.9-367 ms each, 0.4 % on the processor),
// at the moment a pool ran out of room. `report`: every make on demand
// counted by kind and by the thread it fell on (frame threads, unnamed
// title threads, the layer's named threads), with its time. `1`: as
// report, and when a cut leaves a kind's heaps with under [`AHEAD_LOW`]
// free in all and no empty heap, the worker `larp-heap-ahead` (below
// normal priority) makes the next heap and installs it empty, so the take
// that would have made it finds room. A card heap is made ahead only while
// the card's use stays under its target with it (`crate::cardmem::may_grow`:
// it displaces no kept texture; refused, counted, the take makes it on
// demand as today). Empty heaps go by the module's rule (one spare a kind).
// Should be near 0 with `1`: makes on demand on title threads.

/// Free bytes of a kind's heaps under which the next is made ahead, at
/// least: the line is the kind's recent use over [`LEAD_MS`] (its peak rate,
/// decaying), between this and two heaps.
const AHEAD_LOW: u64 = 48 << 20;
/// How far ahead of its use a kind's room is kept: a heap's making took up
/// to 342 ms in F8 under the load's storage burst.
const LEAD_MS: u64 = 1_000;
/// A kind that grew twice within this long keeps two empty heaps.
const GREW_TWICE_MS: u64 = 60_000;

/// `LARP_HEAP_AHEAD_UPLOAD_MB` (default 1024, 256-8192): the upload heaps
/// are never released while they hold no more than this (`1`).
fn upload_bound() -> u64 {
    static B: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *B.get_or_init(|| {
        std::env::var("LARP_HEAP_AHEAD_UPLOAD_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(1024)
            .clamp(256, 8192)
            << 20
    })
}

/// `LARP_HEAP_AHEAD_UPLOAD_HEAPS` (default 4, 0-64): upload heaps made at
/// start by the worker, before the world (`1`), within the bound.
fn upload_stock() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("LARP_HEAP_AHEAD_UPLOAD_HEAPS").ok().and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(4).min(64)
    })
}

/// A make counts "in play" after this long since the first heap of any
/// kind (start-up, world load and warp come before).
const WARM_MS: u64 = 150_000;

/// Per kind: heaps held now, the most held at once (the high-water), the
/// most held after warm; bytes free in its heaps (idle) now and most.
static HELD: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static HELD_MAX: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static HELD_MAX_PLAY: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static IDLE_MAX: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Per kind, window and run: makes after warm, frames a make overlapped
/// (the frames from its start to its end), makes overlapping 2+ frames.
static PLAY: [[[AtomicU64; 3]; 4]; 2] = [const { [const { [const { AtomicU64::new(0) }; 3] }; 4] }; 2];

fn held_bytes(pool: &Pool) -> u64 {
    pool.heaps.iter().flatten().map(|h| h.size).sum()
}

fn warm() -> bool {
    ms_now() > WARM_MS
}

/// Under the lock, after a heap of `kind` is installed.
fn note_held(pool: &Pool, kind: Kind) {
    if ahead_mode() == 0 {
        return;
    }
    let n = pool.heaps.iter().flatten().count() as u64;
    let k = kind as usize;
    HELD[k].store(n, Ordering::Relaxed);
    HELD_MAX[k].fetch_max(n, Ordering::Relaxed);
    if warm() {
        HELD_MAX_PLAY[k].fetch_max(n, Ordering::Relaxed);
    }
}

/// A heap of `kind` was made, begun in frame `from` (now ended).
fn make_span(kind: Kind, from: u64) {
    let frames = crate::frame::current().saturating_sub(from) + 1;
    for w in &PLAY {
        let k = &w[kind as usize];
        if warm() {
            k[0].fetch_add(1, Ordering::Relaxed);
        }
        k[1].fetch_add(frames, Ordering::Relaxed);
        if frames >= 2 {
            k[2].fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Bytes cut per kind since the start (`1` only), its rate (bytes/s, the
/// peak decaying a tenth a tick), the worker's last look.
static CUT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static RATE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static RATE_PEAK: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Per kind: when (ms) its last two heaps were made.
static GREW: Mutex<[[u64; 2]; 4]> = Mutex::new([[0; 2]; 4]);

/// The kind's line ([`AHEAD_LOW`]).
fn line(kind: Kind) -> u64 {
    let rate = RATE[kind as usize].load(Ordering::Relaxed);
    (rate * LEAD_MS / 1000).clamp(AHEAD_LOW, 2 * HEAP)
}

/// Empty heaps a kind keeps: two if it grew twice in [`GREW_TWICE_MS`] or
/// its line is past one heap, else one.
fn spares(kind: usize) -> usize {
    let [a, b] = GREW.lock().unwrap_or_else(|e| e.into_inner())[kind];
    let now = ms_now();
    let twice = a != 0 && b != 0 && now.saturating_sub(a.min(b)) < GREW_TWICE_MS;
    if twice || RATE[kind].load(Ordering::Relaxed) * LEAD_MS / 1000 > HEAP { 2 } else { 1 }
}

/// A heap of `kind` is being made (on demand or ahead): kept for [`spares`].
fn note_grown(kind: Kind) {
    let mut g = GREW.lock().unwrap_or_else(|e| e.into_inner());
    let k = &mut g[kind as usize];
    *k = [k[1], ms_now().max(1)];
}

/// Under the lock: whether `pool` of `kind` is short of room ahead.
fn short_of_room(pool: &Pool, kind: Kind) -> bool {
    let (free, empty) =
        pool.heaps.iter().flatten().fold((0u64, 0usize), |(f, e), h| (f + h.free_bytes, e + usize::from(h.empty())));
    free < line(kind) && empty < keep_now(kind as usize)
}

/// One making of a kind's heap at a time (`1`).
static MAKING: Mutex<[bool; 4]> = Mutex::new([false; 4]);
static MADE_CV: std::sync::Condvar = std::sync::Condvar::new();

/// Held while making a heap of its kind.
struct MakingGuard(usize);
impl Drop for MakingGuard {
    fn drop(&mut self) {
        if self.0 < 4 {
            MAKING.lock().unwrap_or_else(|e| e.into_inner())[self.0] = false;
            MADE_CV.notify_all();
        }
    }
}

/// `Some`: make it (no other making of `kind`). `None`: another making of
/// `kind` ended while this waited (at most a second): take again.
fn making_turn(kind: Kind) -> Option<MakingGuard> {
    let k = kind as usize;
    let mut m = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    if !m[k] {
        m[k] = true;
        return Some(MakingGuard(k));
    }
    let began = std::time::Instant::now();
    while m[k] && began.elapsed() < std::time::Duration::from_secs(1) {
        m = MADE_CV.wait_timeout(m, std::time::Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
    }
    let ns = began.elapsed().as_nanos() as u64;
    if !AHEAD_WORKER.get() {
        ahead_add(kind, A_JOINED, 1);
        ahead_add(kind, A_JOINED + 1, ns);
    }
    if m[k] {
        // Still making after a second: this one makes its own (counted).
        ahead_add(kind, A_JOIN_GAVE_UP, 1);
        return Some(MakingGuard(usize::MAX));
    }
    None
}

fn ahead_mode() -> u8 {
    static M: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *M.get_or_init(|| {
        let m = match std::env::var("LARP_HEAP_AHEAD").as_deref().map(str::trim) {
            // On by default since 1.2.4: it won both interleaved pairs on the porch bench
            // (PERF-HA-*: 32.2 vs 31.2 and 34.4 vs 32.2 fps, 1.0/1.2 vs 2.8/1.8 long frames a minute).
            Ok("0") => 0,
            Ok("report") => 1,
            _ => 2,
        };
        if m != 0 {
            let _ = ms_now(); // the clock of "after warm" starts here
            tracing::info!(
                "LARP_HEAP_AHEAD={}: makes of {} MiB heaps of placed buffers counted by kind and thread{}",
                if m == 1 { "report" } else { "1" },
                HEAP >> 20,
                if m == 2 {
                    format!(
                        "; the next heap made ahead on a worker when a kind's free room falls under its line (its use over {LEAD_MS} ms, {} MB to two heaps) with fewer empty heaps than its spares (two for a kind that grew twice in a minute); one making of a kind at a time (card heaps under the card target)",
                        AHEAD_LOW >> 20
                    )
                } else {
                    String::new()
                }
            );
            crate::stall::on_exit(|| ahead_line(true));
        }
        m
    })
}

/// The worker, started at the first take with `1` (it stocks the upload
/// kind at once).
fn ahead_start() {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        if let Err(e) = std::thread::Builder::new().name("larp-heap-ahead".into()).spawn(ahead_worker) {
            tracing::warn!(error = %e, "LARP_HEAP_AHEAD: no worker thread; heaps are made on demand as today");
        }
    });
}

/// Per kind: on demand on frame threads, unnamed title threads, named layer
/// threads (count, ns each), made ahead (count, ns), refused by the card's
/// target, wanted. Window [0] and run [1].
const A_FRAME: usize = 0;
const A_TITLE: usize = 2;
const A_LAYER: usize = 4;
const A_AHEAD: usize = 6;
const A_REFUSED: usize = 8;
const A_WANTED: usize = 9;
/// A heap made ahead released again while empty within [`FIGHT_S`] (by
/// `crate::memman`'s release of empty spares under RAM pressure): the two
/// would make and release heaps in turn, so heaps of that kind are not
/// made ahead for [`HOLD_S`]; and asks skipped while so held.
const A_FOUGHT: usize = 10;
const A_HELD: usize = 11;
/// Takes short of room that waited for another making of the kind (count,
/// ns), and those that gave up after a second and made their own.
const A_JOINED: usize = 12;
const A_JOIN_GAVE_UP: usize = 14;
const A_N: usize = 15;
const FIGHT_S: u64 = 10;
const HOLD_S: u64 = 30;
/// Per kind: the last heap made ahead (its raw pointer, 0 none) and when
/// (ms since the first), and the end of a hold (ms; 0 none).
static LAST_AHEAD: Mutex<[(usize, u64, u64); 4]> = Mutex::new([(0, 0, 0); 4]);

fn ms_now() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}
static AHEAD_COUNTS: [[[AtomicU64; A_N]; 4]; 2] = [const { [const { [const { AtomicU64::new(0) }; A_N] }; 4] }; 2];
static AHEAD_LONGEST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn ahead_add(kind: Kind, at: usize, n: u64) {
    for w in &AHEAD_COUNTS {
        w[kind as usize][at].fetch_add(n, Ordering::Relaxed);
    }
}

thread_local! {
    static AHEAD_WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `take` made a heap of `kind` in `ns` (any thread; the worker's own are
/// counted by it).
fn ahead_made_on_demand(kind: Kind, ns: u64) {
    if AHEAD_WORKER.get() {
        return;
    }
    let at = if crate::hoststall::frame_thread() {
        A_FRAME
    } else if std::thread::current().name().is_none() {
        A_TITLE
    } else {
        A_LAYER
    };
    ahead_add(kind, at, 1);
    ahead_add(kind, at + 1, ns);
    for l in &AHEAD_LONGEST {
        l.fetch_max(ns, Ordering::Relaxed);
    }
}

static WANT: [std::sync::atomic::AtomicBool; 4] = [const { std::sync::atomic::AtomicBool::new(false) }; 4];
static WAKE_LOCK: Mutex<bool> = Mutex::new(false);
static WAKE: std::sync::Condvar = std::sync::Condvar::new();

fn ahead_want(kind: Kind) {
    if WANT[kind as usize].swap(true, Ordering::Relaxed) {
        return;
    }
    ahead_add(kind, A_WANTED, 1);
    ahead_start();
    *WAKE_LOCK.lock().unwrap_or_else(|e| e.into_inner()) = true;
    WAKE.notify_one();
}

fn ahead_worker() {
    AHEAD_WORKER.set(true);
    // SAFETY: a plain call on our own thread.
    unsafe {
        use windows::Win32::System::Threading::*;
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    if ahead_mode() == 2 {
        upload_prestock();
    }
    let mut last = std::time::Instant::now();
    let mut last_cut = [0u64; 4];
    loop {
        {
            // Woken by a take short of room, else a look every 100 ms.
            let mut woken = WAKE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            if !*woken {
                woken = WAKE.wait_timeout(woken, std::time::Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
            }
            *woken = false;
        }
        // Each kind's use rate: the peak, decaying a tenth a look.
        let dt = last.elapsed().as_secs_f64().max(0.01);
        last = std::time::Instant::now();
        for k in 0..4 {
            let cut = CUT[k].load(Ordering::Relaxed);
            let now_rate = (cut.saturating_sub(last_cut[k]) as f64 / dt) as u64;
            last_cut[k] = cut;
            let r = RATE[k].load(Ordering::Relaxed);
            let r = now_rate.max(r - r / 10);
            RATE[k].store(r, Ordering::Relaxed);
            RATE_PEAK[k].fetch_max(r, Ordering::Relaxed);
        }
        // `LARP_HEAPS_GIVE_BACK`: the card's figures looked at (once a frame
        // at most, `crate::cardmem`), and near the budget the card kind's
        // empty heaps past what it keeps there released, here, off the frame.
        // Under it nothing is swept: empty heaps go by `put_back`'s rule.
        if give_back() {
            let _ = crate::cardmem::figures();
            if crate::cardmem::pressed() {
                sweep(Kind::Card, keep_now(Kind::Card as usize));
            }
        }
        // `LARP_HEAPS_FREE_RANGES=1`: at 95% of the budget, idle chunks short-held and every
        // empty card heap released.
        if free_ranges() {
            let _ = crate::cardmem::figures();
            let (used, budget) = crate::cardmem::pressure_figures();
            let tight = ranges_tight(used, budget) || FR_FLUSH_UNTIL.load(Ordering::Relaxed) > ms_now();
            FR_TIGHT.store(tight, Ordering::Relaxed);
            if tight {
                let n = sweep(Kind::Card, 0);
                fr_add(FR_RELEASED, n);
                if n > 0 {
                    fr_add(FR_RELEASED_BYTES, last_swept_bytes());
                }
            }
        }
        // `LARP_SPIKE_GIVE_BACK=1`: after a burst, the card heaps left empty go
        // (`crate::cardmem::settling`).
        if crate::cardmem::settling() {
            let n = sweep(Kind::Card, 0);
            if n > 0 {
                crate::cardmem::spike_heaps_given(last_swept_bytes());
            }
        }
        if ahead_mode() != 2 {
            continue;
        }
        for kind in [Kind::Card, Kind::Upload, Kind::ReadBack, Kind::Shared] {
            // A kind in use is looked at whether asked or not (the line
            // moves with the rate); at most two heaps of it a look.
            let asked = WANT[kind as usize].swap(false, Ordering::Relaxed);
            let used = CUT[kind as usize].load(Ordering::Relaxed) != 0;
            if asked || used {
                for _ in 0..2 {
                    if !ahead_make(kind) {
                        break;
                    }
                }
            }
        }
    }
}

/// The worker: the next heap of `kind`, if its heaps are still short of
/// room; whether one was made.
fn ahead_make(kind: Kind) -> bool {
    let now = ms_now();
    let last = LAST_AHEAD.lock().unwrap_or_else(|e| e.into_inner())[kind as usize];
    if last.2 > now {
        ahead_add(kind, A_HELD, 1);
        return false;
    }
    {
        let pools = pools();
        let pool = &pools[kind as usize];
        if pool.refused {
            return false;
        }
        // The last heap made ahead gone again soon after: released while
        // empty (a heap given back by its pieces is released only when
        // another stands empty, which is then not this ask): hold off.
        if last.0 != 0
            && now.saturating_sub(last.1) < FIGHT_S * 1000
            && !pool.heaps.iter().flatten().any(|h| h.heap.as_raw() as usize == last.0)
        {
            drop(pools);
            ahead_add(kind, A_FOUGHT, 1);
            let mut l = LAST_AHEAD.lock().unwrap_or_else(|e| e.into_inner());
            l[kind as usize] = (0, now, now + HOLD_S * 1000);
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::info!(
                    "LARP_HEAP_AHEAD: a heap made ahead was released again while empty within {FIGHT_S} s (RAM release of spares); that kind is not made ahead for {HOLD_S} s at a time (said once)"
                );
            });
            return false;
        }
        if !short_of_room(pool, kind) {
            return false;
        }
    }
    if ahead_refused_near_budget(kind == Kind::Card, give_back(), crate::cardmem::pressed())
        || (kind == Kind::Card && (crate::cardmem::settling() || !crate::cardmem::may_grow(HEAP)))
    {
        ahead_add(kind, A_REFUSED, 1);
        return false;
    }
    if kind == Kind::Upload && HELD[Kind::Upload as usize].load(Ordering::Relaxed) * HEAP + HEAP > upload_bound() {
        return false;
    }
    // A take of this kind making one now: that one serves.
    let _making = {
        let mut m = MAKING.lock().unwrap_or_else(|e| e.into_inner());
        if m[kind as usize] {
            return false;
        }
        m[kind as usize] = true;
        MakingGuard(kind as usize)
    };
    note_grown(kind);
    let Some(host) = crate::host::host() else { return false };
    let desc = heap_desc(kind, HEAP);
    let mut heap: Option<ID3D12Heap> = None;
    let began = std::time::Instant::now();
    let from = crate::frame::current();
    // SAFETY: plain creation.
    let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
    make_span(kind, from);
    let Some(heap) = made.ok().and(heap) else { return false };
    ahead_add(kind, A_AHEAD, 1);
    ahead_add(kind, A_AHEAD + 1, began.elapsed().as_nanos() as u64);
    crate::made::at("heap of placed buffers", HEAP);
    crate::hostmem::heap_of_pieces(kind.place(), HEAP);
    crate::residency::set_heap(&host.device, &heap, kind.residency());
    crate::host::name(&heap, || "a heap of placed buffers (made ahead)".into());
    let mut free = BTreeMap::new();
    free.insert(0, HEAP);
    LAST_AHEAD.lock().unwrap_or_else(|e| e.into_inner())[kind as usize] = (heap.as_raw() as usize, now, 0);
    let made = Heap { heap, free, free_bytes: HEAP, size: HEAP };
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    match pool.heaps.iter().position(Option::is_none) {
        Some(i) => pool.heaps[i] = Some(made),
        None => pool.heaps.push(Some(made)),
    }
    note_held(pool, kind);
    true
}

/// The worker's start (`1`): the upload kind stocked with
/// [`upload_stock`] empty heaps, within its bound, before the world loads.
/// Made with the kind's making held, one at a time.
fn upload_prestock() {
    let want = upload_stock() as u64;
    let Some(host) = crate::host::host() else { return };
    for _ in 0..want {
        let held = {
            let pools = pools();
            held_bytes(&pools[Kind::Upload as usize])
        };
        if held / HEAP >= want || held + HEAP > upload_bound() {
            break;
        }
        let _making = {
            let mut m = MAKING.lock().unwrap_or_else(|e| e.into_inner());
            if m[Kind::Upload as usize] {
                break;
            }
            m[Kind::Upload as usize] = true;
            MakingGuard(Kind::Upload as usize)
        };
        let desc = heap_desc(Kind::Upload, HEAP);
        let mut heap: Option<ID3D12Heap> = None;
        let began = std::time::Instant::now();
        // SAFETY: plain creation.
        let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.ok().and(heap) else { break };
        PRESTOCK.fetch_add(1, Ordering::Relaxed);
        PRESTOCK_NS.fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
        crate::made::at("heap of placed buffers", HEAP);
        crate::hostmem::heap_of_pieces(Kind::Upload.place(), HEAP);
        crate::residency::set_heap(&host.device, &heap, Kind::Upload.residency());
        crate::host::name(&heap, || "a heap of placed buffers (upload, stocked at start)".into());
        let mut free = BTreeMap::new();
        free.insert(0, HEAP);
        let made = Heap { heap, free, free_bytes: HEAP, size: HEAP };
        let mut pools = pools();
        let pool = &mut pools[Kind::Upload as usize];
        match pool.heaps.iter().position(Option::is_none) {
            Some(i) => pool.heaps[i] = Some(made),
            None => pool.heaps.push(Some(made)),
        }
        note_held(pool, Kind::Upload);
    }
}
static PRESTOCK: AtomicU64 = AtomicU64::new(0);
static PRESTOCK_NS: AtomicU64 = AtomicU64::new(0);

/// Every 5 s (`crate::host`'s report) and at exit.
pub(crate) fn ahead_report() {
    if ahead_mode() != 0 {
        ahead_line(false);
    } else if give_back() || free_ranges() {
        tracing::info!("heaps of {} MiB, the last 5 s{}", HEAP >> 20, give_back_part(false));
    }
}

fn ahead_line(exit: bool) {
    let w = usize::from(exit);
    let get = |a: &AtomicU64| if exit { a.load(Ordering::Relaxed) } else { a.swap(0, Ordering::Relaxed) };
    const NAMES: [&str; 4] = ["card", "upload", "read-back", "shared"];
    let kinds = [Kind::Card, Kind::Upload, Kind::ReadBack, Kind::Shared];
    // Free bytes in each kind's heaps (held idle) and the heaps held, now.
    let (idle_now, held_now): ([u64; 4], [u64; 4]) = {
        let pools = pools();
        (
            std::array::from_fn(|k| pools[k].heaps.iter().flatten().map(|h| h.free_bytes).sum()),
            std::array::from_fn(|k| pools[k].heaps.iter().flatten().count() as u64),
        )
    };
    for (k, i) in idle_now.iter().enumerate() {
        IDLE_MAX[k].fetch_max(*i, Ordering::Relaxed);
    }
    let mut parts = Vec::new();
    for (k, name) in NAMES.iter().enumerate() {
        let c: [u64; A_N] = std::array::from_fn(|i| get(&AHEAD_COUNTS[w][k][i]));
        if c.iter().all(|&x| x == 0) {
            continue;
        }
        let ms = |ns: u64| ns as f64 / 1e6;
        parts.push(format!(
            "{name}: on demand on frame threads {} ({:.1} ms), title threads {} ({:.1} ms), layer threads {} ({:.1} ms); \
             made ahead {} ({:.1} ms), refused by the card target {}, asked ahead {}, released again while empty within {FIGHT_S} s (then held {HOLD_S} s) {}, asks skipped while held {}; takes that waited for another making of the kind {} ({:.1} ms; gave up after 1 s and made their own {}); use rate now {:.0} MB/s (peak {:.0}), line {} MB, spares kept {}; heaps held now {} (high-water {}, after warm {}), \
             idle in them now {:.0} MB (most {:.0} MB); made after warm {} (aim 0 for upload), frames a make overlapped {}, \
             makes over 2+ frames {}",
            c[A_FRAME],
            ms(c[A_FRAME + 1]),
            c[A_TITLE],
            ms(c[A_TITLE + 1]),
            c[A_LAYER],
            ms(c[A_LAYER + 1]),
            c[A_AHEAD],
            ms(c[A_AHEAD + 1]),
            c[A_REFUSED],
            c[A_WANTED],
            c[A_FOUGHT],
            c[A_HELD],
            c[A_JOINED],
            ms(c[A_JOINED + 1]),
            c[A_JOIN_GAVE_UP],
            RATE[k].load(Ordering::Relaxed) as f64 / 1048576.0,
            RATE_PEAK[k].load(Ordering::Relaxed) as f64 / 1048576.0,
            line(kinds[k]) >> 20,
            keep_now(k),
            held_now[k],
            HELD_MAX[k].load(Ordering::Relaxed),
            HELD_MAX_PLAY[k].load(Ordering::Relaxed),
            idle_now[k] as f64 / 1048576.0,
            IDLE_MAX[k].load(Ordering::Relaxed) as f64 / 1048576.0,
            get(&PLAY[w][k][0]),
            get(&PLAY[w][k][1]),
            get(&PLAY[w][k][2]),
        ));
    }
    let longest = get(&AHEAD_LONGEST[w]);
    tracing::info!(
        "heap ahead (LARP_HEAP_AHEAD={}) {}: heaps of {} MiB {}; longest on demand {:.3} ms; upload heaps stocked at start {} ({:.1} ms), kept while held is at most {} MB{}",
        if ahead_mode() == 2 { "1" } else { "report" },
        if exit { "at exit, the whole run" } else { "the last 5 s" },
        HEAP >> 20,
        if parts.is_empty() { "none made".to_string() } else { parts.join("; ") },
        longest as f64 / 1e6,
        PRESTOCK.load(Ordering::Relaxed),
        PRESTOCK_NS.load(Ordering::Relaxed) as f64 / 1e6,
        upload_bound() >> 20,
        give_back_part(exit)
    );
}

// ------------------------------------------------------------ give back

// `LARP_HEAPS_GIVE_BACK=0|1` (1, on, by default since 1.3; module comment,
// "Given back near the card's budget"). The parlour logs (larp-dilih 1.3):
// a 3070 at 106% of its budget refused 390 asks ahead and then made 3 card
// heaps on frame threads (to 112%, paging at 3 fps) while 461 MB stood free
// in its heaps; a 5080 held 1,022 MB free in them after an interior's burst.

/// While the card kind made a heap within this long, it keeps one empty heap
/// near the budget (not none).
const GRACE_MS: u64 = 10_000;

/// `LARP_HEAPS_GIVE_BACK` (on unless `0`), read once.
fn give_back() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("LARP_HEAPS_GIVE_BACK").is_ok_and(|v| v.trim() == "0");
        tracing::info!(
            "LARP_HEAPS_GIVE_BACK={}: {}",
            u8::from(on),
            if on {
                format!(
                    "near the card's budget ({}% of it, or past the target) the {} MiB card heaps of placed buffers \
                     (geometry, ray tracing) keep no empty heap (one while one was made in the last {} s), none is made \
                     ahead, and the empty ones are released off the frame; pieces are cut from the fullest heap's \
                     shortest free piece that fits",
                    crate::cardmem::NEAR_PCT,
                    HEAP >> 20,
                    GRACE_MS / 1000
                )
            } else {
                "empty card heaps are kept and made ahead as in 1.3 before it".to_owned()
            }
        );
        on
    })
}

/// Empty heaps a kind keeps: `old` (its rule before, [`spares`] or one),
/// or near the card's budget for the card kind with give-back on, none, one
/// while it `grew` within [`GRACE_MS`].
fn keep_spares(old: usize, on: bool, pressed: bool, grew: bool) -> usize {
    if on && pressed { usize::from(grew).min(old) } else { old }
}

/// [`keep_spares`] of `kind` now.
fn keep_now(kind: usize) -> usize {
    let old = if ahead_mode() == 2 { spares(kind) } else { 1 };
    let on = give_back() && kind == Kind::Card as usize;
    if !on {
        return old;
    }
    keep_spares(old, on, crate::cardmem::pressed(), grew_within(kind, GRACE_MS))
}

/// Whether a heap of `kind` was made in the last `ms`.
fn grew_within(kind: usize, ms: u64) -> bool {
    let last = GREW.lock().unwrap_or_else(|e| e.into_inner())[kind][1];
    last != 0 && ms_now().saturating_sub(last) < ms
}

/// Whether the worker makes no card heap ahead: near the budget, with
/// give-back on.
fn ahead_refused_near_budget(card: bool, on: bool, pressed: bool) -> bool {
    card && on && pressed
}

/// Of a kind's heaps (number, whether empty), the numbers of the empty ones
/// past the first `keep` empty ones: those to release.
fn sweep_pick(heaps: impl Iterator<Item = (usize, bool)>, keep: usize) -> Vec<usize> {
    heaps.filter(|&(_, empty)| empty).map(|(i, _)| i).skip(keep).collect()
}

/// Releases `kind`'s empty heaps past `keep` ([`sweep_pick`]), outside the
/// lock; how many. An empty heap holds no piece, and a piece goes back only
/// once no submission may use it (module comment), so none is in use.
fn sweep(kind: Kind, keep: usize) -> u64 {
    let gone: Vec<Heap> = {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        let heaps = pool.heaps.iter().enumerate().filter_map(|(i, h)| h.as_ref().map(|h| (i, h.empty())));
        let numbers = sweep_pick(heaps, keep);
        numbers.into_iter().filter_map(|i| pool.heaps[i].take()).collect()
    };
    let n = gone.len() as u64;
    let mut bytes = 0;
    for h in gone {
        crate::hostmem::heap_of_pieces_gone(kind.place(), h.size);
        COUNT[3].fetch_add(1, Ordering::Relaxed);
        bytes += h.size;
        drop(h);
    }
    if n > 0 {
        gb_add(GB_GIVEN, n);
        gb_add(GB_GIVEN_BYTES, bytes);
        LAST_SWEPT_BYTES.store(bytes, Ordering::Relaxed);
    }
    n
}

/// The memory watch's trim (`crate::memwatch`): the card kind's empty heaps
/// released at once as near the budget; how many (0 with give-back off).
pub(crate) fn trim_for_watch() -> u64 {
    // `LARP_HEAPS_FREE_RANGES=1`: every empty card heap, and the idle chunks short-held for the
    // next [`FR_FLUSH_MS`] (their pieces come back once the submission that unmaps them ends; the
    // worker's sweep then releases what empties).
    if free_ranges() {
        FR_FLUSH_UNTIL.store(ms_now() + FR_FLUSH_MS, Ordering::Relaxed);
        FR_TIGHT.store(true, Ordering::Relaxed);
        let n = sweep(Kind::Card, 0);
        fr_add(FR_RELEASED, n);
        if n > 0 {
            fr_add(FR_RELEASED_BYTES, last_swept_bytes());
        }
        fr_add(FR_TRIMS, 1);
        return n;
    }
    if !give_back() {
        return 0;
    }
    let k = Kind::Card as usize;
    let old = if ahead_mode() == 2 { spares(k) } else { 1 };
    sweep(Kind::Card, keep_spares(old, true, true, grew_within(k, GRACE_MS)))
}

/// The title's frame reset for a new upscaler mode (`crate::cardmem::title_reset`): every empty card heap released
/// now; how many.
pub(crate) fn release_empty_card_heaps() -> u64 {
    sweep(Kind::Card, 0)
}

/// Card heaps released by give-back since the start, for the memory watch.
pub(crate) fn given_back() -> u64 {
    GB_COUNTS[1][GB_GIVEN].load(Ordering::Relaxed)
}

/// Their bytes (heaps of [`HEAP`] and, with `LARP_HEAPS_BUDGET=1`, [`SMALL_HEAP`]).
pub(crate) fn given_back_bytes() -> u64 {
    GB_COUNTS[1][GB_GIVEN_BYTES].load(Ordering::Relaxed)
}

/// The bytes the last sweep released, for the memory watch's trim line.
static LAST_SWEPT_BYTES: AtomicU64 = AtomicU64::new(0);

/// [`LAST_SWEPT_BYTES`], for a sweep that released heaps.
pub(crate) fn last_swept_bytes() -> u64 {
    LAST_SWEPT_BYTES.load(Ordering::Relaxed)
}

/// Give-back counts, window [0] and run [1]: card heaps released by it,
/// card heaps made on demand near the budget, and takes near the budget
/// that found room at the second look.
const GB_GIVEN: usize = 0;
const GB_PAST: usize = 1;
const GB_RETRIED: usize = 2;
const GB_GIVEN_BYTES: usize = 3;
static GB_COUNTS: [[AtomicU64; 4]; 2] = [const { [const { AtomicU64::new(0) }; 4] }; 2];
/// When (ms; `u64::MAX` never) the last heap made near the budget was said.
static PAST_SAID: AtomicU64 = AtomicU64::new(u64::MAX);
/// Said at most once in this long.
const PAST_SAY_MS: u64 = 60_000;

fn gb_add(at: usize, n: u64) {
    for w in &GB_COUNTS {
        w[at].fetch_add(n, Ordering::Relaxed);
    }
}

/// Whether a thing last said at `last` (ms; `u64::MAX` never) is said again
/// at `now`: once per `every`; `last` set to `now` if so.
fn due(last: &AtomicU64, now: u64, every: u64) -> bool {
    let was = last.load(Ordering::Relaxed);
    (was == u64::MAX || now >= was.saturating_add(every))
        && last.compare_exchange(was, now, Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

/// A heap of `kind` made on demand with the card near its budget: no heap
/// had room, and the take cannot fail. Counted (both settings of
/// give-back), said at most once a minute.
fn made_past_budget(kind: Kind) {
    gb_add(GB_PAST, 1);
    if due(&PAST_SAID, ms_now(), PAST_SAY_MS) {
        let (used, budget) = crate::cardmem::pressure_figures();
        let (held, free) = {
            let pools = pools();
            let p = &pools[kind as usize];
            (p.heaps.iter().flatten().count(), p.heaps.iter().flatten().map(|h| h.free_bytes).sum::<u64>())
        };
        tracing::warn!(
            "card memory near its budget: the card's use {} of a budget of {} MB ({}%), and a {} MiB card heap of placed \
             buffers (geometry, ray tracing) was made on demand: no free piece long enough in the {held} held ({} MB \
             free in them); a draw needs it, so it is made; {} made so since the start (said at most once a minute)",
            used >> 20,
            budget >> 20,
            if budget == 0 { 0 } else { used as u128 * 100 / budget as u128 },
            HEAP >> 20,
            free >> 20,
            GB_COUNTS[1][GB_PAST].load(Ordering::Relaxed),
        );
    }
}

/// The give-back part of the 5 s heap line (and at exit, the run's), with
/// the layer's heaps' free space as the memory watch counts it.
fn give_back_part(exit: bool) -> String {
    let c: [u64; 4] = std::array::from_fn(|i| {
        if exit { GB_COUNTS[1][i].load(Ordering::Relaxed) } else { GB_COUNTS[0][i].swap(0, Ordering::Relaxed) }
    });
    let (used, budget) = crate::cardmem::pressure_figures();
    let a = crate::hostmem::now();
    let card = crate::hostmem::Place::Card as usize;
    let ours: u64 = pools()[Kind::Card as usize].heaps.iter().flatten().map(|h| h.free_bytes).sum();
    format!(
        "; give-back (LARP_HEAPS_GIVE_BACK={}): the card near its budget now {} (use {} of {} MB), card heaps kept empty {}; \
         card heaps released empty {} ({} MB), made on demand near the budget {} (room found at the second look {}); \
         free in the layer's heaps {} MB on the card ({} MB in the texture heaps, {} MB in these card heaps), {} MB in the PC's memory",
        u8::from(give_back()),
        if crate::cardmem::pressed() { "yes" } else { "no" },
        used >> 20,
        budget >> 20,
        keep_now(Kind::Card as usize),
        c[GB_GIVEN],
        c[GB_GIVEN_BYTES] >> 20,
        c[GB_PAST],
        c[GB_RETRIED],
        a.free[card] >> 20,
        a.streamed_free >> 20,
        ours >> 20,
        a.free[crate::hostmem::Place::Pc as usize] >> 20,
    ) + &free_ranges_part(exit)
        + &budget_part(exit)
        + &crate::cardmem::over_and_spike_part(exit)
}

// ------------------------------------------------------------ free ranges

// `LARP_HEAPS_FREE_RANGES=0|1` (0, off; 1.4, for cards of 6-12 GB). Give-back
// (above) releases only EMPTY card heaps: the 5080's 1,022 MB and the 3070's
// 461 MB idle after the parlour's burst were free ranges inside heaps that
// still held a piece. A placed piece is never moved (buffers and structures
// are named by their addresses; "mapping a tile into or out of an
// acceleration structure invalidates that tile's contents"), so the free
// ranges are given back by emptying heaps faster, at 95% of the card's
// budget or more (or for [`FR_FLUSH_MS`] after the memory watch's trim):
// - the reserved buffers' idle chunks (`crate::sparse`: geometry 4 MiB,
//   positions 1 MiB, structures 64 KiB), which hold their piece for 2 s
//   with no user, are unmapped after [`FR_IDLE_US`]: their pieces are free
//   ranges no one can read, held only to save a mapping;
// - pieces are still cut from the fullest heap with room, so the emptiest
//   heaps are the ones that drain;
// - every empty card heap is released by the worker within its 100 ms look
//   (no spare, no grace), and by the memory watch's trim at once.
// The 5 s heap line says what it did (`free ranges (LARP_HEAPS_FREE_RANGES=1)`).

/// The share of the card's budget, percent, at which free ranges are given back.
const FR_PCT: u64 = 95;
/// An idle chunk's hold at [`FR_PCT`]: long enough that a structure freed and
/// built again in the next frame or two keeps its mapping.
const FR_IDLE_US: u64 = 250_000;
/// How long after the memory watch's trim the hold stays short, ms.
const FR_FLUSH_MS: u64 = 5_000;

/// `LARP_HEAPS_FREE_RANGES` (off unless `1`), read once.
fn free_ranges() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::memguard::switch("LARP_HEAPS_FREE_RANGES");
        if on {
            tracing::info!(
                "LARP_HEAPS_FREE_RANGES=1: at {FR_PCT}% of the card's budget or more (and {} s after the memory watch's \
                 trim) idle chunks of the reserved buffers (geometry, ray tracing) are unmapped after {} ms instead of \
                 2 s, so their free pieces empty the card heaps, and every empty card heap is released within 100 ms",
                FR_FLUSH_MS / 1000,
                FR_IDLE_US / 1000,
            );
        }
        on
    })
}

/// Whether `used` of `budget` is at [`FR_PCT`] or more (false with no budget).
fn ranges_tight(used: u64, budget: u64) -> bool {
    budget > 0 && u128::from(used) * 100 >= u128::from(budget) * u128::from(FR_PCT)
}

/// Whether the worker found the card tight at its last look.
static FR_TIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Until when (ms) the memory watch's trim keeps the hold short.
static FR_FLUSH_UNTIL: AtomicU64 = AtomicU64::new(0);

/// How long a reserved buffer's idle chunk keeps its piece (`crate::sparse`
/// `send`): `normal`, or [`FR_IDLE_US`] while the card is tight with the switch
/// (or for [`BUD_FLUSH_MS`] after `LARP_HEAPS_BUDGET`'s trim).
pub(crate) fn idle_hold_us(normal: u64) -> u64 {
    let tight = free_ranges() && FR_TIGHT.load(Ordering::Relaxed);
    idle_hold(normal, tight || BUD_FLUSH_UNTIL.load(Ordering::Relaxed) > ms_now() || crate::cardmem::settling())
}

fn idle_hold(normal: u64, tight: bool) -> u64 {
    if tight { normal.min(FR_IDLE_US) } else { normal }
}

/// `crate::sparse` unmapped an idle chunk of `bytes` before its normal hold.
pub(crate) fn unmapped_early(bytes: u64) {
    fr_add(FR_EARLY, 1);
    fr_add(FR_EARLY_BYTES, bytes);
}

/// Free-ranges counts, window [0] and run [1]: idle chunks unmapped early
/// and their bytes, card heaps released, the memory watch's trims.
const FR_EARLY: usize = 0;
const FR_EARLY_BYTES: usize = 1;
const FR_RELEASED: usize = 2;
const FR_TRIMS: usize = 3;
const FR_RELEASED_BYTES: usize = 4;
static FR_COUNTS: [[AtomicU64; 5]; 2] = [const { [const { AtomicU64::new(0) }; 5] }; 2];

fn fr_add(at: usize, n: u64) {
    for w in &FR_COUNTS {
        w[at].fetch_add(n, Ordering::Relaxed);
    }
}

/// Of a kind's heaps (free bytes and size each), the partly used ones: how
/// many, their free bytes, and the longest free piece in any of them.
fn partly_used<'a>(heaps: impl Iterator<Item = (u64, u64, &'a BTreeMap<u64, u64>)>) -> (u64, u64, u64) {
    heaps.filter(|&(free, size, _)| free > 0 && free < size).fold((0, 0, 0), |(n, f, most), (free, _, pieces)| {
        (n + 1, f + free, most.max(pieces.values().copied().max().unwrap_or(0)))
    })
}

/// The free-ranges part of the 5 s heap line (empty with the switch off).
fn free_ranges_part(exit: bool) -> String {
    if !free_ranges() {
        return String::new();
    }
    let c: [u64; 5] = std::array::from_fn(|i| {
        if exit { FR_COUNTS[1][i].load(Ordering::Relaxed) } else { FR_COUNTS[0][i].swap(0, Ordering::Relaxed) }
    });
    let (n, free, most) = {
        let pools = pools();
        partly_used(pools[Kind::Card as usize].heaps.iter().flatten().map(|h| (h.free_bytes, h.size, &h.free)))
    };
    let (used, budget) = crate::cardmem::pressure_figures();
    format!(
        "; free ranges (LARP_HEAPS_FREE_RANGES=1): at {FR_PCT}% now {} (use {} of {} MB); idle chunks unmapped early {} \
         ({} MB back to the heaps); card heaps released {} ({} MB given back); memory watch trims {}; free inside partly \
         used card heaps {} MB in {n} heaps (longest free piece {} MB)",
        if FR_TIGHT.load(Ordering::Relaxed) { "yes" } else { "no" },
        used >> 20,
        budget >> 20,
        c[FR_EARLY],
        c[FR_EARLY_BYTES] >> 20,
        c[FR_RELEASED],
        c[FR_RELEASED_BYTES] >> 20,
        c[FR_TRIMS],
        free >> 20,
        most >> 20,
    )
}

// ------------------------------------------------------------ budget-aware heaps

// `LARP_HEAPS_BUDGET=0|1` (0, off; 1.4, for cards of 6-12 GB). Only the heaps
// made ahead asked the card's target (`crate::cardmem::may_grow`); a take
// short of room made a whole 128 MiB heap on demand whatever the use: the
// parlour's 3070 refused 390 asks ahead at 106% of its budget and then made 3
// card heaps on frame threads (70.8 ms of stalls, +403 MB, to 112% and 3 fps),
// and heaps were made on demand over the budget twice before that. With `1`,
// a card take short of room that would take the use past the target goes, in
// order, with no wait:
// 1. one more look at the heaps' free space (pieces come back from other
//    threads and the retire while this one looked);
// 2. a trim asked, off this thread: the reserved buffers' idle chunks
//    short-held for [`BUD_FLUSH_MS`] (their pieces come back after the next
//    submission), and the kept textures asked for a heap's bytes of room at
//    the next frame's trim (`crate::cardmem::ask_room`, the cache class first);
// 3. a heap of [`SMALL_HEAP`] in place of 128 MiB: every piece fits one
//    ([`MOST`]), and what the burst does not fill costs a quarter. A draw
//    still never fails for want of a heap.
// The 5 s heap line says what it did (`budget (LARP_HEAPS_BUDGET=1)`).

/// The card heap made past the target with `LARP_HEAPS_BUDGET=1`: the
/// largest piece, so any take fits one.
const SMALL_HEAP: u64 = MOST;
/// How long the idle chunks stay short-held after a trim asked by a take, ms.
const BUD_FLUSH_MS: u64 = 2_000;

/// `LARP_HEAPS_BUDGET` (off unless `1`), read once.
fn heaps_budget() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::memguard::switch("LARP_HEAPS_BUDGET");
        if on {
            tracing::info!(
                "LARP_HEAPS_BUDGET=1: a card heap of placed buffers (geometry, ray tracing) made on demand past the card's \
                 target looks at the heaps' free space again, asks a trim (idle chunks given back, kept textures for \
                 the room) and is made {} MiB instead of {} MiB",
                SMALL_HEAP >> 20,
                HEAP >> 20
            );
        }
        on
    })
}

/// What a take short of room does with `LARP_HEAPS_BUDGET=1` ([`heaps_budget`]):
/// the size of the heap to make ([`HEAP`] while the card's use stays under its
/// target with it), or the piece a second look found.
fn budget_size(kind: Kind, len: u64) -> Result<u64, (ID3D12Heap, usize, u64)> {
    // By the last look's figures: no lock, no call into the system.
    if !crate::cardmem::past_target_with(HEAP) {
        return Ok(HEAP);
    }
    bud_add(BUD_OVER, 1);
    if let Cut::Got(got) = cut(kind, len) {
        bud_add(BUD_REUSED, 1);
        return Err(got);
    }
    BUD_FLUSH_UNTIL.store(ms_now() + BUD_FLUSH_MS, Ordering::Relaxed);
    crate::cardmem::ask_room(HEAP);
    bud_add(BUD_TRIMS, 1);
    let size = budget_heap_size(len);
    bud_add(BUD_SMALL, 1);
    bud_add(BUD_SMALL_BYTES, size);
    bud_add(BUD_SAVED_BYTES, HEAP - size);
    Ok(size)
}

/// The heap made past the target for a piece of `len`: [`SMALL_HEAP`] (every
/// piece is at most [`MOST`]), or [`HEAP`] for a longer one.
fn budget_heap_size(len: u64) -> u64 {
    if len <= SMALL_HEAP { SMALL_HEAP } else { HEAP }
}

/// Until when (ms) a take's trim keeps the idle chunks short-held.
static BUD_FLUSH_UNTIL: AtomicU64 = AtomicU64::new(0);

/// Budget counts, window [0] and run [1]: card takes short of room past the
/// target, of them served by the second look, trims asked, small heaps made
/// and their bytes, and the bytes not made (128 MiB less the small heap's).
const BUD_OVER: usize = 0;
const BUD_REUSED: usize = 1;
const BUD_TRIMS: usize = 2;
const BUD_SMALL: usize = 3;
const BUD_SMALL_BYTES: usize = 4;
const BUD_SAVED_BYTES: usize = 5;
static BUD_COUNTS: [[AtomicU64; 6]; 2] = [const { [const { AtomicU64::new(0) }; 6] }; 2];

fn bud_add(at: usize, n: u64) {
    for w in &BUD_COUNTS {
        w[at].fetch_add(n, Ordering::Relaxed);
    }
}

/// The budget part of the 5 s heap line (empty with the switch off).
fn budget_part(exit: bool) -> String {
    if !heaps_budget() {
        return String::new();
    }
    let c: [u64; 6] = std::array::from_fn(|i| {
        if exit { BUD_COUNTS[1][i].load(Ordering::Relaxed) } else { BUD_COUNTS[0][i].swap(0, Ordering::Relaxed) }
    });
    let small_now = pools()[Kind::Card as usize].heaps.iter().flatten().filter(|h| h.size == SMALL_HEAP).count();
    format!(
        "; budget (LARP_HEAPS_BUDGET=1): card takes short of room past the target {} (room found at the second look {}); \
         trims asked {}; small heaps made {} ({} MB, {} MB not made against {} MiB heaps); small card heaps held now {}",
        c[BUD_OVER],
        c[BUD_REUSED],
        c[BUD_TRIMS],
        c[BUD_SMALL],
        c[BUD_SMALL_BYTES] >> 20,
        c[BUD_SAVED_BYTES] >> 20,
        HEAP >> 20,
        small_now,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    /// A heap's free pieces from (offset, length) in MB.
    fn free(pieces: &[(u64, u64)]) -> (u64, BTreeMap<u64, u64>) {
        let map: BTreeMap<u64, u64> = pieces.iter().map(|&(at, n)| (at * MB, n * MB)).collect();
        (map.values().sum(), map)
    }

    #[test]
    fn spares_near_the_budget_and_not() {
        // Not near the budget, or give-back off: the old rule (one, or two for a kind that grew twice).
        for old in [1, 2] {
            assert_eq!(keep_spares(old, true, false, false), old);
            assert_eq!(keep_spares(old, true, false, true), old);
            assert_eq!(keep_spares(old, false, true, false), old, "LARP_HEAPS_GIVE_BACK=0");
            assert_eq!(keep_spares(old, false, true, true), old, "LARP_HEAPS_GIVE_BACK=0");
        }
        // Near it: none; one while the kind made a heap in the last GRACE_MS.
        assert_eq!(keep_spares(2, true, true, false), 0);
        assert_eq!(keep_spares(1, true, true, false), 0);
        assert_eq!(keep_spares(2, true, true, true), 1);
        assert_eq!(keep_spares(1, true, true, true), 1);
    }

    #[test]
    fn a_piece_is_cut_from_the_fullest_heap_with_room_best_fit_in_it() {
        // Heap 0: 100 MB free (one piece); heap 1: 20 MB free in 4 + 8 + 8 MB; heap 2: 6 MB free (one piece of 6).
        let h0 = free(&[(28, 100)]);
        let h1 = free(&[(0, 4), (40, 8), (90, 8)]);
        let h2 = free(&[(10, 6)]);
        let heaps = || [(0, h0.0, &h0.1), (1, h1.0, &h1.1), (2, h2.0, &h2.1)].into_iter();
        // 4 MB: heap 2 is the fullest with room; its 6 MB piece.
        assert_eq!(pick(heaps(), 4 * MB, true), Some((2, 10 * MB, 6 * MB)));
        // 7 MB: heap 2 has no piece that long; heap 1 next fullest, best fit an 8 MB piece (the first of equals).
        assert_eq!(pick(heaps(), 7 * MB, true), Some((1, 40 * MB, 8 * MB)));
        // 3 MB from heap 1 alone: best fit is the 4 MB piece; first fit is that too (offset 0).
        let one = || [(1, h1.0, &h1.1)].into_iter();
        assert_eq!(pick(one(), 3 * MB, true), Some((1, 0, 4 * MB)));
        // 3 MB where the first piece is the longer: best fit takes the shorter, first fit the first.
        let h3 = free(&[(0, 16), (50, 4)]);
        let three = || [(3, h3.0, &h3.1)].into_iter();
        assert_eq!(pick(three(), 3 * MB, true), Some((3, 50 * MB, 4 * MB)));
        assert_eq!(pick(three(), 3 * MB, false), Some((3, 0, 16 * MB)), "LARP_HEAPS_GIVE_BACK=0: first fit");
        // 32 MB: only heap 0.
        assert_eq!(pick(heaps(), 32 * MB, true), Some((0, 28 * MB, 100 * MB)));
        // Longer than any free piece: none.
        assert_eq!(pick(heaps(), 101 * MB, true), None);
        // Equal free bytes: the lower number.
        let a = free(&[(0, 10)]);
        let b = free(&[(0, 10)]);
        assert_eq!(pick([(5, a.0, &a.1), (2, b.0, &b.1)].into_iter(), MB, true), Some((2, 0, 10 * MB)));
    }

    #[test]
    fn the_sweep_releases_only_empty_heaps_past_the_spares() {
        // Heaps 0 to 5: 0, 1, 3 and 4 empty; 2 and 5 hold pieces.
        let heaps = || [(0, true), (1, true), (2, false), (3, true), (4, true), (5, false)].into_iter();
        assert_eq!(sweep_pick(heaps(), 0), [0, 1, 3, 4]);
        assert_eq!(sweep_pick(heaps(), 1), [1, 3, 4]);
        assert_eq!(sweep_pick(heaps(), 2), [3, 4]);
        assert_eq!(sweep_pick(heaps(), 4), Vec::<usize>::new());
        assert_eq!(sweep_pick(heaps(), 9), Vec::<usize>::new());
        // Partly used heaps are never picked, whatever their free space.
        assert!(sweep_pick([(0, false), (1, false)].into_iter(), 0).is_empty());
    }

    #[test]
    fn no_card_heap_is_made_ahead_near_the_budget() {
        assert!(ahead_refused_near_budget(true, true, true));
        // Not near it, give-back off, or another kind: as before (the card target's own check follows).
        assert!(!ahead_refused_near_budget(true, true, false));
        assert!(!ahead_refused_near_budget(true, false, true));
        assert!(!ahead_refused_near_budget(false, true, true));
        // Near the budget no kind is short of room ahead either: no empty heap is wanted.
        assert_eq!(keep_spares(2, true, true, false), 0);
    }

    #[test]
    fn free_ranges_are_given_back_from_95_percent() {
        assert!(!ranges_tight(9_499, 10_000));
        assert!(ranges_tight(9_500, 10_000));
        assert!(ranges_tight(11_000, 10_000), "over the budget");
        assert!(!ranges_tight(5_000, 0), "no budget reported");
        // The 3070 of the parlour log: 7,735 of 7,250 MB.
        assert!(ranges_tight(7_735 * MB, 7_250 * MB));
        // The idle hold: short only while tight, never longer than the normal one.
        assert_eq!(idle_hold(2_000_000, false), 2_000_000);
        assert_eq!(idle_hold(2_000_000, true), FR_IDLE_US);
        assert_eq!(idle_hold(100_000, true), 100_000);
    }

    #[test]
    fn partly_used_heaps_are_counted_with_their_free_space() {
        let full = free(&[]);
        let empty = free(&[(0, 128)]);
        let a = free(&[(0, 4), (40, 30)]);
        let b = free(&[(10, 6)]);
        let heaps = [(full.0, HEAP, &full.1), (empty.0, HEAP, &empty.1), (a.0, HEAP, &a.1), (b.0, HEAP, &b.1)];
        assert_eq!(partly_used(heaps.into_iter()), (2, 40 * MB, 30 * MB), "the empty and the full heap are not counted");
        assert_eq!(partly_used(std::iter::empty()), (0, 0, 0));
    }

    #[test]
    fn a_heap_made_past_the_target_is_small_and_still_fits_every_piece() {
        assert_eq!(budget_heap_size(STEP), SMALL_HEAP);
        assert_eq!(budget_heap_size(MOST), SMALL_HEAP, "the largest piece cut from a heap fits a small one");
        assert_eq!(budget_heap_size(MOST + STEP), HEAP);
        assert_eq!(SMALL_HEAP * 4, HEAP, "a quarter of a heap");
        // A small heap all free is empty; counted as partly used it is not.
        let small = free(&[(0, 32)]);
        assert_eq!(small.0, SMALL_HEAP);
        assert_eq!(partly_used([(small.0, SMALL_HEAP, &small.1)].into_iter()), (0, 0, 0));
        let half = free(&[(16, 16)]);
        assert_eq!(partly_used([(half.0, SMALL_HEAP, &half.1)].into_iter()), (1, 16 * MB, 16 * MB));
    }

    #[test]
    fn a_heap_made_near_the_budget_is_counted_and_said_once_a_minute() {
        let before = GB_COUNTS[1][GB_PAST].load(Ordering::Relaxed);
        made_past_budget(Kind::Card);
        made_past_budget(Kind::Card);
        assert_eq!(GB_COUNTS[1][GB_PAST].load(Ordering::Relaxed), before + 2);
        // The warning's pace: once, then not again within a minute.
        let last = AtomicU64::new(u64::MAX);
        assert!(due(&last, 0, PAST_SAY_MS), "the first is said, even at 0 ms");
        assert!(!due(&last, 30_000, PAST_SAY_MS));
        assert!(!due(&last, 59_999, PAST_SAY_MS));
        assert!(due(&last, 60_000, PAST_SAY_MS));
        assert!(!due(&last, 61_000, PAST_SAY_MS));
        assert!(due(&last, 120_000, PAST_SAY_MS));
    }
}
