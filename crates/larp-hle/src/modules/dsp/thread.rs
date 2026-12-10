//! `LARP_DSP_THREAD=1` (off; A/B): the reverb's convolutions are computed by
//! a thread of ours, as on the console a coprocessor computes them, not on
//! the title's audio thread where they are submitted.
//!
//! Unset, a command is computed where it is submitted
//! ([`super::XDspSubmitCommand`]). Dan measured the four reverb streams at
//! 5.4 of the title's audio thread's 38.5 ms a 49 ms frame, with the thread
//! at 78 % of a processor and late when many sounds played.
//!
//! Set, a convolution stream's submission copies the input block and hands
//! the command over; the thread writes the output, then the result, then
//! the ticket (`completed`), in the order submitted. Every command of such a
//! stream goes to the thread, so its tickets complete in order. A
//! deactivation waits for the stream's commands on their way. Streams that
//! do not convolve complete at once, as unset.
//!
//! From Dan's Nerr fork (larp-dan/nerr-fork eb8337b, GPL-3.0-or-later),
//! fitted to this layer's DSP (its `Submit` lock, which the thread takes for
//! the convolution's state).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use super::{Command, S_OK, Stream, conv};

/// Whether `LARP_DSP_THREAD=1` (asked once).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_DSP_THREAD").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("LARP_DSP_THREAD=1: the reverb's convolutions are computed on a thread of ours");
        }
        on
    })
}

/// A convolution stream's command on its way to [`worker`].
struct Job {
    stream: *const Stream,
    ticket: u32,
    gains: [f32; 2],
    /// A copy of the title's input block; `None` when it gave none (silence).
    input: Option<Box<[f32; conv::BLOCK]>>,
    /// The title's output buffer; null when it gave none (nothing written).
    output: *mut f32,
    at: Instant,
}

// SAFETY: the stream lives until `XDspDeactivate`, which waits for its jobs;
// the output is the title's buffer for this command, written once.
unsafe impl Send for Job {}

struct Queue {
    jobs: VecDeque<Job>,
    /// Input blocks to copy into, so a submission does not allocate once warm.
    blocks: Vec<Box<[f32; conv::BLOCK]>>,
    /// The thread runs; `None` before the first hand-over, `Some(false)` if it could not start.
    started: Option<bool>,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue { jobs: VecDeque::new(), blocks: Vec::new(), started: None });
/// A job was queued.
static WORK: Condvar = Condvar::new();
/// A job was completed.
static IDLE: Condvar = Condvar::new();

fn queue() -> MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner())
}

/// For the audio minute line: convolutions computed, the time from their
/// submission to their completion summed and the longest, and the longest
/// computation, in microseconds.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// [`COUNTS`] as text, reset; `None` unless `LARP_DSP_THREAD=1`.
pub(crate) fn take_line() -> Option<String> {
    if !on() {
        return None;
    }
    let [n, sum, longest, compute] = COUNTS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    Some(format!(
        "{n} convolutions computed by the DSP thread; from submission to completion {} us on average, longest \
         {longest} us (a block lasts 21333 us); the longest computation {compute} us",
        sum / n.max(1)
    ))
}

/// Hands `command`, ticket `ticket` of `stream` (a convolution stream; the
/// caller holds its `submit` lock), to the thread; false when there is no
/// thread (the caller computes it).
pub(super) fn hand(stream: &Stream, command: &Command, ticket: u32) -> bool {
    let mut queue = queue();
    if queue.started.is_none() {
        let started = match std::thread::Builder::new().name("larp audio DSP".into()).spawn(worker) {
            Ok(_) => true,
            Err(e) => {
                tracing::error!("audio DSP: the convolution thread could not start ({e}): computed where submitted");
                false
            }
        };
        queue.started = Some(started);
    }
    if queue.started != Some(true) {
        return false;
    }
    // SAFETY: the title's input buffer holds one block of the stream (1024
    // mono frames); copied, so it is the title's again at once.
    let input = (!command.input.is_null()).then(|| {
        let mut block = queue.blocks.pop().unwrap_or_else(|| Box::new([0.0; conv::BLOCK]));
        block.copy_from_slice(unsafe { &*command.input.cast::<[f32; conv::BLOCK]>() });
        block
    });
    stream.pending.fetch_add(1, Ordering::Release);
    queue.jobs.push_back(Job { stream, ticket, gains: command.gains, input, output: command.output, at: Instant::now() });
    drop(queue);
    WORK.notify_one();
    true
}

/// Waits until the thread has completed every command of `stream`: they
/// write the title's buffers and the stream's status.
pub(super) fn settle(stream: &Stream) {
    let mut queue = queue();
    while stream.pending.load(Ordering::Acquire) != 0 {
        queue = IDLE.wait(queue).unwrap_or_else(|e| e.into_inner());
    }
}

/// The DSP's thread: computes the convolutions in the order submitted.
fn worker() {
    let priority = super::super::audio::audio_worker_start();
    tracing::info!(priority, "audio DSP: convolution thread started (LARP_DSP_THREAD)");
    let mut queue = queue();
    loop {
        let Some(job) = queue.jobs.pop_front() else {
            queue = WORK.wait(queue).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        drop(queue);
        // SAFETY: the stream outlives its pending jobs (`XDspDeactivate` settles them).
        let stream = unsafe { &*job.stream };
        let began = Instant::now();
        {
            let mut submit = stream.submit.lock().unwrap_or_else(|e| e.into_inner());
            if !job.output.is_null() {
                // SAFETY: the title's output buffer holds one block of the
                // stream (1024 mono frames), apart from its input.
                let output = unsafe { std::slice::from_raw_parts_mut(job.output, conv::BLOCK) };
                match (submit.conv.as_mut(), &job.input) {
                    (Some(c), Some(input)) => c.process(input, job.gains, output),
                    _ => output.fill(0.0),
                }
            }
            stream.status.result.store(S_OK, Ordering::Relaxed);
            // Release: the output and the result are seen before the ticket is.
            stream.status.completed.store(job.ticket, Ordering::Release);
        }
        COUNTS[0].fetch_add(1, Ordering::Relaxed);
        let whole = job.at.elapsed().as_micros() as u64;
        COUNTS[1].fetch_add(whole, Ordering::Relaxed);
        COUNTS[2].fetch_max(whole, Ordering::Relaxed);
        COUNTS[3].fetch_max(began.elapsed().as_micros() as u64, Ordering::Relaxed);
        queue = self::queue();
        if let Some(block) = job.input {
            queue.blocks.push(block);
        }
        // (Under the queue's lock: a deactivation waiting for it does not miss it.)
        stream.pending.fetch_sub(1, Ordering::Release);
        IDLE.notify_all();
    }
}
