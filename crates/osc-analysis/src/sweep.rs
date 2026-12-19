//! Sweep detection (Phase 9): pitch glides and filter sweeps → `SweepStart` / `SweepEnd`.
//!
//! Two paths feed one state machine:
//! - **Tonal**: the most prominent spectral peaks of each frame (parabolic interpolation, prominence over
//!   the median of their ±¼-octave neighbourhood) are linked into tracks across hops in log frequency.
//! - **Noise**: the frequency of the spectral bump that stands out above the running-average spectrum
//!   (¼-octave bands), for filtered-noise risers and filter sweeps.
//!
//! A sweep is a track whose recent history fits a straight line in log frequency (`max_resid_oct`) for at
//! least `min_dur_ms`, travelling at least `min_travel_oct` at `min_slope_oct_s` or faster. It is
//! announced as soon as that holds, with `time` = where the straight segment began, and ends when the
//! track stalls, vanishes, or after `max_dur_s`. Kick-drum pitch drops (falling, ending low, starting not
//! very high) are rejected. Pure and allocation-free after construction.

use osc_core::config::SweepConfig;
use osc_core::{Event, EventKind};

/// Track history kept (points). At 48 kHz / 256-sample hops this is ~1.4 s.
const HIST: usize = 256;
/// Tonal tracks kept at once.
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
    id: u32,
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
            id: 0,
            pts: vec![Point::default(); HIST],
            head: 0,
            len: 0,
            last_t: f64::NEG_INFINITY,
            alive: false,
            used_until: f64::NEG_INFINITY,
            matched: false,
        }
    }

    fn reset(&mut self, id: u32, p: Point) {
        self.id = id;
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

    /// The longest straight segment ending at the newest point, within `max_s`, not before `used_until`.
    fn segment(&self, max_s: f64, max_resid: f32) -> Option<Segment> {
        let newest = self.back(0);
        let mut f = Fit::default();
        let mut best = None;
        for i in 0..self.len {
            let p = self.back(i);
            if newest.t - p.t > max_s || p.t < self.used_until {
                break;
            }
            f.add(p);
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
    slope: f32,
    resid: f32,
    prom: f32,
    /// Points in the segment.
    n: usize,
}

/// Thresholds of one path (tonal or noise).
#[derive(Clone, Copy)]
struct Criteria {
    min_dur: f64,
    min_travel: f32,
    min_slope: f32,
    max_resid: f32,
    min_prom: f32,
    reject_kicks: bool,
}

#[derive(Clone, Copy)]
struct Active {
    /// Track index; `usize::MAX` = the noise track.
    track: usize,
    rising: bool,
    start: f64,
    min_slope: f32,
}

pub(crate) struct SweepTracker {
    cfg: SweepConfig,
    hop_s: f64,
    /// Frame centre lies this far before the hop time. Seconds.
    centre_lag: f64,
    bin_hz: f32,
    lo_bin: usize,
    hi_bin: usize,
    /// Power per bin of the current frame. dB.
    db: Vec<f32>,
    scratch: Vec<f32>,
    cands: Vec<(usize, f32)>,
    peaks: Vec<Point>,
    tracks: Vec<Track>,
    next_id: u32,
    links: Vec<(f32, usize, usize)>,
    // noise path
    noise_bins: Vec<(usize, usize)>,
    noise_fast: Vec<f32>,
    noise_slow: Vec<f32>,
    noise_excess: Vec<f32>,
    noise_track: Track,
    noise_a_fast: f32,
    noise_a_slow: f32,
    tonal: Criteria,
    noise: Criteria,
    active: Option<Active>,
    last_end: f64,
    hops: u64,
}

impl SweepTracker {
    pub(crate) fn new(
        cfg: &SweepConfig,
        hop_s: f64,
        fft_size: usize,
        sample_rate: u32,
        n_bins: usize,
    ) -> SweepTracker {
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
        SweepTracker {
            hop_s,
            centre_lag: 0.5 * fft_size as f64 / f64::from(sample_rate),
            bin_hz,
            lo_bin: to_bin(cfg.min_hz),
            hi_bin: to_bin(cfg.max_hz),
            db: vec![0.0; n_bins],
            scratch: Vec::with_capacity(n_bins),
            cands: Vec::with_capacity(MAX_CANDIDATES),
            peaks: Vec::with_capacity(cfg.max_peaks),
            tracks: vec![Track::new(); MAX_TRACKS],
            next_id: 1,
            links: Vec::with_capacity(MAX_TRACKS * cfg.max_peaks),
            noise_bins,
            noise_fast: vec![f32::NAN; nb],
            noise_slow: vec![f32::NAN; nb],
            noise_excess: vec![0.0; nb],
            noise_track: Track::new(),
            noise_a_fast: alpha(cfg.noise_fast_ms / 1000.0),
            noise_a_slow: alpha(cfg.noise_slow_s),
            tonal: Criteria {
                min_dur: f64::from(cfg.min_dur_ms) / 1000.0,
                min_travel: cfg.min_travel_oct,
                min_slope: cfg.min_slope_oct_s,
                max_resid: cfg.max_resid_oct,
                min_prom: cfg.min_mean_prominence_db,
                reject_kicks: true,
            },
            noise: Criteria {
                min_dur: f64::from(cfg.noise_min_dur_ms) / 1000.0,
                min_travel: cfg.noise_min_travel_oct,
                min_slope: cfg.noise_min_slope_oct_s,
                max_resid: cfg.noise_max_resid_oct,
                min_prom: cfg.noise_min_contrast_db,
                reject_kicks: false,
            },
            cfg: cfg.clone(),
            active: None,
            last_end: f64::NEG_INFINITY,
            hops: 0,
        }
    }

    /// One hop. `power` is the main spectrum's power per bin for the frame ending at `time`.
    /// `silent` ends any sweep and pauses tracking.
    pub(crate) fn update(&mut self, time: f64, power: &[f32], silent: bool, out: &mut Vec<Event>) {
        if !self.cfg.enabled {
            return;
        }
        self.hops += 1;
        let t = time - self.centre_lag;
        if silent {
            for tr in &mut self.tracks {
                tr.alive = false;
            }
            self.noise_track.alive = false;
            self.end(time, out);
            return;
        }
        for (d, &p) in self.db.iter_mut().zip(power) {
            *d = 10.0 * (p + 1e-14).log10();
        }
        self.find_peaks(t);
        self.link(t);
        if self.cfg.noise_enabled {
            self.noise_update(power, t);
        }

        let max_gap = f64::from(self.cfg.max_gap_ms) / 1000.0 + 1e-6;
        // ---- an active sweep: continue or end
        if let Some(a) = self.active {
            let track = if a.track == usize::MAX {
                &self.noise_track
            } else {
                &self.tracks[a.track]
            };
            let end_window = self.end_window(a.track);
            let gap = if a.track == usize::MAX {
                3.0 * max_gap
            } else {
                max_gap
            };
            let stalled = if !track.alive || t - track.last_t > gap {
                true
            } else if t - a.start < end_window {
                false
            } else {
                let dir = if a.rising { 1.0 } else { -1.0 };
                track
                    .slope_since(t - end_window)
                    .is_some_and(|s| s * dir < self.cfg.end_slope_ratio * a.min_slope)
            };
            let handed_over = stalled && self.hand_over(a, t);
            if (stalled && !handed_over) || time - a.start >= f64::from(self.cfg.max_dur_s) {
                self.end(time, out);
            }
        }
        // ---- kill tracks that lost their peak
        for tr in &mut self.tracks {
            if tr.alive && t - tr.last_t > max_gap {
                tr.alive = false;
            }
        }
        if self.noise_track.alive && t - self.noise_track.last_t > 3.0 * max_gap {
            self.noise_track.alive = false;
        }
        // ---- a new sweep
        if self.active.is_some() || time - self.last_end < f64::from(self.cfg.min_gap_ms) / 1000.0 {
            return;
        }
        let mut best: Option<(f32, usize, Segment, Criteria)> = None;
        let fit_max = f64::from(self.cfg.fit_max_s);
        for (i, tr) in self.tracks.iter().enumerate() {
            if !tr.alive || tr.last_t < t - 1e-9 {
                continue;
            }
            if let Some(seg) = tr.segment(fit_max, self.tonal.max_resid)
                && let Some(s) = self.qualifies(&seg, &self.tonal)
                && best.as_ref().is_none_or(|b| s > b.0)
            {
                best = Some((s, i, seg, self.tonal));
            }
        }
        if self.cfg.noise_enabled
            && self.noise_track.alive
            && self.noise_track.last_t >= t - 1e-9
            && let Some(seg) = self.noise_track.segment(fit_max, self.noise.max_resid)
            && let Some(s) = self.qualifies(&seg, &self.noise)
            && best.as_ref().is_none_or(|b| s > b.0)
        {
            best = Some((s, usize::MAX, seg, self.noise));
        }
        if let Some((strength, track, seg, crit)) = best {
            let rising = seg.slope > 0.0;
            let start = seg.start.max(self.last_end).max(0.0);
            out.push(Event {
                kind: EventKind::SweepStart { rising },
                strength,
                time: start,
            });
            if track == usize::MAX {
                self.noise_track.used_until = seg.end + 1e-6;
            } else {
                self.tracks[track].used_until = seg.end + 1e-6;
            }
            self.active = Some(Active {
                track,
                rising,
                start,
                min_slope: crit.min_slope,
            });
        }
    }

    /// The active sweep's track stalled or vanished: continue on another track (or the noise track) that
    /// is near where the sweep should be now and still moving the same way. True if it found one.
    fn hand_over(&mut self, a: Active, t: f64) -> bool {
        let from = if a.track == usize::MAX {
            &self.noise_track
        } else {
            &self.tracks[a.track]
        };
        let pred = from.predict(t);
        let dir = if a.rising { 1.0 } else { -1.0 };
        let ok = |tr: &Track, end_window: f64| {
            tr.alive
                && tr.last_t >= t - 1e-9
                && (tr.back(0).y - pred).abs() <= 2.0 * self.cfg.max_jump_oct
                && tr
                    .slope_since(t - end_window)
                    .is_some_and(|s| s * dir >= self.cfg.end_slope_ratio * a.min_slope)
        };
        let (tonal_w, noise_w) = (self.end_window(0), self.end_window(usize::MAX));
        let next = (0..self.tracks.len())
            .filter(|&i| i != a.track && ok(&self.tracks[i], tonal_w))
            .min_by(|&i, &j| {
                let d = |k: usize| (self.tracks[k].back(0).y - pred).abs();
                d(i).total_cmp(&d(j))
            })
            .or_else(|| {
                (a.track != usize::MAX && self.cfg.noise_enabled && ok(&self.noise_track, noise_w))
                    .then_some(usize::MAX)
            });
        match next {
            Some(i) => {
                if let Some(act) = &mut self.active {
                    act.track = i;
                }
                true
            }
            None => false,
        }
    }

    /// Window over which a track's recent slope is judged. Seconds.
    fn end_window(&self, track: usize) -> f64 {
        let ms = if track == usize::MAX {
            self.cfg.noise_end_window_ms
        } else {
            self.cfg.end_window_ms
        };
        f64::from(ms) / 1000.0
    }

    fn end(&mut self, time: f64, out: &mut Vec<Event>) {
        if let Some(a) = self.active.take() {
            out.push(Event {
                kind: EventKind::SweepEnd,
                strength: 1.0,
                time: time.max(a.start),
            });
            self.last_end = time;
            // The rest of this motion must not re-trigger.
            let tr = if a.track == usize::MAX {
                &mut self.noise_track
            } else {
                &mut self.tracks[a.track]
            };
            tr.used_until = tr.last_t + 1e-6;
        }
    }

    /// Strength (0..1) if the segment is a sweep under `c`.
    fn qualifies(&self, s: &Segment, c: &Criteria) -> Option<f32> {
        let dur = s.end - s.start;
        let travel = (s.y_end - s.y_start).abs();
        let slope = s.slope.abs();
        if dur < c.min_dur
            || travel < c.min_travel
            || slope < c.min_slope
            || s.resid > c.max_resid
            || s.prom < c.min_prom
            || (s.n as f64) < f64::from(self.cfg.min_density) * (dur / self.hop_s + 1.0)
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
        let speed = ((slope / c.min_slope - 1.0) / 4.0).clamp(0.0, 1.0);
        let clarity = ((s.prom - c.min_prom) / 15.0).clamp(0.0, 1.0);
        let straight = 1.0 - 0.5 * (s.resid / c.max_resid).clamp(0.0, 1.0);
        Some(((0.3 + 0.35 * speed + 0.35 * clarity) * straight).clamp(0.05, 1.0))
    }

    /// The frame's most prominent tonal peaks into `self.peaks`.
    fn find_peaks(&mut self, t: f64) {
        self.peaks.clear();
        self.cands.clear();
        let (lo, hi) = (self.lo_bin, self.hi_bin);
        let top = self.db[lo..hi]
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let floor = top - self.cfg.max_below_top_db;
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
                if prom >= self.cfg.min_prominence_db {
                    if self.cands.len() == MAX_CANDIDATES {
                        break;
                    }
                    self.cands.push((k, prom));
                }
            }
        }
        self.cands.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        for &(k, prom) in self.cands.iter().take(self.cfg.max_peaks) {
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
    fn link(&mut self, t: f64) {
        self.links.clear();
        for (ti, tr) in self.tracks.iter_mut().enumerate() {
            tr.matched = false;
            if !tr.alive {
                continue;
            }
            let pred = tr.predict(t);
            // Bridged hops (a drum hit masking the peak) widen the gate.
            let missed = ((t - tr.last_t) / self.hop_s - 1.0).round().max(0.0) as f32;
            let gate = self.cfg.max_jump_oct * (1.0 + 0.5 * missed);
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
            let active = self.active.map(|a| a.track);
            let slot = self
                .tracks
                .iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != active)
                .min_by(|a, b| {
                    (a.1.alive, a.1.last_t)
                        .partial_cmp(&(b.1.alive, b.1.last_t))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i);
            if let Some(i) = slot {
                let id = self.next_id;
                self.next_id = self.next_id.wrapping_add(1);
                self.tracks[i].reset(id, p);
            }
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
        self.scratch.clear();
        self.scratch.extend_from_slice(&self.noise_excess);
        let m = self.scratch.len() / 2;
        let med = *self.scratch.select_nth_unstable_by(m, f32::total_cmp).1;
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
        let tr = &mut self.noise_track;
        if tr.alive && (y - tr.predict(t)).abs() <= self.cfg.noise_max_jump_oct {
            tr.push(p);
        } else if !(self.active.is_some_and(|a| a.track == usize::MAX) && tr.alive) {
            tr.reset(0, p);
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
}
