//! Sync-out mode (Phase 10B): the portable core of the delayed audio path.
//!
//! Windows plays to a virtual cable; the app captures the cable, analyses the samples at once and plays
//! the *same* samples on to the real speakers `D` ms later. The analysis then runs `D` ahead of what is
//! heard, so the Director can schedule every event at its true `time` (see `Event::time`).
//!
//! ```text
//! capture callback ──push()──▶ rtrb SPSC ring (raw capture frames) ──render()──▶ playback callback
//!                     stamps (frames pushed, time)            drift-corrected cubic resampler,
//!                     through a seqlock                       channel map, fades, crossfades
//! ```
//!
//! Both callbacks are real-time safe (CLAUDE.md rule 1): no allocation, locks, logging or blocking.
//! Everything is allocated in [`delay_line`]; shared state is atomics only.
//!
//! **What "delay" means.** The delay of the sample at the playback read position is
//! `(frames captured by now − its frame index) / in_rate`, where "frames captured by now" is the
//! frames pushed so far plus the capture clock time since the last packet arrived. The packet
//! staircase on the capture side is therefore invisible, and the measurement is taken at the start of
//! each playback block, i.e. for the first frame written. `D` is the time from a sample's *arrival*
//! (the same instant the analysis thread stamps its stream clock with) to the moment the playback
//! callback hands it to the device; the device's own output latency comes on top and is reported
//! separately ([`SyncHandle::output_latency_s`]).
//!
//! **Drift.** The two devices run on different crystals (±100–300 ppm). A PI controller on the
//! smoothed delay error sets a tiny resampling ratio (at most `max_correction`, default ±0.1 %), so
//! the delay stays at `D` without clicks. Large errors (a live change of `D`, a stall) resync at once:
//! too much delay is skipped with a short raised-cosine crossfade; too little is made up by fading out,
//! holding silence until the buffer holds `D`, and fading back in (nothing is lost, playback resumes
//! where it stopped). An underrun (the ring runs dry) fades out over the frames that are left and does
//! the same.
//!
//! **Rates and channels.** Capture and output may differ in both. Channels are mapped per frame
//! (mono → all, many → mono as the L/R average, else channel by channel, extra outputs silent), and the
//! rate is converted in the same, single interpolation step as the drift correction: a 32-tap
//! Kaiser-windowed sinc when the rates differ (≈ −80 dB images/aliases, flat to ~0.8 × the lower
//! Nyquist), 4-point Catmull-Rom when they match and only the ±0.1 % drift ratio is applied
//! (exact for linear signals; −0.5 dB at 10 kHz in the worst fractional phase).

use rtrb::{Consumer, Producer, RingBuffer};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering, fence};

/// Most output channels that get a signal; any more are written silent.
pub const MAX_CHANNELS: usize = 8;
/// Smallest delay that is accepted. Seconds. Below this the ring can't absorb one capture packet
/// plus one output period.
pub const MIN_DELAY_S: f64 = 0.02;
/// Fade-in / fade-out / crossfade length. Seconds.
const FADE_S: f64 = 0.005;
/// Time constant of the delay-error smoother. Seconds.
const EMA_TAU_S: f64 = 0.5;
/// PI gains on the smoothed delay error (seconds → resampling ratio offset). With the plant
/// `delay' = drift − correction` this is a second-order loop at ω = 0.3 rad/s, ζ ≈ 0.7: a 200 ppm drift
/// step is absorbed within ~15 s with a peak error well under a millisecond.
const KP: f64 = 0.42;
const KI: f64 = 0.09;
/// Longest the capture side may stay quiet before its clock stops counting as running (WASAPI
/// loopback delivers no packets during digital silence). Seconds.
const MAX_CAPTURE_GAP_S: f64 = 0.03;
/// Half-length of the windowed-sinc kernel used when the rates differ (32 taps).
const SINC_HALF: usize = 16;
/// Kernel phases in the sinc table (linearly interpolated between).
const SINC_PHASES: usize = 256;
/// Kaiser window β of the sinc kernel (≈ 80 dB stopband).
const SINC_BETA: f64 = 8.0;
/// Sinc cutoff as a fraction of the lower of the two Nyquist frequencies.
const SINC_CUTOFF: f64 = 0.88;

/// Construction parameters for [`delay_line`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncParams {
    /// Capture sample rate. Hz.
    pub in_rate: u32,
    /// Capture channels (interleaved).
    pub in_channels: usize,
    /// Output sample rate. Hz.
    pub out_rate: u32,
    /// Output channels (interleaved).
    pub out_channels: usize,
    /// Initial delay `D`. Seconds (clamped to `MIN_DELAY_S..=max_delay_s`).
    pub delay_s: f64,
    /// Largest delay the ring is sized for (live changes are clamped to it). Seconds.
    pub max_delay_s: f64,
    /// A smoothed delay error larger than this resyncs at once (skip or hold) instead of being
    /// slewed by the drift correction. Seconds.
    pub resync_s: f64,
    /// Largest resampling ratio offset the drift correction may use (1e-3 = ±0.1 %).
    pub max_correction: f64,
}

/// Counters and readings, for the status line.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SyncStats {
    /// Measured (smoothed) delay. Seconds.
    pub delay_s: f64,
    /// Current drift correction. Parts per million (positive = reading faster).
    pub correction_ppm: f64,
    /// Times the ring ran dry while playing.
    pub underruns: u32,
    /// Crossfaded skips because the delay was too large.
    pub skips: u32,
    /// Holds (fade out, wait, fade in) because the delay was too small, underruns excluded.
    pub holds: u32,
    /// Capture frames dropped because the ring was full.
    pub dropped_frames: u64,
    /// Whether audio is currently being played (false while waiting for the buffer to fill).
    pub playing: bool,
}

#[derive(Debug)]
struct Shared {
    // Seqlock-protected (frames pushed, time of that push).
    seq: AtomicU64,
    pushed: AtomicU64,
    push_time_bits: AtomicU64,
    target_us: AtomicU32,
    max_delay_us: u32,
    /// `u32::MAX` = not reported.
    out_latency_us: AtomicU32,
    delay_us: AtomicI32,
    correction_ppb: AtomicI32,
    underruns: AtomicU32,
    skips: AtomicU32,
    holds: AtomicU32,
    dropped: AtomicU64,
    playing: AtomicU32,
}

impl Shared {
    fn publish_push(&self, pushed: u64, time_s: f64) {
        // Single writer, so the seqlock writer never waits.
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        self.pushed.store(pushed, Ordering::Relaxed);
        self.push_time_bits
            .store(time_s.to_bits(), Ordering::Relaxed);
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    /// A consistent (frames pushed, time) pair, or `None` if the writer kept interfering (bounded
    /// retries: the reader never spins indefinitely).
    fn read_push(&self) -> Option<(u64, f64)> {
        for _ in 0..8 {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let p = self.pushed.load(Ordering::Relaxed);
            let t = f64::from_bits(self.push_time_bits.load(Ordering::Relaxed));
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == s1 {
                return Some((p, t));
            }
        }
        None
    }
}

/// Control and status of a running delay line; cheap to clone, usable from any thread.
#[derive(Debug, Clone)]
pub struct SyncHandle {
    shared: Arc<Shared>,
}

impl SyncHandle {
    /// The target delay `D`. Seconds.
    pub fn delay_s(&self) -> f64 {
        f64::from(self.shared.target_us.load(Ordering::Relaxed)) * 1e-6
    }

    /// Set `D` (clamped to `MIN_DELAY_S..=max_delay_s`); the playback side resyncs at once.
    /// Returns the value applied. Seconds.
    pub fn set_delay_s(&self, delay_s: f64) -> f64 {
        let us = clamp_delay_us(delay_s, self.shared.max_delay_us);
        self.shared.target_us.store(us, Ordering::Relaxed);
        f64::from(us) * 1e-6
    }

    /// Output-device latency as the playback side last reported it (buffered audio + device
    /// pipeline), `None` if the backend doesn't report one. Seconds.
    pub fn output_latency_s(&self) -> Option<f64> {
        match self.shared.out_latency_us.load(Ordering::Relaxed) {
            u32::MAX => None,
            us => Some(f64::from(us) * 1e-6),
        }
    }

    /// How far behind the capture the listener hears: `D` + output latency (reported, else
    /// `fallback_latency_s`). Seconds.
    pub fn heard_delay_s(&self, fallback_latency_s: f64) -> f64 {
        self.delay_s() + self.output_latency_s().unwrap_or(fallback_latency_s)
    }

    /// Counters and readings.
    pub fn stats(&self) -> SyncStats {
        let s = &self.shared;
        SyncStats {
            delay_s: f64::from(s.delay_us.load(Ordering::Relaxed)) * 1e-6,
            correction_ppm: f64::from(s.correction_ppb.load(Ordering::Relaxed)) * 1e-3,
            underruns: s.underruns.load(Ordering::Relaxed),
            skips: s.skips.load(Ordering::Relaxed),
            holds: s.holds.load(Ordering::Relaxed),
            dropped_frames: s.dropped.load(Ordering::Relaxed),
            playing: s.playing.load(Ordering::Relaxed) != 0,
        }
    }
}

fn clamp_delay_us(delay_s: f64, max_us: u32) -> u32 {
    let us = (delay_s * 1e6).round();
    if us.is_finite() {
        (us as i64).clamp((MIN_DELAY_S * 1e6) as i64, i64::from(max_us)) as u32
    } else {
        max_us.min(150_000)
    }
}

/// Producer half: lives in the capture callback.
pub struct CaptureSide {
    producer: Producer<f32>,
    channels: usize,
    pushed: u64,
    shared: Arc<Shared>,
}

impl CaptureSide {
    /// Queue one capture packet (interleaved, `in_channels` wide). `now_s` is a monotonic clock shared
    /// with the playback side (seconds; the app uses `Instant` since a common epoch). Real-time safe.
    /// If the ring is full (the output stopped), the frames that don't fit are dropped and counted.
    pub fn push(&mut self, data: &[f32], now_s: f64) {
        let frames = data.len() / self.channels;
        if frames == 0 {
            return;
        }
        let fit = (self.producer.slots() / self.channels).min(frames);
        if fit > 0
            && let Ok(chunk) = self.producer.write_chunk_uninit(fit * self.channels)
        {
            chunk.fill_from_iter(data[..fit * self.channels].iter().copied());
        }
        if fit < frames {
            self.shared
                .dropped
                .fetch_add((frames - fit) as u64, Ordering::Relaxed);
        }
        self.pushed += fit as u64;
        self.shared.publish_push(self.pushed, now_s);
    }
}

/// Where an output channel's signal comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Src {
    Ch(usize),
    Mix2(usize, usize),
    Silent,
}

/// The per-output-channel source table for `in_ch` → `out_ch`.
fn channel_map(in_ch: usize, out_ch: usize) -> [Src; MAX_CHANNELS] {
    let mut map = [Src::Silent; MAX_CHANNELS];
    for (c, m) in map.iter_mut().enumerate().take(out_ch) {
        *m = if in_ch == 1 {
            Src::Ch(0)
        } else if out_ch == 1 {
            Src::Mix2(0, 1)
        } else if c < in_ch {
            Src::Ch(c)
        } else {
            Src::Silent // e.g. stereo into 5.1: centre/LFE/surrounds stay quiet
        };
    }
    map
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// Silent, not consuming: waiting for the buffer to hold `D`.
    Hold,
    /// Playing (fading in until the gain reaches 1).
    Play,
    /// Fading out, still consuming; then `Hold`.
    FadeOut,
}

#[derive(Debug, Clone, Copy)]
struct Xfade {
    /// Input frames skipped: the incoming stream reads at `pos + skip`.
    skip: f64,
    k: u32,
    len: u32,
}

/// Consumer half: lives in the playback callback.
pub struct PlaybackSide {
    consumer: Consumer<f32>,
    in_ch: usize,
    out_ch: usize,
    map: [Src; MAX_CHANNELS],
    in_rate: f64,
    base_step: f64,
    kernel: Kernel,
    /// Read position, in input frames from the ring's head (≥ `kernel.history()` once started).
    pos: f64,
    /// Input frames committed (removed from the ring) so far.
    read_total: u64,
    mode: Mode,
    gain: f32,
    fade_step: f32,
    fade_len: u32,
    xfade: Option<Xfade>,
    target_us: u32,
    err_ema: f64,
    integ: f64,
    correction: f64,
    last_now: Option<f64>,
    last_push: (u64, f64),
    resync_s: f64,
    max_correction: f64,
    capacity_frames: usize,
    shared: Arc<Shared>,
}

/// Build a delay line: the capture half, the playback half and a control handle.
/// All allocation happens here; the halves' methods are real-time safe.
pub fn delay_line(p: SyncParams) -> (CaptureSide, PlaybackSide, SyncHandle) {
    let in_ch = p.in_channels.max(1);
    let out_ch = p.out_channels.max(1);
    let in_rate = f64::from(p.in_rate.max(1));
    let out_rate = f64::from(p.out_rate.max(1));
    let max_delay_s = p.max_delay_s.max(MIN_DELAY_S);
    // Room for the largest delay plus one second of slack (overruns are skipped long before).
    let capacity_frames = ((max_delay_s + 1.0) * in_rate).ceil() as usize;
    let (producer, consumer) = RingBuffer::<f32>::new(capacity_frames * in_ch);
    let max_delay_us = (max_delay_s * 1e6).round() as u32;
    let target_us = clamp_delay_us(p.delay_s, max_delay_us);
    let shared = Arc::new(Shared {
        seq: AtomicU64::new(0),
        pushed: AtomicU64::new(0),
        push_time_bits: AtomicU64::new(0f64.to_bits()),
        target_us: AtomicU32::new(target_us),
        max_delay_us,
        out_latency_us: AtomicU32::new(u32::MAX),
        delay_us: AtomicI32::new(0),
        correction_ppb: AtomicI32::new(0),
        underruns: AtomicU32::new(0),
        skips: AtomicU32::new(0),
        holds: AtomicU32::new(0),
        dropped: AtomicU64::new(0),
        playing: AtomicU32::new(0),
    });
    let fade_len = ((FADE_S * out_rate).round() as u32).max(1);
    let kernel = if p.in_rate == p.out_rate {
        Kernel::Cubic
    } else {
        Kernel::Sinc(sinc_table(SINC_CUTOFF * (out_rate / in_rate).min(1.0)))
    };
    let capture = CaptureSide {
        producer,
        channels: in_ch,
        pushed: 0,
        shared: shared.clone(),
    };
    let playback = PlaybackSide {
        consumer,
        in_ch,
        out_ch,
        map: channel_map(in_ch, out_ch),
        in_rate,
        base_step: in_rate / out_rate,
        pos: kernel.history() as f64,
        kernel,
        read_total: 0,
        mode: Mode::Hold,
        gain: 0.0,
        fade_step: 1.0 / fade_len as f32,
        fade_len,
        xfade: None,
        target_us,
        err_ema: 0.0,
        integ: 0.0,
        correction: 0.0,
        last_now: None,
        last_push: (0, f64::NEG_INFINITY),
        resync_s: p.resync_s.max(0.001),
        max_correction: p.max_correction.clamp(0.0, 0.01),
        capacity_frames,
        shared: shared.clone(),
    };
    (capture, playback, SyncHandle { shared })
}

/// Interleaved ring contents as one indexable view.
struct View<'a> {
    a: &'a [f32],
    b: &'a [f32],
    ch: usize,
}

impl View<'_> {
    #[inline]
    fn at(&self, i: usize) -> f32 {
        if i < self.a.len() {
            self.a[i]
        } else {
            self.b.get(i - self.a.len()).copied().unwrap_or(0.0)
        }
    }

    #[inline]
    fn get(&self, frame: usize, src: Src) -> f32 {
        let base = frame * self.ch;
        match src {
            Src::Ch(c) => self.at(base + c),
            Src::Mix2(l, r) => 0.5 * (self.at(base + l) + self.at(base + r)),
            Src::Silent => 0.0,
        }
    }

    /// Interpolated value of `src` with `taps`.
    #[inline]
    fn dot(&self, taps: &Taps, src: Src) -> f32 {
        if src == Src::Silent {
            return 0.0;
        }
        let mut acc = 0.0;
        for (k, w) in taps.w[..taps.n].iter().enumerate() {
            acc += w * self.get(taps.base + k, src);
        }
        acc
    }
}

/// Interpolation weights for one fractional position: frames `base .. base + n`.
struct Taps {
    base: usize,
    n: usize,
    w: [f32; 2 * SINC_HALF],
}

/// The interpolator. Rates equal (drift correction only, ratio within ±0.1 %): 4-point Catmull-Rom.
/// Rates differ: 32-tap Kaiser-windowed sinc, low-passed below the lower Nyquist, so the conversion
/// and the drift correction happen in one step.
enum Kernel {
    Cubic,
    /// `(SINC_PHASES + 1) × 2·SINC_HALF` weights, one row per phase.
    Sinc(Box<[f32]>),
}

impl Kernel {
    /// Frames needed before `⌊p⌋`.
    fn history(&self) -> usize {
        match self {
            Kernel::Cubic => 1,
            Kernel::Sinc(_) => SINC_HALF - 1,
        }
    }

    /// Frames needed after `⌊p⌋`.
    fn ahead(&self) -> usize {
        match self {
            Kernel::Cubic => 2,
            Kernel::Sinc(_) => SINC_HALF,
        }
    }

    #[inline]
    fn taps(&self, p: f64) -> Taps {
        let i = p.floor();
        let t = p - i;
        let i = i as usize;
        let mut w = [0.0f32; 2 * SINC_HALF];
        match self {
            Kernel::Cubic => {
                let t = t as f32;
                let (t2, t3) = (t * t, t * t * t);
                w[0] = 0.5 * (-t3 + 2.0 * t2 - t);
                w[1] = 0.5 * (3.0 * t3 - 5.0 * t2 + 2.0);
                w[2] = 0.5 * (-3.0 * t3 + 4.0 * t2 + t);
                w[3] = 0.5 * (t3 - t2);
                Taps {
                    base: i - 1,
                    n: 4,
                    w,
                }
            }
            Kernel::Sinc(table) => {
                let f = t * SINC_PHASES as f64;
                let j = (f.floor() as usize).min(SINC_PHASES - 1);
                let a = (f - j as f64) as f32;
                let n = 2 * SINC_HALF;
                let r0 = &table[j * n..(j + 1) * n];
                let r1 = &table[(j + 1) * n..(j + 2) * n];
                for k in 0..n {
                    w[k] = r0[k] + a * (r1[k] - r0[k]);
                }
                Taps {
                    base: i + 1 - SINC_HALF,
                    n,
                    w,
                }
            }
        }
    }
}

/// Kaiser-windowed sinc table with cutoff `fc` (fraction of the input Nyquist), rows normalised to
/// unity DC gain.
fn sinc_table(fc: f64) -> Box<[f32]> {
    fn bessel_i0(x: f64) -> f64 {
        let (mut sum, mut term) = (1.0, 1.0);
        for k in 1..50 {
            term *= (x / (2.0 * k as f64)).powi(2);
            sum += term;
            if term < 1e-12 * sum {
                break;
            }
        }
        sum
    }
    let n = 2 * SINC_HALF;
    let h = SINC_HALF as f64;
    let i0b = bessel_i0(SINC_BETA);
    let mut table = vec![0.0f32; (SINC_PHASES + 1) * n];
    for j in 0..=SINC_PHASES {
        let t = j as f64 / SINC_PHASES as f64;
        let row = &mut table[j * n..(j + 1) * n];
        let mut w = [0.0f64; 2 * SINC_HALF];
        for (k, wk) in w.iter_mut().enumerate() {
            let x = (k as f64 - (h - 1.0)) - t;
            let y = std::f64::consts::PI * fc * x;
            let sinc = if y.abs() < 1e-12 { 1.0 } else { y.sin() / y };
            let r = (x / h).clamp(-1.0, 1.0);
            *wk = fc * sinc * bessel_i0(SINC_BETA * (1.0 - r * r).sqrt()) / i0b;
        }
        let sum: f64 = w.iter().sum();
        for (r, wk) in row.iter_mut().zip(w) {
            *r = (wk / sum) as f32;
        }
    }
    table.into_boxed_slice()
}

impl PlaybackSide {
    /// Report the output device's latency (time from this callback to the first frame being heard),
    /// e.g. cpal's `playback − callback` timestamps. Real-time safe.
    pub fn set_output_latency_s(&self, latency_s: f64) {
        let us = (latency_s * 1e6).round();
        if us.is_finite() && us >= 0.0 {
            self.shared.out_latency_us.store(
                (us as u64).min(u64::from(u32::MAX - 1)) as u32,
                Ordering::Relaxed,
            );
        }
    }

    /// Fill one output block (interleaved, `out_channels` wide). `now_s` is the same monotonic clock
    /// the capture side stamps with. Real-time safe.
    pub fn render(&mut self, out: &mut [f32], now_s: f64) {
        let out_ch = self.out_ch;
        let frames = out.len() / out_ch;
        if let Some(p) = self.shared.read_push() {
            self.last_push = p;
        }
        let (pushed, push_t) = self.last_push;
        let readable = self.consumer.slots() / self.in_ch;
        let dt = self.last_now.map_or(0.0, |t| (now_s - t).clamp(0.0, 0.1));
        self.last_now = Some(now_s);

        // Delay of the sample at the read position (see the module docs).
        let gap = (now_s - push_t).clamp(0.0, MAX_CAPTURE_GAP_S);
        let waiting = pushed as f64 - (self.read_total as f64 + self.pos);
        let delay = waiting / self.in_rate + gap;

        let target_us = self.shared.target_us.load(Ordering::Relaxed);
        let target_changed = target_us != self.target_us;
        let prev_target_us = self.target_us;
        self.target_us = target_us;
        let target = f64::from(target_us) * 1e-6;
        let err = delay - target;

        let Ok(chunk) = self.consumer.read_chunk(readable * self.in_ch) else {
            out.fill(0.0);
            return;
        };
        let (a, b) = chunk.as_slices();
        let view = View {
            a,
            b,
            ch: self.in_ch,
        };
        // Last frame index the interpolator may touch is ⌊p⌋ + 2.
        let last_ok = readable as f64 - (self.kernel.ahead() + 1) as f64;

        match self.mode {
            Mode::Hold => {
                // Start once `D` is buffered and this block can be played in full.
                let excess = (err * self.in_rate).max(0.0);
                let start = self.pos + excess;
                if err >= 0.0 && start + frames as f64 * self.base_step * 1.01 <= last_ok {
                    self.pos = start;
                    self.mode = Mode::Play;
                    self.gain = 0.0;
                    self.err_ema = 0.0;
                    self.fade_step = 1.0 / self.fade_len as f32;
                }
            }
            Mode::Play | Mode::FadeOut => {
                self.err_ema += (err - self.err_ema) * dt / (EMA_TAU_S + dt);
                let ring_nearly_full = readable * 10 > self.capacity_frames * 9;
                if self.mode == Mode::Play && self.xfade.is_some() && target_changed {
                    self.target_us = prev_target_us; // handle the change once the crossfade is done
                }
                if self.mode == Mode::Play && self.xfade.is_none() {
                    // Decide on the smoothed error (robust to callback jitter), act on the raw
                    // one (accurate to the jitter, which the drift loop then absorbs).
                    let resync = target_changed || self.err_ema.abs() > self.resync_s;
                    let e = err;
                    if (resync || ring_nearly_full) && e > 0.0 {
                        // Too much delay: crossfade to the stream `e` later.
                        let skip = e * self.in_rate;
                        let len = self.fade_len;
                        let far = self.pos + skip + f64::from(len) * self.base_step * 1.01;
                        if far <= last_ok {
                            self.xfade = Some(Xfade { skip, k: 0, len });
                            self.shared.skips.fetch_add(1, Ordering::Relaxed);
                            self.err_ema = 0.0;
                        }
                    } else if resync && e < 0.0 {
                        // Too little delay: fade out, hold silence until `D` is buffered, fade in.
                        self.mode = Mode::FadeOut;
                        self.fade_step = fade_out_step(self.gain, self.fade_len);
                        self.shared.holds.fetch_add(1, Ordering::Relaxed);
                        self.err_ema = 0.0;
                    } else {
                        self.integ = (self.integ + KI * self.err_ema * dt)
                            .clamp(-self.max_correction, self.max_correction);
                        self.correction = (KP * self.err_ema + self.integ)
                            .clamp(-self.max_correction, self.max_correction);
                    }
                }
            }
        }

        let step = self.base_step * (1.0 + self.correction);
        // Underrun check: how many output frames the readable input covers.
        let reach = self.pos + self.xfade.map_or(0.0, |x| x.skip);
        let playable = if self.mode == Mode::Hold {
            0
        } else {
            (((last_ok - reach) / step).floor().max(0.0) as usize).min(frames)
        };
        if self.mode != Mode::Hold && playable < frames {
            // Ring running dry: fade out over what is left, then silence and rebuffer.
            if let Some(x) = self.xfade.take() {
                self.pos += x.skip; // finish the skip at once (only the newer stream fades out)
            }
            self.shared.underruns.fetch_add(1, Ordering::Relaxed);
            let n = ((last_ok - self.pos) / step).floor().max(0.0) as u32;
            self.mode = Mode::FadeOut;
            self.fade_step = fade_out_step(self.gain, n.min(self.fade_len));
        }

        for f in 0..frames {
            let o = &mut out[f * out_ch..(f + 1) * out_ch];
            if self.mode == Mode::Hold || self.pos > last_ok {
                o.fill(0.0);
                if self.mode == Mode::FadeOut {
                    self.mode = Mode::Hold;
                }
                continue;
            }
            match self.mode {
                Mode::Play => self.gain = (self.gain + self.fade_step).min(1.0),
                Mode::FadeOut => self.gain = (self.gain - self.fade_step).max(0.0),
                Mode::Hold => {}
            }
            let g = self.gain;
            match &mut self.xfade {
                Some(x) => {
                    let w = 0.5 - 0.5 * (std::f32::consts::PI * x.k as f32 / x.len as f32).cos();
                    let near_taps = self.kernel.taps(self.pos);
                    let far_taps = self.kernel.taps(self.pos + x.skip);
                    for (c, s) in o.iter_mut().enumerate() {
                        let src = self.map.get(c).copied().unwrap_or(Src::Silent);
                        let near = view.dot(&near_taps, src);
                        let next = view.dot(&far_taps, src);
                        *s = g * ((1.0 - w) * near + w * next);
                    }
                    x.k += 1;
                    if x.k >= x.len {
                        self.pos += x.skip;
                        self.xfade = None;
                    }
                }
                None => {
                    let taps = self.kernel.taps(self.pos);
                    for (c, s) in o.iter_mut().enumerate() {
                        let src = self.map.get(c).copied().unwrap_or(Src::Silent);
                        *s = g * view.dot(&taps, src);
                    }
                }
            }
            self.pos += step;
            if self.mode == Mode::FadeOut && self.gain <= 0.0 {
                self.mode = Mode::Hold;
            }
        }

        // Drop what is behind the read position, keeping the interpolator's history.
        let commit = (self.pos.floor() as usize)
            .saturating_sub(self.kernel.history())
            .min(readable);
        chunk.commit(commit * self.in_ch);
        self.pos -= commit as f64;
        self.read_total += commit as u64;

        let s = &self.shared;
        s.delay_us
            .store((delay * 1e6).round() as i32, Ordering::Relaxed);
        s.correction_ppb
            .store((self.correction * 1e9).round() as i32, Ordering::Relaxed);
        s.playing
            .store(u32::from(self.mode != Mode::Hold), Ordering::Relaxed);
    }
}

/// Per-frame gain step that fades `gain` to 0 over `n` output frames (≥ 1).
fn fade_out_step(gain: f32, n: u32) -> f32 {
    if gain > 0.0 {
        gain / n.max(1) as f32
    } else {
        1.0
    }
}

/// Holds analysis snapshots until the listener hears them (sync-out): the renderer then sees the
/// state of the audio being heard, while events (already queued by the Director at their `time`)
/// arrive `D` early. Pure timing maths; the app supplies a monotonic wall clock in seconds.
#[derive(Debug)]
pub struct StateDelay<T> {
    hist: VecDeque<(f64, T)>,
    /// (stream time, wall time at which that stream time was "now") of the newest push.
    newest: Option<(f64, f64)>,
    cap: usize,
    min_spacing_s: f64,
}

impl<T> StateDelay<T> {
    /// Keep at most `cap` snapshots (older ones are dropped); a snapshot less than `min_spacing_s`
    /// after the previous one replaces it, so `cap × min_spacing_s` is the longest delay always covered.
    pub fn new(cap: usize, min_spacing_s: f64) -> Self {
        StateDelay {
            hist: VecDeque::with_capacity(cap.max(2)),
            newest: None,
            cap: cap.max(2),
            min_spacing_s,
        }
    }

    /// Add a snapshot of stream time `time` that was current at wall time `wall_s`.
    pub fn push(&mut self, time: f64, wall_s: f64, item: T) {
        if self.hist.back().is_some_and(|(t, _)| time < *t) {
            self.hist.clear(); // stream restarted / seeked back
        }
        if self.hist.len() >= 2
            && self
                .hist
                .back()
                .is_some_and(|(t, _)| time - *t < self.min_spacing_s)
        {
            self.hist.pop_back();
        }
        if self.hist.len() >= self.cap {
            self.hist.pop_front();
        }
        self.hist.push_back((time, item));
        self.newest = Some((time, wall_s));
    }

    /// The stream time being heard at wall time `now_s`, `delay_s` behind the newest analysed sample
    /// (extrapolated by at most 0.25 s, like the renderer's clock).
    pub fn heard_time(&self, now_s: f64, delay_s: f64) -> Option<f64> {
        self.newest
            .map(|(t, w)| t + (now_s - w).clamp(0.0, 0.25) - delay_s)
    }

    /// The newest snapshot already heard at `now_s`, with the wall time at which its stream time was
    /// heard (so `time + (now − that)` extrapolates the heard clock). `None` while nothing is heard yet.
    pub fn pick(&mut self, now_s: f64, delay_s: f64) -> Option<(&T, f64, f64)> {
        let h = self.heard_time(now_s, delay_s)?;
        while self.hist.len() >= 2 && self.hist[1].0 <= h {
            self.hist.pop_front();
        }
        let (t, item) = self.hist.front()?;
        (*t <= h).then_some((item, *t, now_s - (h - *t)))
    }
}

#[cfg(test)]
mod tests;
