//! The console's DirectStorage (`XCRDAPI.dll`): a factory that opens files
//! and creates request queues and status arrays the title polls. Its
//! interfaces have grown since 2020 (new interface ids, new slots); the
//! slots here are the ones the title calls, read from its call
//! sites. Slots nobody has needed yet log their offset.
//!
//! Submitted requests of every queue run on one pool of workers, as the
//! console's hardware runs them: in parallel, started in queue order,
//! queues served by weighted round robin over their priorities (about 10x
//! per level, counted in bytes), with at most the staging buffer's worth of
//! compressed source in flight. Each request reads its source (a file or
//! memory), inflates zlib data and/or unpacks BCPack data, and writes the
//! destination, an address (a request whose destination is physical pages
//! fails, [`execute`]). Completion is what stays
//! in order: a status entry is written once every request enqueued before
//! it on its queue has finished, with the first failure (in queue order)
//! since the previous status entry, or success.
//!
//! A BCPack request from a file is served from the decoded-result store
//! when it holds the same request's bytes, and its decoded bytes are kept
//! there when not ([`store`]); a plain zlib request inflated lately is
//! copied from a working set in memory ([`inflate_cache`]); every other
//! request is decoded.
//! Diagnostics builds count the requests and their time ([`stats`]).
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::{CStr, c_char, c_void};
use std::os::windows::fs::FileExt;
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

use larp_formats::bcpack::{self, Tables};
use larp_gpu::mips::Destination;

mod destinations;
mod inflate; // LARP_INFLATE=fast: zlib streams by libdeflate
mod inflate_cache; // LARP_INFLATE_CACHE_MB: recent plain zlib results reused
mod readers; // LARP_DSTORAGE_READERS: a read handle per worker
mod reads; // LARP_DSTORAGE_FILE_READS: archive reads at once
mod same; // LARP_DSTORAGE_SAME: a repeat into a destination that holds it completes at once
mod stats;
mod store;

use stats::{Phase, Served, Stamp};

use super::xasync::{E_INVALIDARG, E_NOTIMPL, E_PENDING};
use super::xgameruntime::{Guid, HRESULT, Methods, Object, S_OK, add_ref, missing, put};
use crate::{HleModule, hle_export};

/// The factory interface the title asks for.
const FACTORY: Guid = Guid::new(
    0x6295_9d11,
    0xd45f,
    0x4884,
    [0xa0, 0xa3, 0xf7, 0x86, 0x2e, 0xa2, 0x43, 0xae],
);
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;
/// `HRESULT_FROM_WIN32(ERROR_HANDLE_EOF)`: the source ends early.
const END_OF_FILE: HRESULT = 0x8007_0026_u32 as i32;
/// `HRESULT_FROM_WIN32(ERROR_INVALID_DATA)`: a bad compressed stream.
const INVALID_DATA: HRESULT = 0x8007_000D_u32 as i32;

type Out = *mut *mut c_void;

static FACTORY_OBJECT: Object = Object::new("dstorage factory", &FACTORY_VTABLE);

pub extern "system" fn DStorageGetFactory(iid: *const Guid, out: Out) -> HRESULT {
    // SAFETY: the title passes a GUID (null tolerated).
    match unsafe { iid.as_ref() } {
        Some(&iid) if iid == FACTORY => {
            put(out, std::ptr::from_ref(&FACTORY_OBJECT).cast_mut().cast())
        }
        iid => {
            tracing::warn!(iid = ?iid.map(Guid::to_string), "DStorageGetFactory: unknown interface");
            E_NOINTERFACE
        }
    }
}

/// One of our objects with state: the runtime's object header (method
/// table first), a reference count, then `T`.
#[repr(C)]
struct Instance<T> {
    base: Object,
    refs: AtomicU32,
    state: T,
}

impl<T> Instance<T> {
    fn create(base: Object, state: T) -> *mut c_void {
        Box::into_raw(Box::new(Instance {
            base,
            refs: AtomicU32::new(1),
            state,
        }))
        .cast()
    }
}

extern "system" fn add_ref_instance<T>(this: *const Instance<T>) -> u32 {
    // SAFETY: an instance we created and the title still holds.
    unsafe { &*this }.refs.fetch_add(1, Ordering::Relaxed) + 1
}

extern "system" fn release<T>(this: *mut Instance<T>) -> u32 {
    // SAFETY: as above.
    let left = unsafe { &*this }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: the last reference; created by `Instance::create`.
        drop(unsafe { Box::from_raw(this) });
    }
    left
}

fn iid_text(iid: *const Guid) -> String {
    // SAFETY: the title passes a GUID (null tolerated).
    unsafe { iid.as_ref() }.map_or_else(|| "null".into(), Guid::to_string)
}

/// `HRESULT_FROM_WIN32` of a host error.
fn from_win32(error: &std::io::Error) -> HRESULT {
    error
        .raw_os_error()
        .map_or(E_INVALIDARG, |e| (0x8007_0000 | (e as u32 & 0xffff)) as i32)
}

// The factory.

type Factory = *const Object;

/// Opens `path` for reading; the file object owns the handle.
extern "system" fn open_file(_: Factory, path: *const u16, iid: *const Guid, out: Out) -> HRESULT {
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    if path.is_null() {
        return E_INVALIDARG;
    }
    // Goes through `files`, so paths on our virtual drives work too; flags as given
    // (`LARP_FILES_BUFFERED` is for the title's opens, not these random-read handles).
    let handle = super::files::open_w_as_given(
        path,
        GENERIC_READ,
        FILE_SHARE_READ,
        std::ptr::null(),
        OPEN_EXISTING,
        0,
        std::ptr::null_mut(),
    );
    // SAFETY: the title passes a NUL-terminated path.
    let name = unsafe {
        let len = (0..).take_while(|&i| *path.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(path, len))
    };
    if handle as isize == -1 {
        let error = std::io::Error::last_os_error();
        tracing::warn!(path = name, %error, "dstorage: opening a file failed");
        return from_win32(&error);
    }
    tracing::debug!(path = name, iid = iid_text(iid), "dstorage: file opened");
    // SAFETY: a handle we just opened and nobody else owns.
    let file = unsafe { std::fs::File::from_raw_handle(handle) };
    let id = store::FileId::of(&name, &file);
    let readers = readers::Readers::of(&file);
    let file = Instance::create(Object::new("dstorage file", &FILE_VTABLE), File { generation: File::next_generation(), file, readers, id });
    put(out, file)
}

/// `(capacity, name, iid, out)`.
extern "system" fn create_status_array(
    _: Factory,
    capacity: u32,
    name: *const c_char,
    iid: *const Guid,
    out: Out,
) -> HRESULT {
    tracing::debug!(
        capacity,
        name = text(name),
        iid = iid_text(iid),
        "dstorage: status array"
    );
    let entries = (0..capacity).map(|_| AtomicI32::new(S_OK)).collect();
    let array = Instance::create(
        Object::new("dstorage status array", &STATUS_VTABLE),
        StatusArray { entries },
    );
    put(out, array)
}

/// The queue's description: as in 2020 (source type, capacity, priority,
/// name), plus a field the title sets to 1.
#[repr(C)]
struct QueueDesc {
    source_type: u64,
    capacity: u16,
    priority: i8,
    name: *const c_char,
    unknown: u64,
}

extern "system" fn create_queue(
    _: Factory,
    desc: *const QueueDesc,
    iid: *const Guid,
    out: Out,
) -> HRESULT {
    // SAFETY: the title passes its description (null tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let name = text(desc.name);
    tracing::debug!(
        source = desc.source_type,
        capacity = desc.capacity,
        priority = desc.priority,
        name,
        unknown = desc.unknown,
        iid = iid_text(iid),
        "dstorage: queue"
    );
    let Some(scheduler) = scheduler() else {
        return E_OUTOFMEMORY;
    };
    let mut lanes = scheduler.lock();
    let id = lanes.next_id;
    lanes.next_id += 1;
    let lane = Lane::new(desc.priority, desc.capacity);
    lanes.lanes.insert(id, lane);
    drop(lanes);
    put(
        out,
        Instance::create(Object::new("dstorage queue", &QUEUE_VTABLE), Queue { id }),
    )
}

fn staging_override() -> Option<u64> {
    static BYTES: OnceLock<Option<u64>> = OnceLock::new();
    *BYTES.get_or_init(|| {
        std::env::var("LARP_DSTORAGE_STAGING_MB")
            .or_else(|_| std::env::var("DARNER_DSTORAGE_STAGING_MB"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|mb| mb.clamp(16, 512) << 20)
    })
}

/// The title asks for 32 MiB and stops if this fails.
extern "system" fn set_staging_buffer_size(_: Factory, size: u32) -> HRESULT {
    let effective = staging_override().unwrap_or_else(|| u64::from(size));
    tracing::debug!(requested = size, effective, "dstorage: staging buffer size");
    if let Some(scheduler) = scheduler() {
        scheduler.lock().staging = effective;
    }
    S_OK
}

fn text(name: *const c_char) -> String {
    if name.is_null() {
        return String::new();
    }
    // SAFETY: a NUL-terminated name from the title.
    unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned()
}

static FACTORY_VTABLE: Methods<16> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),            // 0x18 (2020: queue creation)
    open_file as *const (),               // 0x20
    create_status_array as *const (),     // 0x28
    missing::<6> as *const (),            // 0x30 (2020: CPU affinity)
    missing::<7> as *const (),            // 0x38 (2020: debug flags)
    set_staging_buffer_size as *const (), // 0x40
    missing::<9> as *const (),
    create_queue as *const (), // 0x50
    missing::<11> as *const (),
    missing::<12> as *const (),
    missing::<13> as *const (),
    missing::<14> as *const (),
    missing::<15> as *const (),
]);

// Files.

struct File {
    /// This open's number, new at every open (`LARP_INFLATE_CACHE_MB` knows
    /// a file's reads by it: the same path opened again is another file).
    generation: u64,
    file: std::fs::File,
    /// Handles of its own for each worker's read (`LARP_DSTORAGE_READERS`; none unless set).
    readers: readers::Readers,
    /// What the decoded-result store knows it by (`None`: its size and
    /// time could not be read; nothing of it is stored).
    id: Option<store::FileId>,
}

impl File {
    fn next_generation() -> u64 {
        static NEXT_OPEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        NEXT_OPEN.fetch_add(1, Ordering::Relaxed)
    }
}

static FILE_VTABLE: Methods<8> = Methods([
    missing::<0> as *const (),
    add_ref_instance::<File> as *const (),
    release::<File> as *const (),
    missing::<3> as *const (),
    missing::<4> as *const (),
    missing::<5> as *const (),
    missing::<6> as *const (),
    missing::<7> as *const (),
]);

// Status arrays.

struct StatusArray {
    entries: Box<[AtomicI32]>,
}

type Array = *mut Instance<StatusArray>;

/// The result of the requests before entry `index`: pending, the first
/// failure, or success.
extern "system" fn status_result(this: Array, index: u32) -> HRESULT {
    // SAFETY: an array we created and the title still holds.
    let entries = &unsafe { &*this }.state.entries;
    entries
        .get(index as usize)
        .map_or(E_INVALIDARG, |e| e.load(Ordering::Acquire))
}

/// The title polls this (entry 0, a `Sleep(1)` loop) and never
/// reads the result itself.
extern "system" fn is_complete(this: Array, index: u32) -> bool {
    status_result(this, index) != E_PENDING
}

static STATUS_VTABLE: Methods<5> = Methods([
    missing::<0> as *const (),
    add_ref_instance::<StatusArray> as *const (),
    release::<StatusArray> as *const (),
    is_complete as *const (),   // 0x18
    status_result as *const (), // 0x20
]);

// Queues.

/// A queue object: its lane in the scheduler.
struct Queue {
    id: u64,
}

impl Drop for Queue {
    fn drop(&mut self) {
        close_lane(self.id);
    }
}

type QueueRef = *const Instance<Queue>;

/// Every queue's requests, run by a pool of workers.
struct Scheduler {
    lanes: Mutex<Lanes>,
    /// Requests to start, or staging space freed.
    work: Condvar,
    /// A request finished (for full queues and `close`).
    finished: Condvar,
}

/// Priority weights per class (low, normal, high and real-time), as the
/// console's: about 10x per level, counted against request sizes.
const COST: [u64; 3] = [100, 10, 1];
/// The console's default staging buffer.
const STAGING: u64 = 32 << 20;
/// Maximum smaller requests that may bypass a blocked minimum-virtual-time
/// winner before `Lanes::start` pauses bypasses so in-flight staging drains.
const MAX_HOL_BYPASS: usize = 4;

#[derive(Clone, Copy)]
struct BlockedWinner {
    lane: u64,
    seq: u64,
    bypasses: usize,
}

struct Lanes {
    lanes: HashMap<u64, Lane>,
    destinations: destinations::Destinations,
    next_id: u64,
    /// Submission order over all queues.
    next_seq: u64,
    /// Bytes of staging held by running requests, and the limit.
    staged: u64,
    staging: u64,
    /// A start waited for staging space since the last finish.
    starved: bool,
    /// Blocked minimum-virtual-time winner and its bypass count for HoL fairness.
    blocked: Option<BlockedWinner>,
    /// Weighted round robin: each class's virtual time (bytes × cost), and
    /// the time of the last start; within a class, the lane clock of the
    /// last start.
    clock: [u64; 3],
    now: u64,
    lane_now: [u64; 3],
    /// The order reads of one class start in ([`order_oldest`]).
    oldest: bool,
}

/// A queue's requests in the scheduler.
struct Lane {
    class: usize,
    capacity: usize,
    /// Bytes started, for round robin among the lanes of a class.
    clock: u64,
    /// Enqueued, not yet submitted.
    unsubmitted: Vec<Command>,
    /// Submitted, by sequence number: reads not started (with when they
    /// were submitted, and their destination: [`Command::Read`]), status
    /// entries not written, reads running, and failures not yet reported.
    reads: VecDeque<Waiting>,
    statuses: VecDeque<(u64, Status)>,
    /// Reads running, each with its destination range if it names an
    /// address ([`Request::address_destination`]).
    running: BTreeMap<u64, Option<(usize, usize)>>,
    failures: BTreeMap<u64, HRESULT>,
    closed: bool,
}

/// A read submitted and not started: its number, when it was submitted, and
/// its destination ([`Command::Read`]).
type Waiting = (u64, QueuedRequest, Stamp, Option<Destination>);

// SAFETY: requests point into title memory and our own objects, which stay
// valid until the title has seen them complete; status arrays count their
// references atomically.
unsafe impl Send for Lane {}

/// A read a worker runs.
struct Job {
    lane: u64,
    seq: u64,
    request: QueuedRequest,
    /// Its destination ([`Command::Read`]), taken when it has run.
    into: Option<Destination>,
    staging: u64,
    queued: Stamp,
}

// SAFETY: as for `Lane`.
unsafe impl Send for Job {}

#[cfg(windows)]
fn total_ram_gib() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` is initialized to the struct size and Windows fills the buffer.
    (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0).then_some(mem.ullTotalPhys >> 30)
}

#[cfg(not(windows))]
fn total_ram_gib() -> Option<u64> {
    None
}

/// Physical-RAM worker tiers matching `larp_gpu::pipeline::make::memory_cap`.
///
/// Unset `LARP_DSTORAGE_WORKERS` shares system RAM with concurrent host
/// D3D12 pipeline compilation (~400–600 MiB working set per compile worker,
/// capped by the same tiers) and DirectStorage staging (`STAGING` = 32 MiB
/// default, plus per-worker decode allocations and thread stacks). Bounding
/// default decompression workers to `memory_cap(ram_gib)` (4 at <=16 GiB,
/// 6 at <=24 GiB, 12 at <=32 GiB, 16 at <=64 GiB, 24 above, 8 if unknown;
/// `GlobalMemoryStatusEx` rounds `ullTotalPhys >> 30` down, so 16/24/32/64 GiB
/// hosts typically report 15/23/31/63 GiB) prevents thread/allocator pressure
/// on high-core-count, 16–32 GiB PCs (workers at
/// `THREAD_PRIORITY_BELOW_NORMAL` with `LARP_DSTORAGE_PRIORITY=below`). Explicit `LARP_DSTORAGE_WORKERS` /
/// `DARNER_DSTORAGE_WORKERS` stays uncapped by RAM (`clamp(1, 64)`).
fn memory_cap(ram_gib: Option<u64>) -> usize {
    match ram_gib {
        Some(gb) if gb <= 16 => 4,
        Some(gb) if gb <= 24 => 6,
        Some(gb) if gb <= 32 => 12,
        Some(gb) if gb <= 64 => 16,
        Some(_) => 24,
        None => 8,
    }
}

fn dstorage_workers_for(ram_gib: Option<u64>, parallelism: usize) -> usize {
    parallelism.max(1).min(memory_cap(ram_gib))
}

/// The scheduler, with its workers started on first use; `None` if not
/// even one worker could start.
fn scheduler() -> Option<&'static Scheduler> {
    static SCHEDULER: OnceLock<Option<Scheduler>> = OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let scheduler = SCHEDULER
        .get_or_init(|| {
            Some(Scheduler {
                lanes: Mutex::new(Lanes {
                    lanes: HashMap::new(),
                    destinations: Default::default(),
                    next_id: 0,
                    next_seq: 0,
                    staged: 0,
                    staging: staging_override().unwrap_or(STAGING),
                    starved: false,
                    blocked: None,
                    clock: [0; 3],
                    now: 0,
                    lane_now: [0; 3],
                    oldest: order_oldest(),
                }),
                work: Condvar::new(),
                finished: Condvar::new(),
            })
        })
        .as_ref()?;
    STARTED.call_once(|| {
        // `LARP_DSTORAGE_WORKERS` wins; else the pool's size from `cpus` (`LARP_THREADS_AUTO`),
        // capped by installed RAM ([`memory_cap`]).
        let workers = std::env::var("LARP_DSTORAGE_WORKERS")
            .or_else(|_| std::env::var("DARNER_DSTORAGE_WORKERS"))
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .map(|n| n.clamp(1, 64))
            .unwrap_or_else(|| {
                dstorage_workers_for(total_ram_gib(), larp_gpu::cpus::threads(larp_gpu::cpus::Pool::Storage))
            });
        let started = (0..workers)
            .filter(|i| {
                std::thread::Builder::new()
                    .name(format!("dstorage {i}"))
                    .spawn(|| work(scheduler))
                    .is_ok()
            })
            .count();
        tracing::info!(
            workers = started,
            order = if order_oldest() { "oldest" } else { "fair" },
            wake = if wake_one() { "one" } else { "all" },
            priority = if normal_priority() { "normal" } else { "below normal" },
            "dstorage: workers (LARP_DSTORAGE_ORDER, LARP_DSTORAGE_WAKE, LARP_DSTORAGE_PRIORITY)"
        );
        larp_gpu::cpus::bulk_pool("dstorage", started); // `LARP_BULK_CORES`
        #[cfg(feature = "diagnostics")]
        larp_gpu::on_report(stats::report);
    });
    Some(scheduler)
}

impl Scheduler {
    fn lock(&self) -> MutexGuard<'_, Lanes> {
        self.lanes.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Keeps BCPack requests' decoded bytes in `dir` (a folder of the cache)
/// across runs ([`store`]).
pub fn use_cache(dir: std::path::PathBuf) {
    store::open(dir);
}

/// Requests waiting for a worker and running, over every queue.
#[cfg(feature = "diagnostics")]
fn depth_now() -> (usize, usize) {
    let Some(scheduler) = scheduler() else {
        return (0, 0);
    };
    let lanes = scheduler.lock();
    lanes
        .lanes
        .values()
        .fold((0, 0), |(w, r), l| (w + l.reads.len(), r + l.running.len()))
}

/// A two-valued switch, read where it is used: true for `default` (also
/// unset, or neither value: one warning), false for `other`.
fn switch_is(name: &str, default: &str, other: &str) -> bool {
    match std::env::var(name).as_deref().map(str::trim) {
        Ok(v) if v == other => false,
        Ok(v) if v != default => {
            tracing::warn!(
                "dstorage: {name}={v} is neither {default} nor {other}; {default} is used"
            );
            true
        }
        _ => true,
    }
}

/// `LARP_DSTORAGE_ORDER` (read once): in which order the workers start the
/// reads of queues of one priority. `oldest` (the default): the oldest
/// submitted batch first, and in each batch its costliest reads first
/// ([`cost`]). `fair`: the queue that has started the fewest bytes first, as
/// before.
///
/// Why (DropItLikeItsHot d0150b1d7, from ReVIctory f49e421 by zeex64): the
/// title's queues are the slots of one batch ring, and it retires the ring in
/// order (it asks the oldest batch whether it is done and stops at the first
/// that is not), once or twice a frame. A batch done before an older one is
/// not seen until that one is, and the next texture job list waits on the
/// pages of a batch not seen done. Shared fairly between the batches in
/// flight, the workers made every one of them finish late when they were all
/// busy; oldest first finishes each in the ring's order, as soon as it can.
/// The weighted round robin between priorities is kept.
fn order_oldest() -> bool {
    static OLDEST: OnceLock<bool> = OnceLock::new();
    *OLDEST.get_or_init(|| switch_is("LARP_DSTORAGE_ORDER", "oldest", "fair"))
}

/// `LARP_DSTORAGE_WAKE` (read once): how many idle workers a submit wakes.
/// `all` (the default): every worker, as before. `one`: one per read it adds,
/// at most. Back to `all` by default after a run on `one` sat at the loading
/// screen with no texture decoded for 4.5 minutes (N12-124-long20, 1 of 14
/// runs): a lost wake is suspected until shown otherwise.
fn wake_one() -> bool {
    static ONE: OnceLock<bool> = OnceLock::new();
    // Tests run the one-per-read wake: the riskier of the two.
    *ONE.get_or_init(|| cfg!(test) || !switch_is("LARP_DSTORAGE_WAKE", "all", "one"))
}

/// Workers waiting in `work` for something to start (changed under the
/// scheduler's lock; one woken counts until it has the lock again, so this
/// never counts fewer than are waiting).
static IDLE_WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Wakes workers for `reads` reads just added ([`wake_one`]); called with the
/// scheduler's lock held. No wake is lost: a woken worker that finds its read
/// taken waits again, and a busy one looks for the next read before it waits.
fn wake(scheduler: &Scheduler, reads: usize) {
    if !wake_one() {
        scheduler.work.notify_all();
        return;
    }
    for _ in 0..reads.min(IDLE_WORKERS.load(Ordering::Relaxed)) {
        scheduler.work.notify_one();
    }
}

/// What a read is thought to cost a worker, in nanoseconds, for the order of
/// a batch's reads ([`order_oldest`]). larp measures no per-codec rate it
/// could ask here (`LARP_DSTORAGE_STAGES` times the phases, for the log), so
/// these are DropItLikeItsHot's, measured on one thread on the title's own
/// streams: a read about 2 ns a byte (between the host's file cache and the
/// disk) and the decode by bytes out (zlib 860 MB/s; BCPack BC1/BC4 244,
/// BC3/BC5 224, BC6/BC7 about 140). The few multi-megabyte BC7 levels are
/// what keep a batch running longest: started first, the batch's other reads
/// run beside them instead of after. A hit in the decoded-result store
/// ([`store`]) costs far less than this says; it only starts earlier.
fn cost(request: &Request) -> u64 {
    let options = request.options;
    let read = if options & MEMORY_SOURCE != 0 {
        0
    } else {
        2 * u64::from(request.source_size) + 50_000
    };
    // Picoseconds a byte out.
    let per_byte = match ((options & BCPACK) >> 1, options & ZLIB != 0) {
        (0, true) => 1_200,
        (0, false) => 0,
        (bc, zlib) => {
            let bc = match bc {
                1 | 4 => 4_100,
                3 | 5 => 4_500,
                _ => 7_400,
            };
            // The zlib stage inflates the packed stream, smaller than the blocks.
            bc + if zlib { 800 } else { 0 }
        }
    };
    read + u64::from(request.destination_size) * per_byte / 1000
}

/// The workers run below the title's threads (against stutter) unless `LARP_DSTORAGE_PRIORITY=normal`,
/// an A/B (NoneNameDev/SomeRandomGame c7b0920: below normal, distant textures came in late).
fn normal_priority() -> bool {
    std::env::var("LARP_DSTORAGE_PRIORITY").is_ok_and(|v| v.trim().eq_ignore_ascii_case("normal"))
}

/// A worker: runs the next read of the most deserving queue.
fn work(scheduler: &'static Scheduler) {
    #[cfg(windows)]
    if !normal_priority() {
        // SAFETY: pseudo-handle is valid for the current thread.
        unsafe {
            windows_sys::Win32::System::Threading::SetThreadPriority(
                windows_sys::Win32::System::Threading::GetCurrentThread(),
                windows_sys::Win32::System::Threading::THREAD_PRIORITY_BELOW_NORMAL,
            );
        }
    }
    // `LARP_BULK_CORES`: off a hybrid PC's fast cores (`after_warm`: at the first job after the warm).
    larp_gpu::cpus::bulk_thread("dstorage");
    let mut lanes = scheduler.lock();
    loop {
        let Some(mut job) = lanes.start() else {
            IDLE_WORKERS.fetch_add(1, Ordering::Relaxed);
            lanes = scheduler.work.wait(lanes).unwrap_or_else(|e| e.into_inner());
            IDLE_WORKERS.fetch_sub(1, Ordering::Relaxed);
            continue;
        };
        drop(lanes);
        larp_gpu::cpus::bulk_thread("dstorage");
        stats::started(job.queued);
        let result = execute(&job.request, job.into.as_ref());
        // Release source staging budget before synchronous mip landing so another
        // queued read can enter staging without waiting on GPU upload scheduling.
        if matches!(job.into, Some(Destination::Buffer(_))) && job.staging > 0 {
            let mut lanes = scheduler.lock();
            lanes.release_staging(&mut job);
            if std::mem::take(&mut lanes.starved) {
                scheduler.work.notify_all();
            }
        }
        // A read into a mip handle's transient buffer: its bytes are in
        // (or failed), and the buffer it completes is detiled and its copy
        // queued here, before the status entry after it is written
        // (`Lanes::finish`): a view the title writes after the status never
        // names a level whose copy is not queued. Its hold on the buffer's
        // memory goes with it.
        if let Some(into) = job.into.take() {
            larp_gpu::mips::landed(into, result.is_ok());
        }
        stats::finished(&job.request, *result.as_ref().unwrap_or(&Served::Failed));
        // The file's reference goes before the scheduler's lock is taken and
        // before `Lanes::finish` writes the status entry (larp #5461).
        job.request.release_file();
        lanes = stats::locked(|| scheduler.lock());
        lanes.finish(&job, result.map(drop));
        if std::mem::take(&mut lanes.starved) {
            scheduler.work.notify_all();
        }
        scheduler.finished.notify_all();
    }
}

impl Lanes {
    /// Starts the next read of the class with the least virtual time, from
    /// its lane that has started the fewest bytes (with [`order_oldest`]: its
    /// lane whose first read is numbered lowest, the oldest batch), if the staging buffer
    /// has room for it (or nothing else holds any). If the winning lane's
    /// front request exceeds remaining staging, allows up to `MAX_HOL_BYPASS`
    /// smaller front requests from other lanes to bypass, then pauses bypasses
    /// until in-flight staging drains enough for the blocked winner (or
    /// `staged == 0` for oversized requests).
    fn start(&mut self) -> Option<Job> {
        if let Some(blocked) = self.blocked {
            let still_front = self
                .lanes
                .get(&blocked.lane)
                .and_then(|l| l.reads.front())
                .is_some_and(|(seq, ..)| *seq == blocked.seq);
            if !still_front {
                self.blocked = None;
            }
        }

        let clock = self.clock;
        let staged = self.staged;
        let staging = self.staging;
        // A lane's first read is of its oldest batch, whose reads are
        // numbered between that batch's submit and the next ([`Lanes::submit`]),
        // so the first reads' numbers order the lanes' oldest batches.
        let oldest = self.oldest;
        let key = |l: &Lane, seq: u64| {
            let within = if oldest { seq } else { l.clock };
            (clock[l.class], l.class, within, seq)
        };
        let fits = |bytes: u64| staged == 0 || staged.saturating_add(bytes) <= staging;

        let (_, winner_id, winner_seq, winner_staging) = self
            .lanes
            .iter()
            .filter_map(|(&id, l)| {
                let (seq, req, _, _) = l.reads.front()?;
                Some((key(l, *seq), id, *seq, staging_bytes(req)))
            })
            .min_by_key(|&(k, _, _, _)| k)?;

        let id = if fits(winner_staging) {
            if self.blocked.is_some_and(|b| b.seq == winner_seq) {
                self.blocked = None;
            }
            winner_id
        } else {
            // Preserve accumulated bypasses if another blocked leader takes
            // over while `staged > 0` so alternating leaders cannot starve.
            let bypasses = self.blocked.map_or(0, |b| b.bypasses);
            if self.blocked.is_none_or(|b| b.seq != winner_seq) {
                self.blocked = Some(BlockedWinner {
                    lane: winner_id,
                    seq: winner_seq,
                    bypasses,
                });
            }
            if bypasses >= MAX_HOL_BYPASS {
                self.starved = true;
                stats::refused();
                return None;
            }
            let Some(bypass_id) = self
                .lanes
                .iter()
                .filter_map(|(&id, l)| {
                    let (seq, req, _, _) = l.reads.front()?;
                    fits(staging_bytes(req)).then_some((key(l, *seq), id))
                })
                .min_by_key(|&(k, _)| k)
                .map(|(_, id)| id)
            else {
                self.starved = true;
                stats::refused();
                return None;
            };
            if let Some(blocked) = &mut self.blocked {
                blocked.bypasses += 1;
            }
            bypass_id
        };
        let lane = self.lanes.get_mut(&id)?;
        let class = lane.class;
        let (seq, request, queued, into) = lane.reads.pop_front()?;
        let staging = staging_bytes(&request);
        lane.running.insert(seq, request.address_destination());
        self.staged += staging;
        let size = u64::from(request.destination_size.max(request.source_size)).max(1);
        self.now = self.clock[class];
        self.clock[class] += size * COST[class];
        self.lane_now[class] = lane.clock;
        lane.clock += size;
        Some(Job {
            lane: id,
            seq,
            request,
            into,
            staging,
            queued,
        })
    }

    fn release_staging(&mut self, job: &mut Job) {
        self.staged -= std::mem::take(&mut job.staging);
    }

    fn finish(&mut self, job: &Job, result: Result<(), HRESULT>) {
        self.staged -= job.staging;
        if let Some(lane) = self.lanes.get_mut(&job.lane) {
            if let Some(dest) = lane.running.remove(&job.seq) { self.destinations.remove(dest); }
            if let Err(hr) = result {
                lane.failures.insert(job.seq, hr);
            }
            lane.flush();
        }
    }

    /// Moves a queue's enqueued commands to the workers (on the title's
    /// Submit, or because the queue fills). Returns the reads it added.
    ///
    /// Each read keeps the number of its place in the queue (a status entry
    /// waits for every read numbered below it, and reports the first failure
    /// by number). With [`order_oldest`] the reads between two status entries
    /// (a batch) start costliest first: they are only reordered among
    /// themselves, batches stay in order, so a lane's first read is still of
    /// its oldest batch and numbered below that batch's status entry
    /// ([`Lane::flush`] asks only the first).
    fn submit(&mut self, id: u64) -> usize {
        let Some(class) = self.lanes.get(&id).map(|l| l.class) else {
            return 0;
        };
        // A class that had nothing waiting starts from now, not from the
        // credit it left behind.
        if !self
            .lanes
            .values()
            .any(|l| l.class == class && !l.reads.is_empty())
        {
            self.clock[class] = self.clock[class].max(self.now);
        }
        let Some(lane) = self.lanes.get_mut(&id) else {
            return 0;
        };
        if lane.reads.is_empty() {
            lane.clock = lane.clock.max(self.lane_now[class]);
        }
        let now = Stamp::now();
        let oldest = self.oldest;
        let before = lane.reads.len();
        // Where the reads of the batch being added start in `reads` (reads
        // submitted before without their status are left where they are).
        let mut batch = before;
        let costliest_first = |reads: &mut VecDeque<Waiting>, from: usize| {
            if oldest && reads.len() - from > 1 {
                reads.make_contiguous()[from..]
                    .sort_by_key(|(_, r, ..)| std::cmp::Reverse(cost(r)));
            }
        };
        for command in std::mem::take(&mut lane.unsubmitted) {
            let seq = self.next_seq;
            self.next_seq += 1;
            match command {
                Command::Read(request, into) => lane.reads.push_back((seq, request, now, into)),
                Command::Status(mut status) => {
                    costliest_first(&mut lane.reads, batch);
                    batch = lane.reads.len();
                    status.submitted = now;
                    lane.statuses.push_back((seq, status));
                }
            }
        }
        costliest_first(&mut lane.reads, batch);
        let added = lane.reads.len() - before;
        lane.flush();
        stats::depth(self.lanes.values().map(|l| l.reads.len()).sum());
        added
    }
}

impl Lane {
    fn new(priority: i8, capacity: u16) -> Lane {
        Lane {
            class: priority.clamp(-1, 1).wrapping_add(1) as usize,
            capacity: usize::from(capacity),
            clock: 0,
            unsubmitted: Vec::new(),
            reads: VecDeque::new(),
            statuses: VecDeque::new(),
            running: BTreeMap::new(),
            failures: BTreeMap::new(),
            closed: false,
        }
    }

    /// Requests and status entries held, submitted or not.
    fn entries(&self) -> usize {
        self.unsubmitted.len() + self.reads.len() + self.statuses.len() + self.running.len()
    }

    /// Writes the status entries whose earlier reads have all finished.
    fn flush(&mut self) {
        while let Some(&(seq, _)) = self.statuses.front() {
            let waiting = self.reads.front().map(|r| r.0);
            if waiting.into_iter().chain(self.running.first_key_value().map(|r| *r.0)).any(|s| s < seq) {
                return;
            }
            let Some((_, status)) = self.statuses.pop_front() else {
                return;
            };
            let later = self.failures.split_off(&seq);
            let first = std::mem::replace(&mut self.failures, later)
                .into_values()
                .next();
            status
                .entry()
                .store(first.unwrap_or(S_OK), Ordering::Release);
            stats::status_written(status.submitted);
        }
    }
}

/// Staging bytes a request holds while it runs: what it buffers between
/// the file and the destination. Plain file reads have a bounce buffer too;
/// zlib before BCPack also holds the inflated source alongside the input.
fn staging_bytes(request: &Request) -> u64 {
    let file = request.options & MEMORY_SOURCE == 0;
    let two_stages = request.options & ZLIB != 0 && request.options & BCPACK != 0;
    u64::from(file) * u64::from(request.source_size)
        + u64::from(two_stages) * u64::from(request.intermediate_size)
}

/// Ends a queue: what was not started is dropped, and this waits for the
/// reads already running (they write title memory).
fn close_lane(id: u64) {
    let Some(scheduler) = scheduler() else {
        return;
    };
    let mut lanes = scheduler.lock();
    let Lanes { lanes: queues, destinations, .. } = &mut *lanes;
    let Some(lane) = queues.get_mut(&id) else {
        return;
    };
    lane.closed = true;
    // Dropped after the lock: each may release the last reference of its
    // file (larp #5461).
    let mut dropped = Vec::new();
    for command in lane.unsubmitted.drain(..) {
        if let Command::Read(r, _) = command {
            destinations.remove(r.address_destination());
            dropped.push(r);
        }
    }
    for (_, r, _, _) in lane.reads.drain(..) {
        destinations.remove(r.address_destination());
        dropped.push(r);
    }
    lane.statuses.clear(); // releases their arrays
    while lanes.lanes.get(&id).is_some_and(|l| !l.running.is_empty()) {
        lanes = scheduler
            .finished
            .wait(lanes)
            .unwrap_or_else(|e| e.into_inner());
    }
    lanes.lanes.remove(&id);
    scheduler.finished.notify_all();
    drop(lanes);
    drop(dropped);
}

/// A read request as the title builds it, 0x48 bytes.
#[repr(C)]
#[derive(Clone, Copy)]
struct Request {
    options: u64,
    /// An address, or with `PAGE_DESTINATION` an array of 64 KiB page
    /// numbers (such a request fails, [`execute`]).
    destination: *mut c_void,
    /// With `PAGE_DESTINATION`, the low 16 bits are where in the first page
    /// the destination starts.
    _page_offset: u64,
    destination_size: u32,
    /// Our file object, or with `MEMORY_SOURCE` an address.
    source: *const c_void,
    offset: u64,
    source_size: u32,
    /// Compressed size between two decompression stages; unused here.
    intermediate_size: u32,
    /// Matched by cancellation; the title leaves it 0.
    tag: u64,
    name: *const c_char,
}

impl Request {
    /// The range of title memory the read writes, if it names it by address
    /// (not with `PAGE_DESTINATION`).
    fn address_destination(&self) -> Option<(usize, usize)> {
        (self.options & PAGE_DESTINATION == 0).then_some((self.destination as usize, self.destination_size as usize))
    }

    /// Our file object, for a request that reads one: none for a memory
    /// source, options `execute` refuses before it touches the source, or a
    /// null source (larp #5461).
    fn file_source(&self) -> Option<*mut Instance<File>> {
        (self.options & !(ZLIB | BCPACK) == 0 && !self.source.is_null()).then(|| self.source.cast_mut().cast())
    }
}

/// A read request enqueued and not finished, holding a reference on its file
/// object: a title that releases its `IDStorageFile` right after enqueueing
/// (allowed: the runtime keeps the file until the request completes) no
/// longer frees it under a queued or running read (larp #5461).
struct QueuedRequest {
    request: Request,
}

impl QueuedRequest {
    fn new(request: Request) -> QueuedRequest {
        if let Some(file) = request.file_source() {
            add_ref_instance(file);
        }
        QueuedRequest { request }
    }

    /// Gives the file's reference back early (once the read has run).
    fn release_file(&mut self) {
        if let Some(file) = self.request.file_source() {
            self.request.source = std::ptr::null();
            release(file);
        }
    }
}

impl Drop for QueuedRequest {
    fn drop(&mut self) {
        self.release_file();
    }
}

impl std::ops::Deref for QueuedRequest {
    type Target = Request;

    fn deref(&self) -> &Request {
        &self.request
    }
}

/// Whether a read the layer serves, enqueued and not finished or dropped,
/// writes title memory in `[at, at + len)` by address: the streaming
/// allocator's question before it hands a released block out again
/// (`larp_gpu::pager` `install`).
pub fn destination_in_flight(at: usize, len: usize) -> bool {
    let Some(scheduler) = scheduler() else {
        return false;
    };
    scheduler.lock().destinations.meets(at, len)
}

// Request options.
/// Inflate zlib (RFC 1950) data.
const ZLIB: u64 = 1;
/// Bits 1-4: decode BCPack data of this BC format number (0: none).
const BCPACK: u64 = 0xf << 1;
/// The destination is physical pages: the title's streaming pager's pool
/// named its pages so, and it does not run (`larp_gpu::pager`), so every
/// read names its destination by address. A request with it fails, said
/// once ([`execute`]).
const PAGE_DESTINATION: u64 = 1 << 21;
const MEMORY_SOURCE: u64 = 1 << 22;
// Bits 5-20 select a further transform, bit 23 a source in physical pages;
// The title's packages need neither, so requests with them fail.

enum Command {
    /// A read, with where its address destination lies, asked at its
    /// enqueue (`larp_gpu::mips::destination`; none for page
    /// destinations): from then on the request names that memory, and one
    /// in a mip handle's transient buffer holds the buffer's memory until
    /// the request has run (`larp_gpu::mips::landed`) or is dropped
    /// unrun (a queue closed).
    Read(QueuedRequest, Option<Destination>),
    Status(Status),
}


/// A status entry to write, holding a reference on its array.
struct Status {
    array: Array,
    index: u32,
    /// When the title submitted it.
    submitted: Stamp,
}

impl Drop for Status {
    fn drop(&mut self) {
        release(self.array);
    }
}

impl Status {
    fn entry(&self) -> &AtomicI32 {
        // SAFETY: we hold a reference; the index was checked when enqueued.
        &unsafe { &*self.array }.state.entries[self.index as usize]
    }
}

extern "system" fn enqueue_request(this: QueueRef, request: *const Request) {
    // SAFETY: the title passes its request (null tolerated).
    let Some(&request) = (unsafe { request.as_ref() }) else {
        return;
    };
    let into = request
        .address_destination()
        .map(|(at, len)| larp_gpu::mips::destination(at, len));
    queue(this, Command::Read(QueuedRequest::new(request), into));
}

extern "system" fn enqueue_status(this: QueueRef, array: Array, index: u32) {
    // SAFETY: the title passes an array we created (null tolerated).
    let Some(entries) = (unsafe { array.as_ref() }).map(|a| &a.state.entries) else {
        return;
    };
    let Some(entry) = entries.get(index as usize) else {
        tracing::warn!(index, "dstorage: status entry out of range");
        return;
    };
    entry.store(E_PENDING, Ordering::Release);
    add_ref_instance(array);
    queue(
        this,
        Command::Status(Status {
            array,
            index,
            submitted: Stamp::now(),
        }),
    );
}

/// Adds a command to the queue; blocks while the queue is full. A queue's
/// requests start at the title's Submit and not before.
///
/// The title fills a batch of up to 4,095 requests into a queue of 4,159
/// (`g_xmem_stream_batch_request_limit` 4095, set by sub_1428CB7D0; the
/// queue line in the log says its capacity) and only at its own Submit
/// (`xmem_pager_submit_vfn` 0x1400E88F0) makes their destinations: first
/// `xmem_pager_flush` 0x140F2C470 maps the batch's pages in its CPU window
/// (`XMemMapPhysicalPagesScatter`) and its GPU window (the page-mapping
/// copies) and writes each mapped page's physical frame into
/// `g_xmem_pager_page_frames` (`xmem_pager_set_page_frame` 0x1455AA6A0,
/// called only there), the array a page-destination request names; then
/// it enqueues the status entry and submits. A request started before
/// that reads the page array of the last mapping of those pages (no code
/// clears an entry when a page is unmapped: `xmem_pager_take_page_frame`
/// 0x14221BA60 leaves it) or zeros (`filled`), and an address destination
/// in the CPU window is written before its pages are mapped there: the
/// bytes go to the pages of the range's previous owner, and the pages the
/// title's resource gets keep what they held. The title sees the request
/// complete all the same and places the resource.
///
/// A queue submits on its own only when it is full and the title could
/// otherwise wait for room forever (never with the title's batches, which
/// fit).
fn queue(this: QueueRef, command: Command) {
    // SAFETY: a queue we created and the title still holds.
    let id = unsafe { &*this }.state.id;
    let Some(scheduler) = scheduler() else {
        return;
    };
    let mut lanes = scheduler.lock();
    loop {
        let Some(lane) = lanes.lanes.get(&id).filter(|l| !l.closed) else {
            return; // closed: dropped (a status releases its array)
        };
        // One slot stays free, as the console's count of empty slots says.
        if lane.entries() + 1 < lane.capacity.max(2) {
            break;
        }
        // Full with commands the title has not submitted: nothing would
        // ever make room. They go now.
        if !lane.unsubmitted.is_empty() {
            let added = lanes.submit(id);
            wake(scheduler, added);
            continue;
        }
        lanes = scheduler
            .finished
            .wait(lanes)
            .unwrap_or_else(|e| e.into_inner());
    }
    let Lanes { lanes: queues, destinations, .. } = &mut *lanes;
    let Some(lane) = queues.get_mut(&id) else {
        return;
    };
    if let Command::Read(r, _) = &command { destinations.add(r.address_destination()); }
    lane.unsubmitted.push(command);
}

extern "system" fn submit(this: QueueRef) {
    let _zone = larp_tracy::zone!("dstorage: the title submits");
    // SAFETY: as above.
    let id = unsafe { &*this }.state.id;
    let Some(scheduler) = scheduler() else {
        return;
    };
    let mut lanes = scheduler.lock();
    let pending = lanes.lanes.get(&id).map_or(0, |l| l.unsubmitted.len());
    tracing::trace!(commands = pending, "dstorage: submit");
    let added = lanes.submit(id);
    wake(scheduler, added);
}

/// Ends the queue whatever its reference count: what was not started never
/// completes, and this returns once the reads already running have
/// finished. The title calls this, not `Release`.
extern "system" fn close(this: QueueRef) {
    // SAFETY: as above.
    close_lane(unsafe { &*this }.state.id);
}

/// Says why a request failed; its result.
fn fail(request: &Request, hr: HRESULT, why: &str) -> HRESULT {
    tracing::warn!(
        options = format_args!("{:#x}", request.options),
        offset = request.offset,
        source_size = request.source_size,
        destination_size = request.destination_size,
        intermediate_size = request.intermediate_size,
        tag = request.tag,
        name = text(request.name),
        hr = format_args!("{:#010x}", hr as u32),
        "dstorage: request failed: {why}"
    );
    hr
}

/// Reads, inflates and/or unpacks, and writes one request; how it was
/// served.
fn execute(request: &Request, into: Option<&Destination>) -> Result<Served, HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: request", "{} B", request.destination_size);
    let options = request.options;
    let fail = |hr: HRESULT, why: &str| fail(request, hr, why);
    if options & PAGE_DESTINATION != 0 {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                options = format_args!("{options:#x}"),
                destination_size = request.destination_size,
                name = text(request.name),
                "dstorage: requests that name their destination by physical pages are not supported: they fail \
                 with their destinations unwritten"
            );
        });
        return Err(E_NOTIMPL);
    }
    if options & !(ZLIB | BCPACK | MEMORY_SOURCE) != 0 {
        return Err(fail(E_NOTIMPL, "unsupported options"));
    }
    if request.source.is_null() || request.destination.is_null() {
        return Err(fail(E_INVALIDARG, "no source or destination"));
    }
    let bc = ((options & BCPACK) >> 1) as u8;
    let size = request.destination_size as usize;
    if options & (ZLIB | BCPACK) == 0 {
        if request.source_size > request.destination_size {
            return Err(fail(E_INVALIDARG, "source larger than destination"));
        }
        let size = request.source_size as usize;
        if !matches!(into, Some(Destination::Title | Destination::Buffer(_))) {
            return Err(fail(E_INVALIDARG, "copying"));
        }
        // A file read into a title address is the kernel's write, and the
        // kernel does not fault into the GPU side's guard: a block guarded
        // again between `kernel_write_begins` and the read (the guard over all
        // the views of a page protects other views from other threads) made
        // the read fail with ERROR_INVALID_USER_BUFFER, and the title stops
        // at the failed request (runs amd-C and amd-C2, seconds after the
        // world's first frame). It is read beside and copied in: our copy
        // faults into the guard like the title's own writes.
        // Opening title pages before file I/O leaves them exposed throughout
        // the disk wait, and reports a write even if no bytes could be read.
        let bytes = if options & MEMORY_SOURCE == 0 {
            let mut data = vec![0; size];
            read_into(request, &mut data).map_err(|hr| fail(hr, "reading the plain source"))?;
            Some(data)
        } else { None };
        return stats::timed(Phase::Write, || {
            into_destination(request, into, size, |out| {
                if let Some(data) = &bytes { out.copy_from_slice(data); }
                else { read_into(request, out)?; }
                Ok(size)
            })
        })
        .map(|()| Served::Plain)
        .map_err(|hr| fail(hr, "copying"));
    }
    let tables = if bc != 0 { Some(bcpack_tables()?) } else { None };
    // (`LARP_DSTORAGE_SAME`) The destination holds it already: done; else
    // noted once written.
    let same = same::key(request, file_id(request));
    if let Some(key) = &same
        && same::holds(request, into, key)
    {
        return Ok(Served::Same);
    }
    let served = compressed(request, into, bc, size, tables)?;
    if let Some(key) = same {
        same::wrote(request, into, key);
    }
    Ok(served)
}

/// [`execute`] for a compressed request that runs: from the store, or
/// decoded.
fn compressed(
    request: &Request,
    into: Option<&Destination>,
    bc: u8,
    size: usize,
    tables: Option<&'static Tables>,
) -> Result<Served, HRESULT> {
    // (`LARP_INFLATE_CACHE_MB`) A plain zlib request decoded lately is
    // copied from the working set; one it does not serve is decoded below.
    if bc == 0
        && let Some(served) = reused(request, into, size, inflate_cache::budget())
    {
        return served;
    }
    // The store: a BCPack request from a file it holds is written from
    // there, through the same destination path as a decode.
    let wanted = store::wanted(request, file_id(request));
    let found = wanted.as_ref().and_then(|w| stats::timed(Phase::Store, || w.find()));
    if let (Some(found_in), Some(loc)) = (&wanted, found) {
        // (`LARP_DSTORAGE_HIT_DIRECT`) Into a transient buffer, our own memory,
        // the record is read straight in (a bad one is decoded over). A title
        // address keeps the copy: the kernel's read does not fault into the
        // guards (see the plain reads in `execute`).
        if store::direct() && !store::check() && loc.decoded_len() <= size && matches!(into, Some(Destination::Buffer(_))) {
            let read = stats::timed(Phase::Store, || {
                into_destination(request, into, size, |out| found_in.fetch_into(loc, out).ok_or(INVALID_DATA))
            });
            if read.is_ok() {
                return Ok(Served::Stored);
            }
        } else if let Some(stored) = stats::timed(Phase::Store, || found_in.fetch(loc)) {
            let bytes = stored.bytes();
            if store::check() {
                let mut decoded = vec![0; size];
                let n = unpacked_source(request, bc)
                    .and_then(|source| unpack(request, bc, tables, &source, &mut decoded))
                    .ok();
                found_in.checked(request, bytes, n.map(|n| &decoded[..n]));
            }
            let n = bytes.len().min(size);
            stats::timed(Phase::Write, || {
                into_destination(request, into, size, |out| {
                    out[..n].copy_from_slice(&bytes[..n]);
                    Ok(n)
                })
            })?;
            return Ok(Served::Stored);
        }
    }
    decoded(request, into, bc, size, tables, wanted)
}

/// A plain zlib request written from the inflated bytes of
/// [`inflate_cache`] (each shard holding up to `limit` bytes): what
/// [`decoded`] writes, the same bytes (the title fixes of [`unpack`] applied
/// to the copy, the set keeping the raw ones) and the same length. `None`
/// when the set does not serve it (not a plain zlib request, out of its
/// sizes, off, or a source that cannot be read or inflated): [`decoded`]
/// runs it as without the set, its partial write and failure the same.
fn reused(request: &Request, into: Option<&Destination>, size: usize, limit: usize) -> Option<Result<Served, HRESULT>> {
    if !matches!(into, Some(Destination::Title | Destination::Buffer(_))) {
        return None;
    }
    let data = inflate_cache::serve_with_limit(request, limit)?;
    let n = data.len();
    let written = stats::timed(Phase::Write, || {
        into_destination(request, into, size, |out| {
            out[..n].copy_from_slice(&data);
            crate::exitgame::patch_inflated(&mut out[..n]);
            Ok(n)
        })
    });
    Some(written.map(|()| Served::Decoded))
}

/// Inflates and/or unpacks a compressed request into its destination,
/// handing the result to the store when it wants it.
fn decoded(
    request: &Request,
    into: Option<&Destination>,
    bc: u8,
    size: usize,
    tables: Option<&'static Tables>,
    wanted: Option<store::Wanted<'_>>,
) -> Result<Served, HRESULT> {
    let options = request.options;
    let source = unpacked_source(request, bc)?;
    let mut kept = None;
    stats::timed(Phase::Write, || {
        into_destination(request, into, size, |out| {
            let n = unpack(request, bc, tables, &source, out)?;
            if let Some(wanted) = &wanted {
                kept = stats::timed(Phase::Store, || wanted.keep(&out[..n]));
            }
            Ok(n)
        })
    })?;
    if let (Some(wanted), Some(kept)) = (wanted, kept) {
        wanted.put(kept);
    }
    tracing::trace!(
        options = format_args!("{options:#x}"),
        offset = request.offset,
        size,
        "dstorage: request done"
    );
    Ok(Served::Decoded)
}

/// The store's name for a request's file (none for a memory source).
fn file_id(request: &Request) -> Option<&store::FileId> {
    if request.options & MEMORY_SOURCE != 0 {
        return None;
    }
    // SAFETY: a file object we created; the title keeps it open until the
    // request completes.
    unsafe { &*request.source.cast::<Instance<File>>() }
        .state
        .id
        .as_ref()
}

/// A compressed request's source as the last stage takes it: read, and
/// with zlib before BCPack (the console's order) inflated.
fn unpacked_source(request: &Request, bc: u8) -> Result<Cow<'static, [u8]>, HRESULT> {
    let source = read_source(request).map_err(|hr| fail(request, hr, "reading the source"))?;
    if bc != 0 && request.options & ZLIB != 0 {
        let mut packed = vec![0; request.intermediate_size as usize];
        let n = inflate(&source, &mut packed).map_err(|hr| fail(request, hr, "zlib"))?;
        packed.truncate(n);
        return Ok(Cow::Owned(packed));
    }
    Ok(source)
}

/// The last stage into `out` (the destination's size): BCPack with
/// `tables`, else zlib. Returns the bytes it produced.
fn unpack(request: &Request, bc: u8, tables: Option<&Tables>, source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    match tables {
        Some(tables) => stats::timed(Phase::Unpack, || bcpack::decode(bc, source, out, tables))
            .map(|()| out.len())
            .map_err(|e| fail(request, INVALID_DATA, &e.to_string())),
        None => {
            let n = inflate(source, out).map_err(|hr| fail(request, hr, "zlib"))?;
            crate::exitgame::patch_inflated(&mut out[..n]);
            Ok(n)
        }
    }
}

/// Inflates a zlib stream into `out`, returning the bytes written. A stream
/// that ends short of `out` passes: the title's chunks fill it exactly, and
/// nothing says that is required.
fn inflate(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: inflate");
    stats::timed(Phase::Inflate, || inflate_into(source, out))
}

fn inflate_into(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    if inflate::fast() {
        return inflate::fast_into(source, out);
    }
    zlib_rs_into(source, out)
}

/// [`inflate_into`] by zlib-rs (the default).
fn zlib_rs_into(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    thread_local! {
        static INFLATE: std::cell::RefCell<zlib_rs::Inflate> =
            std::cell::RefCell::new(zlib_rs::Inflate::new(true, 15));
    }
    INFLATE.with_borrow_mut(|state| {
        state.reset(true);
        // `Inflate::decompress` cannot distinguish a valid empty stream from
        // an insufficient buffer when `avail_out == 0`, so use a 1-byte scratch
        // destination and verify `written <= out_len` afterward.
        let out_len = out.len();
        let mut scratch = [0u8; 1];
        let dest = if out_len == 0 { &mut scratch[..] } else { out };
        let (mut in_pos, mut out_pos) = (0usize, 0usize);
        let status = loop {
            match state.decompress(
                &source[in_pos..],
                &mut dest[out_pos..],
                zlib_rs::InflateFlush::NoFlush,
            ) {
                Ok(zlib_rs::Status::StreamEnd) => break Ok(zlib_rs::Status::StreamEnd),
                Ok(zlib_rs::Status::Ok) => {
                    let next_in = state.total_in() as usize;
                    let next_out = state.total_out() as usize;
                    if next_in == in_pos && next_out == out_pos {
                        break Ok(zlib_rs::Status::BufError);
                    }
                    in_pos = next_in;
                    out_pos = next_out;
                }
                other => break other,
            }
        };
        let written = state.total_out() as usize;
        match status {
            Ok(zlib_rs::Status::StreamEnd) if written <= out_len => Ok(written),
            other => {
                tracing::debug!(?other, "dstorage: zlib stream");
                Err(INVALID_DATA)
            }
        }
    })
}

/// The BCPack format's constant tables, parsed once for the process. If
/// they do not parse every BCPack request fails: one warning, then debug.
fn bcpack_tables() -> Result<&'static Tables, HRESULT> {
    static TABLES: OnceLock<Result<Tables, String>> = OnceLock::new();
    static WARNED: AtomicBool = AtomicBool::new(false);
    match TABLES.get_or_init(load_bcpack_tables) {
        Ok(tables) => Ok(tables),
        Err(why) if !WARNED.swap(true, Ordering::Relaxed) => {
            tracing::warn!("dstorage: BCPack requests fail: {why}");
            Err(E_NOTIMPL)
        }
        Err(_) => {
            tracing::trace!("dstorage: BCPack request failed: no tables");
            Err(E_NOTIMPL)
        }
    }
}

/// The tables larp ships with; logs once which lanes decode
/// (`LARP_BCPACK_SCALAR=1` forces the scalar ones).
fn load_bcpack_tables() -> Result<Tables, String> {
    tracing::info!("dstorage: BCPack lanes {}", bcpack::lanes_in_use());
    if bcpack::bc7_fast() {
        tracing::info!("dstorage: BCPack BC7 blocks made with BMI2 (LARP_BCPACK_BC7=fast)");
    }
    Tables::builtin().map_err(|e| format!("the built-in BCPack tables: {e}"))
}

/// A compressed request's source: borrowed from memory, or read from the
/// file.
fn read_source(request: &Request) -> Result<Cow<'static, [u8]>, HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: read the source");
    let size = request.source_size as usize;
    if request.options & MEMORY_SOURCE != 0 {
        // SAFETY: the title's source holds `size` bytes until completion.
        let bytes = unsafe { std::slice::from_raw_parts(request.source.cast(), size) };
        return Ok(Cow::Borrowed(bytes));
    }
    let mut bytes = vec![0; size];
    read_into(request, &mut bytes)?;
    Ok(Cow::Owned(bytes))
}

/// Fills `out` (the source size) from the request's file or memory.
fn read_into(request: &Request, out: &mut [u8]) -> Result<(), HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: read");
    stats::timed(Phase::Read, || read_from(request, out))
}

fn read_from(request: &Request, out: &mut [u8]) -> Result<(), HRESULT> {
    if request.options & MEMORY_SOURCE != 0 {
        // SAFETY: the title's source holds `out.len()` bytes until completion.
        out.copy_from_slice(unsafe { std::slice::from_raw_parts(request.source.cast(), out.len()) });
        return Ok(());
    }
    let _turn = reads::permit();
    // SAFETY: a file object we created; the title keeps it open.
    let state = &unsafe { &*request.source.cast::<Instance<File>>() }.state;
    // (`LARP_DSTORAGE_READERS`) A handle of its own, else the file's.
    let reader = state.readers.take(&state.file);
    let file = reader.as_ref().unwrap_or(&state.file);
    let mut done = 0;
    let read = loop {
        if done == out.len() {
            break Ok(());
        }
        match file.seek_read(&mut out[done..], request.offset + done as u64) {
            Ok(0) => break Err(END_OF_FILE),
            Ok(n) => done += n,
            Err(error) => break Err(from_win32(&error)),
        }
    };
    if let Some(reader) = reader {
        state.readers.give(reader);
    }
    read
}

/// Runs `fill` on the destination's first `len` bytes; `fill` returns how
/// many it produced. GPU-visible destinations are host memory like the
/// rest (GPU address = CPU address), so the address is written in place.
/// `into` is where the destination lies, asked at the request's enqueue
/// ([`Command::Read`]). One inside a mip handle's transient buffer
/// (`larp_gpu::mips::read_into`) is the layer's own memory: written
/// there, with nothing announced. One that is a handle, or that runs past
/// such a buffer, is no memory to write: the request fails.
fn into_destination(
    request: &Request,
    into: Option<&Destination>,
    len: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<usize, HRESULT>,
) -> Result<(), HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: into the destination");
    match into {
        Some(Destination::Title) => {}
        Some(Destination::Buffer(_)) => {
            // SAFETY: the buffer holds the request's `destination_size`
            // bytes, at least `len`, and the request's hold keeps them until
            // it has run.
            let out = unsafe { std::slice::from_raw_parts_mut(request.destination.cast::<u8>(), len) };
            return fill(out).map(drop);
        }
        // (None: a page destination, which `execute` fails before.)
        Some(Destination::Refused) | None => return Err(E_INVALIDARG),
    }
    // Opens the guarded blocks. `fill` writes from user mode (a file read is
    // read beside first, see `execute`), so a block guarded again meanwhile
    // faults into the guard instead of failing the write.
    larp_gpu::kernel_write_begins(request.destination as usize, len);
    // SAFETY: the title's destination holds `destination_size` bytes, at
    // least `len`, and nothing else writes it until completion.
    let out = unsafe { std::slice::from_raw_parts_mut(request.destination.cast::<u8>(), len) };
    let done = fill(out);
    // The GPU side is told the bytes changed once they are in: `fill` reads
    // the file and decodes, and told before it a submission or a texture
    // drain that began meanwhile took the destination half written, with
    // nothing to tell it again. (After a failure too: part may be written.)
    larp_gpu::kernel_wrote(request.destination as usize, len);
    done.map(drop)
}

/// Slots by the 2020 order, which the argument shapes at
/// the title's call sites match (0x18, 0x20, 0x30 and 0x40 are called).
static QUEUE_VTABLE: Methods<12> = Methods([
    missing::<0> as *const (),
    add_ref_instance::<Queue> as *const (),
    release::<Queue> as *const (),
    enqueue_request as *const (), // 0x18
    enqueue_status as *const (),  // 0x20
    missing::<5> as *const (),    // 0x28 (2020: fence signal)
    submit as *const (),          // 0x30
    missing::<7> as *const (),    // 0x38 (2020: cancel by tag)
    close as *const (),           // 0x40
    missing::<9> as *const (),    // 0x48 (2020: error event)
    missing::<10> as *const (),   // 0x50 (2020: error record)
    missing::<11> as *const (),   // 0x58 (2020: queue info)
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dstorage",
        dlls: &["xcrdapi.dll"],
        exports: vec![hle_export!(DStorageGetFactory)],
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;

    #[test]
    fn the_staging_gate_charges_plain_files_and_the_overlapping_decode_buffers() {
        let base = Request {
            options: 0, destination: std::ptr::null_mut(), _page_offset: 0, destination_size: 64 << 20,
            source: std::ptr::null(), offset: 0, source_size: 8 << 20, intermediate_size: 24 << 20,
            tag: 0, name: std::ptr::null(),
        };
        let size = |options| staging_bytes(&Request { options, ..base });
        assert_eq!(size(0) * 4, STAGING);
        assert_eq!(size(MEMORY_SOURCE), 0);
        assert_eq!(size(ZLIB), 8 << 20);
        assert_eq!(size(ZLIB | 2), STAGING);
        assert_eq!(size(MEMORY_SOURCE | ZLIB | 2), 24 << 20);
    }

    /// Held by the tests that use the process's scheduler and its workers:
    /// one that starts a read itself would take another's.
    static GLOBAL_SCHEDULER: Mutex<()> = Mutex::new(());

    fn queue_for_test() -> *mut Instance<Queue> {
        let desc = QueueDesc { source_type: 0, capacity: 8, priority: 0, name: std::ptr::null(), unknown: 1 };
        let mut raw = std::ptr::null_mut();
        assert_eq!(create_queue(std::ptr::null(), &desc, std::ptr::null(), &mut raw), S_OK);
        raw.cast()
    }

    #[test]
    fn cancelling_a_queue_leaves_an_overlapping_running_read_protected() {
        let _alone = GLOBAL_SCHEDULER.lock().unwrap_or_else(|e| e.into_inner());
        let (a, b) = (queue_for_test(), queue_for_test());
        let mut bytes = [0u8; 96];
        let source = [1u8; 32];
        let at = bytes.as_ptr() as usize;
        let r = Request {
            options: MEMORY_SOURCE, destination: bytes.as_mut_ptr().cast(), _page_offset: 0, destination_size: 32,
            source: source.as_ptr().cast(), offset: 0, source_size: 32, intermediate_size: 0, tag: 0, name: std::ptr::null(),
        };
        enqueue_request(a, &r);
        enqueue_request(b, &r);
        enqueue_request(b, &Request { destination: bytes[64..].as_mut_ptr().cast(), ..r });
        assert!(destination_in_flight(at + 64, 32));

        let scheduler = scheduler().unwrap();
        let job = {
            let mut lanes = scheduler.lock();
            // SAFETY: the test holds its newly created queue until `release`.
            let id = unsafe { (*a).state.id };
            lanes.submit(id);
            assert!(lanes.destinations.meets(at, 32));
            let job = lanes.start().expect("the submitted read");
            assert_eq!(job.lane, id);
            job
        };
        close(b);
        assert!(!destination_in_flight(at + 64, 32));
        assert!(destination_in_flight(at + 31, 1));
        scheduler.lock().finish(&job, Err(E_INVALIDARG));
        assert!(!destination_in_flight(at, 32));
        release(a);
        release(b);
    }

    #[test]
    fn dstorage_workers_are_capped_by_installed_memory() {
        assert_eq!(dstorage_workers_for(Some(15), 16), 4);
        assert_eq!(dstorage_workers_for(Some(16), 16), 4);
        assert_eq!(dstorage_workers_for(Some(17), 16), 6);
        assert_eq!(dstorage_workers_for(Some(23), 16), 6);
        assert_eq!(dstorage_workers_for(Some(24), 16), 6);
        assert_eq!(dstorage_workers_for(Some(25), 16), 12);
        assert_eq!(dstorage_workers_for(Some(31), 24), 12);
        assert_eq!(dstorage_workers_for(Some(32), 16), 12);
        assert_eq!(dstorage_workers_for(Some(33), 32), 16);
        assert_eq!(dstorage_workers_for(Some(63), 32), 16);
        assert_eq!(dstorage_workers_for(Some(64), 32), 16);
        assert_eq!(dstorage_workers_for(Some(65), 32), 24);
        assert_eq!(dstorage_workers_for(Some(128), 32), 24);
        assert_eq!(dstorage_workers_for(None, 12), 8);
        assert_eq!(dstorage_workers_for(Some(32), 4), 4);
        assert_eq!(dstorage_workers_for(Some(16), 0), 1);
    }

    fn test_lanes(staging: u64) -> Lanes {
        Lanes {
            lanes: HashMap::new(),
            destinations: Default::default(),
            next_id: 0,
            next_seq: 0,
            staged: 0,
            staging,
            starved: false,
            blocked: None,
            clock: [0; 3],
            now: 0,
            lane_now: [0; 3],
            oldest: true,
        }
    }

    fn test_req(source_size: u32, options: u64) -> Request {
        Request {
            options,
            destination: std::ptr::null_mut(),
            _page_offset: 0,
            destination_size: source_size,
            source: std::ptr::null(),
            offset: 0,
            source_size,
            intermediate_size: 0,
            tag: 0,
            name: std::ptr::null(),
        }
    }

/// `payload` as a zlib stream of one stored block, its Adler-32 broken
    /// with `bad`.
    fn stored_zlib(payload: &[u8], bad: bool) -> Vec<u8> {
        let len = payload.len() as u16;
        let mut out = vec![0x78, 0x01, 0x01];
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(payload);
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in payload {
            a = (a + u32::from(byte)) % 65521;
            b = (b + a) % 65521;
        }
        out.extend_from_slice(&(((b << 16) | a) ^ u32::from(bad)).to_be_bytes());
        out
    }

    /// A zlib request from memory into `out`, a title address.
    fn zlib_into(source: &[u8], out: &mut [u8]) -> Request {
        Request {
            options: ZLIB | MEMORY_SOURCE,
            destination: out.as_mut_ptr().cast(),
            destination_size: out.len() as u32,
            source: source.as_ptr().cast(),
            source_size: source.len() as u32,
            ..test_req(0, 0)
        }
    }

    /// (`LARP_INFLATE_CACHE_MB`) A stream that does not inflate is not served
    /// from the working set: the uncached path runs it, so the destination
    /// is written as far and the result is the same as without the set.
    #[test]
    fn a_working_set_miss_that_fails_writes_and_fails_as_uncached() {
        let payload: Vec<u8> = (0..6000u32).map(|i| (i * 7 + i / 13) as u8).collect();
        let source = stored_zlib(&payload, true);
        let into = Some(&Destination::Title);
        let mut before = vec![0xccu8; 8192];
        let uncached = decoded(&zlib_into(&source, &mut before), into, 0, 8192, None, None);
        assert!(uncached.is_err());
        for _ in 0..2 {
            let mut out = vec![0xccu8; 8192];
            assert!(reused(&zlib_into(&source, &mut out), into, 8192, 1 << 20).is_none());
            let now = compressed(&zlib_into(&source, &mut out), into, 0, 8192, None);
            assert_eq!(now.err(), uncached.as_ref().err().copied());
            assert!(out == before);
        }
    }

    /// (`LARP_INFLATE_CACHE_MB`) The working set keeps the raw inflated
    /// bytes; the title fix of `unpack` (the pause menu's Exit item) is
    /// applied to each copy, on the miss and on the hit, so the destination
    /// gets what the uncached path writes.
    #[test]
    fn a_working_set_copy_gets_the_title_fix_on_a_miss_and_on_a_hit() {
        let binding = crate::exitgame::for_tests(true);
        let mut payload: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8 | 0x80).collect();
        payload[1000..1000 + binding.len()].copy_from_slice(binding);
        let source = stored_zlib(&payload, false);
        let into = Some(&Destination::Title);
        let mut uncached = vec![0xccu8; 8192];
        let served = decoded(&zlib_into(&source, &mut uncached), into, 0, 8192, None, None);
        let mut copies = [vec![0xccu8; 8192], vec![0xccu8; 8192]];
        let reuses = copies
            .iter_mut()
            .map(|out| reused(&zlib_into(&source, out), into, 8192, 1 << 20).map(|r| matches!(r, Ok(Served::Decoded))))
            .collect::<Vec<_>>();
        let raw = inflate_cache::serve_with_limit(&zlib_into(&source, &mut [0; 8192]), 1 << 20).unwrap();
        crate::exitgame::for_tests(false);
        assert!(matches!(served, Ok(Served::Decoded)));
        assert!(uncached[..5000] != payload[..] && uncached[5000..].iter().all(|&b| b == 0xcc));
        assert_eq!(reuses, [Some(true), Some(true)]);
        assert!(copies.iter().all(|out| *out == uncached));
        assert!(raw.as_slice() == payload.as_slice());
    }

    fn push_read(lanes: &mut Lanes, id: u64, source_size: u32) {
        lanes
            .lanes
            .get_mut(&id)
            .unwrap()
            .unsubmitted
            .push(Command::Read(QueuedRequest::new(test_req(source_size, 0)), None));
        lanes.submit(id);
    }

    #[test]
    fn start_bypasses_head_of_line_blocking_across_lanes_and_allows_first_large_request() {
        let mut lanes = test_lanes(16 << 20);
        lanes.lanes.insert(1, Lane::new(1, 8));
        lanes.lanes.insert(2, Lane::new(0, 8));

        // First large request (> staging) is still allowed when staged == 0.
        push_read(&mut lanes, 1, 20 << 20);
        let mut large = lanes.start().expect("first large request allowed");
        assert_eq!(large.lane, 1);
        assert_eq!(lanes.staged, 20 << 20);
        lanes.release_staging(&mut large);
        assert_eq!(lanes.staged, 0);
        assert_eq!(large.staging, 0);
        lanes.finish(&large, Ok(()));
        assert_eq!(lanes.staged, 0);

        // Hold 10 MiB in flight; high-priority lane 1 wants 12 MiB (doesn't fit),
        // normal-priority lane 2 wants 4 MiB (fits) -> lane 2 starts instead of HoL blocking.
        push_read(&mut lanes, 2, 10 << 20);
        let hold = lanes.start().expect("10 MiB request fits");
        assert_eq!(lanes.staged, 10 << 20);

        push_read(&mut lanes, 1, 12 << 20);
        push_read(&mut lanes, 2, 4 << 20);

        let small = lanes.start().expect("smaller lane 2 request bypasses HoL");
        assert_eq!(small.lane, 2);
        assert_eq!(lanes.staged, 14 << 20);
        assert!(!lanes.starved);

        // Now only lane 1's 12 MiB remains and doesn't fit -> starved.
        assert!(lanes.start().is_none());
        assert!(lanes.starved);

        lanes.finish(&hold, Ok(()));
        lanes.finish(&small, Ok(()));
        assert_eq!(lanes.staged, 0);
        let now_fits = lanes.start().expect("lane 1 fits once staging freed");
        assert_eq!(now_fits.lane, 1);
        lanes.finish(&now_fits, Ok(()));
    }

    #[test]
    fn start_prevents_hol_starvation_under_sustained_small_requests() {
        // 1. Sustained stream of small requests while a holding job keeps staging > 0.
        let mut lanes = test_lanes(16 << 20);
        lanes.lanes.insert(1, Lane::new(1, 32));
        lanes.lanes.insert(2, Lane::new(0, 64));

        push_read(&mut lanes, 2, 10 << 20);
        let hold = lanes.start().expect("10 MiB hold starts");
        assert_eq!(lanes.staged, 10 << 20);

        push_read(&mut lanes, 1, 12 << 20);
        for _ in 0..8 {
            push_read(&mut lanes, 2, 2 << 20);
        }

        let mut bypasses = 0usize;
        for _ in 0..(MAX_HOL_BYPASS + 4) {
            if let Some(job) = lanes.start() {
                assert_eq!(job.lane, 2, "only small fitting requests may bypass hold");
                bypasses += 1;
                lanes.finish(&job, Ok(()));
                push_read(&mut lanes, 2, 2 << 20);
            } else {
                assert!(lanes.starved);
                break;
            }
        }
        assert_eq!(bypasses, MAX_HOL_BYPASS);

        lanes.finish(&hold, Ok(()));
        assert_eq!(lanes.staged, 0);
        let large = lanes
            .start()
            .expect("blocked large winner starts immediately after drain");
        assert_eq!(large.lane, 1);
        assert_eq!(large.staging, 12 << 20);
        lanes.finish(&large, Ok(()));

        // 2. Partial drain where hold finishes while a 6 MiB bypass stays in flight:
        //    subsequent 6 MiB requests cannot keep staged >= 6 MiB forever.
        let mut lanes = test_lanes(16 << 20);
        lanes.lanes.insert(1, Lane::new(1, 32));
        lanes.lanes.insert(2, Lane::new(0, 64));

        push_read(&mut lanes, 2, 8 << 20);
        let hold = lanes.start().expect("8 MiB hold starts");
        push_read(&mut lanes, 1, 12 << 20);
        push_read(&mut lanes, 2, 6 << 20);
        push_read(&mut lanes, 2, 6 << 20);

        let mut in_flight = lanes.start().expect("first 6 MiB bypasses hold");
        assert_eq!(in_flight.lane, 2);
        lanes.finish(&hold, Ok(()));
        assert_eq!(lanes.staged, 6 << 20);

        let mut total_bypasses = 1usize;
        for _ in 0..MAX_HOL_BYPASS {
            push_read(&mut lanes, 2, 6 << 20);
            if let Some(next) = lanes.start() {
                assert_eq!(next.lane, 2);
                total_bypasses += 1;
                lanes.finish(&in_flight, Ok(()));
                in_flight = next;
            } else {
                assert!(lanes.starved);
                break;
            }
        }
        assert_eq!(total_bypasses, MAX_HOL_BYPASS);
        assert!(lanes.start().is_none());
        assert!(lanes.starved);

        lanes.finish(&in_flight, Ok(()));
        assert_eq!(lanes.staged, 0);
        let large = lanes
            .start()
            .expect("12 MiB winner starts once remaining bypass drains");
        assert_eq!(large.lane, 1);
        lanes.finish(&large, Ok(()));

        // 3. Oversized winner (> staging) still starts at staged == 0 even with small stream.
        let mut lanes = test_lanes(16 << 20);
        lanes.lanes.insert(1, Lane::new(1, 32));
        lanes.lanes.insert(2, Lane::new(0, 64));

        push_read(&mut lanes, 2, 10 << 20);
        let hold = lanes.start().expect("10 MiB hold starts");
        push_read(&mut lanes, 1, 20 << 20);
        for _ in 0..8 {
            push_read(&mut lanes, 2, 2 << 20);
        }

        for _ in 0..MAX_HOL_BYPASS {
            let job = lanes.start().expect("bypass within budget");
            assert_eq!(job.lane, 2);
            lanes.finish(&job, Ok(()));
            push_read(&mut lanes, 2, 2 << 20);
        }
        assert!(lanes.start().is_none());
        assert!(lanes.starved);

        lanes.finish(&hold, Ok(()));
        assert_eq!(lanes.staged, 0);
        let oversized = lanes
            .start()
            .expect("oversized request starts when staged == 0");
        assert_eq!(oversized.lane, 1);
        assert_eq!(lanes.staged, 20 << 20);
        lanes.finish(&oversized, Ok(()));

        let resumed = lanes
            .start()
            .expect("small stream resumes once oversized finishes");
        assert_eq!(resumed.lane, 2);
        lanes.finish(&resumed, Ok(()));
    }

    fn new_array(entries: u32) -> Array {
        let mut raw = std::ptr::null_mut();
        let none = std::ptr::null();
        assert_eq!(
            create_status_array(none, entries, none.cast(), none.cast(), &mut raw),
            S_OK
        );
        raw.cast()
    }

    fn push(lanes: &mut Lanes, id: u64, command: Command) {
        lanes.lanes.get_mut(&id).unwrap().unsubmitted.push(command);
    }

    fn status(array: Array, index: u32) -> Command {
        add_ref_instance(array);
        // SAFETY: an array the test made and holds.
        let entries = unsafe { &(*array).state.entries };
        entries[index as usize].store(E_PENDING, Ordering::Release);
        let submitted = Stamp::now();
        Command::Status(Status {
            array,
            index,
            submitted,
        })
    }

    /// With the oldest batch first the weighted round robin between
    /// priorities stays; within one, the queue submitted first goes first.
    /// Fairly shared, the two queues of one priority take turns.
    #[test]
    fn oldest_first_keeps_the_round_robin_between_priorities() {
        for oldest in [false, true] {
            let mut lanes = test_lanes(STAGING);
            lanes.oldest = oldest;
            lanes.lanes.insert(0, Lane::new(0, 4096));
            lanes.lanes.insert(1, Lane::new(1, 4096));
            lanes.lanes.insert(2, Lane::new(1, 4096));
            for id in 0..3 {
                for _ in 0..400 {
                    push(&mut lanes, id, Command::Read(QueuedRequest::new(test_req(4096, 0)), None));
                }
                assert_eq!(lanes.submit(id), 400);
            }
            let mut started = [0u32; 3];
            for _ in 0..330 {
                let job = lanes.start().unwrap();
                started[job.lane as usize] += 1;
                lanes.finish(&job, Ok(()));
            }
            assert_eq!(started, if oldest { [30, 300, 0] } else { [30, 150, 150] });
        }
    }

    /// The title's batches, one per queue of one priority, start in the
    /// order they were submitted (the order the title retires them in)
    /// whatever the bytes each queue started before; `fair` keeps the old
    /// order, the queue that started the fewest bytes first.
    #[test]
    fn the_oldest_batch_starts_first() {
        for oldest in [false, true] {
            let mut lanes = test_lanes(STAGING);
            lanes.oldest = oldest;
            let array = new_array(3);
            for id in 0..3 {
                lanes.lanes.insert(id, Lane::new(0, 4096));
            }
            // Queue 2 has started more bytes before: fairness puts it last.
            lanes.lanes.get_mut(&2).unwrap().clock = 1 << 30;
            for (index, id) in [2, 0, 1].into_iter().enumerate() {
                for _ in 0..4 {
                    push(&mut lanes, id, Command::Read(QueuedRequest::new(test_req(4096, 0)), None));
                }
                push(&mut lanes, id, status(array, index as u32));
                assert_eq!(lanes.submit(id), 4);
            }
            let order: Vec<u64> = (0..12)
                .map(|_| {
                    let job = lanes.start().unwrap();
                    lanes.finish(&job, Ok(()));
                    job.lane
                })
                .collect();
            let expected: &[u64] = if oldest {
                &[2, 2, 2, 2, 0, 0, 0, 0, 1, 1, 1, 1]
            } else {
                &[0, 1, 0, 1, 0, 1, 0, 1, 2, 2, 2, 2]
            };
            assert_eq!(order, expected);
            assert!((0..3).all(|i| status_result(array, i) == S_OK));
            release(array);
        }
    }

    /// Within a batch the costliest reads start first; the status entry
    /// still waits for all of them and reports the first failure in the
    /// queue's order, not the order they ran in; the next batch's reads wait
    /// for the batch before.
    #[test]
    fn a_batchs_costliest_reads_start_first() {
        let mut lanes = test_lanes(1 << 30);
        lanes.lanes.insert(0, Lane::new(1, 4096));
        let array = new_array(2);
        let bc7 = 7 << 1;
        let read = |size: u32, options| {
            let request = Request {
                options,
                ..test_req(size, 0)
            };
            Command::Read(QueuedRequest::new(request), None)
        };
        // seq 0: zlib 64 KiB, 1: BC7 4 MiB, 2: plain 16 KiB, 3: BC1 256 KiB,
        // then the status (4).
        let bc1 = 1 << 1;
        for (size, options) in [
            (64 << 10, ZLIB),
            (4 << 20, bc7),
            (16 << 10, 0),
            (256 << 10, bc1),
        ] {
            push(&mut lanes, 0, read(size, options));
        }
        push(&mut lanes, 0, status(array, 0));
        // The next batch: an 8 MiB zlib read (5), costlier than all of the
        // first batch but one, and its status (6).
        push(&mut lanes, 0, read(8 << 20, ZLIB));
        push(&mut lanes, 0, status(array, 1));
        assert_eq!(lanes.submit(0), 5);
        let jobs: Vec<Job> = (0..5).map(|_| lanes.start().unwrap()).collect();
        let seqs: Vec<u64> = jobs.iter().map(|j| j.seq).collect();
        assert_eq!(seqs, [1, 3, 0, 2, 5]);
        let results = || (status_result(array, 0), status_result(array, 1));
        // The plain read (2) fails first, then the zlib one (0): the entry
        // says the zlib one's, first in the queue.
        lanes.finish(&jobs[3], Err(E_INVALIDARG));
        lanes.finish(&jobs[0], Ok(()));
        lanes.finish(&jobs[4], Ok(()));
        assert_eq!(results(), (E_PENDING, E_PENDING));
        lanes.finish(&jobs[2], Err(INVALID_DATA));
        assert_eq!(results(), (E_PENDING, E_PENDING));
        lanes.finish(&jobs[1], Ok(()));
        assert_eq!(results(), (INVALID_DATA, S_OK));
        release(array);
    }

    /// Under `oldest`, within one priority: the oldest batch's read that does
    /// not fit the staging buffer lets at most `MAX_HOL_BYPASS` newer ones
    /// pass, then starts once what is staged drains.
    #[test]
    fn oldest_first_keeps_the_staging_limit_and_the_bypass_cap() {
        let mut lanes = test_lanes(16 << 20);
        for id in 0..3 {
            lanes.lanes.insert(id, Lane::new(0, 64));
        }
        push_read(&mut lanes, 0, 10 << 20);
        let hold = lanes.start().expect("10 MiB hold starts");
        push_read(&mut lanes, 1, 12 << 20);
        for _ in 0..8 {
            push_read(&mut lanes, 2, 2 << 20);
        }
        for _ in 0..MAX_HOL_BYPASS {
            let job = lanes.start().expect("a newer small read passes");
            assert_eq!(job.lane, 2);
            assert!(lanes.staged <= lanes.staging);
            lanes.finish(&job, Ok(()));
        }
        assert!(lanes.start().is_none());
        assert!(lanes.starved);
        lanes.finish(&hold, Ok(()));
        let blocked = lanes
            .start()
            .expect("the oldest batch's read, once drained");
        assert_eq!(blocked.lane, 1);
        lanes.finish(&blocked, Ok(()));
    }

    /// Reads put to the workers by many queues from many threads at once,
    /// with the workers woken one per read (the default; queues of 8 also
    /// submit themselves when full): every read runs and every status entry
    /// is written.
    #[test]
    fn submits_from_many_threads_all_complete() {
        const THREADS: usize = 8;
        const BATCHES: usize = 40;
        let _alone = GLOBAL_SCHEDULER.lock().unwrap_or_else(|e| e.into_inner());
        std::thread::scope(|s| {
            for t in 0..THREADS {
                s.spawn(move || {
                    let (queue, array) = (queue_for_test(), new_array(1));
                    let source: Vec<u8> = (0..4096 + t).map(|i| (i * 31 + t) as u8).collect();
                    let len = source.len();
                    for b in 0..BATCHES {
                        let n = 1 + (b * 7 + t) % 9;
                        let mut out = vec![0u8; len * n];
                        for i in 0..n {
                            let r = Request {
                                options: MEMORY_SOURCE,
                                destination: out[i * len..].as_mut_ptr().cast(),
                                source: source.as_ptr().cast(),
                                ..test_req(len as u32, 0)
                            };
                            enqueue_request(queue, &r);
                        }
                        enqueue_status(queue, array, 0);
                        submit(queue);
                        let since = std::time::Instant::now();
                        while !is_complete(array, 0) {
                            let secs = since.elapsed().as_secs();
                            assert!(secs < 30, "thread {t} batch {b}: a read never ran");
                            std::thread::yield_now();
                        }
                        assert_eq!(status_result(array, 0), S_OK, "thread {t} batch {b}");
                        assert!(out.chunks(len).all(|c| c == source));
                    }
                    close(queue);
                    release(queue);
                    release(array);
                });
            }
        });
    }

    /// larp #5461: a queued read holds its file object, so the title's release
    /// right after enqueueing leaves it alive until the read is done with it;
    /// memory sources and refused options take no reference.
    #[test]
    fn a_queued_read_holds_its_file() {
        let path = std::env::temp_dir().join(format!("larp-dstorage-hold-{}.bin", std::process::id()));
        std::fs::write(&path, [0u8; 16]).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        let readers = readers::Readers::of(&file);
        let file: *mut Instance<File> =
            Instance::create(Object::new("dstorage file", &FILE_VTABLE), File { generation: File::next_generation(), file, readers, id: None }).cast();
        // SAFETY: alive while the test holds a reference.
        let refs = || unsafe { &*file }.refs.load(Ordering::Acquire);
        let read = |options| Request { source: file.cast_const().cast(), ..test_req(16, options) };
        let mut queued = QueuedRequest::new(read(ZLIB));
        assert_eq!(refs(), 2);
        drop(QueuedRequest::new(read(MEMORY_SOURCE)));
        drop(QueuedRequest::new(read(PAGE_DESTINATION)));
        assert_eq!(refs(), 2);
        // The title releases its file; the read's reference keeps it.
        assert_eq!(release(file), 1);
        queued.release_file();
        assert!(queued.source.is_null());
        drop(queued); // nothing left to release
        let _ = std::fs::remove_file(&path);
    }

    /// File reads from many threads through the real workers, woken one per
    /// read, with a staging buffer that holds two of them: most starts are
    /// refused for staging (and pass the head-of-line bypass), and every
    /// worker refused must be woken again when staging is freed. Every read
    /// runs and every status entry is written.
    #[test]
    fn file_reads_under_a_tight_staging_buffer_all_complete() {
        const THREADS: usize = 6;
        const BATCHES: usize = 25;
        const LEN: usize = 48 << 10;
        let _alone = GLOBAL_SCHEDULER.lock().unwrap_or_else(|e| e.into_inner());
        let path = std::env::temp_dir().join(format!("larp-dstorage-{}.bin", std::process::id()));
        let bytes: Vec<u8> = (0..LEN * 8).map(|i| (i * 7 + i / 4096) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        let readers = readers::Readers::of(&file);
        let file = Instance::create(Object::new("dstorage file", &FILE_VTABLE), File { generation: File::next_generation(), file, readers, id: None });
        let file = file as usize; // shared by the threads; released at the end
        let scheduler = scheduler().unwrap();
        let staging = std::mem::replace(&mut scheduler.lock().staging, 2 * LEN as u64 + 1);
        std::thread::scope(|s| {
            for t in 0..THREADS {
                let bytes = &bytes;
                s.spawn(move || {
                    let (queue, array) = (queue_for_test(), new_array(1));
                    for b in 0..BATCHES {
                        let n = 1 + (b * 5 + t) % 6;
                        let mut out = vec![0u8; LEN * n];
                        for i in 0..n {
                            let offset = (((b + i + t) % 8) * LEN) as u64;
                            let r = Request {
                                destination: out[i * LEN..].as_mut_ptr().cast(),
                                source: file as *const c_void,
                                offset,
                                ..test_req(LEN as u32, 0)
                            };
                            enqueue_request(queue, &r);
                        }
                        enqueue_status(queue, array, 0);
                        submit(queue);
                        let since = std::time::Instant::now();
                        while !is_complete(array, 0) {
                            let secs = since.elapsed().as_secs();
                            assert!(secs < 30, "thread {t} batch {b}: a read never ran");
                            std::thread::yield_now();
                        }
                        assert_eq!(status_result(array, 0), S_OK, "thread {t} batch {b}");
                        for i in 0..n {
                            let at = ((b + i + t) % 8) * LEN;
                            assert!(out[i * LEN..][..LEN] == bytes[at..at + LEN]);
                        }
                    }
                    close(queue);
                    release(queue);
                    release(array);
                });
            }
        });
        let mut lanes = scheduler.lock();
        assert_eq!(lanes.staged, 0);
        lanes.staging = staging;
        drop(lanes);
        release(file as *mut Instance<File>);
        let _ = std::fs::remove_file(&path);
    }
}
