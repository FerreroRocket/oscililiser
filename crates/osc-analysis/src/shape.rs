//! Shape recognition (Phase 10): sounds recognised by the shape of their spectrogram → `Shape { id, contour }`.
//!
//! **Spectrogram.** Every hop the main power spectrum is reduced to a log-frequency spectrum
//! (`bins_per_octave` bins from `min_hz` to `max_hz`; FFT bins are summed into each log bin, and log bins
//! narrower than an FFT bin interpolate) and kept in a ring, stamped with the centre time of its window.
//!
//! **Segmentation and foreground.** Every percussive onset (all streams) opens a segment at the onset time,
//! unless it falls within `merge_ms` of an open segment's start. The segment's background is the per-bin
//! median of the `background_s` before the onset (frozen for the segment), and its foreground per frame is
//! the power above `background_margin_db` × that background, so pads and loops underneath don't count.
//! The segment ends when its foreground level stays `end_drop_db` below its peak for `end_hold_ms`, at the
//! next onset if it has already decayed `next_onset_drop_db` by then, or after `max_dur_s`.
//!
//! **Descriptor** (pitch- and speed-invariant):
//! - the dominant component's log frequency (the strongest foreground peak, kept continuous; for noisy
//!   sounds the foreground centroid) *relative to its start*, resampled to 16 points over the sound;
//! - the foreground level relative to its peak, resampled to 16 points (30 dB = 1);
//! - the mean foreground spectrum *relative to the dominant bin*, in ½-octave steps over ±3 octaves.
//!
//! Distance: weighted mean of the contour difference (small-band DTW), the envelope and the profile
//! differences, each in units of its configured scale, plus penalties for a tonal/noisy mismatch and for
//! durations further apart than `max_speed_ratio`.
//!
//! **Clustering.** A finished sound joins the nearest of up to `candidates` clusters within `threshold`
//! (template: running mean), else starts one (evicting the least recently heard cluster, id holders last).
//! A cluster heard `min_occurrences` times within `memory_s` gets one of 32 ids (a free one, else the
//! least recently heard holder's) and a contour class from its template; a cluster heard `loop_max` times
//! within `loop_window_s` is a loop and never reports (with `exclude_drums`, as are drum-triggered sounds
//! shorter than `drum_max_ms`).
//!
//! **Reporting.** Once a cluster holds an id, a new sound is matched from its first `prefix_ms` (up to
//! `report_by_ms`) against the template stretched by several speed factors, and reported as soon as it
//! matches within `prefix_threshold`; otherwise it is reported when it ends, if its cluster holds an id.
//! `time` = the sound's onset. Pure, deterministic, no allocation after construction.

use osc_core::config::ShapeConfig;
use osc_core::{Contour, Event, EventKind};

/// Contour / envelope points.
pub(crate) const N_PTS: usize = 16;
/// Spectral profile points: −3..+3 octaves around the dominant in ½-octave steps.
const N_PROF: usize = 13;
/// Ids.
pub(crate) const MAX_IDS: usize = 32;
/// Segments open at once.
const MAX_ACTIVE: usize = 6;
/// Occurrence times remembered per cluster.
const OCC: usize = 16;
/// Envelope / profile dB per unit.
const DB_UNIT: f32 = 30.0;
/// Stretch factors tried by early recognition (duration of the new sound / template mean duration).
const STRETCH: [f32; 7] = [0.5, 0.63, 0.8, 1.0, 1.25, 1.6, 2.0];
/// Prefix points compared by early recognition.
const PREFIX_PTS: usize = 8;
/// The onset flux peaks when the attack is this many half-windows past the window centre (calibrated on
/// the synthetic chirps).
const ONSET_LEAD: f64 = 0.5;
/// Penalty for comparing a tonal sound with a noisy one.
const TONAL_PENALTY: f32 = 0.5;

/// A finished sound's descriptor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Descriptor {
    /// Dominant log2 frequency relative to the start. Octaves.
    pub contour: [f32; N_PTS],
    /// Level relative to the peak / 30 dB, −1..0.
    pub env: [f32; N_PTS],
    /// Mean foreground level relative to the dominant / 30 dB, −1..0.2.
    pub prof: [f32; N_PROF],
    /// ln(duration in seconds).
    pub log_dur: f32,
    pub tonal: bool,
    /// Dominant at the start, in octaves above `min_hz` (not part of the distance).
    pub start_oct: f32,
}

/// Diagnostics for one finished segment (only recorded when the log is enabled; for the lab).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeLog {
    /// Onset. Seconds (stream time).
    pub t0: f64,
    /// Described length. Seconds.
    pub dur: f64,
    /// Started by kick/snare/hat onsets only.
    pub drum: bool,
    /// Why it was not clustered (`None` = clustered).
    pub skipped: Option<&'static str>,
    /// Followed the dominant peak (else the centroid).
    pub tonal: bool,
    /// Dominant frequency at the start. Hz.
    pub start_hz: f32,
    /// Foreground peak over the background's total power. dB.
    pub salience_db: f32,
    /// Candidate cluster it joined (index; not stable across evictions).
    pub cluster: usize,
    /// Distance to that cluster's template (0 for a new cluster).
    pub dist: f32,
    /// Its own contour class.
    pub contour: Contour,
    /// The cluster's id after this sound, if any.
    pub id: Option<u8>,
    /// Reported early (prefix match) with this id.
    pub early: Option<u8>,
    /// The cluster is a loop.
    pub looped: bool,
    /// Contour (octaves relative to the start), 16 points.
    pub contour_pts: [f32; N_PTS],
}

#[derive(Clone, Copy)]
enum BinMap {
    /// Sum of FFT bins `lo..hi`.
    Sum(usize, usize),
    /// Linear interpolation between FFT bins `i` and `i + 1`.
    Interp(usize, f32),
}

#[derive(Clone)]
struct Seg {
    active: bool,
    t0: f64,
    /// A kick/snare/hat onset opened or joined it.
    drum: bool,
    /// It started while an earlier sound was still loud.
    overlapped: bool,
    bg: Vec<f32>,
    bg_total: f32,
    /// Ring frame number of the next frame to process.
    next_frame: u64,
    /// Time of the segment's first frame.
    first_t: f64,
    n: usize,
    level: Vec<f32>,
    dom: Vec<f32>,
    cen: Vec<f32>,
    prom: Vec<f32>,
    /// Dominant bin of the latest frame (continuity).
    last_dom: Option<usize>,
    prof_acc: [f32; N_PROF],
    prof_w: f32,
    peak: f32,
    below: usize,
    reported: bool,
    early: Option<u8>,
    prefix_tried_n: usize,
}

impl Seg {
    fn new(n_bins: usize, max_frames: usize) -> Seg {
        Seg {
            active: false,
            t0: 0.0,
            drum: false,
            overlapped: false,
            bg: vec![0.0; n_bins],
            bg_total: 0.0,
            next_frame: 0,
            first_t: 0.0,
            n: 0,
            level: vec![0.0; max_frames],
            dom: vec![0.0; max_frames],
            cen: vec![0.0; max_frames],
            prom: vec![0.0; max_frames],
            last_dom: None,
            prof_acc: [0.0; N_PROF],
            prof_w: 0.0,
            peak: f32::NEG_INFINITY,
            below: 0,
            reported: false,
            early: None,
            prefix_tried_n: 0,
        }
    }
}

#[derive(Clone)]
struct Cluster {
    tmpl: Descriptor,
    members: u32,
    tonal_votes: i32,
    occ: [f64; OCC],
    occ_pos: usize,
    last: f64,
    id: Option<u8>,
    contour: Contour,
}

impl Cluster {
    fn count_since(&self, since: f64) -> usize {
        self.occ.iter().filter(|&&t| t >= since).count()
    }
}

pub(crate) struct ShapeTracker {
    cfg: ShapeConfig,
    hop_s: f64,
    /// Window centre lags the hop time by this. Seconds.
    centre_s: f64,
    /// Half the FFT window. Seconds.
    half_window_s: f64,
    n_bins: usize,
    bpo: f32,
    map: Vec<BinMap>,
    ring: Vec<f32>,
    ring_t: Vec<f64>,
    ring_len: usize,
    /// Frames written so far.
    frames: u64,
    max_frames: usize,
    segs: Vec<Seg>,
    clusters: Vec<Cluster>,
    owner: [Option<usize>; MAX_IDS],
    margin: f32,
    /// Running loudest segment peak (decays 1 dB/s), for event strength. dB.
    loud_ref: f32,
    scratch: Vec<f32>,
    fg: Vec<f32>,
    fg_db: Vec<f32>,
    /// Per-segment diagnostics, when enabled.
    log: Option<Vec<ShapeLog>>,
    /// dB rows of the last three frames (newest first), for the onset flux.
    db_hist: Vec<f32>,
    /// Onset flux history (ring) and its last two values.
    flux_hist: Vec<f32>,
    flux_pos: usize,
    flux_prev: [f32; 2],
    last_own_onset: f64,
}

impl ShapeTracker {
    pub(crate) fn new(
        cfg: &ShapeConfig,
        hop_s: f64,
        fft_size: usize,
        sample_rate: u32,
        n_fft_bins: usize,
    ) -> ShapeTracker {
        let bin_hz = sample_rate as f32 / fft_size as f32;
        let bpo = cfg.bins_per_octave as f32;
        let octaves = (cfg.max_hz / cfg.min_hz).log2();
        let n_bins = ((octaves * bpo).ceil() as usize).max(4);
        let log_min = cfg.min_hz.log2();
        let max_fft = n_fft_bins.saturating_sub(2).max(1);
        let map = (0..n_bins)
            .map(|b| {
                let lo_hz = 2f32.powf(log_min + b as f32 / bpo);
                let hi_hz = 2f32.powf(log_min + (b + 1) as f32 / bpo);
                let lo = (lo_hz / bin_hz).ceil() as usize;
                let hi = (hi_hz / bin_hz).ceil() as usize;
                if hi > lo && hi <= max_fft + 1 {
                    BinMap::Sum(lo.max(1), hi.min(max_fft + 1))
                } else {
                    let c = (lo_hz * hi_hz).sqrt() / bin_hz;
                    let i = (c.floor() as usize).min(max_fft - 1);
                    BinMap::Interp(i, (c - i as f32).clamp(0.0, 1.0))
                }
            })
            .collect();
        let ring_len = ((f64::from(cfg.background_s) + 1.0) / hop_s).ceil() as usize + 16;
        let max_frames = (f64::from(cfg.max_dur_s) / hop_s).ceil() as usize + 2;
        let half_window_s = 0.5 * fft_size as f64 / f64::from(sample_rate);
        ShapeTracker {
            cfg: cfg.clone(),
            hop_s,
            centre_s: half_window_s,
            half_window_s,
            n_bins,
            bpo,
            map,
            ring: vec![0.0; ring_len * n_bins],
            ring_t: vec![f64::NEG_INFINITY; ring_len],
            ring_len,
            frames: 0,
            max_frames,
            segs: (0..MAX_ACTIVE)
                .map(|_| Seg::new(n_bins, max_frames))
                .collect(),
            clusters: Vec::with_capacity(cfg.candidates),
            owner: [None; MAX_IDS],
            margin: 10f32.powf(cfg.background_margin_db / 10.0),
            loud_ref: f32::NEG_INFINITY,
            scratch: Vec::with_capacity(ring_len.max(2 * n_bins)),
            fg: vec![0.0; n_bins],
            fg_db: vec![0.0; n_bins],
            log: None,
            db_hist: vec![0.0; 3 * n_bins],
            flux_hist: vec![0.0; (1.0 / hop_s).ceil() as usize],
            flux_pos: 0,
            flux_prev: [0.0; 2],
            last_own_onset: f64::NEG_INFINITY,
        }
    }

    /// Spectral-flux onset on the log-frequency spectrum (rise over the max of the ±1-bin neighbourhood two
    /// frames back, so vibrato and glides don't count), peak-picked one frame late against
    /// `max(onset_min_rise_db, onset_ratio × median)` of the last second. Returns the onset time.
    fn detect_onset(&mut self) -> Option<f64> {
        let n = self.n_bins;
        let slot = ((self.frames - 1) % self.ring_len as u64) as usize;
        self.db_hist.copy_within(0..2 * n, n);
        let mut top = f32::NEG_INFINITY;
        for b in 0..n {
            let v = 10.0 * (self.ring[slot * n + b] + 1e-20).log10();
            self.db_hist[b] = v;
            top = top.max(v);
        }
        let floor = top - 80.0;
        let mut flux = 0.0;
        if self.frames > 3 {
            for b in 0..n {
                let r = |bb: usize| self.db_hist[2 * n + bb].max(floor);
                let reference = r(b.saturating_sub(1)).max(r(b)).max(r((b + 1).min(n - 1)));
                flux += (self.db_hist[b].max(floor) - reference).max(0.0);
            }
            flux /= n as f32;
        }
        self.flux_hist[self.flux_pos] = flux;
        self.flux_pos = (self.flux_pos + 1) % self.flux_hist.len();
        self.scratch.clear();
        self.scratch.extend_from_slice(&self.flux_hist);
        let m = self.scratch.len() / 2;
        let med = *self.scratch.select_nth_unstable_by(m, f32::total_cmp).1;
        let [prev, prev2] = self.flux_prev;
        self.flux_prev = [flux, prev];
        let thr = self.cfg.onset_min_rise_db.max(self.cfg.onset_ratio * med);
        // The frame before the newest one is the candidate.
        let t_prev =
            self.ring_t[((self.frames + self.ring_len as u64 - 2) % self.ring_len as u64) as usize];
        let t_on = t_prev + ONSET_LEAD * self.half_window_s;
        let merge = f64::from(self.cfg.merge_ms) / 1000.0;
        if prev > thr && prev >= prev2 && prev > flux && t_on - self.last_own_onset >= merge {
            self.last_own_onset = t_on;
            return Some(t_on);
        }
        None
    }

    /// Record a [`ShapeLog`] per finished segment (allocates; for the lab and tests).
    pub(crate) fn enable_log(&mut self) {
        self.log.get_or_insert_with(Vec::new);
    }

    /// The diagnostics recorded so far.
    pub(crate) fn log(&self) -> &[ShapeLog] {
        self.log.as_deref().unwrap_or(&[])
    }

    /// One hop: `power` is the main spectrum for the window ending at `time`; `events` are this hop's
    /// new events (only the percussive onsets are used). `Shape` events go to `out`.
    pub(crate) fn update(
        &mut self,
        time: f64,
        power: &[f32],
        events: &[Event],
        silent: bool,
        out: &mut Vec<Event>,
    ) {
        // ---- log-frequency frame into the ring
        let slot = (self.frames % self.ring_len as u64) as usize;
        let row = &mut self.ring[slot * self.n_bins..(slot + 1) * self.n_bins];
        for (v, m) in row.iter_mut().zip(&self.map) {
            *v = match *m {
                BinMap::Sum(lo, hi) => power[lo..hi].iter().sum(),
                BinMap::Interp(i, f) => power[i] * (1.0 - f) + power[i + 1] * f,
            };
        }
        self.ring_t[slot] = time - self.centre_s;
        self.frames += 1;
        self.loud_ref -= self.hop_s as f32;
        if !self.cfg.enabled {
            return;
        }

        // ---- own onset detection (tonal sounds the drum-tuned streams miss)
        let own = self.detect_onset();

        // ---- onsets open (or end) segments
        let merge = f64::from(self.cfg.merge_ms) / 1000.0;
        let mut cands = [(0.0f64, false); 9];
        let mut n_c = 0;
        if let Some(t) = own {
            cands[0] = (t, false);
            n_c = 1;
        }
        for e in events.iter().filter(|e| e.kind.is_percussive()) {
            if n_c < cands.len() {
                cands[n_c] = (
                    e.time,
                    matches!(e.kind, EventKind::Kick | EventKind::Snare | EventKind::Hat),
                );
                n_c += 1;
            }
        }
        for &(t_on, drum) in &cands[..n_c] {
            // The drum streams' times and the own detector's can differ by a frame or two on hard hits.
            if drum {
                for s in &mut self.segs {
                    if s.active && (t_on - s.t0).abs() < 1.5 * merge {
                        s.drum = true;
                    }
                }
            }
            if self
                .segs
                .iter()
                .any(|s| s.active && (t_on - s.t0).abs() < merge)
            {
                continue;
            }
            if silent {
                continue;
            }
            // An onset inside a sound that is still loud: if it turns out to be a drum hit, it is part of
            // that sound's texture rather than a new sound.
            let overlapped = self.segs.iter().any(|s| {
                s.active
                    && s.t0 < t_on
                    && s.n > 0
                    && s.level[s.n - 1] > s.peak - self.cfg.next_onset_drop_db
            });
            if drum && overlapped {
                continue;
            }
            // Earlier segments that have already decayed end at this onset.
            for i in 0..MAX_ACTIVE {
                if self.segs[i].active && self.segs[i].t0 < t_on {
                    let s = &mut self.segs[i];
                    let k = ((t_on - s.first_t) / self.hop_s).floor();
                    if k >= 1.0 && (k as usize) <= s.n {
                        let k = k as usize;
                        if s.level[k - 1] <= s.peak - self.cfg.next_onset_drop_db {
                            s.n = k;
                            self.finish(i, time, out);
                        }
                    }
                }
            }
            let slot = match self.segs.iter().position(|s| !s.active) {
                Some(i) => i,
                None => {
                    let oldest = (0..MAX_ACTIVE)
                        .min_by(|&a, &b| self.segs[a].t0.total_cmp(&self.segs[b].t0))
                        .expect("MAX_ACTIVE > 0");
                    self.finish(oldest, time, out);
                    oldest
                }
            };
            self.open(slot, t_on, drum);
            self.segs[slot].overlapped = overlapped;
        }

        // ---- advance open segments over the new frames
        for i in 0..MAX_ACTIVE {
            if !self.segs[i].active {
                continue;
            }
            let ended = self.advance(i);
            if ended {
                self.finish(i, time, out);
            } else {
                self.try_prefix(i, time, out);
            }
        }
    }

    /// Ring frame number range still held.
    fn oldest_frame(&self) -> u64 {
        self.frames.saturating_sub(self.ring_len as u64)
    }

    fn frame(&self, f: u64) -> (&[f32], f64) {
        let slot = (f % self.ring_len as u64) as usize;
        (
            &self.ring[slot * self.n_bins..(slot + 1) * self.n_bins],
            self.ring_t[slot],
        )
    }

    fn open(&mut self, i: usize, t0: f64, drum: bool) {
        let bg_from = t0 - f64::from(self.cfg.background_s);
        let bg_to = t0 - self.half_window_s;
        let first = self.oldest_frame();
        let mut next = self.frames;
        // First frame whose window centre is at or after the onset.
        for f in first..self.frames {
            if self.frame(f).1 >= t0 - 1e-9 {
                next = f;
                break;
            }
        }
        let n_bins = self.n_bins;
        let mut total = 0.0;
        for b in 0..n_bins {
            self.scratch.clear();
            for f in first..self.frames {
                let (row, t) = self.frame(f);
                if t >= bg_from && t <= bg_to {
                    self.scratch.push(row[b]);
                }
            }
            let v = if self.scratch.is_empty() {
                0.0
            } else {
                let m = self.scratch.len() / 2;
                *self.scratch.select_nth_unstable_by(m, f32::total_cmp).1
            };
            self.segs[i].bg[b] = v;
        }
        // What was already sounding just before the onset counts as background too (an earlier sound's
        // tail must not become this one's foreground).
        if let Some(pre) = (first..self.frames)
            .rev()
            .find(|&f| self.frame(f).1 <= bg_to)
        {
            let slot = (pre % self.ring_len as u64) as usize;
            let row = &self.ring[slot * n_bins..(slot + 1) * n_bins];
            for b in 0..n_bins {
                let near = row[b.saturating_sub(1)]
                    .max(row[b])
                    .max(row[(b + 1).min(n_bins - 1)]);
                let bg = &mut self.segs[i].bg[b];
                *bg = bg.max(near);
            }
        }
        for b in 0..n_bins {
            total += self.segs[i].bg[b];
        }
        let s = &mut self.segs[i];
        s.active = true;
        s.t0 = t0;
        s.drum = drum;
        s.bg_total = total;
        s.next_frame = next;
        s.first_t = f64::NAN;
        s.n = 0;
        s.last_dom = None;
        s.prof_acc = [0.0; N_PROF];
        s.prof_w = 0.0;
        s.peak = f32::NEG_INFINITY;
        s.below = 0;
        s.reported = false;
        s.early = None;
        s.prefix_tried_n = 0;
    }

    /// Process the segment's unprocessed frames; true when it has ended.
    fn advance(&mut self, i: usize) -> bool {
        let end_hold =
            ((f64::from(self.cfg.end_hold_ms) / 1000.0 / self.hop_s).ceil() as usize).max(1);
        while self.segs[i].next_frame < self.frames {
            let f = self.segs[i].next_frame;
            self.segs[i].next_frame += 1;
            if f < self.oldest_frame() {
                continue;
            }
            let t = self.frame(f).1;
            self.frame_features(i, f);
            let s = &mut self.segs[i];
            if s.n == 0 {
                s.first_t = t;
            }
            let k = s.n;
            s.n += 1;
            let l = s.level[k];
            s.peak = s.peak.max(l);
            if l < s.peak - self.cfg.end_drop_db {
                s.below += 1;
                if s.below >= end_hold {
                    s.n -= s.below;
                    return true;
                }
            } else {
                s.below = 0;
            }
            if s.n >= self.max_frames - 1 || (t - s.t0) >= f64::from(self.cfg.max_dur_s) {
                return true;
            }
        }
        false
    }

    /// Foreground features of ring frame `f` for segment `i`, written at index `segs[i].n`.
    fn frame_features(&mut self, i: usize, f: u64) {
        let n_bins = self.n_bins;
        let slot = (f % self.ring_len as u64) as usize;
        let row = &self.ring[slot * n_bins..(slot + 1) * n_bins];
        let s = &self.segs[i];
        let mut sum = 0.0f32;
        let mut wsum = 0.0f32;
        for (b, ((fg, &p), &bg)) in self.fg.iter_mut().zip(row).zip(&s.bg).enumerate() {
            let v = (p - self.margin * bg).max(0.0);
            *fg = v;
            sum += v;
            wsum += v * b as f32;
        }
        let level = 10.0 * (sum + 1e-20).log10();
        let floor = level - 60.0;
        for b in 0..n_bins {
            self.fg_db[b] = (10.0 * (self.fg[b] + 1e-20).log10()).max(floor);
        }
        // Dominant: the strongest foreground bin, kept continuous when a comparable peak is near the last one.
        let mut best = 0;
        for b in 1..n_bins {
            if self.fg[b] > self.fg[best] {
                best = b;
            }
        }
        if let Some(prev) = s.last_dom {
            let jump = (self.cfg.max_jump_oct * self.bpo).round() as usize;
            if best.abs_diff(prev) > jump {
                let lo = prev.saturating_sub(jump);
                let hi = (prev + jump).min(n_bins - 1);
                let mut near = lo;
                for b in lo..=hi {
                    if self.fg[b] > self.fg[near] {
                        near = b;
                    }
                }
                if self.fg_db[near] >= self.fg_db[best] - 6.0 {
                    best = near;
                }
            }
        }
        let delta = if best > 0 && best + 1 < n_bins {
            let (a, b, c) = (self.fg_db[best - 1], self.fg_db[best], self.fg_db[best + 1]);
            let den = a - 2.0 * b + c;
            if den < -1e-6 {
                (0.5 * (a - c) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            }
        } else {
            0.0
        };
        // Prominence over the ±1-octave median.
        let w = self.bpo as usize;
        let (lo, hi) = (best.saturating_sub(w), (best + w).min(n_bins - 1));
        self.scratch.clear();
        self.scratch.extend_from_slice(&self.fg_db[lo..=hi]);
        let m = self.scratch.len() / 2;
        let med = *self.scratch.select_nth_unstable_by(m, f32::total_cmp).1;
        let prom = self.fg_db[best] - med;
        // Spectral profile around the dominant (frames within 12 dB of the running peak).
        let s = &mut self.segs[i];
        let k = s.n;
        s.level[k] = level;
        s.dom[k] = (best as f32 + delta) / self.bpo;
        s.cen[k] = if sum > 0.0 {
            wsum / sum / self.bpo
        } else {
            s.dom[k]
        };
        s.prom[k] = prom;
        s.last_dom = Some(best);
        if level >= s.peak.max(level) - 12.0 && sum > 0.0 {
            let half = (self.bpo / 4.0).round().max(1.0) as isize;
            let top = self.fg_db[best];
            for (j, acc) in s.prof_acc.iter_mut().enumerate() {
                let c = best as isize + ((j as f32 - 6.0) * 0.5 * self.bpo).round() as isize;
                let (mut v, mut cnt) = (0.0, 0);
                for b in (c - half)..=(c + half) {
                    if b >= 0 && (b as usize) < n_bins {
                        v += self.fg_db[b as usize];
                        cnt += 1;
                    }
                }
                let rel = if cnt > 0 {
                    v / cnt as f32 - top
                } else {
                    -DB_UNIT
                };
                *acc += (rel / DB_UNIT).clamp(-1.0, 0.2);
            }
            s.prof_w += 1.0;
        }
    }

    /// Descriptor of the first `n` frames of segment `i` (None if too short / not salient).
    fn describe(&self, i: usize, n: usize, for_prefix: bool) -> Option<Descriptor> {
        let s = &self.segs[i];
        if n < 3 {
            return None;
        }
        let peak = s.level[..n]
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        if !for_prefix && peak < 10.0 * (s.bg_total + 1e-20).log10() + self.cfg.min_salience_db {
            return None;
        }
        // Tonal: the median prominence of the loud frames.
        let mut proms = [0.0f32; 64];
        let mut np = 0;
        for k in 0..n {
            if s.level[k] >= peak - 12.0 && np < proms.len() {
                proms[np] = s.prom[k];
                np += 1;
            }
        }
        let proms = &mut proms[..np.max(1)];
        proms.sort_by(f32::total_cmp);
        let tonal = proms[proms.len() / 2] >= self.cfg.tonal_prominence_db;
        // Skip the frames before the attack has built up.
        let lead = s.level[..n]
            .iter()
            .position(|&l| l >= peak - 15.0)
            .unwrap_or(0);
        let src = if tonal {
            &s.dom[lead..n]
        } else {
            &s.cen[lead..n]
        };
        let level = &s.level[lead..n];
        let n = n - lead;
        if n < 3 {
            return None;
        }
        // Hold the contour through frames too quiet to trust; median-of-3 smoothing.
        let mut y = [0.0f32; 256];
        let n = n.min(y.len());
        let mut held = f32::NAN;
        for k in 0..n {
            if level[k] >= peak - 24.0 || held.is_nan() {
                held = src[k];
            }
            y[k] = held;
        }
        let mut sm = [0.0f32; 256];
        for k in 0..n {
            let (a, b, c) = (y[k.saturating_sub(1)], y[k], y[(k + 1).min(n - 1)]);
            sm[k] = a.max(b).min(a.min(b).max(c));
        }
        // Start reference: median of the first three loud frames.
        let mut first = [0.0f32; 3];
        let mut nf = 0;
        for k in 0..n {
            if level[k] >= peak - 12.0 {
                first[nf] = sm[k];
                nf += 1;
                if nf == 3 {
                    break;
                }
            }
        }
        let first = &mut first[..nf.max(1)];
        first.sort_by(f32::total_cmp);
        let reference = first[first.len() / 2];
        let mut d = Descriptor {
            contour: [0.0; N_PTS],
            env: [0.0; N_PTS],
            prof: [0.0; N_PROF],
            log_dur: ((n as f64 * self.hop_s) as f32).ln(),
            tonal,
            start_oct: reference,
        };
        for p in 0..N_PTS {
            let x = p as f32 * (n - 1) as f32 / (N_PTS - 1) as f32;
            d.contour[p] = (interp(&sm[..n], x) - reference).clamp(-3.0, 3.0);
            d.env[p] = ((interp(&level[..n], x) - peak) / DB_UNIT).clamp(-1.0, 0.0);
        }
        if s.prof_w > 0.0 {
            for (o, a) in d.prof.iter_mut().zip(&s.prof_acc) {
                *o = a / s.prof_w;
            }
        }
        Some(d)
    }

    /// Distance between two descriptors.
    fn distance(&self, a: &Descriptor, b: &Descriptor) -> f32 {
        let c = &self.cfg;
        let dc = dtw(&a.contour, &b.contour, c.dtw_band) / c.contour_scale_oct;
        let de = mean_abs(&a.env, &b.env) / c.envelope_scale;
        let ds = mean_abs(&a.prof, &b.prof) / c.spectrum_scale;
        let w = c.weight_contour + c.weight_envelope + c.weight_spectrum;
        let mut d = (c.weight_contour * dc + c.weight_envelope * de + c.weight_spectrum * ds) / w;
        if a.tonal != b.tonal {
            d += TONAL_PENALTY;
        }
        let speed = ((a.log_dur - b.log_dur).abs() - c.max_speed_ratio.ln()).max(0.0);
        d + 2.0 * speed
    }

    /// Early recognition of an open segment against the clusters that hold an id.
    fn try_prefix(&mut self, i: usize, time: f64, out: &mut Vec<Event>) {
        let c = &self.cfg;
        let s = &self.segs[i];
        if s.reported || s.n < 3 || s.n == s.prefix_tried_n {
            return;
        }
        let age = s.n as f64 * self.hop_s;
        if age * 1000.0 < f64::from(c.prefix_ms) || age * 1000.0 > f64::from(c.report_by_ms) {
            return;
        }
        // A drum-triggered sound may still turn out to be a plain hit.
        if (c.exclude_drums && s.drum && age * 1000.0 < f64::from(c.drum_max_ms))
            || (s.drum && s.overlapped)
        {
            return;
        }
        // Try every other hop.
        if s.n < s.prefix_tried_n + 2 {
            return;
        }
        self.segs[i].prefix_tried_n = self.segs[i].n;
        let n = self.segs[i].n;
        let Some(obs) = self.describe(i, n, true) else {
            return;
        };
        // Observed series at absolute times: the descriptor spans the n frames heard so far.
        let mut best: Option<(usize, f32)> = None;
        let mut runner_up = f32::INFINITY;
        let loop_since = time - f64::from(c.loop_window_s);
        for (ci, cl) in self.clusters.iter().enumerate() {
            // Shapes heard at least twice compete (as runner-up) even before they hold an id.
            if cl.members < 2 || cl.count_since(loop_since) >= c.loop_max {
                continue;
            }
            let mut cl_best = f32::INFINITY;
            let tdur = cl.tmpl.log_dur.exp() as f64;
            for &st in &STRETCH {
                let dur = tdur * f64::from(st);
                let frac = (age / dur) as f32;
                if !(c.prefix_min_frac..=1.0).contains(&frac) {
                    continue;
                }
                let (mut dc, mut de, mut de_mean) = (0.0f32, [0.0f32; PREFIX_PTS], 0.0f32);
                for (j, dej) in de.iter_mut().enumerate() {
                    let u = j as f32 / (PREFIX_PTS - 1) as f32; // position in the observed prefix
                    let x_obs = u * (N_PTS - 1) as f32;
                    let x_t = u * frac * (N_PTS - 1) as f32;
                    dc += (interp(&obs.contour, x_obs) - interp(&cl.tmpl.contour, x_t)).abs();
                    *dej = interp(&obs.env, x_obs) - interp(&cl.tmpl.env, x_t);
                    de_mean += *dej;
                }
                de_mean /= PREFIX_PTS as f32;
                let de_v = de.iter().map(|x| (x - de_mean).abs()).sum::<f32>() / PREFIX_PTS as f32;
                let dc = dc / PREFIX_PTS as f32;
                let ds = mean_abs(&obs.prof, &cl.tmpl.prof);
                let w = c.weight_contour + c.weight_envelope + c.weight_spectrum;
                let mut d = (c.weight_contour * dc / c.contour_scale_oct
                    + c.weight_envelope * de_v / c.envelope_scale
                    + c.weight_spectrum * ds / c.spectrum_scale)
                    / w;
                if obs.tonal != cl.tmpl.tonal {
                    d += TONAL_PENALTY;
                }
                cl_best = cl_best.min(d);
            }
            match best {
                Some((_, b)) if cl_best >= b => runner_up = runner_up.min(cl_best),
                _ => {
                    if let Some((_, b)) = best {
                        runner_up = runner_up.min(b);
                    }
                    if cl_best.is_finite() {
                        best = Some((ci, cl_best));
                    }
                }
            }
        }
        // Only when the match is unambiguous (a dip starts like a fall).
        if let Some((ci, d)) = best.filter(|b| {
            b.1 <= c.prefix_threshold
                && runner_up - b.1 >= c.prefix_margin
                && self.clusters[b.0].id.is_some()
        }) {
            let conf = 1.0 - d / c.prefix_threshold;
            let cl = &self.clusters[ci];
            let id = cl.id.expect("filtered");
            let ev = Event {
                kind: EventKind::Shape {
                    id,
                    contour: cl.contour,
                },
                strength: self.strength(i, conf),
                time: self.segs[i].t0,
            };
            out.push(ev);
            self.segs[i].reported = true;
            self.segs[i].early = Some(id);
        }
    }

    fn strength(&self, i: usize, conf: f32) -> f32 {
        let s = &self.segs[i];
        let loud = ((s.peak - (self.loud_ref - 30.0)) / 30.0).clamp(0.0, 1.0);
        ((0.5 + 0.5 * conf.clamp(0.0, 1.0)) * (0.4 + 0.6 * loud)).clamp(0.0, 1.0)
    }

    /// Close segment `i`: describe it, cluster it, report it if its cluster holds an id.
    fn finish(&mut self, i: usize, _time: f64, out: &mut Vec<Event>) {
        let n = self.segs[i].n;
        self.segs[i].active = false;
        let dur = n as f64 * self.hop_s;
        let (t0, drum) = (self.segs[i].t0, self.segs[i].drum);
        let mut entry = ShapeLog {
            t0,
            dur,
            drum,
            skipped: None,
            tonal: false,
            start_hz: 0.0,
            salience_db: 0.0,
            cluster: usize::MAX,
            dist: 0.0,
            contour: Contour::Flat,
            id: None,
            early: self.segs[i].early,
            looped: false,
            contour_pts: [0.0; N_PTS],
        };
        let skip = if dur * 1000.0 < f64::from(self.cfg.min_dur_ms) {
            Some("short")
        } else if self.cfg.exclude_drums && drum && dur * 1000.0 < f64::from(self.cfg.drum_max_ms) {
            Some("drum")
        } else if drum && self.segs[i].overlapped {
            Some("masked")
        } else {
            None
        };
        let desc = if skip.is_none() {
            self.describe(i, n, false)
        } else {
            None
        };
        let Some(d) = desc else {
            entry.skipped = Some(skip.unwrap_or("faint"));
            if let Some(log) = &mut self.log {
                log.push(entry);
            }
            return;
        };
        let peak = self.segs[i].peak;
        self.loud_ref = self.loud_ref.max(peak);
        // A sound starting on a drum hit must be tonal to be more than the hit, and nothing whose dominant
        // starts in the kick's range counts (the drum streams' kick times and ours don't always coincide).
        let start_hz = self.cfg.min_hz * 2f32.powf(d.start_oct);
        if self.cfg.exclude_drums && ((drum && !d.tonal) || start_hz < self.cfg.drum_min_hz) {
            entry.skipped = Some("drum");
            entry.tonal = d.tonal;
            entry.start_hz = start_hz;
            if let Some(log) = &mut self.log {
                log.push(entry);
            }
            return;
        }
        let (ci, dist) = self.assign(&d, t0);
        let cl = &self.clusters[ci];
        let looped = self.cfg.exclude_drums
            && cl.count_since(t0 - f64::from(self.cfg.loop_window_s)) >= self.cfg.loop_max;
        entry.tonal = d.tonal;
        entry.start_hz = self.cfg.min_hz * 2f32.powf(d.start_oct);
        entry.salience_db = peak - 10.0 * (self.segs[i].bg_total + 1e-20).log10();
        entry.cluster = ci;
        entry.dist = dist;
        entry.contour = classify(&d.contour, self.cfg.flat_oct);
        entry.id = cl.id;
        entry.looped = looped;
        entry.contour_pts = d.contour;
        if let Some(log) = &mut self.log {
            log.push(entry);
        }
        if looped || self.segs[i].reported {
            return;
        }
        if let Some(id) = cl.id {
            let conf = 1.0 - dist / self.cfg.threshold;
            out.push(Event {
                kind: EventKind::Shape {
                    id,
                    contour: cl.contour,
                },
                strength: self.strength(i, conf),
                time: t0,
            });
        }
    }

    /// Put a descriptor into a cluster; (cluster index, distance to its template before the update).
    fn assign(&mut self, d: &Descriptor, t: f64) -> (usize, f32) {
        let c = self.cfg.clone();
        let best = self
            .clusters
            .iter()
            .enumerate()
            .map(|(i, cl)| (i, self.distance(d, &cl.tmpl)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let (idx, dist) = match best {
            Some((i, dist)) if dist <= c.threshold => {
                let cl = &mut self.clusters[i];
                cl.members += 1;
                let rate = (1.0 / cl.members as f32).max(0.15);
                let tm = &mut cl.tmpl;
                for (m, &x) in tm.contour.iter_mut().zip(&d.contour) {
                    *m += rate * (x - *m);
                }
                for (m, &x) in tm.env.iter_mut().zip(&d.env) {
                    *m += rate * (x - *m);
                }
                for (m, &x) in tm.prof.iter_mut().zip(&d.prof) {
                    *m += rate * (x - *m);
                }
                tm.log_dur += rate * (d.log_dur - tm.log_dur);
                cl.tonal_votes += if d.tonal { 1 } else { -1 };
                tm.tonal = cl.tonal_votes > 0 || (cl.tonal_votes == 0 && tm.tonal);
                (i, dist)
            }
            _ => {
                let fresh = Cluster {
                    tmpl: *d,
                    members: 1,
                    tonal_votes: if d.tonal { 1 } else { -1 },
                    occ: [f64::NEG_INFINITY; OCC],
                    occ_pos: 0,
                    last: t,
                    id: None,
                    contour: classify(&d.contour, c.flat_oct),
                };
                if self.clusters.len() < c.candidates {
                    self.clusters.push(fresh);
                    (self.clusters.len() - 1, 0.0)
                } else {
                    let victim = (0..self.clusters.len())
                        .min_by(|&a, &b| {
                            let (ca, cb) = (&self.clusters[a], &self.clusters[b]);
                            ca.id
                                .is_some()
                                .cmp(&cb.id.is_some())
                                .then(ca.last.total_cmp(&cb.last))
                        })
                        .expect("candidates ≥ 1");
                    if let Some(id) = self.clusters[victim].id {
                        self.owner[id as usize] = None;
                    }
                    self.clusters[victim] = fresh;
                    (victim, 0.0)
                }
            }
        };
        let cl = &mut self.clusters[idx];
        cl.occ[cl.occ_pos] = t;
        cl.occ_pos = (cl.occ_pos + 1) % OCC;
        cl.last = t;
        if cl.id.is_none() && cl.count_since(t - f64::from(c.memory_s)) >= c.min_occurrences {
            let id = match self.owner.iter().position(Option::is_none) {
                Some(free) => free,
                None => (0..MAX_IDS)
                    .min_by(|&a, &b| {
                        let la = self.owner[a].map_or(f64::NEG_INFINITY, |o| self.clusters[o].last);
                        let lb = self.owner[b].map_or(f64::NEG_INFINITY, |o| self.clusters[o].last);
                        la.total_cmp(&lb)
                    })
                    .expect("ids"),
            };
            if let Some(o) = self.owner[id] {
                self.clusters[o].id = None;
            }
            self.owner[id] = Some(idx);
            let cl = &mut self.clusters[idx];
            cl.id = Some(id as u8);
            cl.contour = classify(&cl.tmpl.contour, c.flat_oct);
        }
        (idx, dist)
    }
}

/// Linear interpolation of `v` at fractional index `x`.
fn interp(v: &[f32], x: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let x = x.clamp(0.0, (v.len() - 1) as f32);
    let i = x.floor() as usize;
    if i + 1 >= v.len() {
        return v[v.len() - 1];
    }
    let f = x - i as f32;
    v[i] * (1.0 - f) + v[i + 1] * f
}

fn mean_abs(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len().max(1) as f32
}

/// Mean absolute difference along the best warping path within ±`band` steps.
pub(crate) fn dtw(a: &[f32; N_PTS], b: &[f32; N_PTS], band: usize) -> f32 {
    const INF: f32 = f32::INFINITY;
    // (cost, path length)
    let mut d = [[(INF, 0u32); N_PTS]; N_PTS];
    for i in 0..N_PTS {
        let lo = i.saturating_sub(band);
        let hi = (i + band).min(N_PTS - 1);
        for j in lo..=hi {
            let c = (a[i] - b[j]).abs();
            let prev = if i == 0 && j == 0 {
                (0.0, 0)
            } else {
                let mut p = (INF, 0);
                for (pi, pj) in [
                    (i.wrapping_sub(1), j),
                    (i, j.wrapping_sub(1)),
                    (i.wrapping_sub(1), j.wrapping_sub(1)),
                ] {
                    if pi < N_PTS && pj < N_PTS {
                        let q = d[pi][pj];
                        if q.0 < INF
                            && (p.0 == INF || q.0 / q.1.max(1) as f32 <= p.0 / p.1.max(1) as f32)
                        {
                            p = q;
                        }
                    }
                }
                p
            };
            if prev.0 < INF {
                d[i][j] = (prev.0 + c, prev.1 + 1);
            }
        }
    }
    let (c, n) = d[N_PTS - 1][N_PTS - 1];
    c / n.max(1) as f32
}

/// The broad contour of a 16-point log-frequency trajectory (relative to its start).
pub(crate) fn classify(y: &[f32; N_PTS], flat_oct: f32) -> Contour {
    let (lo, hi) = y
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| {
            (a.min(v), b.max(v))
        });
    let range = hi - lo;
    if range < flat_oct {
        return Contour::Flat;
    }
    // Legs: moves of at least `h` between turning points (hysteresis).
    let h = (0.35 * range).max(0.6 * flat_oct);
    let mut legs = [0i8; 8];
    let mut n_legs = 0;
    let (mut ext, mut dir) = (y[0], 0i8);
    let anchor = y[0];
    for &v in &y[1..] {
        match dir {
            0 => {
                if v - anchor >= h {
                    dir = 1;
                    ext = v;
                } else if anchor - v >= h {
                    dir = -1;
                    ext = v;
                } else {
                    // Track the extreme in both directions until a leg forms.
                    if (v - anchor).abs() > (ext - anchor).abs() {
                        ext = v;
                    }
                }
            }
            1 => {
                if v > ext {
                    ext = v;
                } else if ext - v >= h {
                    if n_legs < legs.len() {
                        legs[n_legs] = 1;
                        n_legs += 1;
                    }
                    dir = -1;
                    ext = v;
                }
            }
            _ => {
                if v < ext {
                    ext = v;
                } else if v - ext >= h {
                    if n_legs < legs.len() {
                        legs[n_legs] = -1;
                        n_legs += 1;
                    }
                    dir = 1;
                    ext = v;
                }
            }
        }
    }
    if dir != 0 && n_legs < legs.len() {
        legs[n_legs] = dir;
        n_legs += 1;
    }
    match n_legs {
        0 => Contour::Flat,
        1 => {
            if legs[0] > 0 {
                Contour::Rising
            } else {
                Contour::Falling
            }
        }
        2 => {
            if legs[0] > 0 {
                Contour::Arch
            } else {
                Contour::Dip
            }
        }
        _ => Contour::Zigzag,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(f: impl Fn(f32) -> f32) -> [f32; N_PTS] {
        std::array::from_fn(|i| f(i as f32 / (N_PTS - 1) as f32))
    }

    #[test]
    fn contour_classes() {
        let flat = 0.25;
        assert_eq!(classify(&line(|_| 0.05), flat), Contour::Flat);
        assert_eq!(classify(&line(|u| 1.5 * u), flat), Contour::Rising);
        assert_eq!(classify(&line(|u| -2.0 * u), flat), Contour::Falling);
        // a falling sweep with a small uptick at the end is still falling
        assert_eq!(
            classify(
                &line(|u| if u < 0.9 {
                    -2.0 * u
                } else {
                    -1.8 + 1.0 * (u - 0.9)
                }),
                flat
            ),
            Contour::Falling
        );
        assert_eq!(
            classify(&line(|u| -(2.0 * u - 1.0).powi(2) + 1.0), flat),
            Contour::Arch
        );
        assert_eq!(
            classify(&line(|u| (2.0 * u - 1.0).powi(2) - 1.0), flat),
            Contour::Dip
        );
        assert_eq!(
            classify(
                &line(|u| 0.6 * (u * 4.0 * std::f32::consts::PI).sin()),
                flat
            ),
            Contour::Zigzag
        );
    }

    #[test]
    fn dtw_tolerates_small_shifts() {
        let a = line(|u| -2.0 * u);
        let b = line(|u| -2.0 * (u * 1.15).min(1.0));
        assert!(dtw(&a, &b, 2) < mean_abs(&a, &b));
        assert_eq!(dtw(&a, &a, 2), 0.0);
    }
}

#[cfg(test)]
mod signal_tests {
    use crate::Analyzer;
    use osc_core::{Config, Contour, Event, EventKind};
    use std::f64::consts::TAU;

    const SR: u32 = 48_000;
    const BPM: f64 = 172.0;

    fn config() -> Config {
        let mut c: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        c.analysis.shapes.enabled = true; // off by default in the product
        c
    }

    struct Mix(Vec<f32>);

    impl Mix {
        fn add(&mut self, t: f64, shot: &[f32], gain: f32) {
            let start = (t * f64::from(SR)) as usize;
            for (i, &x) in shot.iter().enumerate() {
                if let Some(y) = self.0.get_mut(start + i) {
                    *y += gain * x;
                }
            }
        }
    }

    /// Bright tone following `freq(u)` (u = 0..1 over `dur`), with a quick attack and a decay.
    fn tone(dur: f64, freq: impl Fn(f64) -> f64) -> Vec<f32> {
        let n = (dur * f64::from(SR)) as usize;
        let mut phase = 0.0f64;
        (0..n)
            .map(|i| {
                let u = i as f64 / n as f64;
                phase += TAU * freq(u) / f64::from(SR);
                let x = phase.sin() + 0.5 * (2.0 * phase).sin() + 0.3 * (3.0 * phase).sin();
                let env =
                    (u * n as f64 / 240.0).min(1.0) * (1.0 - 0.6 * u) * (1.0 - u).min(0.05) * 20.0;
                (0.35 * x * env) as f32
            })
            .collect()
    }

    fn kick() -> Vec<f32> {
        let n = (0.3 * f64::from(SR)) as usize;
        let mut phase = 0.0f64;
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(SR);
                phase += TAU * (45.0 + 105.0 * (-t / 0.03).exp()) / f64::from(SR);
                (phase.sin() * (-t / 0.09).exp()) as f32
            })
            .collect()
    }

    fn hat(seed: u32) -> Vec<f32> {
        let mut x = seed.max(1);
        let mut p = 0.0f32;
        (0..(0.06 * f64::from(SR)) as usize)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                let w = x as f32 / u32::MAX as f32 * 2.0 - 1.0;
                let d = w - p;
                p = w;
                0.3 * d * (-(i as f32) / (0.012 * SR as f32)).exp()
            })
            .collect()
    }

    /// Drums (kick on 1 and the "and" of 3, hats on 8ths) for `bars` bars. Returns the mix.
    fn drums(bars: usize) -> Mix {
        let s16 = 60.0 / BPM / 4.0;
        let len = (bars as f64 * 16.0 * s16 + 1.0) * f64::from(SR);
        let mut m = Mix(vec![0.0; len as usize]);
        let k = kick();
        for bar in 0..bars {
            let t = 0.1 + bar as f64 * 16.0 * s16;
            m.add(t, &k, 0.8);
            m.add(t + 10.0 * s16, &k, 0.7);
            for h in 0..8 {
                m.add(t + 2.0 * h as f64 * s16, &hat(bar as u32 * 8 + h + 1), 0.6);
            }
        }
        m
    }

    fn analyse(m: &Mix, cfg: &Config) -> Vec<Event> {
        let stereo: Vec<f32> = m.0.iter().flat_map(|&x| [x, x]).collect();
        let mut a = Analyzer::new(SR, cfg);
        a.enable_shape_log();
        let mut out = Vec::new();
        for block in stereo.chunks(1024) {
            out.extend(a.process(block).1);
        }
        if std::env::var_os("SHAPE_LOG").is_some() {
            for l in a.shape_log() {
                eprintln!(
                    "{:7.3} {:5.3} drum={} skip={:?} tonal={} cl={} d={:.2} {:?} id={:?} early={:?} loop={} {:?}",
                    l.t0,
                    l.dur,
                    l.drum,
                    l.skipped,
                    l.tonal,
                    l.cluster,
                    l.dist,
                    l.contour,
                    l.id,
                    l.early,
                    l.looped,
                    l.contour_pts
                        .iter()
                        .map(|x| (x * 10.0).round() / 10.0)
                        .collect::<Vec<_>>()
                );
            }
        }
        out
    }

    fn shapes(ev: &[Event]) -> Vec<(f64, u8, Contour)> {
        ev.iter()
            .filter_map(|e| match e.kind {
                EventKind::Shape { id, contour } => Some((e.time, id, contour)),
                _ => None,
            })
            .collect()
    }

    /// "Peow" (falling chirp, 2 octaves) and "wop" (dip and back) at several pitches and speeds over drums.
    fn peow_wop_mix() -> (Mix, Vec<(f64, &'static str)>) {
        let bars = 40;
        let mut m = drums(bars);
        let s16 = 60.0 / BPM / 4.0;
        let peows = [
            (1.0, 1.0),
            (1.5, 1.0),
            (0.7, 1.0),
            (1.0, 1.6),
            (1.5, 0.7),
            (0.7, 1.6),
        ];
        let mut truth = Vec::new();
        for bar in (1..bars).step_by(2) {
            let t = 0.1 + (bar as f64 * 16.0 + 5.0) * s16;
            let k = bar / 2;
            let (p, sp) = peows[k % peows.len()];
            if k % 2 == 0 {
                let shot = tone(0.28 / sp, |u| 2400.0 * p * 2f64.powf(-2.0 * u));
                m.add(t, &shot, 0.7);
                truth.push((t, "peow"));
            } else {
                let shot = tone(0.32 / sp, |u| {
                    700.0 * p * 2f64.powf(-1.3 * (std::f64::consts::PI * u).sin())
                });
                m.add(t, &shot, 0.7);
                truth.push((t, "wop"));
            }
        }
        (m, truth)
    }

    #[test]
    fn peows_and_wops_get_their_own_ids() {
        let (m, truth) = peow_wop_mix();
        let ev = shapes(&analyse(&m, &config()));
        let near = |t: f64| ev.iter().find(|e| (e.0 - t).abs() < 0.03);
        let mut ids = std::collections::BTreeMap::<&str, Vec<(u8, Contour)>>::new();
        for &(t, name) in &truth {
            if std::env::var_os("SHAPE_LOG").is_some() {
                eprintln!("truth {t:.3} {name}");
            }
            if let Some(e) = near(t) {
                ids.entry(name).or_default().push((e.1, e.2));
            }
        }
        let n_of = |name: &str| truth.iter().filter(|x| x.1 == name).count();
        for (name, want) in [("peow", Contour::Falling), ("wop", Contour::Dip)] {
            let got = &ids.get(name).cloned().unwrap_or_default();
            // All but the first few (the cluster has to be heard min_occurrences times) are recognised.
            assert!(
                got.len() + 3 >= n_of(name),
                "{name}: {got:?} of {}; all shapes {ev:?}",
                n_of(name)
            );
            assert!(got.iter().all(|g| g.0 == got[0].0), "{name} ids {got:?}");
            assert!(got.iter().all(|g| g.1 == want), "{name} contour {got:?}");
        }
        assert_ne!(ids["peow"][0].0, ids["wop"][0].0);
        // Nothing fires on the drums.
        let off: Vec<_> = ev
            .iter()
            .filter(|e| !truth.iter().any(|t| (t.0 - e.0).abs() < 0.03))
            .collect();
        assert!(off.is_empty(), "shapes off the sounds: {off:?}");
    }

    #[test]
    fn shapes_are_deterministic() {
        let (m, _) = peow_wop_mix();
        let a = analyse(&m, &config());
        let b = analyse(&m, &config());
        assert_eq!(shapes(&a), shapes(&b));
        assert!(!shapes(&a).is_empty());
    }

    #[test]
    fn steady_tone_is_flat_or_nothing() {
        let bars = 24;
        let mut m = drums(bars);
        let s16 = 60.0 / BPM / 4.0;
        let shot = tone(0.3, |_| 900.0);
        for bar in (1..bars).step_by(2) {
            m.add(0.1 + (bar as f64 * 16.0 + 5.0) * s16, &shot, 0.7);
        }
        let ev = shapes(&analyse(&m, &config()));
        assert!(ev.iter().all(|e| e.2 == Contour::Flat), "{ev:?}");
    }

    #[test]
    fn plain_kicks_give_no_shapes() {
        let s16 = 60.0 / BPM / 4.0;
        let bars = 24;
        let mut m = Mix(vec![
            0.0;
            ((bars as f64 * 16.0 * s16 + 1.0) * f64::from(SR))
                as usize
        ]);
        let k = kick();
        for bar in 0..bars {
            for pos in [0.0, 6.0, 10.0] {
                m.add(0.1 + (bar as f64 * 16.0 + pos) * s16, &k, 0.8);
            }
        }
        let ev = shapes(&analyse(&m, &config()));
        assert!(ev.is_empty(), "{ev:?}");
        // With the exclusion off the kicks may well cluster; the option is what keeps them out.
        let mut cfg = config();
        cfg.analysis.shapes.exclude_drums = false;
        let _ = shapes(&analyse(&m, &cfg));
    }
}
