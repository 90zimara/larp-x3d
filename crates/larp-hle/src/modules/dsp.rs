//! The console's audio DSP (`chad.dll`): streams that convolve blocks of
//! float samples with an impulse response (reverb), or run other block
//! transforms, on a coprocessor.
//!
//! A title connects once with a memory block for the DSP, activates
//! streams, and submits one command per block (gains, an input and an
//! output buffer). Activation hands back a status block whose second word is
//! the ticket of the last completed command and whose fourth is its result;
//! the title checks it one block later and treats a late command as an
//! overrun. Commands complete when submitted here.
//!
//! Mono convolutions of 1024-frame blocks are computed on the CPU ([`conv`]):
//! the only streams the title activates (one wet-only convolution on each
//! channel of its two reverb submixes; four 256-frame mixer blocks make one
//! command, gains 1 and 1, input and output apart). The impulse response is
//! the title's wave asset as stored, in the coprocessor's own layout:
//! 2048-float partitions of interleaved complex bins (a last partition
//! starting with the word 0xFFFFACE1 is a marker, not response), convolved
//! with a ring of the input blocks' spectra. The title's code computes no
//! transform, so the layout is read off the assets, not off the code.
// shortcut: stereo and 512-frame convolutions, and the other block
// transforms, are not computed (the title activates none); their outputs
// are zeros. A command is computed where it is submitted, on the title's
// mixer thread.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use super::xasync::E_INVALIDARG;
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

const CONVOLUTION: u32 = 1;
/// Option bits that need a stereo stream, and one convolution refuses.
const STEREO_OPTIONS: u32 = 2 | 8;
const NOT_FOR_CONVOLUTION: u32 = 4;

/// Impulse response partitions of the convolutions active now, for the audio minute line: each
/// costs its share of every reverb block, computed on the title's mixer thread.
static PARTITIONS: AtomicU32 = AtomicU32::new(0);

pub(crate) fn partitions() -> u32 {
    PARTITIONS.load(Ordering::Relaxed)
}

pub struct Dsp {
    max_streams: u32,
    active: Mutex<u32>,
}

/// What activation describes.
#[repr(C, packed)]
pub struct StreamDesc {
    kind: u32,
    options: u32,
    frames: u32,
    channels: u32,
    ir_floats: u32,
    ir: *const f32,
}

/// The status block a stream's owner polls from other threads: atomics, so
/// a poll never races a submission (DropItLikeItsHot fba29a4a9).
#[repr(C)]
pub struct Status {
    submitted: AtomicU32,
    completed: AtomicU32,
    reserved: AtomicU32,
    result: AtomicI32,
}

const _: () = {
    assert!(size_of::<Status>() == 16);
    assert!(align_of::<Status>() == 4);
    assert!(std::mem::offset_of!(Status, submitted) == 0);
    assert!(std::mem::offset_of!(Status, completed) == 4);
    assert!(std::mem::offset_of!(Status, result) == 12);
};

/// What a submission changes, one at a time.
struct Submit {
    /// The last ticket handed out.
    last: u32,
    /// A mono convolution of 1024-frame blocks, computed here ([`conv`]);
    /// `None` for every other stream, whose output is silence.
    conv: Option<conv::Convolver>,
}

pub struct Stream {
    dsp: *mut Dsp,
    frames: u32,
    channels: u32,
    /// Submissions of one stream from several threads take turns: tickets
    /// go up one by one, the convolution's state is never raced, and each
    /// output is whole before `completed` says so.
    submit: Mutex<Submit>,
    status: Box<Status>,
    /// (`LARP_DSP_THREAD`) A convolution computed by [`thread`]; fixed at activation.
    threaded: bool,
    /// (`LARP_DSP_THREAD`) Its commands handed to [`thread`] and not yet completed.
    pending: AtomicU32,
}

mod thread;

/// The DSP thread's line for the audio minute line (`LARP_DSP_THREAD`).
pub(crate) fn thread_line() -> Option<String> {
    thread::take_line()
}

/// CPU convolution of mono 1024-frame blocks with a partitioned
/// frequency-domain impulse response.
pub mod conv {
    use std::sync::OnceLock;

    /// Frames in one block.
    pub const BLOCK: usize = 1024;
    /// The transform's size, and the floats in one impulse response
    /// partition (bins 0..1024, interleaved re/im).
    const N: usize = 2 * BLOCK;
    /// The first word of a trailing partition that is not response.
    const MARKER: u32 = 0xFFFF_ACE1;
    /// The loudest output sample a block may hold (16x full scale); past it the block is muted.
    const LOUDEST: f32 = 16.0;

    type C = (f32, f32);

    struct Fft {
        /// `(cos, sin)` of 2πk/N for k in 0..N/2.
        twiddles: Vec<C>,
        reversed: Vec<u32>,
    }

    fn fft() -> &'static Fft {
        static FFT: OnceLock<Fft> = OnceLock::new();
        FFT.get_or_init(|| {
            let bits = N.trailing_zeros();
            Fft {
                twiddles: (0..N / 2)
                    .map(|k| {
                        let a = 2.0 * std::f64::consts::PI * k as f64 / N as f64;
                        (a.cos() as f32, a.sin() as f32)
                    })
                    .collect(),
                reversed: (0..N as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect(),
            }
        })
    }

    impl Fft {
        /// In place, unnormalized: forward with e^(-2πi kn/N), inverse
        /// with e^(+2πi kn/N).
        fn run(&self, buf: &mut [C], inverse: bool) {
            for i in 0..N {
                let j = self.reversed[i] as usize;
                if i < j {
                    buf.swap(i, j);
                }
            }
            let mut len = 2;
            while len <= N {
                let half = len / 2;
                let step = N / len;
                for start in (0..N).step_by(len) {
                    for j in 0..half {
                        let (c, s) = self.twiddles[j * step];
                        let (wr, wi) = if inverse { (c, s) } else { (c, -s) };
                        let (br, bi) = buf[start + j + half];
                        let t = (br * wr - bi * wi, br * wi + bi * wr);
                        let a = buf[start + j];
                        buf[start + j] = (a.0 + t.0, a.1 + t.1);
                        buf[start + j + half] = (a.0 - t.0, a.1 - t.1);
                    }
                }
                len *= 2;
            }
        }
    }

    /// `LARP_DSP_REAL_FFT=1` (off): a block's two transforms as half-size (1024-point) complex
    /// transforms of the real signal packed in pairs, with a pack or unpack of the spectrum
    /// (gamingwithhomie #1824 by way of uwutaube's PR #272): about half the transform work. The
    /// same spectra and output up to float rounding; off, the 2048-point transforms as before.
    fn real_fft_on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = std::env::var("LARP_DSP_REAL_FFT").is_ok_and(|v| v.trim() == "1");
            if on {
                tracing::info!("audio DSP: reverb transforms as half-size real transforms (LARP_DSP_REAL_FFT=1)");
            }
            on
        })
    }

    /// Half-size complex transform length for the `N`-point real transform.
    const M: usize = BLOCK;

    struct RealFft {
        /// `(cos, sin)` of 2πk/M for k in 0..M/2 (the M-point complex transform).
        twiddles: Vec<C>,
        /// Bit-reversal permutation for M.
        reversed: Vec<u16>,
        /// `(cos, sin)` of 2πk/N for k in 0..=M/2 (the real pack and unpack).
        real_twiddles: Vec<C>,
    }

    fn real_fft() -> &'static RealFft {
        static FFT: OnceLock<RealFft> = OnceLock::new();
        FFT.get_or_init(|| {
            let bits = M.trailing_zeros();
            let turn = |k: usize, n: usize| {
                let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
                (a.cos() as f32, a.sin() as f32)
            };
            RealFft {
                twiddles: (0..M / 2).map(|k| turn(k, M)).collect(),
                reversed: (0..M as u32).map(|i| (i.reverse_bits() >> (32 - bits)) as u16).collect(),
                real_twiddles: (0..=M / 2).map(|k| turn(k, N)).collect(),
            }
        })
    }

    impl RealFft {
        /// In place, unnormalized, `M` points.
        fn run(&self, buf: &mut [C], inverse: bool) {
            for i in 0..M {
                let j = self.reversed[i] as usize;
                if i < j {
                    buf.swap(i, j);
                }
            }
            let mut len = 2;
            while len <= M {
                let half = len / 2;
                let step = M / len;
                for start in (0..M).step_by(len) {
                    for j in 0..half {
                        let (c, s) = self.twiddles[j * step];
                        let (wr, wi) = if inverse { (c, s) } else { (c, -s) };
                        let (br, bi) = buf[start + j + half];
                        let t = (br * wr - bi * wi, br * wi + bi * wr);
                        let a = buf[start + j];
                        buf[start + j] = (a.0 + t.0, a.1 + t.1);
                        buf[start + j + half] = (a.0 - t.0, a.1 - t.1);
                    }
                }
                len *= 2;
            }
        }

        /// Bins 0..BLOCK of the `N`-point transform of `input` followed by `BLOCK` zeros, into
        /// `slot` (interleaved re/im, as [`Fft::run`]'s first `BLOCK` bins). `work`: `M` long.
        fn forward(&self, input: &[f32; BLOCK], work: &mut [C], slot: &mut [f32]) {
            let x = |v: f32| if v.is_finite() { v } else { 0.0 };
            for i in 0..BLOCK / 2 {
                work[i] = (x(input[2 * i]), x(input[2 * i + 1]));
            }
            work[BLOCK / 2..M].fill((0.0, 0.0));
            self.run(work, false);
            slot[0] = work[0].0 + work[0].1;
            slot[1] = 0.0;
            slot[M] = work[M / 2].0;
            slot[M + 1] = -work[M / 2].1;
            for k in 1..M / 2 {
                let (ar, ai) = work[k];
                let (br, bi) = work[M - k];
                let (er, ei) = (0.5 * (ar + br), 0.5 * (ai - bi));
                let (or, oi) = (0.5 * (ai + bi), 0.5 * (br - ar));
                let (c, s) = self.real_twiddles[k];
                let (tr, ti) = (or * c + oi * s, oi * c - or * s);
                slot[2 * k] = er + tr;
                slot[2 * k + 1] = ei + ti;
                slot[2 * (M - k)] = er - tr;
                slot[2 * (M - k) + 1] = ti - ei;
            }
        }

        /// The real `N`-point inverse of the Hermitian spectrum whose bins 0..BLOCK are `acc`
        /// (bin `BLOCK` zero; bin 0's imaginary part left out, as the real part of the full
        /// inverse leaves it), unnormalized: `work[n]` is samples `2n` and `2n + 1`.
        fn inverse(&self, acc: &[C], work: &mut [C]) {
            work[0] = (acc[0].0, acc[0].0);
            work[M / 2] = (2.0 * acc[M / 2].0, -2.0 * acc[M / 2].1);
            for k in 1..M / 2 {
                let (yr, yi) = acc[k];
                let (zr, zi) = acc[M - k];
                let (er, ei) = (yr + zr, yi - zi);
                let (dr, di) = (yr - zr, yi + zi);
                let (c, s) = self.real_twiddles[k];
                let (or, oi) = (dr * c - di * s, dr * s + di * c);
                work[k] = (er - oi, ei + or);
                work[M - k] = (er + oi, or - ei);
            }
            self.run(work, true);
        }
    }

    /// Which half of its `N`-sample transform a partition's response sits in, read off the
    /// response at activation. A block's input fills the first half (the second is zeros), so
    /// each block's convolution is `N` samples long: one half is this block's output, the other
    /// spills into the next block's (overlap-add).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Layout {
        /// Response in the second half (a block's delay built in): this block's output is the
        /// second half, the first half spills into the next.
        Late,
        /// Response in the first half: the first half is this block's, the second spills.
        Early,
        /// Neither half clearly, or `LARP_AUDIO_REVERB_OVERLAP=0`: the second half alone, as up
        /// to 1.2.4 (the spill dropped, a jump at every block edge).
        Second,
    }

    /// Energy share of the response's second halves (the first 4 partitions; the rest decay
    /// alike) and the layout it says: a half needs 90 %.
    fn layout(ir: &[f32], partitions: usize) -> (Layout, f32) {
        let fft = fft();
        let mut work = vec![(0.0f32, 0.0f32); N];
        let (mut first, mut second) = (0f64, 0f64);
        for h in ir.chunks_exact(N).take(partitions.min(4)) {
            // Bin 0's second word may carry the Nyquist bin; both are left out here.
            work[0] = (h[0], 0.0);
            work[BLOCK] = (0.0, 0.0);
            for b in 1..BLOCK {
                work[b] = (h[2 * b], h[2 * b + 1]);
                work[N - b] = (h[2 * b], -h[2 * b + 1]);
            }
            fft.run(&mut work, true);
            first += work[..BLOCK].iter().map(|s| f64::from(s.0).powi(2)).sum::<f64>();
            second += work[BLOCK..].iter().map(|s| f64::from(s.0).powi(2)).sum::<f64>();
        }
        let share = if first + second > 0.0 { (second / (first + second)) as f32 } else { 0.5 };
        let layout = match share {
            s if s >= 0.9 => Layout::Late,
            s if s <= 0.1 => Layout::Early,
            _ => Layout::Second,
        };
        (layout, share)
    }

    pub struct Convolver {
        /// The response's partitions, `N` floats each.
        ir: Vec<f32>,
        /// The last `partitions` input spectra (bins 0..1024, interleaved),
        /// the newest at `pos`.
        ring: Vec<f32>,
        pos: usize,
        partitions: usize,
        work: Vec<C>,
        acc: Vec<C>,
        layout: Layout,
        late_share: f32,
        /// The last block's spill into this one, unscaled.
        spill: Vec<f32>,
        /// [`real_fft_on`] at activation.
        real: bool,
    }

    impl Convolver {
        /// From the title's impulse response; `None` if it holds no whole
        /// partition of response. `overlap`: `LARP_AUDIO_REVERB_OVERLAP`.
        pub fn new(ir: &[f32], overlap: bool) -> Option<Self> {
            let mut partitions = ir.len() / N;
            if partitions > 0 && ir[(partitions - 1) * N].to_bits() == MARKER {
                partitions -= 1;
            }
            if partitions == 0 {
                return None;
            }
            // A response with NaN or infinity would poison every block it touches for good: refused
            // (the voice then has no reverb).
            if ir[..partitions * N].iter().any(|v| !v.is_finite()) {
                return None;
            }
            let ir = ir[..partitions * N].to_vec();
            let (found, late_share) = layout(&ir, partitions);
            Some(Self {
                ir,
                ring: vec![0.0; partitions * N],
                pos: 0,
                partitions,
                work: vec![(0.0, 0.0); N],
                acc: vec![(0.0, 0.0); BLOCK],
                layout: if overlap { found } else { Layout::Second },
                late_share,
                spill: vec![0.0; BLOCK],
                real: real_fft_on(),
            })
        }

        /// The same with the half-size real transforms on or off (`LARP_DSP_REAL_FFT`), for tests.
        #[cfg(test)]
        pub fn with_real_fft(mut self, real: bool) -> Self {
            self.real = real;
            self
        }

        pub fn partitions(&self) -> usize {
            self.partitions
        }

        pub fn layout(&self) -> Layout {
            self.layout
        }

        pub fn late_share(&self) -> f32 {
            self.late_share
        }

        /// One block: `output` is the convolution's 1024 samples for this block (with the last
        /// block's spill, [`Layout`]), scaled by the gain ramping from `gains[0]` to `gains[1]`.
        pub fn process(&mut self, input: &[f32; BLOCK], gains: [f32; 2], output: &mut [f32]) {
            let fft = fft();
            let work = &mut self.work;
            if self.real {
                // (non-finite input samples are silence there too)
                real_fft().forward(input, &mut work[..M], &mut self.ring[self.pos * N..][..N]);
            } else {
                // A non-finite input sample is silence: it would stay in the ring for `partitions` blocks.
                for (w, &x) in work[..BLOCK].iter_mut().zip(input) {
                    *w = (if x.is_finite() { x } else { 0.0 }, 0.0);
                }
                work[BLOCK..].fill((0.0, 0.0));
                fft.run(work, false);
                let slot = &mut self.ring[self.pos * N..][..N];
                for (b, &(re, im)) in work[..BLOCK].iter().enumerate() {
                    slot[2 * b] = re;
                    slot[2 * b + 1] = im;
                }
            }

            self.acc.fill((0.0, 0.0));
            for k in 0..self.partitions {
                let t = (self.pos + self.partitions - k) % self.partitions;
                let x = &self.ring[t * N..][..N];
                let h = &self.ir[k * N..][..N];
                for (b, acc) in self.acc.iter_mut().enumerate() {
                    let (xr, xi) = (x[2 * b], x[2 * b + 1]);
                    let (hr, hi) = (h[2 * b], h[2 * b + 1]);
                    acc.0 += xr * hr - xi * hi;
                    acc.1 += xr * hi + xi * hr;
                }
            }

            // Sample `i` of the inverse: `work[i].0`, or with the real transforms `work[i / 2]`'s
            // half `i % 2`.
            let real = self.real;
            if real {
                real_fft().inverse(&self.acc, &mut work[..M]);
            } else {
                work[..BLOCK].copy_from_slice(&self.acc);
                work[BLOCK] = (0.0, 0.0);
                for b in 1..BLOCK {
                    let (re, im) = self.acc[b];
                    work[N - b] = (re, -im);
                }
                fft.run(work, true);
            }
            let sample = |work: &[C], i: usize| {
                if real {
                    let pair = work[i / 2];
                    if i.is_multiple_of(2) { pair.0 } else { pair.1 }
                } else {
                    work[i].0
                }
            };

            let scale = 2.0 / N as f32;
            let [g0, g1] = gains;
            let (own, spills) = match self.layout {
                Layout::Late => (BLOCK, Some(0)),
                Layout::Early => (0, Some(BLOCK)),
                Layout::Second => (BLOCK, None),
            };
            for (i, out) in output[..BLOCK].iter_mut().enumerate() {
                let g = g0 + (g1 - g0) * i as f32 / BLOCK as f32;
                let mut y = sample(work, own + i);
                if let Some(at) = spills {
                    y += self.spill[i];
                    self.spill[i] = sample(work, at + i);
                }
                *out = y * scale * g;
            }
            // Still non-finite or far past full scale (a gain or a bad spectrum): this block is
            // silence and the convolution starts again, so the mix never takes a NaN.
            if output[..BLOCK].iter().any(|y| !y.is_finite() || y.abs() > LOUDEST) {
                output[..BLOCK].fill(0.0);
                self.ring.fill(0.0);
                self.spill.fill(0.0);
            }
            self.pos = (self.pos + 1) % self.partitions;
        }
    }
}

/// One block of work.
#[repr(C)]
pub struct Command {
    gains: [f32; 2],
    input: *const f32,
    output: *mut f32,
    reserved: u64,
}

pub extern "system" fn XDspConnectWithMaximumStreamLimit(
    base: *mut c_void,
    base_length: u32,
    ir_seconds: u32,
    max_streams: u32,
    max_channels: u32,
    out: *mut *mut Dsp,
) -> HRESULT {
    if base.is_null()
        || !(0x1_0000..=0x1F40_0000).contains(&base_length)
        || ir_seconds > 0x80
        || max_streams > 0x100
        || max_channels > 2
    {
        return E_INVALIDARG;
    }
    if out.is_null() {
        return E_POINTER;
    }
    tracing::debug!(
        base_length,
        ir_seconds,
        max_streams,
        max_channels,
        "audio DSP: connected"
    );
    let dsp = Box::new(Dsp {
        max_streams,
        active: Mutex::new(0),
    });
    // SAFETY: checked non-null.
    unsafe { out.write(Box::into_raw(dsp)) };
    S_OK
}

pub extern "system" fn XDspDisconnect(dsp: *mut Dsp) -> HRESULT {
    if dsp.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XDspConnectWithMaximumStreamLimit`; disconnected
    // once, after its streams.
    drop(unsafe { Box::from_raw(dsp) });
    S_OK
}

fn valid(desc: &StreamDesc) -> bool {
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    let shape = if kind == CONVOLUTION {
        (1..=2).contains(&channels)
            && matches!(frames, 0x200 | 0x400)
            && options & NOT_FOR_CONVOLUTION == 0
    } else {
        channels == 1 && matches!(frames, 0x200 | 0x400 | 0x800)
    };
    shape && (options & STEREO_OPTIONS == 0 || channels == 2)
}

pub extern "system" fn XDspActivate(
    dsp: *mut Dsp,
    desc: *const StreamDesc,
    status: *mut *const Status,
    stream: *mut *mut Stream,
) -> HRESULT {
    if status.is_null() || stream.is_null() {
        return E_POINTER;
    }
    if dsp.is_null() || desc.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes its description.
    let desc = unsafe { &*desc };
    if !valid(desc) {
        return E_INVALIDARG;
    }
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    tracing::trace!(
        kind,
        options,
        frames,
        channels,
        "audio DSP stream: activated"
    );
    {
        // SAFETY: a connection from `XDspConnectWithMaximumStreamLimit`.
        let dsp = unsafe { &*dsp };
        let mut active = dsp.active.lock().unwrap_or_else(|e| e.into_inner());
        if *active >= dsp.max_streams {
            return E_OUTOFMEMORY;
        }
        *active += 1;
    }
    // `LARP_AUDIO_REVERB=0`: the convolutions are wet only, so silence takes the reverb out.
    let conv = if super::audio::reverb() && kind == CONVOLUTION && channels == 1 && frames == conv::BLOCK as u32 {
        let (ir, ir_floats) = (desc.ir, desc.ir_floats);
        // SAFETY: the title's impulse response, `ir_floats` floats, read
        // (copied) here at activation as the hardware takes it.
        let ir = (!ir.is_null() && ir_floats != 0)
            .then(|| unsafe { std::slice::from_raw_parts(ir, ir_floats as usize) });
        ir.and_then(|ir| conv::Convolver::new(ir, super::audio::reverb_overlap()))
    } else {
        None
    };
    let partitions = conv.as_ref().map_or(0, |c| c.partitions() as u32);
    PARTITIONS.fetch_add(partitions, Ordering::Relaxed);
    let threaded = conv.is_some() && thread::on();
    {
        static SAID: AtomicU32 = AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 32 {
            let layout = conv.as_ref().map(|c| c.layout());
            let late_share = conv.as_ref().map_or(0.0, |c| c.late_share());
            tracing::info!(
                kind,
                options,
                frames,
                channels,
                partitions,
                ?layout,
                late_share,
                "audio DSP stream activated (the first 32 are logged; layout: where the response sits,                  late_share: its energy in the transform's second half)"
            );
        }
    }
    let new = Box::new(Stream {
        dsp,
        frames: desc.frames,
        channels: desc.channels,
        submit: Mutex::new(Submit { last: 0, conv }),
        status: Box::new(Status {
            submitted: AtomicU32::new(0),
            completed: AtomicU32::new(0),
            reserved: AtomicU32::new(0),
            result: AtomicI32::new(S_OK),
        }),
        threaded,
        pending: AtomicU32::new(0),
    });
    let raw = Box::into_raw(new);
    // SAFETY: checked non-null; `raw` lives until `XDspDeactivate`, and the
    // status pointer is taken after the box gave up ownership.
    unsafe {
        status.write(std::ptr::from_ref(&*(*raw).status));
        stream.write(raw);
    }
    S_OK
}

pub extern "system" fn XDspDeactivate(stream: *mut Stream) -> HRESULT {
    if stream.is_null() {
        return E_INVALIDARG;
    }
    // (`LARP_DSP_THREAD`) Its commands on their way are completed first.
    // SAFETY: a stream from `XDspActivate`, not yet deactivated.
    if unsafe { &*stream }.threaded {
        thread::settle(unsafe { &*stream });
    }
    // SAFETY: made by `XDspActivate`; deactivated once.
    let stream = unsafe { Box::from_raw(stream) };
    // SAFETY: the connection outlives its streams.
    let dsp = unsafe { &*stream.dsp };
    let partitions = stream.submit.lock().unwrap_or_else(|e| e.into_inner()).conv.as_ref().map_or(0, |c| c.partitions());
    PARTITIONS.fetch_sub(partitions as u32, Ordering::Relaxed);
    *dsp.active.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
    S_OK
}

/// Completes the command at once: a mono 1024-frame convolution's output is
/// computed ([`conv`]); any other stream's is silence.
pub extern "system" fn XDspSubmitCommand(
    stream: *mut Stream,
    command: *const Command,
    ticket: *mut u32,
) -> HRESULT {
    if stream.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: a stream from `XDspActivate`, the title's command; shared, as
    // other threads poll its status.
    let (stream, command) = unsafe { (&*stream, &*command) };
    super::audio::title_audio_work();
    let at = std::time::Instant::now();
    let mut submit = stream.submit.lock().unwrap_or_else(|e| e.into_inner());
    let next = submit.last.wrapping_add(1);
    submit.last = next;
    stream.status.submitted.store(next, Ordering::Release);
    // (`LARP_DSP_THREAD`) A convolution goes to the DSP thread, which completes its ticket.
    if stream.threaded && thread::hand(stream, command, next) {
        drop(submit);
        super::audio::count::DSP.add(at);
        if !ticket.is_null() {
            // SAFETY: optional out parameter.
            unsafe { ticket.write(next) };
        }
        return S_OK;
    }
    if !command.output.is_null() {
        if let (Some(c), false) = (submit.conv.as_mut(), command.input.is_null()) {
            // SAFETY: the title's input and output buffers each hold one
            // block of the stream (1024 mono frames) and are apart.
            let (input, output) = unsafe {
                (
                    &*command.input.cast::<[f32; conv::BLOCK]>(),
                    std::slice::from_raw_parts_mut(command.output, conv::BLOCK),
                )
            };
            c.process(input, command.gains, output);
        } else {
            let samples = (stream.frames * stream.channels) as usize;
            // SAFETY: the title's output buffer holds one block of the stream.
            unsafe { std::ptr::write_bytes(command.output, 0, samples) };
        }
    }
    stream.status.result.store(S_OK, Ordering::Relaxed);
    // Release: the output and the result are seen before the ticket is.
    stream.status.completed.store(next, Ordering::Release);
    drop(submit);
    super::audio::count::DSP.add(at);
    if !ticket.is_null() {
        // SAFETY: optional out parameter.
        unsafe { ticket.write(next) };
    }
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dsp",
        dlls: &["chad.dll"],
        exports: vec![
            hle_export!(XDspConnectWithMaximumStreamLimit),
            hle_export!(XDspDisconnect),
            hle_export!(XDspActivate),
            hle_export!(XDspDeactivate),
            hle_export!(XDspSubmitCommand),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mono 1024-frame convolution is computed while `LARP_AUDIO_REVERB` is on (the
    /// default); off, the stream has no convolver and its output is silence (the branch every
    /// other stream takes).
    #[test]
    fn a_convolution_is_computed_while_the_reverb_is_on() {
        assert!(super::super::audio::reverb(), "default");
        let mut base = vec![0u8; 0x10_0000];
        let mut dsp = std::ptr::null_mut();
        assert_eq!(
            XDspConnectWithMaximumStreamLimit(base.as_mut_ptr().cast(), 0x10_0000, 24, 4, 2, &mut dsp),
            S_OK
        );
        // One partition: the spectrum of an impulse a block late (bin k is (-1)^k), which
        // puts the input out as it came in.
        let ir: Vec<f32> = (0..conv::BLOCK).flat_map(|k| [if k % 2 == 0 { 1.0 } else { -1.0 }, 0.0]).collect();
        let desc = StreamDesc {
            kind: CONVOLUTION,
            options: 0,
            frames: conv::BLOCK as u32,
            channels: 1,
            ir_floats: ir.len() as u32,
            ir: ir.as_ptr(),
        };
        let (mut status, mut stream) = (std::ptr::null(), std::ptr::null_mut());
        assert_eq!(XDspActivate(dsp, &desc, &mut status, &mut stream), S_OK);
        let input = [0.5f32; conv::BLOCK];
        let mut output = vec![0f32; conv::BLOCK];
        let command = Command {
            gains: [1.0, 1.0],
            input: input.as_ptr(),
            output: output.as_mut_ptr(),
            reserved: 0,
        };
        assert_eq!(XDspSubmitCommand(stream, &command, std::ptr::null_mut()), S_OK);
        assert!(output.iter().any(|&s| s.abs() > 0.1), "the reverb was not computed");
        assert_eq!(XDspDeactivate(stream), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }

    /// (`LARP_DSP_THREAD`) The DSP thread writes the same output as a submission computing it
    /// where it is made, completes the tickets in order, and a deactivation waits for a
    /// convolution on its way, which writes the title's buffer.
    #[test]
    fn a_threaded_convolution_matches_one_computed_where_submitted() {
        let mut base = vec![0u8; 0x10_0000];
        let mut dsp = std::ptr::null_mut();
        assert_eq!(
            XDspConnectWithMaximumStreamLimit(base.as_mut_ptr().cast(), 0x10_0000, 24, 4, 2, &mut dsp),
            S_OK
        );
        let ir: Vec<f32> = (0..2 * conv::BLOCK).flat_map(|k| [(((k * 7919) % 97) as f32 / 97.0 - 0.5) * 0.01, 0.0]).collect();
        let desc = StreamDesc {
            kind: CONVOLUTION,
            options: 0,
            frames: conv::BLOCK as u32,
            channels: 1,
            ir_floats: ir.len() as u32,
            ir: ir.as_ptr(),
        };
        let activate = |threaded: bool| {
            let (mut status, mut stream) = (std::ptr::null(), std::ptr::null_mut());
            assert_eq!(XDspActivate(dsp, &desc, &mut status, &mut stream), S_OK);
            // SAFETY: just activated, nothing submitted yet.
            unsafe { (*stream).threaded = threaded };
            (status, stream)
        };
        let ((_, inline), (status, threaded)) = (activate(false), activate(true));
        let blocks: Vec<Vec<f32>> =
            (0..6).map(|b| (0..conv::BLOCK).map(|i| ((i * 31 + b * 17) % 101) as f32 / 101.0 - 0.5).collect()).collect();
        // SAFETY: the status lives until the stream is deactivated below.
        let completed = unsafe { &(*status).completed };
        for block in &blocks {
            let mut want = vec![0f32; conv::BLOCK];
            let mut got = vec![0f32; conv::BLOCK];
            let command = |output: &mut Vec<f32>| Command { gains: [0.7, 0.9], input: block.as_ptr(), output: output.as_mut_ptr(), reserved: 0 };
            assert_eq!(XDspSubmitCommand(inline, &command(&mut want), std::ptr::null_mut()), S_OK);
            let mut ticket = 0;
            assert_eq!(XDspSubmitCommand(threaded, &command(&mut got), &mut ticket), S_OK);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while completed.load(Ordering::Acquire) != ticket {
                assert!(std::time::Instant::now() < deadline, "the convolution was not completed");
                std::thread::yield_now();
            }
            assert_eq!(want, got, "the same output as computed where submitted");
        }
        // (Not a number until written.)
        let mut last = vec![f32::NAN; conv::BLOCK];
        let command = Command { gains: [1.0, 1.0], input: blocks[0].as_ptr(), output: last.as_mut_ptr(), reserved: 0 };
        assert_eq!(XDspSubmitCommand(threaded, &command, std::ptr::null_mut()), S_OK);
        assert_eq!(XDspDeactivate(threaded), S_OK);
        assert!(last.iter().all(|s| s.is_finite()), "deactivated before its last block was written");
        assert_eq!(XDspDeactivate(inline), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }

    /// Submissions to one stream from several threads at once each get their own ticket, one
    /// to the total, and the status ends at the last (DropItLikeItsHot fba29a4a9's case).
    #[test]
    fn concurrent_submissions_get_one_ticket_each() {
        const THREADS: usize = 8;
        const EACH: usize = 2_000;
        let mut base = vec![0u8; 0x10_0000];
        let mut dsp = std::ptr::null_mut();
        assert_eq!(
            XDspConnectWithMaximumStreamLimit(base.as_mut_ptr().cast(), 0x10_0000, 24, 4, 2, &mut dsp),
            S_OK
        );
        let desc = StreamDesc {
            kind: 2,
            options: 0,
            frames: 0x200,
            channels: 1,
            ir_floats: 0,
            ir: std::ptr::null(),
        };
        let (mut status, mut stream) = (std::ptr::null(), std::ptr::null_mut());
        assert_eq!(XDspActivate(dsp, &desc, &mut status, &mut stream), S_OK);
        let at = stream as usize;
        let mut tickets: Vec<u32> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|_| {
                    scope.spawn(move || {
                        let mut output = vec![1.0f32; 0x200];
                        let command = Command {
                            gains: [1.0, 1.0],
                            input: std::ptr::null(),
                            output: output.as_mut_ptr(),
                            reserved: 0,
                        };
                        (0..EACH)
                            .map(|_| {
                                let mut ticket = 0;
                                assert_eq!(XDspSubmitCommand(at as *mut Stream, &command, &mut ticket), S_OK);
                                assert!(output.iter().all(|&s| s == 0.0), "silence before the ticket");
                                ticket
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
        });
        tickets.sort_unstable();
        let total = (THREADS * EACH) as u32;
        assert_eq!(tickets, (1..=total).collect::<Vec<_>>());
        // SAFETY: the status lives until the stream is deactivated below.
        let status = unsafe { &*status };
        assert_eq!(status.submitted.load(Ordering::Acquire), total);
        assert_eq!(status.completed.load(Ordering::Acquire), total);
        assert_eq!(status.result.load(Ordering::Acquire), S_OK);
        assert_eq!(XDspDeactivate(stream), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }

    /// A response of delayed taps (so the output is known) over three partitions, stored with
    /// each partition's taps in the transform's second half (`late`) or its first: the output is
    /// the input convolved with it across block edges (a tap 700 samples in reaches 700 samples
    /// back into the block before), at twice the level (the title's scale, 2/N on half a
    /// spectrum). Without the overlap (`LARP_AUDIO_REVERB_OVERLAP=0`, 1.2.4) the part reaching
    /// back is missing (#233's crackle with the reverb on).
    fn convolve_taps(late: bool, overlap: bool) -> f32 {
        const B: usize = conv::BLOCK;
        let taps = [(3, 1.0), (700, -0.6), (B + 5, 0.5), (2 * B + 1000, 0.25)];
        let spectrum = |at: usize, gain: f64| {
            (0..B).flat_map(move |k| {
                let a = -2.0 * std::f64::consts::PI * (k * at) as f64 / (2 * B) as f64;
                [a.cos() * gain, a.sin() * gain]
            })
        };
        let mut ir = vec![0f64; 3 * 2 * B];
        for &(tap, gain) in &taps {
            let at = tap % B + if late { B } else { 0 };
            for (i, v) in spectrum(at, gain).enumerate() {
                ir[tap / B * 2 * B + i] += v;
            }
        }
        let ir: Vec<f32> = ir.into_iter().map(|v| v as f32).collect();
        let mut c = conv::Convolver::new(&ir, overlap).unwrap();
        let want_layout = match (overlap, late) {
            (false, _) => conv::Layout::Second,
            (true, true) => conv::Layout::Late,
            (true, false) => conv::Layout::Early,
        };
        assert_eq!(c.layout(), want_layout);
        let signal: Vec<f32> = (0..5 * B).map(|i| (i as f32 * 0.003).sin() + 0.3 * (i as f32 * 0.071).cos()).collect();
        let mut out = vec![0f32; B];
        let mut worst = 0f32;
        for (j, block) in signal.chunks_exact(B).enumerate() {
            c.process(block.try_into().unwrap(), [1.0, 1.0], &mut out);
            for (i, &got) in out.iter().enumerate() {
                let t = j * B + i;
                let want: f32 = taps.iter().filter(|&&(tap, _)| tap <= t).map(|&(tap, g)| 2.0 * g as f32 * signal[t - tap]).sum();
                worst = worst.max((got - want).abs());
            }
        }
        worst
    }

    /// `LARP_DSP_REAL_FFT=1`'s half-size real transforms give the 2048-point transforms' output
    /// (float rounding apart) for every layout, a random response and input with a non-finite sample.
    #[test]
    fn the_real_transforms_give_the_full_transforms_output() {
        const B: usize = conv::BLOCK;
        let mut x = 0x2545_f491u32;
        let mut rand = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as f32 / u32::MAX as f32 - 0.5
        };
        let ir: Vec<f32> = (0..3 * 2 * B).map(|_| rand() * 0.05).collect();
        let mut signal: Vec<f32> = (0..6 * B).map(|_| rand()).collect();
        signal[B + 17] = f32::NAN;
        for overlap in [false, true] {
            let mut old = conv::Convolver::new(&ir, overlap).unwrap().with_real_fft(false);
            let mut new = conv::Convolver::new(&ir, overlap).unwrap().with_real_fft(true);
            let (mut a, mut b) = (vec![0f32; B], vec![0f32; B]);
            let mut worst = 0f32;
            for block in signal.chunks_exact(B) {
                old.process(block.try_into().unwrap(), [0.7, 1.1], &mut a);
                new.process(block.try_into().unwrap(), [0.7, 1.1], &mut b);
                let peak = a.iter().fold(0f32, |m, v| m.max(v.abs())).max(1e-3);
                worst = worst.max(a.iter().zip(&b).map(|(p, q)| (p - q).abs()).fold(0f32, f32::max) / peak);
            }
            assert!(worst < 1e-4, "overlap {overlap}: worst relative difference {worst}");
        }
        for late in [false, true] {
            let mut ir = vec![0f64; 2 * B];
            for k in 0..B {
                let at = 5 + if late { B } else { 0 };
                let a = -2.0 * std::f64::consts::PI * (k * at) as f64 / (2 * B) as f64;
                ir[2 * k] = a.cos();
                ir[2 * k + 1] = a.sin();
            }
            let ir: Vec<f32> = ir.into_iter().map(|v| v as f32).collect();
            let mut c = conv::Convolver::new(&ir, true).unwrap().with_real_fft(true);
            let mut out = vec![0f32; B];
            let blocks: Vec<f32> = (0..2 * B).map(|i| (i as f32 * 0.01).sin()).collect();
            for (j, block) in blocks.chunks_exact(B).enumerate() {
                c.process(block.try_into().unwrap(), [1.0, 1.0], &mut out);
                for (i, &got) in out.iter().enumerate() {
                    let t = j * B + i;
                    let want = if t >= 5 { 2.0 * blocks[t - 5] } else { 0.0 };
                    assert!((got - want).abs() < 2e-3, "late {late} sample {t}: {got} against {want}");
                }
            }
        }
    }

    #[test]
    fn a_partitioned_response_convolves_across_block_edges() {
        assert!(convolve_taps(true, true) < 2e-3, "late layout");
        assert!(convolve_taps(false, true) < 2e-3, "early layout");
        assert!(convolve_taps(true, false) > 0.1, "1.2.4's output drops what reaches into the block before");
    }

    #[test]
    fn non_finite_values_never_reach_the_mix() {
        let b = conv::BLOCK;
        let mut ir = vec![0f32; 2 * 2 * b];
        ir[0] = 1.0;
        let mut bad = ir.clone();
        bad[5] = f32::NAN;
        assert!(conv::Convolver::new(&bad, true).is_none(), "a NaN response is refused");
        bad[5] = f32::INFINITY;
        assert!(conv::Convolver::new(&bad, true).is_none(), "an infinite response is refused");

        let mut c = conv::Convolver::new(&ir, true).unwrap();
        let mut input = [0.5f32; conv::BLOCK];
        input[10] = f32::NAN;
        input[11] = f32::NEG_INFINITY;
        let mut out = vec![0f32; b];
        for _ in 0..4 {
            c.process(&input, [1.0, 1.0], &mut out);
            assert!(out.iter().all(|y| y.is_finite()), "NaN input stays out of the output");
        }
        c.process(&[0.5; conv::BLOCK], [f32::INFINITY, f32::INFINITY], &mut out);
        assert!(out.iter().all(|&y| y == 0.0), "a non-finite gain mutes the block");
        c.process(&[0.5; conv::BLOCK], [1.0, 1.0], &mut out);
        assert!(out.iter().all(|y| y.is_finite()) && out.iter().any(|&y| y != 0.0), "and the next block plays again");
    }

    /// Timing only (`--ignored --nocapture`, release): one block of a 100-partition response.
    #[test]
    #[ignore]
    fn time_a_long_convolution() {
        let ir: Vec<f32> = (0..100 * 2 * conv::BLOCK).map(|i| ((i * 7919) % 1000) as f32 / 1e4).collect();
        let mut c = conv::Convolver::new(&ir, true).unwrap();
        let input: [f32; conv::BLOCK] = std::array::from_fn(|i| (i as f32 * 0.01).sin());
        let mut output = vec![0f32; conv::BLOCK];
        let at = std::time::Instant::now();
        for _ in 0..200 {
            c.process(&input, [1.0, 1.0], &mut output);
        }
        println!("100 partitions: {} us a block", at.elapsed().as_micros() / 200);
    }
}
