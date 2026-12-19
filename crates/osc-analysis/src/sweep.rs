//! Sweep detection (Phase 9): pitch glides and filter sweeps → `SweepStart` / `SweepEnd`.
//!
//! Three sources of frequency trajectories feed one state machine:
//! - **Tonal** (main spectrum): the most prominent peaks of each frame in `min_hz..max_hz` (parabolic
//!   interpolation, prominence over the median of their ±¼-octave neighbourhood), linked into tracks
//!   across hops in log frequency (slope-predicted, bridging short gaps where a drum hit masks the peak).
//! - **Bass** (a longer FFT every few hops): the same tracking in `bass_min_hz..bass_max_hz`, for bass
//!   dives and power-downs. Kicks are rejected by duration (their pitch drop is < ~80 ms).
//! - **Noise**: the frequency of the spectral bump that stands out above the running-average spectrum
//!   (¼-octave bands), for filtered-noise risers and filter sweeps.
//!
//! A sweep is a track whose recent history fits a straight line in log frequency, long, far and fast
//! enough under one of the criteria sets (fast tonal, slow tonal, bass, noise). It is announced as soon
//! as that holds, with `time` = where the straight segment began, and ends when the track stalls,
//! vanishes, or after `max_dur_s`. The end is held back `merge_ms`: a sweep that continues in the same
//! direction within that time extends the current one instead of flickering End/Start.
//! Pure and allocation-free after construction.

use osc_core::config::SweepConfig;
use osc_core::{Event, EventKind};
use realfft::RealToComplex;
use realfft::num_complex::Complex;
use std::sync::Arc;

/// Track history kept (points). At 48 kHz / 256-sample hops this is ~1.4 s of main-spectrum frames.
const HIST: usize = 256;
/// Tracks kept at once per tonal path.
const MAX_TRACKS: usize = 24;
/// Local-maximum candidates examined per frame.
const MAX_CANDIDATES: usize = 96;

#[derive(Clone, Copy, Default)]
struct Point {
    t: f64,
    /// log2(Hz).
    y: f32,
    prom: f32,
}

#[derive(Clone)]
struct Track {
    pts: Vec<Point>,
    /// Ring write position and fill.
    head: usize,
    len: usize,
    last_t: f64,
    alive: bool,
    /// Fitted segments may not start before this (the part already announced).
    used_until: f64,
    matched: bool,
}

impl Track {
    fn new() -> Track {
        Track {
            pts: vec![Point::default(); HIST],
            head: 0,
            len: 0,
            last_t: f64::NEG_INFINITY,
            alive: false,
            used_until: f64::NEG_INFINITY,
            matched: false,
        }
    }

    fn reset(&mut self, p: Point) {
        self.head = 0;
        self.len = 0;
        self.alive = true;
        self.used_until = f64::NEG_INFINITY;
        self.push(p);
    }

    fn push(&mut self, p: Point) {
        self.pts[self.head] = p;
        self.head = (self.head + 1) % HIST;
        self.len = (self.len + 1).min(HIST);
        self.last_t = p.t;
    }

    /// The `i`-th newest point (0 = newest).
    fn back(&self, i: usize) -> Point {
        self.pts[(self.head + HIST - 1 - i) % HIST]
    }

    /// Predicted log-frequency at `t`, from the slope of the last few points.
    fn predict(&self, t: f64) -> f32 {
        let last = self.back(0);
        if self.len < 3 {
            return last.y;
        }
        let n = self.len.min(5);
        let first = self.back(n - 1);
        let dt = (last.t - first.t) as f32;
        if dt <= 0.0 {
            return last.y;
        }
        let slope = (last.y - first.y) / dt;
        last.y + slope * (t - last.t) as f32
    }

    /// Slope over the points newer than `since`. Octaves per second; None with < 3 points.
    fn slope_since(&self, since: f64) -> Option<f32> {
        let mut f = Fit::default();
        for i in 0..self.len {
            let p = self.back(i);
            if p.t < since {
                break;
            }
            f.add(p);
        }
        (f.n >= 3).then(|| f.solve().0)
    }

    /// Slope over the points in `t0..=t1`. Octaves per second; None with < 3 points.
    fn slope_between(&self, t0: f64, t1: f64) -> Option<f32> {
        let mut f = Fit::default();
        for i in 0..self.len {
            let p = self.back(i);
            if p.t < t0 {
                break;
            }
            if p.t <= t1 {
                f.add(p);
            }
        }
        (f.n >= 3).then(|| f.solve().0)
    }

    /// The longest straight segment ending at the newest point, within `max_s`, not before `used_until`.
    fn segment(&self, max_s: f64, max_resid: f32) -> Option<Segment> {
        let newest = self.back(0);
        let mut f = Fit::default();
        let mut best = None;
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for i in 0..self.len {
            let p = self.back(i);
            if newest.t - p.t > max_s || p.t < self.used_until {
                break;
            }
            f.add(p);
            lo = lo.min(p.y);
            hi = hi.max(p.y);
            if f.n >= 4 {
                let (slope, resid) = f.solve();
                if resid > max_resid {
                    break;
                }
                best = Some(Segment {
                    start: p.t,
                    end: newest.t,
                    y_start: p.y,
                    y_end: newest.y,
                    y_lo: lo,
                    y_hi: hi,
                    slope,
                    resid,
                    prom: (f.sp / f.n as f64) as f32,
                    n: f.n,
                });
            }
        }
        best
    }
}

/// Incremental least-squares line fit (time relative to the first point added).
#[derive(Default)]
struct Fit {
    n: usize,
    t0: f64,
    st: f64,
    sy: f64,
    stt: f64,
    sty: f64,
    syy: f64,
    sp: f64,
}

impl Fit {
    fn add(&mut self, p: Point) {
        if self.n == 0 {
            self.t0 = p.t;
        }
        let (t, y) = (p.t - self.t0, f64::from(p.y));
        self.n += 1;
        self.st += t;
        self.sy += y;
        self.stt += t * t;
        self.sty += t * y;
        self.syy += y * y;
        self.sp += f64::from(p.prom);
    }

    /// (slope in octaves/s, RMS residual in octaves).
    fn solve(&self) -> (f32, f32) {
        let n = self.n as f64;
        let vt = self.stt - self.st * self.st / n;
        let cty = self.sty - self.st * self.sy / n;
        let vy = self.syy - self.sy * self.sy / n;
        if vt <= 1e-12 {
            return (0.0, (vy.max(0.0) / n).sqrt() as f32);
        }
        let slope = cty / vt;
        let sse = (vy - slope * cty).max(0.0);
        (slope as f32, (sse / n).sqrt() as f32)
    }
}

#[derive(Clone, Copy, Debug)]
struct Segment {
    start: f64,
    end: f64,
    y_start: f32,
    y_end: f32,
    /// Lowest and highest log-frequency in the segment.
    y_lo: f32,
    y_hi: f32,
    slope: f32,
    resid: f32,
    prom: f32,
    /// Points in the segment.
    n: usize,
}

/// Where a track lives.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Src {
    Tonal(usize),
    Bass(usize),
    Noise,
}

/// Thresholds of one criteria set.
#[derive(Clone, Copy)]
struct Criteria {
    min_dur: f64,
    min_travel: f32,
    min_slope: f32,
    max_resid: f32,
    min_prom: f32,
    /// Share of the segment's frames that must carry a point. 0..1.
    min_density: f32,
    /// Frame spacing of the source. Seconds.
    frame_s: f64,
    /// Window over which the recent slope is judged for the end. Seconds.
    end_window: f64,
    /// Longest reporting delay: segments that start earlier than this before now are not announced. Seconds.
    max_delay: f64,
    reject_kicks: bool,
    reject_vocal: bool,
    /// The second half's slope must be at least this × the first half's (kick pitch envelopes decelerate). 0 = off.
    min_late_slope_ratio: f32,
}

#[derive(Clone, Copy)]
struct Active {
    src: Src,
    rising: bool,
    start: f64,
    crit: Criteria,
    /// The motion stopped at this hop time; the end is held back `merge_ms` in case it continues.
    ending: Option<f64>,
}

/// Peak finding and track linking over one spectrum.
struct TonalPath {
    bin_hz: f32,
    lo_bin: usize,
    hi_bin: usize,
    max_peaks: usize,
    min_prom: f32,
    max_below_top: f32,
    max_jump: f32,
    /// Frame spacing. Seconds.
    frame_s: f64,
    db: Vec<f32>,
    scratch: Vec<f32>,
    cands: Vec<(usize, f32)>,
    peaks: Vec<Point>,
    tracks: Vec<Track>,
    links: Vec<(f32, usize, usize)>,
}

impl TonalPath {
    #[allow(clippy::too_many_arguments)]
    fn new(
        bin_hz: f32,
        n_bins: usize,
        min_hz: f32,
        max_hz: f32,
        max_peaks: usize,
        min_prom: f32,
        max_below_top: f32,
        max_jump: f32,
        frame_s: f64,
    ) -> TonalPath {
        let to_bin = |hz: f32| ((hz / bin_hz).round() as usize).clamp(2, n_bins - 3);
        let max_peaks = max_peaks.min(64);
        TonalPath {
            bin_hz,
            lo_bin: to_bin(min_hz),
            hi_bin: to_bin(max_hz),
            max_peaks,
            min_prom,
            max_below_top,
            max_jump,
            frame_s,
            db: vec![0.0; n_bins],
            scratch: Vec::with_capacity(n_bins),
            cands: Vec::with_capacity(MAX_CANDIDATES),
            peaks: Vec::with_capacity(max_peaks),
            tracks: vec![Track::new(); MAX_TRACKS],
            links: Vec::with_capacity(MAX_TRACKS * max_peaks),
        }
    }

    /// One frame (frame centre `t`): find peaks in `power` and extend the tracks. `keep` is a track
    /// that must not be replaced (the active sweep's).
    fn frame(&mut self, t: f64, power: &[f32], keep: Option<usize>) {
        for (d, &p) in self.db.iter_mut().zip(power) {
            *d = 10.0 * (p + 1e-14).log10();
        }
        self.find_peaks(t);
        self.link(t, keep);
    }

    fn kill_stale(&mut self, t: f64, max_gap: f64) {
        for tr in &mut self.tracks {
            if tr.alive && t - tr.last_t > max_gap {
                tr.alive = false;
            }
        }
    }

    fn find_peaks(&mut self, t: f64) {
        self.peaks.clear();
        self.cands.clear();
        let (lo, hi) = (self.lo_bin, self.hi_bin);
        let top = self.db[lo..hi]
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let floor = top - self.max_below_top;
        for k in lo..hi {
            let v = self.db[k];
            if v >= floor && v > self.db[k - 1] && v >= self.db[k + 1] {
                // ±¼ octave neighbourhood (at least 4 bins each side), peak ±1 bin excluded.
                let half = ((k as f32 * (2f32.powf(0.25) - 1.0)).round() as usize).max(4);
                let (s, e) = (
                    k.saturating_sub(half).max(1),
                    (k + half + 1).min(self.db.len()),
                );
                self.scratch.clear();
                self.scratch.extend(
                    (s..e)
                        .filter(|&j| j + 1 < k || j > k + 1)
                        .map(|j| self.db[j]),
                );
                if self.scratch.is_empty() {
                    continue;
                }
                let m = self.scratch.len() / 2;
                let med = *self.scratch.select_nth_unstable_by(m, f32::total_cmp).1;
                let prom = v - med;
                if prom >= self.min_prom {
                    if self.cands.len() == MAX_CANDIDATES {
                        break;
                    }
                    self.cands.push((k, prom));
                }
            }
        }
        self.cands.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        for &(k, prom) in self.cands.iter().take(self.max_peaks) {
            let (a, b, c) = (self.db[k - 1], self.db[k], self.db[k + 1]);
            let den = a - 2.0 * b + c;
            let d = if den.abs() > 1e-9 {
                (0.5 * (a - c) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            let hz = (k as f32 + d) * self.bin_hz;
            self.peaks.push(Point {
                t,
                y: hz.log2(),
                prom,
            });
        }
    }

    /// Link this frame's peaks to the tracks (greedy by distance to each track's prediction).
    fn link(&mut self, t: f64, keep: Option<usize>) {
        self.links.clear();
        for (ti, tr) in self.tracks.iter_mut().enumerate() {
            tr.matched = false;
            if !tr.alive {
                continue;
            }
            let pred = tr.predict(t);
            // Bridged frames (a drum hit masking the peak) widen the gate.
            let missed = ((t - tr.last_t) / self.frame_s - 1.0).round().max(0.0) as f32;
            let gate = self.max_jump * (1.0 + 0.5 * missed);
            for (pi, p) in self.peaks.iter().enumerate() {
                let d = (p.y - pred).abs();
                if d <= gate {
                    self.links.push((d, ti, pi));
                }
            }
        }
        self.links.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut used = 0u64;
        for &(_, ti, pi) in &self.links {
            if self.tracks[ti].matched || used & (1 << pi) != 0 {
                continue;
            }
            self.tracks[ti].matched = true;
            used |= 1 << pi;
            let p = self.peaks[pi];
            self.tracks[ti].push(p);
        }
        for (pi, &p) in self.peaks.iter().enumerate() {
            if used & (1 << pi) != 0 {
                continue;
            }
            // New track in a free slot, else replace the stalest track (never the active one).
            let slot = self
                .tracks
                .iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != keep)
                .min_by(|a, b| {
                    (a.1.alive, a.1.last_t)
                        .partial_cmp(&(b.1.alive, b.1.last_t))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i);
            if let Some(i) = slot {
                self.tracks[i].reset(p);
            }
        }
    }
}

/// The longer FFT of the bass path.
struct BassFft {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    power: Vec<f32>,
}

pub(crate) struct SweepTracker {
    cfg: SweepConfig,
    hop_s: f64,
    /// Main frame centre lies this far before the hop time. Seconds.
    centre_lag: f64,
    bass_lag: f64,
    tonal: TonalPath,
    bass: TonalPath,
    bass_fft: BassFft,
    bass_every: u64,
    // noise path
    noise_bins: Vec<(usize, usize)>,
    noise_fast: Vec<f32>,
    noise_slow: Vec<f32>,
    noise_excess: Vec<f32>,
    noise_scratch: Vec<f32>,
    noise_track: Track,
    noise_a_fast: f32,
    noise_a_slow: f32,
    fast: Criteria,
    slow: Criteria,
    bass_crit: Criteria,
    noise: Criteria,
    active: Option<Active>,
    last_end: f64,
    hops: u64,
}

impl SweepTracker {
    /// `fft_size` is the main spectrum's, `bass_fft_size` the bass path's (both already scaled to the
    /// sample rate); `n_bins` the main spectrum's bin count.
    pub(crate) fn new(
        cfg: &SweepConfig,
        hop_s: f64,
        fft_size: usize,
        bass_fft_size: usize,
        sample_rate: u32,
        n_bins: usize,
    ) -> SweepTracker {
        let sr = f64::from(sample_rate);
        let bin_hz = sample_rate as f32 / fft_size as f32;
        let to_bin = |hz: f32| ((hz / bin_hz).round() as usize).clamp(2, n_bins - 3);
        let mut noise_bins = Vec::new();
        let mut f = cfg.noise_min_hz;
        while f < cfg.noise_max_hz {
            let f2 = f * 2f32.powf(cfg.noise_band_oct);
            let (s, e) = (to_bin(f), to_bin(f2));
            noise_bins.push((s, e.max(s + 1)));
            f = f2;
        }
        let nb = noise_bins.len();
        let alpha = |tau_s: f32| 1.0 - (-(hop_s as f32) / tau_s).exp();
        let ms = |x: f32| f64::from(x) / 1000.0;
        let bass_every = cfg.bass_every_hops.max(1) as u64;
        let bass_frame_s = hop_s * bass_every as f64;

        let mut planner = realfft::RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(bass_fft_size);
        let output = fft.make_output_vec();
        let scratch = fft.make_scratch_vec();
        let bass_bins = output.len();
        let bass_bin_hz = sample_rate as f32 / bass_fft_size as f32;
        let base = Criteria {
            min_dur: ms(cfg.min_dur_ms),
            min_travel: cfg.min_travel_oct,
            min_slope: cfg.min_slope_oct_s,
            max_resid: cfg.max_resid_oct,
            min_prom: cfg.min_mean_prominence_db,
            min_density: cfg.min_density,
            frame_s: hop_s,
            end_window: ms(cfg.end_window_ms),
            max_delay: f64::from(cfg.max_report_delay_s),
            reject_kicks: true,
            reject_vocal: true,
            min_late_slope_ratio: 0.0,
        };
        SweepTracker {
            hop_s,
            centre_lag: 0.5 * fft_size as f64 / sr,
            bass_lag: 0.5 * bass_fft_size as f64 / sr,
            tonal: TonalPath::new(
                bin_hz,
                n_bins,
                cfg.min_hz,
                cfg.max_hz,
                cfg.max_peaks,
                cfg.min_prominence_db,
                cfg.max_below_top_db,
                cfg.max_jump_oct,
                hop_s,
            ),
            bass: TonalPath::new(
                bass_bin_hz,
                bass_bins,
                cfg.bass_min_hz,
                cfg.bass_max_hz,
                cfg.bass_max_peaks,
                cfg.min_prominence_db,
                cfg.max_below_top_db,
                cfg.bass_max_jump_oct,
                bass_frame_s,
            ),
            bass_fft: BassFft {
                window: crate::spectrum::hann(bass_fft_size),
                input: vec![0.0; bass_fft_size],
                power: vec![0.0; bass_bins],
                output,
                scratch,
                fft,
            },
            bass_every,
            noise_bins,
            noise_fast: vec![f32::NAN; nb],
            noise_slow: vec![f32::NAN; nb],
            noise_excess: vec![0.0; nb],
            noise_scratch: Vec::with_capacity(nb),
            noise_track: Track::new(),
            noise_a_fast: alpha(cfg.noise_fast_ms / 1000.0),
            noise_a_slow: alpha(cfg.noise_slow_s),
            fast: base,
            slow: Criteria {
                min_dur: ms(cfg.slow_min_dur_ms),
                min_travel: cfg.slow_min_travel_oct,
                min_slope: cfg.slow_min_slope_oct_s,
                max_resid: cfg.slow_max_resid_oct,
                min_prom: cfg.slow_min_prominence_db,
                end_window: ms(cfg.slow_end_window_ms),
                // A sung note rarely glides this straight for this long.
                reject_vocal: false,
                ..base
            },
            bass_crit: Criteria {
                min_dur: ms(cfg.bass_min_dur_ms),
                min_travel: cfg.bass_min_travel_oct,
                min_slope: cfg.bass_min_slope_oct_s,
                max_resid: cfg.bass_max_resid_oct,
                min_prom: cfg.bass_min_prominence_db,
                frame_s: bass_frame_s,
                end_window: ms(cfg.bass_end_window_ms),
                min_late_slope_ratio: cfg.bass_min_late_slope_ratio,
                reject_kicks: false,
                reject_vocal: false,
                ..base
            },
            noise: Criteria {
                min_dur: ms(cfg.noise_min_dur_ms),
                min_travel: cfg.noise_min_travel_oct,
                min_slope: cfg.noise_min_slope_oct_s,
                max_resid: cfg.noise_max_resid_oct,
                min_prom: cfg.noise_min_contrast_db,
                min_density: 0.0,
                end_window: ms(cfg.noise_end_window_ms),
                reject_kicks: false,
                reject_vocal: false,
                ..base
            },
            cfg: cfg.clone(),
            active: None,
            last_end: f64::NEG_INFINITY,
            hops: 0,
        }
    }

    /// Whether this hop needs the bass FFT input (call [`Self::bass_input_mut`] and fill it first).
    pub(crate) fn wants_bass(&self) -> bool {
        self.cfg.enabled && self.cfg.bass_enabled && (self.hops + 1) % self.bass_every == 0
    }

    /// The bass FFT's input buffer: the latest `bass_fft_size` mid samples.
    pub(crate) fn bass_input_mut(&mut self) -> &mut [f32] {
        &mut self.bass_fft.input
    }

    fn track(&self, src: Src) -> &Track {
        match src {
            Src::Tonal(i) => &self.tonal.tracks[i],
            Src::Bass(i) => &self.bass.tracks[i],
            Src::Noise => &self.noise_track,
        }
    }

    fn track_mut(&mut self, src: Src) -> &mut Track {
        match src {
            Src::Tonal(i) => &mut self.tonal.tracks[i],
            Src::Bass(i) => &mut self.bass.tracks[i],
            Src::Noise => &mut self.noise_track,
        }
    }

    /// One hop. `power` is the main spectrum's power per bin for the frame ending at `time`. If
    /// [`Self::wants_bass`] was true, the bass input must hold this hop's samples. `silent` ends any
    /// sweep and pauses tracking.
    pub(crate) fn update(&mut self, time: f64, power: &[f32], silent: bool, out: &mut Vec<Event>) {
        if !self.cfg.enabled {
            return;
        }
        let bass_frame = self.wants_bass();
        self.hops += 1;
        let t = time - self.centre_lag;
        if silent {
            for tr in self.tonal.tracks.iter_mut().chain(&mut self.bass.tracks) {
                tr.alive = false;
            }
            self.noise_track.alive = false;
            if let Some(a) = &mut self.active {
                a.ending.get_or_insert(time);
            }
            self.flush_end(time, true, out);
            return;
        }
        let keep = |s: Option<Active>, bass: bool| match s.map(|a| a.src) {
            Some(Src::Tonal(i)) if !bass => Some(i),
            Some(Src::Bass(i)) if bass => Some(i),
            _ => None,
        };
        self.tonal.frame(t, power, keep(self.active, false));
        if bass_frame {
            self.bass_spectrum();
            let tb = time - self.bass_lag;
            let p = std::mem::take(&mut self.bass_fft.power);
            self.bass.frame(tb, &p, keep(self.active, true));
            self.bass_fft.power = p;
        }
        if self.cfg.noise_enabled {
            self.noise_update(power, t);
        }

        let max_gap = f64::from(self.cfg.max_gap_ms) / 1000.0 + 1e-6;
        let bass_gap = max_gap.max(2.5 * self.bass.frame_s);
        // ---- an active sweep: continue, or start holding its end
        if let Some(a) = self.active
            && a.ending.is_none()
        {
            let tr = self.track(a.src);
            let now_t = match a.src {
                Src::Bass(_) => time - self.bass_lag,
                _ => t,
            };
            let gap = match a.src {
                Src::Tonal(_) => max_gap,
                Src::Bass(_) => bass_gap,
                Src::Noise => 3.0 * max_gap,
            };
            let stalled = if !tr.alive || now_t - tr.last_t > gap {
                true
            } else if now_t - a.start < a.crit.end_window {
                false
            } else {
                let dir = if a.rising { 1.0 } else { -1.0 };
                tr.slope_since(now_t - a.crit.end_window)
                    .is_some_and(|s| s * dir < self.cfg.end_slope_ratio * a.crit.min_slope)
            };
            if stalled && !self.hand_over(a, now_t) {
                if let Some(act) = &mut self.active {
                    act.ending = Some(time);
                }
                let src = a.src;
                let lt = self.track(src).last_t;
                self.track_mut(src).used_until = lt + 1e-6;
            } else if time - a.start >= f64::from(self.cfg.max_dur_s) {
                if let Some(act) = &mut self.active {
                    act.ending = Some(time);
                }
                self.flush_end(time, true, out);
            }
        }
        // ---- kill tracks that lost their peak
        self.tonal.kill_stale(t, max_gap);
        self.bass.kill_stale(time - self.bass_lag, bass_gap);
        if self.noise_track.alive && t - self.noise_track.last_t > 3.0 * max_gap {
            self.noise_track.alive = false;
        }

        // ---- a new sweep (or the continuation of one whose end is being held)
        let holding = self.active.is_some_and(|a| a.ending.is_some());
        if self.active.is_some() && !holding {
            return;
        }
        let best = self.best_candidate(time, t);
        if holding {
            let a = self.active.expect("holding");
            match best {
                Some((_, src, seg, crit)) if (seg.slope > 0.0) == a.rising => {
                    // Same gesture: keep going on the new track, no End/Start flicker.
                    self.track_mut(src).used_until = seg.end + 1e-6;
                    self.active = Some(Active {
                        src,
                        crit,
                        ending: None,
                        ..a
                    });
                    return;
                }
                Some(_) => self.flush_end(time, true, out),
                None => {
                    self.flush_end(time, false, out);
                    return;
                }
            }
        }
        if self.active.is_some() || time - self.last_end < f64::from(self.cfg.min_gap_ms) / 1000.0 {
            return;
        }
        if let Some((strength, src, seg, crit)) = best {
            let rising = seg.slope > 0.0;
            let start = seg.start.max(self.last_end).max(0.0);
            out.push(Event {
                kind: EventKind::SweepStart { rising },
                strength,
                time: start,
            });
            self.track_mut(src).used_until = seg.end + 1e-6;
            self.active = Some(Active {
                src,
                rising,
                start,
                crit,
                ending: None,
            });
        }
    }

    /// The strongest qualifying segment over all paths.
    fn best_candidate(&self, time: f64, t: f64) -> Option<(f32, Src, Segment, Criteria)> {
        let fit_max = f64::from(self.cfg.fit_max_s);
        let mut best: Option<(f32, Src, Segment, Criteria)> = None;
        let mut consider = |src: Src, tr: &Track, now_t: f64, crits: &[Criteria]| {
            if !tr.alive || tr.last_t < now_t - 1e-9 {
                return;
            }
            for c in crits {
                // Only the last `max_delay` counts, so a sweep is never announced later than that.
                let window = fit_max.min(c.max_delay - (time - tr.last_t));
                if let Some(seg) = tr.segment(window, c.max_resid)
                    && let Some(s) = self.qualifies(tr, &seg, c)
                    && best.as_ref().is_none_or(|b| s > b.0)
                {
                    best = Some((s, src, seg, *c));
                }
            }
        };
        for (i, tr) in self.tonal.tracks.iter().enumerate() {
            consider(Src::Tonal(i), tr, t, &[self.fast, self.slow]);
        }
        if self.cfg.bass_enabled {
            let tb = self
                .bass
                .tracks
                .iter()
                .map(|tr| tr.last_t)
                .fold(f64::NEG_INFINITY, f64::max);
            for (i, tr) in self.bass.tracks.iter().enumerate() {
                consider(Src::Bass(i), tr, tb, &[self.bass_crit]);
            }
        }
        if self.cfg.noise_enabled {
            consider(Src::Noise, &self.noise_track, t, &[self.noise]);
        }
        best
    }

    /// The active sweep's track stalled or vanished: continue on another track of the same path that
    /// is near where the sweep should be now and still moving the same way. True if it found one.
    fn hand_over(&mut self, a: Active, t: f64) -> bool {
        let pred = self.track(a.src).predict(t);
        let dir = if a.rising { 1.0 } else { -1.0 };
        let ratio = self.cfg.end_slope_ratio;
        let ok = |tr: &Track, gate: f32| {
            tr.alive
                && tr.last_t >= t - 1e-9
                && (tr.back(0).y - pred).abs() <= gate
                && tr
                    .slope_since(t - a.crit.end_window)
                    .is_some_and(|s| s * dir >= ratio * a.crit.min_slope)
        };
        let pick = |path: &TonalPath, own: usize| {
            (0..path.tracks.len())
                .filter(|&i| i != own && ok(&path.tracks[i], 2.0 * path.max_jump))
                .min_by(|&i, &j| {
                    let d = |k: usize| (path.tracks[k].back(0).y - pred).abs();
                    d(i).total_cmp(&d(j))
                })
        };
        let next = match a.src {
            Src::Tonal(i) => pick(&self.tonal, i).map(Src::Tonal).or_else(|| {
                (self.cfg.noise_enabled && ok(&self.noise_track, 2.0 * self.cfg.max_jump_oct))
                    .then_some(Src::Noise)
            }),
            Src::Bass(i) => pick(&self.bass, i).map(Src::Bass),
            Src::Noise => None,
        };
        match next {
            Some(src) => {
                if let Some(act) = &mut self.active {
                    act.src = src;
                }
                true
            }
            None => false,
        }
    }

    /// Emit the held `SweepEnd` once `merge_ms` has passed (or now, with `force`).
    fn flush_end(&mut self, time: f64, force: bool, out: &mut Vec<Event>) {
        let Some(a) = self.active else { return };
        let Some(end) = a.ending else { return };
        if !force && time - end < f64::from(self.cfg.merge_ms) / 1000.0 {
            return;
        }
        out.push(Event {
            kind: EventKind::SweepEnd,
            strength: 1.0,
            time: end.max(a.start),
        });
        self.last_end = end;
        self.active = None;
    }

    /// Strength (0..1) if the segment is a sweep under `c`.
    fn qualifies(&self, tr: &Track, s: &Segment, c: &Criteria) -> Option<f32> {
        let dur = s.end - s.start;
        let travel = (s.y_end - s.y_start).abs();
        let slope = s.slope.abs();
        if dur < c.min_dur
            || travel < c.min_travel
            || slope < c.min_slope
            || s.resid > c.max_resid
            || s.prom < c.min_prom
            || (s.n as f64) < f64::from(c.min_density) * (dur / c.frame_s + 1.0)
        {
            return None;
        }
        if c.reject_kicks
            && s.slope < 0.0
            && s.y_end < self.cfg.kick_end_hz.log2()
            && s.y_start < self.cfg.kick_start_hz.log2()
        {
            return None;
        }
        if c.min_late_slope_ratio > 0.0 {
            let mid = 0.5 * (s.start + s.end);
            let early = tr.slope_between(s.start, mid)?;
            let late = tr.slope_between(mid, s.end)?;
            if late * early.signum() < c.min_late_slope_ratio * early.abs() {
                return None;
            }
        }
        // Small glides entirely inside the vocal range are mostly sung scoops.
        if c.reject_vocal
            && s.y_lo >= self.cfg.vocal_min_hz.log2()
            && s.y_hi <= self.cfg.vocal_max_hz.log2()
            && travel < self.cfg.vocal_min_travel_oct
        {
            return None;
        }
        let speed = ((slope / c.min_slope - 1.0) / 4.0).clamp(0.0, 1.0);
        let clarity = ((s.prom - c.min_prom) / 15.0).clamp(0.0, 1.0);
        let length = ((travel / c.min_travel - 1.0) / 3.0).clamp(0.0, 1.0);
        let straight = 1.0 - 0.5 * (s.resid / c.max_resid).clamp(0.0, 1.0);
        Some(((0.25 + 0.25 * speed + 0.25 * clarity + 0.25 * length) * straight).clamp(0.05, 1.0))
    }

    /// Power spectrum of the bass input.
    fn bass_spectrum(&mut self) {
        let b = &mut self.bass_fft;
        for (x, w) in b.input.iter_mut().zip(&b.window) {
            *x *= w;
        }
        // Can only fail on wrong buffer lengths, which are fixed at construction.
        let _ = b
            .fft
            .process_with_scratch(&mut b.input, &mut b.output, &mut b.scratch);
        for (p, c) in b.power.iter_mut().zip(&b.output) {
            *p = c.norm_sqr();
        }
    }

    /// Noise path: position of the bump above the running-average spectrum.
    fn noise_update(&mut self, power: &[f32], t: f64) {
        let (af, asl) = (self.noise_a_fast, self.noise_a_slow);
        let mut top = f32::NEG_INFINITY;
        for (i, &(s, e)) in self.noise_bins.iter().enumerate() {
            let p: f32 = power[s..e].iter().sum::<f32>() / (e - s) as f32;
            let d = 10.0 * (p + 1e-14).log10();
            let (f, sl) = (&mut self.noise_fast[i], &mut self.noise_slow[i]);
            if f.is_nan() {
                *f = d;
                *sl = d;
            }
            *f += af * (d - *f);
            *sl += asl * (*f - *sl);
            self.noise_excess[i] = *f - *sl;
            top = top.max(*f);
        }
        if self.hops as f64 * self.hop_s < 0.5 * f64::from(self.cfg.noise_slow_s) {
            return;
        }
        self.noise_scratch.clear();
        self.noise_scratch.extend_from_slice(&self.noise_excess);
        let m = self.noise_scratch.len() / 2;
        let med = *self
            .noise_scratch
            .select_nth_unstable_by(m, f32::total_cmp)
            .1;
        let (k, &ex) = self
            .noise_excess
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .expect("noise bands");
        let contrast = ex - med;
        if ex < self.cfg.noise_min_excess_db
            || contrast < self.cfg.noise_min_contrast_db
            || self.noise_fast[k] < top - 30.0
        {
            return;
        }
        let n = self.noise_excess.len();
        let d = if k > 0 && k + 1 < n {
            let (a, b, c) = (
                self.noise_excess[k - 1],
                self.noise_excess[k],
                self.noise_excess[k + 1],
            );
            let den = a - 2.0 * b + c;
            if den.abs() > 1e-9 {
                (0.5 * (a - c) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            }
        } else {
            0.0
        };
        let y = self.cfg.noise_min_hz.log2() + (k as f32 + 0.5 + d) * self.cfg.noise_band_oct;
        let p = Point {
            t,
            y,
            prom: contrast,
        };
        let active_here = self.active.is_some_and(|a| a.src == Src::Noise);
        let tr = &mut self.noise_track;
        if tr.alive && (y - tr.predict(t)).abs() <= self.cfg.noise_max_jump_oct {
            tr.push(p);
        } else if !(active_here && tr.alive) {
            tr.reset(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Analyzer;
    use crate::fixtures;
    use crate::tests::config;
    use std::f64::consts::TAU;

    const SR: u32 = 48_000;

    fn sweeps(samples: &[f32]) -> Vec<Event> {
        let mut a = Analyzer::new(SR, &config());
        let mut ev = Vec::new();
        for b in samples.chunks(2 * 1000) {
            ev.extend(a.process(b).1);
        }
        ev.retain(|e| matches!(e.kind, EventKind::SweepStart { .. } | EventKind::SweepEnd));
        // Always paired, alternating.
        for (i, e) in ev.iter().enumerate() {
            assert_eq!(
                matches!(e.kind, EventKind::SweepStart { .. }),
                i % 2 == 0,
                "unpaired: {ev:?}"
            );
        }
        ev
    }

    fn starts(ev: &[Event]) -> Vec<(f64, bool)> {
        ev.iter()
            .filter_map(|e| match e.kind {
                EventKind::SweepStart { rising } => Some((e.time, rising)),
                _ => None,
            })
            .collect()
    }

    /// Mono → stereo interleaved.
    fn stereo(m: &[f32]) -> Vec<f32> {
        m.iter().flat_map(|&x| [x, x]).collect()
    }

    /// A log glide f0→f1 from t0 for dur seconds, amplitude amp, added into `m`.
    fn glide(m: &mut [f32], t0: f64, dur: f64, f0: f64, f1: f64, amp: f32) {
        let mut ph = 0.0f64;
        let s0 = (t0 * f64::from(SR)) as usize;
        let n = (dur * f64::from(SR)) as usize;
        for i in 0..n {
            let x = i as f64 / n as f64;
            let f = f0 * (f1 / f0).powf(x);
            ph += TAU * f / f64::from(SR);
            let env = (x * 50.0).min(1.0).min((1.0 - x) * 50.0) as f32;
            if let Some(v) = m.get_mut(s0 + i) {
                *v += amp * env * ph.sin() as f32;
            }
        }
    }

    fn drums(secs: f64) -> Vec<f32> {
        let fx = fixtures::jungle_170(SR);
        let n = (secs * f64::from(SR)) as usize;
        let mut m: Vec<f32> = fx
            .samples
            .chunks_exact(2)
            .map(|lr| 0.5 * (lr[0] + lr[1]))
            .collect();
        m.resize(n, 0.0);
        m
    }

    fn kicks(secs: f64) -> Vec<f32> {
        let n = (secs * f64::from(SR)) as usize;
        let mut m = vec![0.0f32; n];
        let period = (0.35 * f64::from(SR)) as usize;
        for s0 in (0..n).step_by(period) {
            let mut ph = 0.0f64;
            for i in 0..(0.25 * f64::from(SR)) as usize {
                let t = i as f64 / f64::from(SR);
                let f = 50.0 + 250.0 * (-t / 0.03).exp();
                ph += TAU * f / f64::from(SR);
                if let Some(v) = m.get_mut(s0 + i) {
                    *v += 0.8 * (-t / 0.12).exp() as f32 * ph.sin() as f32;
                }
            }
        }
        m
    }

    #[test]
    fn rising_glide_over_drums_is_one_rising_sweep() {
        let mut m = drums(6.0);
        glide(&mut m, 3.0, 0.4, 400.0, 1600.0, 0.3);
        let ev = sweeps(&stereo(&m));
        let s = starts(&ev);
        let near: Vec<_> = s.iter().filter(|(t, _)| (t - 3.0).abs() < 0.5).collect();
        assert_eq!(near.len(), 1, "{ev:?}");
        assert!(near[0].1, "rising");
        assert!((near[0].0 - 3.0).abs() <= 0.03, "start at {}", near[0].0);
        assert!(s.len() <= 1, "extra sweeps: {s:?}");
        let end = ev.iter().find(|e| e.kind == EventKind::SweepEnd).unwrap();
        assert!(end.time > 3.2 && end.time < 3.6, "end at {}", end.time);
    }

    #[test]
    fn falling_glide_is_falling() {
        let mut m = drums(6.0);
        glide(&mut m, 2.5, 0.4, 2000.0, 500.0, 0.3);
        let s = starts(&sweeps(&stereo(&m)));
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(!s[0].1);
        assert!((s[0].0 - 2.5).abs() <= 0.03, "start at {}", s[0].0);
    }

    #[test]
    fn filtered_noise_riser_is_rising() {
        // White noise through a 2nd-order bandpass whose centre sweeps 300 Hz → 6 kHz over 2 s.
        let n = 6 * SR as usize;
        let mut m = vec![0.0f32; n];
        let mut seed = 12345u32;
        let (mut y1, mut y2, mut x1, mut x2) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let (t0, dur) = (3.0, 2.0);
        for (i, v) in m.iter_mut().enumerate() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = (seed >> 8) as f64 / f64::from(1u32 << 24) * 2.0 - 1.0;
            let t = i as f64 / f64::from(SR);
            let u = ((t - t0) / dur).clamp(0.0, 1.0);
            let fc = 300.0 * 20f64.powf(u);
            let q = 4.0;
            let w = TAU * fc / f64::from(SR);
            let alpha = w.sin() / (2.0 * q);
            let a0 = 1.0 + alpha;
            let y = (alpha * x - alpha * x2 + 2.0 * w.cos() * y1 - (1.0 - alpha) * y2) / a0;
            (x2, x1, y2, y1) = (x1, x, y1, y);
            let gate = if (t0..t0 + dur).contains(&t) {
                1.0
            } else {
                0.0
            };
            *v = (0.05 * x + gate * 1.5 * y) as f32;
        }
        let s = starts(&sweeps(&stereo(&m)));
        assert!(!s.is_empty(), "no sweep");
        assert!(s.iter().all(|&(t, r)| r && t > 2.9 && t < 5.0), "{s:?}");
        assert!(s.len() <= 2, "{s:?}");
    }

    #[test]
    fn kicks_alone_are_not_sweeps() {
        let s = starts(&sweeps(&stereo(&kicks(8.0))));
        assert!(s.is_empty(), "{s:?}");
    }

    #[test]
    fn drum_loop_is_not_sweeps() {
        let s = starts(&sweeps(&stereo(&drums(8.0))));
        assert!(s.is_empty(), "{s:?}");
    }

    #[test]
    fn steady_and_vibrato_tones_are_not_sweeps() {
        let n = 6 * SR as usize;
        let mut m = vec![0.0f32; n];
        let mut ph = [0.0f64; 2];
        for (i, v) in m.iter_mut().enumerate() {
            let t = i as f64 / f64::from(SR);
            // steady 440 Hz + vibrato tone around 900 Hz (±0.6 semitone at 6 Hz).
            let fv = 900.0 * 2f64.powf(0.05 * (TAU * 6.0 * t).sin());
            ph[0] += TAU * 440.0 / f64::from(SR);
            ph[1] += TAU * fv / f64::from(SR);
            *v = 0.3 * ph[0].sin() as f32 + 0.3 * ph[1].sin() as f32;
        }
        let s = starts(&sweeps(&stereo(&m)));
        assert!(s.is_empty(), "{s:?}");
        let mut k = kicks(6.0);
        for (a, b) in k.iter_mut().zip(&m) {
            *a += b;
        }
        let s = starts(&sweeps(&stereo(&k)));
        assert!(s.is_empty(), "with kicks: {s:?}");
    }

    #[test]
    fn bass_dive_over_kicks_is_falling() {
        // 250 → 60 Hz over 0.25 s (2 octaves), linear in log frequency, between kicks.
        let mut m = kicks(6.0);
        glide(&mut m, 3.1, 0.25, 250.0, 60.0, 0.5);
        let s = starts(&sweeps(&stereo(&m)));
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(!s[0].1);
        assert!((s[0].0 - 3.1).abs() <= 0.06, "start at {}", s[0].0);
    }

    #[test]
    fn slow_riser_is_one_sweep_reported_within_the_delay_cap() {
        // 500 → 1400 Hz over 2 s: 0.74 octave/s, too slow for the fast path.
        let mut m = drums(6.0);
        glide(&mut m, 2.0, 2.0, 500.0, 1400.0, 0.3);
        let mut a = Analyzer::new(SR, &config());
        let mut found = Vec::new();
        for b in m
            .iter()
            .flat_map(|&x| [x, x])
            .collect::<Vec<_>>()
            .chunks(2 * 256)
        {
            let (st, ev) = a.process(b);
            for e in ev {
                if let EventKind::SweepStart { rising } = e.kind {
                    found.push((e.time, rising, st.time - e.time));
                }
            }
        }
        assert_eq!(found.len(), 1, "{found:?}");
        let (t, rising, delay) = found[0];
        assert!(rising);
        assert!((1.95..2.5).contains(&t), "start at {t}");
        assert!(delay <= 0.45, "reported {delay} s late");
    }

    #[test]
    fn a_gesture_with_a_short_hitch_is_one_sweep() {
        // 400 → 800 Hz in 0.2 s, 40 ms hold, then 800 → 1600 Hz in 0.2 s: one rising sweep.
        let n = 4 * SR as usize;
        let mut m = vec![0.0f32; n];
        let mut ph = 0.0f64;
        for (i, v) in m.iter_mut().enumerate() {
            let t = i as f64 / f64::from(SR) - 1.5;
            let oct = if t < 0.0 {
                -1.0
            } else if t < 0.2 {
                t / 0.2
            } else if t < 0.24 {
                1.0
            } else if t < 0.44 {
                1.0 + (t - 0.24) / 0.2
            } else {
                -1.0
            };
            if oct < 0.0 {
                continue;
            }
            ph += TAU * 400.0 * 2f64.powf(oct) / f64::from(SR);
            *v = 0.3 * ph.sin() as f32;
        }
        let ev = sweeps(&stereo(&m));
        let s = starts(&ev);
        assert_eq!(s.len(), 1, "{ev:?}");
        assert!(s[0].1);
    }
}
