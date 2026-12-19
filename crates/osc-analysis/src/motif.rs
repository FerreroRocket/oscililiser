//! Recurring-sound recognition (Phase 8): `Motif { id }` for sounds that keep coming back.
//!
//! **Fingerprint.** Every hop the main power spectrum is reduced to 24 log-spaced bands (`min_hz` to
//! `max_hz`, dB) and kept in a short ring. For each percussive onset (at most one per `min_gap_ms`) the
//! fingerprint is the *change* of those bands from the frame that ends at the onset to the frames
//! `slice_ms`, 2×, 3× and 4× `slice_ms` after it (24 × 4 values): changes inside ±`dead_zone_db` are
//! zeroed, rises clipped to `max_rise_db` and falls to `max_fall_db`, then the vector is mean-removed and
//! L2-normalised. Using the change rather than the spectrum itself keeps the mix underneath out of it.
//! Onsets whose largest rise is below `min_attack_db` are skipped (nothing new to recognise).
//!
//! **Clustering.** A fingerprint joins the most similar of up to `candidates` clusters when the cosine
//! similarity is at least `similarity` (centroid: running mean, then a slow `centroid_rate` update), else
//! it starts a new cluster, replacing the cluster with the fewest occurrences in the last `memory_bars`
//! (oldest first; motif clusters only when nothing else is left).
//!
//! **Motifs.** A cluster with `min_occurrences` within `memory_bars` gets one of 16 motif ids (a free one,
//! else the least recently heard motif's) and keeps it while it stays a candidate. Each new member then
//! fires `Motif { id }` with `time` = the onset, reported 4 × `slice_ms` (+ the onset's own detection
//! latency) after it. Clusters that sound at least `loop_per_bar` times per bar over the last `loop_bars`
//! are the drum loop (handled by the onset streams and the pattern memory) and never fire, nor do
//! clusters whose centroid has a cosine similarity of at least `drum_similarity` with a drum-loop cluster.
//!
//! No motif fires in the first `loop_bars` (the loop test needs the history), nor within `holdoff_ms`
//! of the previous motif.
//!
//! Strength = 0.5 + 0.5 × the onset's strength (0.5..1). Pure and deterministic; no allocation after
//! construction.

use osc_core::config::MotifConfig;
use osc_core::{Event, EventKind};

/// Fingerprint bands.
pub(crate) const FP_BANDS: usize = 24;
/// Fingerprint time slices.
pub(crate) const FP_SLICES: usize = 4;
const FP_DIM: usize = FP_BANDS * FP_SLICES;
/// Hops of band history.
const RING: usize = 96;
/// Occurrence times remembered per cluster.
const OCC: usize = 24;
/// Motif ids.
pub(crate) const MAX_MOTIFS: usize = 16;
/// Onsets waiting for their fingerprint to complete.
const MAX_PENDING: usize = 16;
/// Bar length assumed while the tempo is unknown. Seconds.
const DEFAULT_BAR_S: f64 = 1.4;

#[derive(Clone)]
struct Cluster {
    centroid: [f32; FP_DIM],
    members: u32,
    occ: [f64; OCC],
    occ_pos: usize,
    /// Times of every fingerprint at least `drum_similarity` similar to the centroid (members or not):
    /// the loop test counts these, so a drum sound split over several clusters still reads as the loop.
    near: [f64; OCC],
    near_pos: usize,
    last: f64,
    motif: Option<u8>,
}

impl Cluster {
    fn count_since(&self, since: f64) -> usize {
        self.occ.iter().filter(|&&t| t >= since).count()
    }

    fn near_since(&self, since: f64) -> usize {
        self.near.iter().filter(|&&t| t >= since).count()
    }
}

#[derive(Clone, Copy)]
struct Pending {
    time: f64,
    strength: f32,
}

pub(crate) struct MotifTracker {
    cfg: MotifConfig,
    /// Bin range of each fingerprint band.
    bins: [(usize, usize); FP_BANDS],
    ring: Vec<[f32; FP_BANDS]>,
    ring_time: Vec<f64>,
    ring_pos: usize,
    pending: Vec<Pending>,
    clusters: Vec<Cluster>,
    /// Cluster index holding each motif id.
    owner: [Option<usize>; MAX_MOTIFS],
    last_capture: f64,
    first_capture: f64,
    last_motif: f64,
    fp: [f32; FP_DIM],
}

impl MotifTracker {
    pub(crate) fn new(cfg: &MotifConfig, bin_hz: f32, n_bins: usize) -> MotifTracker {
        let to_bin = |hz: f32| ((hz / bin_hz).round() as usize).clamp(1, n_bins - 1);
        let ratio = (cfg.max_hz / cfg.min_hz).powf(1.0 / FP_BANDS as f32);
        let mut bins = [(0, 0); FP_BANDS];
        for (i, b) in bins.iter_mut().enumerate() {
            let lo = to_bin(cfg.min_hz * ratio.powi(i as i32));
            let hi = to_bin(cfg.min_hz * ratio.powi(i as i32 + 1));
            *b = (lo, hi.max(lo + 1));
        }
        MotifTracker {
            cfg: cfg.clone(),
            bins,
            ring: vec![[0.0; FP_BANDS]; RING],
            ring_time: vec![f64::NEG_INFINITY; RING],
            ring_pos: 0,
            pending: Vec::with_capacity(MAX_PENDING),
            clusters: Vec::with_capacity(cfg.candidates),
            owner: [None; MAX_MOTIFS],
            last_capture: f64::NEG_INFINITY,
            first_capture: f64::NAN,
            last_motif: f64::NEG_INFINITY,
            fp: [0.0; FP_DIM],
        }
    }

    /// One hop: `power` is the main spectrum's power per bin for the frame ending at `time`; `events`
    /// are this hop's new onsets. Completed `Motif` events go to `out`.
    pub(crate) fn update(
        &mut self,
        time: f64,
        power: &[f32],
        events: &[Event],
        bar_s: Option<f64>,
        out: &mut Vec<Event>,
    ) {
        let row = &mut self.ring[self.ring_pos];
        for (v, &(s, e)) in row.iter_mut().zip(&self.bins) {
            let p: f32 = power[s..e].iter().sum();
            *v = 10.0 * (p + 1e-14).log10();
        }
        self.ring_time[self.ring_pos] = time;
        self.ring_pos = (self.ring_pos + 1) % RING;
        if !self.cfg.enabled {
            return;
        }

        let gap = f64::from(self.cfg.min_gap_ms) / 1000.0;
        for e in events.iter().filter(|e| e.kind.is_percussive()) {
            if e.time - self.last_capture >= gap && self.pending.len() < MAX_PENDING {
                self.last_capture = e.time;
                if self.first_capture.is_nan() {
                    self.first_capture = e.time;
                }
                self.pending.push(Pending {
                    time: e.time,
                    strength: e.strength,
                });
            }
        }

        let span = FP_SLICES as f64 * f64::from(self.cfg.slice_ms) / 1000.0;
        let bar_s = bar_s.unwrap_or(DEFAULT_BAR_S);
        let mut i = 0;
        while i < self.pending.len() {
            let p = self.pending[i];
            if time + 1e-9 >= p.time + span {
                self.pending.remove(i);
                let id = if self.fingerprint(p.time) {
                    self.assign(p.time, bar_s)
                } else {
                    None
                };
                // Not before the loop test has `loop_bars` of history; one motif per sound (its own
                // later onsets, like a hat over its tail, don't fire again).
                let warm = p.time - self.first_capture >= f64::from(self.cfg.loop_bars) * bar_s;
                let holdoff = f64::from(self.cfg.holdoff_ms) / 1000.0;
                if let Some(id) = id.filter(|_| warm && p.time - self.last_motif >= holdoff) {
                    self.last_motif = p.time;
                    out.push(Event {
                        kind: EventKind::Motif { id },
                        strength: 0.5 + 0.5 * p.strength.clamp(0.0, 1.0),
                        time: p.time,
                    });
                }
            } else {
                i += 1;
            }
        }
    }

    /// Ring index of the frame whose time is nearest `t`.
    fn nearest(&self, t: f64) -> usize {
        let mut best = 0;
        for i in 0..RING {
            if (self.ring_time[i] - t).abs() < (self.ring_time[best] - t).abs() {
                best = i;
            }
        }
        best
    }

    /// Build the fingerprint of an onset at `t` into `self.fp`. False when there is nothing to recognise.
    fn fingerprint(&mut self, t: f64) -> bool {
        let c = &self.cfg;
        // The frame ending at (or just before) the onset.
        let pre = self.nearest(t - 0.5 * f64::from(c.slice_ms) / 1000.0);
        let mut max_rise = 0.0f32;
        for j in 0..FP_SLICES {
            let idx = self.nearest(t + (j + 1) as f64 * f64::from(c.slice_ms) / 1000.0);
            for b in 0..FP_BANDS {
                let d = self.ring[idx][b] - self.ring[pre][b];
                max_rise = max_rise.max(d);
                let d = if d.abs() < c.dead_zone_db {
                    0.0
                } else {
                    (d - c.dead_zone_db * d.signum()).clamp(-c.max_fall_db, c.max_rise_db)
                };
                self.fp[j * FP_BANDS + b] = d;
            }
        }
        if max_rise < c.min_attack_db {
            return false;
        }
        let mean = self.fp.iter().sum::<f32>() / FP_DIM as f32;
        let mut norm = 0.0;
        for x in &mut self.fp {
            *x -= mean;
            norm += *x * *x;
        }
        if norm < 1e-6 {
            return false;
        }
        let inv = norm.sqrt().recip();
        for x in &mut self.fp {
            *x *= inv;
        }
        true
    }

    /// Put `self.fp` (heard at `t`) into a cluster; returns its motif id if it fires.
    fn assign(&mut self, t: f64, bar_s: f64) -> Option<u8> {
        let c = &self.cfg;
        let memory_since = t - f64::from(c.memory_bars) * bar_s;
        for cl in &mut self.clusters {
            if dot(&cl.centroid, &self.fp) >= c.drum_similarity {
                cl.near[cl.near_pos] = t;
                cl.near_pos = (cl.near_pos + 1) % OCC;
            }
        }
        let best = self
            .clusters
            .iter()
            .enumerate()
            .map(|(i, cl)| (i, dot(&cl.centroid, &self.fp)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let idx = match best {
            Some((i, sim)) if sim >= c.similarity => {
                let cl = &mut self.clusters[i];
                cl.members += 1;
                let rate = (1.0 / cl.members as f32).max(c.centroid_rate);
                for (m, &x) in cl.centroid.iter_mut().zip(&self.fp) {
                    *m += rate * (x - *m);
                }
                let n = dot(&cl.centroid, &cl.centroid).sqrt().max(1e-9);
                for m in &mut cl.centroid {
                    *m /= n;
                }
                i
            }
            _ => {
                let fresh = Cluster {
                    centroid: self.fp,
                    members: 1,
                    occ: [f64::NEG_INFINITY; OCC],
                    occ_pos: 0,
                    near: [f64::NEG_INFINITY; OCC],
                    near_pos: 0,
                    last: t,
                    motif: None,
                };
                if self.clusters.len() < c.candidates {
                    self.clusters.push(fresh);
                    self.clusters.len() - 1
                } else {
                    let victim = (0..self.clusters.len())
                        .min_by(|&a, &b| {
                            let key = |i: usize| {
                                let cl = &self.clusters[i];
                                (cl.motif.is_some(), cl.count_since(memory_since), cl.last)
                            };
                            let (ka, kb) = (key(a), key(b));
                            ka.0.cmp(&kb.0)
                                .then(ka.1.cmp(&kb.1))
                                .then(ka.2.total_cmp(&kb.2))
                        })
                        .expect("candidates ≥ 1");
                    if let Some(id) = self.clusters[victim].motif {
                        self.owner[id as usize] = None;
                    }
                    self.clusters[victim] = fresh;
                    victim
                }
            }
        };
        let c = &self.cfg;
        let cl = &mut self.clusters[idx];
        cl.occ[cl.occ_pos] = t;
        cl.occ_pos = (cl.occ_pos + 1) % OCC;
        cl.last = t;
        let recurring = cl.count_since(memory_since) >= c.min_occurrences as usize;
        let loop_bars = f64::from(c.loop_bars);
        let in_loop = cl
            .near_since(t - loop_bars * bar_s)
            .max(cl.count_since(t - loop_bars * bar_s)) as f64
            >= f64::from(c.loop_per_bar) * loop_bars;
        if !recurring || in_loop {
            return None;
        }
        // Distinctive sounds only: not a variant of a drum-loop sound.
        let loop_since = t - loop_bars * bar_s;
        let min_loop = (f64::from(c.loop_per_bar) * loop_bars).ceil() as usize;
        let centroid = self.clusters[idx].centroid;
        let drum_like = self.clusters.iter().enumerate().any(|(j, o)| {
            j != idx
                && o.near_since(loop_since).max(o.count_since(loop_since)) >= min_loop
                && dot(&o.centroid, &centroid) >= c.drum_similarity
        });
        if drum_like {
            return None;
        }
        if self.clusters[idx].motif.is_none() {
            let id = match self.owner.iter().position(Option::is_none) {
                Some(free) => free,
                None => (0..MAX_MOTIFS)
                    .min_by(|&a, &b| {
                        let la = self.owner[a].map_or(f64::NEG_INFINITY, |o| self.clusters[o].last);
                        let lb = self.owner[b].map_or(f64::NEG_INFINITY, |o| self.clusters[o].last);
                        la.total_cmp(&lb)
                    })
                    .expect("16 ids"),
            };
            if let Some(o) = self.owner[id] {
                self.clusters[o].motif = None;
            }
            self.owner[id] = Some(idx);
            self.clusters[idx].motif = Some(id as u8);
        }
        self.clusters[idx].motif
    }
}

fn dot(a: &[f32; FP_DIM], b: &[f32; FP_DIM]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
