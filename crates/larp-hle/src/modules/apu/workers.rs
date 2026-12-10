//! `LARP_APU_WORKERS=1` (off; A/B): the audio decoder's commands are run by
//! threads of ours, as the console's audio hardware runs them beside the
//! title's processors, not by the title's audio thread where it queues them.
//!
//! Unset, a command is decoded where it is queued ([`super::XApuEnqueueCommand`]).
//! Dan measured that as a third of the title's audio thread (12.8 of its
//! 38.5 ms a 49 ms frame, the thread at 78 % of a processor), its passes late
//! and the sound crackling when many sounds played at once; with the workers
//! (and `LARP_DSP_THREAD`) the thread was at 49 to 67 %.
//!
//! Set, each connection has [`WORKERS`] threads. A stream's commands run in
//! their order, different streams' beside each other, and the results come
//! out in the order of the commands. The title finds a result for every
//! command it queued, as when they ran at once: a dequeue whose command no
//! thread has begun runs it itself, one whose command a worker is at waits
//! for it. A result's event (`SIGNAL`) is set when the result is there.
//!
//! From Dan's Nerr fork (larp-dan/nerr-fork eb8337b, GPL-3.0-or-later),
//! fitted to this layer's decoder (its kept decode-only decoders and its
//! scratch buffer, its counts of the title's audio work).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

use opus_pure::OpusDecoder;
use windows_sys::Win32::System::Threading::SetEvent;

use super::{
    ACTIVATE, ALREADY_ACTIVE, ApuResult, CommandId, Connection, DEACTIVATE, DECODE_OPUS, E_INVALIDARG, HRESULT,
    INVALID_COMMAND, INVALID_STREAM, NOTIFY, PENDING_RESULTS, PROCESS, Process, QUEUE_FULL, RESET, RESET_DECODER,
    S_OK, SIGNAL, Stream,
};

/// Threads that run the commands of one connection.
const WORKERS: usize = 3;

/// Whether `LARP_APU_WORKERS=1` (asked once).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_APU_WORKERS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("LARP_APU_WORKERS=1: the audio decoder's commands run on threads of ours");
        }
        on
    })
}

/// What a command asks, read from the title's memory when it is queued.
#[derive(Clone, Copy)]
enum Work {
    Activate { channels: u32, start_pitch: f32 },
    Deactivate,
    Reset { decoder_only: bool },
    Notify,
    Process(Process),
}

/// A command queued and not yet dequeued.
struct Job {
    id: CommandId,
    work: Work,
    /// Set once it was run.
    result: Option<ApuResult>,
}

// SAFETY: the raw pointers of a process command are title addresses in the
// connection's memory, read and written by the one thread that runs it.
unsafe impl Send for Job {}

/// A stream's place.
#[derive(Default)]
struct Slot {
    /// Its decoder and converter while it is active (taken out by the
    /// thread that runs a command of its).
    stream: Option<Stream>,
    /// Its commands not yet begun, by their number ([`State::first`]), in order.
    waiting: VecDeque<u64>,
    /// It is in [`State::ready`].
    listed: bool,
    /// A thread runs a command of its: no other begins one.
    running: bool,
}

struct State {
    slots: Vec<Slot>,
    /// Decoders of deactivated decode-only streams, reset, for the next
    /// activations (as `super::State::spare`).
    spare: Vec<OpusDecoder>,
    /// For the command a dequeue of the title's runs itself. Taken while in use.
    scratch: Option<Vec<f32>>,
    /// Results not yet dequeued, per stream.
    queued: Vec<u32>,
    /// The commands not yet dequeued, in their order, and the number of the
    /// first (a command's number is its place among all ever queued).
    jobs: VecDeque<Job>,
    first: u64,
    /// Streams with commands to run that no thread has taken.
    ready: VecDeque<u32>,
    commands: u32,
    dequeued: u32,
    closing: bool,
}

/// A connection's workers and what they share.
pub(super) struct Pool {
    state: Mutex<State>,
    /// A stream has commands to run, or the connection closes.
    work: Condvar,
    /// A command's result is there.
    done: Condvar,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

/// How the title's dequeues found their results, for the audio minute line:
/// there already, run by the dequeue itself, waited for; and the time the
/// title's threads spent waiting (us, summed and longest).
static DEQUEUES: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// [`DEQUEUES`] as text, reset; `None` unless `LARP_APU_WORKERS=1`.
pub(crate) fn take_line() -> Option<String> {
    if !on() {
        return None;
    }
    let [there, ran, waited, wait_sum, wait_us] = DEQUEUES.each_ref().map(|n| n.swap(0, Relaxed));
    Some(format!(
        "{} results dequeued: {there} were there, {ran} the dequeue ran itself, {waited} it waited for a worker \
         ({} ms in all, longest {wait_us} us)",
        there + ran + waited,
        wait_sum / 1000
    ))
}

impl Pool {
    pub(super) fn new(streams: usize, per_stream: usize) -> Pool {
        Pool {
            state: Mutex::new(State {
                slots: (0..streams).map(|_| Slot { waiting: VecDeque::with_capacity(per_stream), ..Slot::default() }).collect(),
                spare: Vec::new(),
                scratch: Some(Vec::new()),
                queued: vec![0; streams],
                jobs: VecDeque::with_capacity(streams * per_stream),
                first: 0,
                ready: VecDeque::with_capacity(streams),
                commands: 0,
                dequeued: 0,
                closing: false,
            }),
            work: Condvar::new(),
            done: Condvar::new(),
            threads: Mutex::new(Vec::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts the workers of `connection`, whose pool this is; it lives
    /// until [`Pool::stop`] has ended them.
    pub(super) fn start(connection: *const Connection) {
        // SAFETY: the connection was just made and is not freed before `stop`.
        let pool = unsafe { (*connection).pool.as_ref() }.expect("a connection with workers");
        let address = connection as usize;
        let mut threads = pool.threads.lock().unwrap_or_else(|e| e.into_inner());
        for n in 0..WORKERS {
            let spawned = std::thread::Builder::new()
                .name(format!("larp Opus decoder {n}"))
                .spawn(move || worker(address as *const Connection, n));
            match spawned {
                Ok(thread) => threads.push(thread),
                // (With none, every command is run by its dequeue.)
                Err(e) => tracing::warn!("audio decoder: a worker thread could not start: {e}"),
            }
        }
    }

    /// Ends the workers: a command at hand is finished, the rest are left.
    pub(super) fn stop(&self) {
        self.lock().closing = true;
        self.work.notify_all();
        let threads = std::mem::take(&mut *self.threads.lock().unwrap_or_else(|e| e.into_inner()));
        for thread in threads {
            let _ = thread.join();
        }
    }

    /// Queues a command for its stream (at most `per_stream` not yet
    /// dequeued); a worker runs it. Refused as without workers: a stream out
    /// of range, a full queue, then a kind this does not know.
    pub(super) fn enqueue(&self, per_stream: u32, command: *const CommandId, id: CommandId, total: *mut u32) -> HRESULT {
        let mut state = self.lock();
        let stream = id.stream as usize;
        if stream >= state.slots.len() {
            return INVALID_STREAM;
        }
        if state.queued[stream] >= per_stream {
            return QUEUE_FULL;
        }
        let work = match id.kind {
            ACTIVATE => {
                // SAFETY: an activate command is this struct.
                let activate = unsafe { command.cast::<super::Activate>().read_unaligned() };
                Work::Activate { channels: activate.channels, start_pitch: activate.start_pitch }
            }
            DEACTIVATE => Work::Deactivate,
            RESET => Work::Reset { decoder_only: id.options & RESET_DECODER != 0 },
            NOTIFY => Work::Notify,
            PROCESS => {
                // The title's audio thread: joins Pro Audio, its gaps counted, as without workers.
                super::super::audio::title_audio_work();
                // SAFETY: a process command is this struct.
                Work::Process(unsafe { command.cast::<Process>().read_unaligned() })
            }
            _ => return INVALID_COMMAND,
        };
        let number = state.first + state.jobs.len() as u64;
        state.jobs.push_back(Job { id, work, result: None });
        state.queued[stream] += 1;
        state.commands = state.commands.wrapping_add(1);
        let slot = &mut state.slots[stream];
        slot.waiting.push_back(number);
        // (A thread that runs the stream now takes this one after it.)
        if !slot.running && !slot.listed {
            slot.listed = true;
            state.ready.push_back(stream as u32);
            self.work.notify_one();
        }
        if !total.is_null() {
            // SAFETY: optional out parameter.
            unsafe { total.write(state.commands) };
        }
        S_OK
    }

    /// The result of the oldest command queued: there for every command
    /// queued (the module's text).
    pub(super) fn dequeue(&self, connection: &Connection, out: *mut ApuResult) -> HRESULT {
        let mut state = self.lock();
        let mut how = 0;
        let mut waited = None::<std::time::Instant>;
        loop {
            let Some(job) = state.jobs.front() else {
                return PENDING_RESULTS;
            };
            if job.result.is_some() {
                break;
            }
            let stream = job.id.stream as usize;
            // Not run and its stream not running: it is the stream's next.
            let scratch = if state.slots[stream].running { None } else { state.scratch.take() };
            if let Some(mut scratch) = scratch {
                how = how.max(1);
                state.slots[stream].running = true;
                let at = std::time::Instant::now();
                state = run(connection, self, state, stream, &mut scratch, 1);
                super::super::audio::count::OPUS.add(at);
                state.scratch = Some(scratch);
            } else {
                how = 2;
                waited.get_or_insert_with(std::time::Instant::now);
                state = self.done.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        }
        DEQUEUES[how].fetch_add(1, Relaxed);
        if let Some(at) = waited {
            let us = at.elapsed().as_micros() as u64;
            DEQUEUES[3].fetch_add(us, Relaxed);
            DEQUEUES[4].fetch_max(us, Relaxed);
        }
        let Some(Job { result: Some(result), .. }) = state.jobs.pop_front() else {
            return PENDING_RESULTS;
        };
        state.first += 1;
        let stream = result.id.stream as usize;
        state.queued[stream] -= 1;
        state.dequeued = state.dequeued.wrapping_add(1);
        // SAFETY: the title passes room for one result.
        unsafe { out.write_unaligned(result) };
        S_OK
    }

    /// The results to dequeue: one for every command queued.
    pub(super) fn result_count(&self, total: *mut u32) -> u32 {
        let state = self.lock();
        if !total.is_null() {
            // SAFETY: optional out parameter.
            unsafe { total.write(state.dequeued) };
        }
        state.jobs.len() as u32
    }
}

/// A thread of the connection's: runs the commands of the streams in
/// [`State::ready`] until the connection closes.
fn worker(connection: *const Connection, n: usize) {
    let priority = super::super::audio::audio_worker_start();
    if n == 0 {
        tracing::info!(priority, threads = WORKERS, "audio decoder: worker threads started (LARP_APU_WORKERS)");
    }
    // SAFETY: the connection outlives its workers (`XApuDisconnect` stops them first).
    let connection = unsafe { &*connection };
    let pool = connection.pool.as_ref().expect("a connection with workers");
    let mut scratch = Vec::new();
    let mut state = pool.lock();
    loop {
        if state.closing {
            return;
        }
        let Some(stream) = state.ready.pop_front() else {
            state = pool.work.wait(state).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        let slot = &mut state.slots[stream as usize];
        slot.listed = false;
        // (Taken meanwhile by a dequeue of the title's, which lists it again
        // if it leaves commands.)
        if slot.running || slot.waiting.is_empty() {
            continue;
        }
        slot.running = true;
        state = run(connection, pool, state, stream as usize, &mut scratch, usize::MAX);
    }
}

/// Runs up to `most` of the waiting commands of `stream`, whose `running`
/// the caller has set, in their order; the lock is not held while one runs.
/// Leaves the stream not running, and listed if commands are left.
fn run<'a>(
    connection: &Connection,
    pool: &'a Pool,
    mut state: MutexGuard<'a, State>,
    stream: usize,
    scratch: &mut Vec<f32>,
    most: usize,
) -> MutexGuard<'a, State> {
    for _ in 0..most {
        let Some(number) = state.slots[stream].waiting.pop_front() else {
            break;
        };
        let job = &state.jobs[(number - state.first) as usize];
        let (id, work) = (job.id, job.work);
        let mut held = state.slots[stream].stream.take();
        drop(state);
        let result = execute(connection, pool, stream, id, work, &mut held, scratch);
        state = pool.lock();
        state.slots[stream].stream = held;
        // (A command not yet run is never dequeued: it is still in the queue.)
        let at = (number - state.first) as usize;
        state.jobs[at].result = Some(result);
        pool.done.notify_all();
        if id.options & SIGNAL != 0 && !connection.event.is_null() {
            // SAFETY: our event.
            unsafe { SetEvent(connection.event) };
        }
    }
    let slot = &mut state.slots[stream];
    slot.running = false;
    if !slot.waiting.is_empty() && !slot.listed {
        slot.listed = true;
        state.ready.push_back(stream as u32);
        pool.work.notify_one();
    }
    state
}

/// One command on its stream (`held`, out of its slot for the while), as
/// `XApuEnqueueCommand` runs it without workers.
fn execute(
    connection: &Connection,
    pool: &Pool,
    stream: usize,
    id: CommandId,
    work: Work,
    held: &mut Option<Stream>,
    scratch: &mut Vec<f32>,
) -> ApuResult {
    let mut result = ApuResult {
        id,
        state: 0,
        state_data: 0,
        usec: 0,
        error: S_OK,
        frames: 0,
        output_length: 0,
        output: std::ptr::null_mut(),
        pitch: 1.0,
        input_length: 0,
        input: std::ptr::null(),
    };
    match work {
        Work::Activate { channels, start_pitch } => {
            tracing::debug!(stream, channels, process = connection.process, "audio stream activated");
            result.error = if held.is_some() {
                ALREADY_ACTIVE
            } else {
                let kept = (connection.process == DECODE_OPUS)
                    .then(|| {
                        let mut state = pool.lock();
                        let at = state.spare.iter().position(|d| d.channels() == channels as usize);
                        at.map(|at| state.spare.swap_remove(at))
                    })
                    .flatten();
                if let Some(decoder) = kept {
                    *held = Some(Stream { decoder: Some(decoder), converter: None });
                    S_OK
                } else {
                    match Stream::new(connection.process, channels, start_pitch) {
                        Some(s) => {
                            *held = Some(s);
                            S_OK
                        }
                        None => {
                            tracing::warn!(stream, channels, process = connection.process, "audio decoder: a stream of these channels is not taken");
                            E_INVALIDARG
                        }
                    }
                }
            };
        }
        Work::Deactivate => {
            if let Some(Stream { decoder: Some(mut d), converter: None }) = held.take()
                && d.reset_state().is_ok()
            {
                pool.lock().spare.push(d);
            }
            #[cfg(feature = "diagnostics")]
            super::opus_log(connection, stream, None);
        }
        Work::Reset { decoder_only } => {
            if let Some(s) = held {
                s.reset(decoder_only);
            }
        }
        Work::Notify => {}
        Work::Process(command) => {
            match held {
                Some(Stream { decoder: Some(d), converter: None }) => {
                    super::process(d, connection.options, &command, scratch, &mut result);
                }
                Some(s) => s.convert(connection, &command, &mut result),
                None => result.error = INVALID_STREAM,
            }
            #[cfg(feature = "diagnostics")]
            super::opus_log(connection, stream, Some(result.frames));
        }
    }
    super::report(&id, connection.process, &result);
    result
}

#[cfg(test)]
mod tests {
    use super::super::tests::{activate, connect_workers, id};
    use super::super::*;

    /// Commands queued in a batch for two streams, run by whichever thread
    /// gets to them, give their results in the order they were queued, and
    /// a stream's commands run in their order (its second output goes on
    /// from its first), as without workers.
    #[test]
    fn batched_commands_give_their_results_in_order() {
        for workers in [false, true] {
            for _ in 0..if workers { 50 } else { 1 } {
                let (handle, base) = connect_workers(CONVERT_PCM, 256, 0, workers);
                let frames = 300usize;
                let samples: Vec<f32> = (0..frames).flat_map(|i| [i as f32, -(i as f32)]).collect();
                // SAFETY: inside the connection memory.
                unsafe { std::ptr::copy_nonoverlapping(samples.as_ptr().cast::<u8>(), base, samples.len() * 4) };
                let process = |stream: u32| Process {
                    id: id(PROCESS, stream),
                    pitch_ramp: 0.0,
                    target_pitch: 1.0,
                    first_frame: 0,
                    frame_count: frames as u32,
                    input_length: (samples.len() * 4) as u32,
                    input: base,
                    output_length: 256 * 2 * 4,
                    output: base.wrapping_add(0x1_0000 * (1 + stream as usize)),
                };
                let queue = |command: *const CommandId| {
                    assert_eq!(XApuEnqueueCommand(handle, command, std::ptr::null_mut()), S_OK);
                };
                let (a0, a1) = (activate(0, 2, 1.0), activate(1, 2, 1.0));
                let (p0, p1) = (process(0), process(1));
                queue((&raw const a0).cast());
                queue((&raw const a1).cast());
                for _ in 0..2 {
                    queue((&raw const p0).cast());
                    queue((&raw const p1).cast());
                }
                assert_eq!(XApuGetResultCount(handle, std::ptr::null_mut()), 6);
                let mut seen = Vec::new();
                for _ in 0..6 {
                    let mut result = std::mem::MaybeUninit::<ApuResult>::zeroed();
                    assert_eq!(XApuDequeueResult(handle, result.as_mut_ptr()), S_OK);
                    // SAFETY: written above.
                    let r = unsafe { result.assume_init() };
                    let (kind, stream, error, given, data) = (r.id.kind, r.id.stream, r.error, r.frames, r.state_data);
                    assert_eq!(error, S_OK);
                    seen.push((kind, stream, given, data & 0xffff));
                }
                // 300 frames in: 299 converted, 256 given; then 300 more: 343 there, 256 given.
                let expected = [
                    (ACTIVATE, 0, 0, 0),
                    (ACTIVATE, 1, 0, 0),
                    (PROCESS, 0, 256, 43),
                    (PROCESS, 1, 256, 43),
                    (PROCESS, 0, 256, 87),
                    (PROCESS, 1, 256, 87),
                ];
                assert_eq!(seen, expected, "workers {workers}");
                let mut result = std::mem::MaybeUninit::<ApuResult>::zeroed();
                assert_eq!(XApuDequeueResult(handle, result.as_mut_ptr()), PENDING_RESULTS);
                assert_eq!(XApuDisconnect(handle), S_OK);
            }
        }
    }

    /// A stream's queue is full at the connection's commands per stream,
    /// with workers as without; a dequeue frees a place.
    #[test]
    fn a_full_queue_is_refused_with_workers_too() {
        for workers in [false, true] {
            let (handle, _) = connect_workers(CONVERT_PCM, 256, 0, workers);
            let notify = id(NOTIFY, 1);
            for _ in 0..4 {
                assert_eq!(XApuEnqueueCommand(handle, (&raw const notify).cast(), std::ptr::null_mut()), S_OK);
            }
            assert_eq!(XApuEnqueueCommand(handle, (&raw const notify).cast(), std::ptr::null_mut()), QUEUE_FULL);
            let mut result = std::mem::MaybeUninit::<ApuResult>::zeroed();
            assert_eq!(XApuDequeueResult(handle, result.as_mut_ptr()), S_OK);
            assert_eq!(XApuEnqueueCommand(handle, (&raw const notify).cast(), std::ptr::null_mut()), S_OK);
            let bad = id(PROCESS, 9);
            assert_eq!(XApuEnqueueCommand(handle, (&raw const bad).cast(), std::ptr::null_mut()), INVALID_STREAM);
            assert_eq!(XApuDisconnect(handle), S_OK);
        }
    }
}
