//! Onset streams (PLAN §2.3 Rhythm): filterbank spectral flux with an adaptive threshold.
//!
//! **Flux.** The spectrum is split into ~⅓-octave bin groups (`Spectrum::groups`); each group's level is
//! `ln(1 + λ·A)` (A = group RMS amplitude ×√2, 1 for a full-scale sine). A band's flux is the mean
//! positive rise of its groups' levels from the previous hop. Grouping (rather than per-bin flux)
//! matters: a decaying noise tail moves every *bin* up or down at random, so per-bin flux stays
//! positive, while a group's level only falls.
//!
//! **Streams.**
//! - **kick**: rise of the sub + bass level, weighted by the low bands' share of the *new* power
//!   (`ΔP_low / ΔP_total`, positive parts). A kick's new energy is mostly low; a snare's or click's is
//!   not, even though either lifts a quiet low band by many dB in log terms.
//! - **snare**: geometric mean of low-mid flux (body) and high-mid flux (noise), so it needs both,
//!   weighted by the low-mid + high-mid share of the new power so a click centred in the mids doesn't count.
//! - **hat**: presence + air flux, weighted by √(their share of the new power) (√ because hats are quiet
//!   and any sustained bass takes a bite of the new power).
//! - **broadband**: mean of the seven band fluxes, unweighted: the fallback for hits whose new energy
//!   none of the named streams' bands explain (clicks, stabs, chops).
//!
//! **Threshold** per stream: the largest of `median + max(k·MAD, rel·median)` over the previous
//! `threshold_window_s`; `flux_floor`; `min_peak_ratio ×` the stream's `strength_percentile` flux
//! (flickers far below its typical hits); and `mask_ratio ×` the stream's recent peak decaying with
//! `mask_decay_ms` (a hit's ringing tail can't retrigger).
//!
//! **Peak picking.** Frame n−1 is an onset when it exceeds its threshold, is a local maximum (one hop of
//! look-ahead) and is `min_interval_ms` after the stream's previous onset.
//!
//! **Ownership.** One hit usually lifts several streams (a snare's attack leaks into the bass band, its
//! noise into the hat band), and not at the same moment: a 2048-point window sees the high-frequency attack
//! a frame or two before the low-frequency body. So a candidate waits `coincidence_ms` before it is
//! decided. A stream's *dominance* in a frame is the share of that frame's new power that falls in the
//! stream's own bands (kick: sub+bass; snare: low-mid+high-mid; hat: presence+air; other: mid), times
//! `priority_weights`, and 0 while the stream is below threshold. A candidate becomes an event only if its
//! dominance beats every other stream's within ±`coincidence_ms` (ties go to kick > snare > hat > other).
//! A kick additionally needs a broadband attack in that window: the level swings of a kick's tail beating
//! against a sustained sub have none. Event *times* are exact; the decision is reported `coincidence_ms`
//! later, or (Phase 10D) as early as `early_hops` after the peak when the winner is already clear: its
//! dominance is at least `early_margin` × every rival's seen so far in the window (and a kick's broadband
//! attack has been seen). Rivals only grow, so a candidate that already lost is dropped at once too.
//! A high-frequency attack is seen a hop or two before a hit's body, so the margin, not a single
//! hop, is what keeps a snare's attack from being given to the hat stream.

use crate::norm::{Normaliser, Scale};
use crate::spectrum::Spectrum;
use osc_core::config::{NormalisationConfig, OnsetConfig};
use osc_core::{Band, EventKind, NUM_BANDS, OnsetStrengths};

/// Stream order = priority order.
const KINDS: [EventKind; 4] = [
    EventKind::Kick,
    EventKind::Snare,
    EventKind::Hat,
    EventKind::Onset,
];

struct Stream {
    history: Vec<f32>,
    pos: usize,
    filled: usize,
    scratch: Vec<f32>,
    /// Detection function of frames n−1 and n−2, and the threshold that applied to n−1.
    prev: f32,
    prev2: f32,
    prev_thr: f32,
    /// Decaying recent peak, for masking.
    mask: f32,
    /// Stream time of the first frame of the current run of non-zero detection values.
    rise_start: f64,
    last_onset: f64,
    strength: Normaliser,
}

impl Stream {
    /// max(median + max(k·MAD, rel·median), mean_ratio·mean) of the history; ∞ until there are a
    /// few values. The mean term matters on dense music: a rectified flux is zero most frames, so
    /// median and MAD collapse to 0 while a moving bassline keeps producing small peaks.
    fn statistical_threshold(&mut self, k: f32, rel: f32, mean_ratio: f32) -> f32 {
        let n = self.filled;
        if n < 3 {
            return f32::INFINITY;
        }
        let s = &mut self.scratch[..n];
        s.copy_from_slice(&self.history[..n]);
        let mean = s.iter().sum::<f32>() / n as f32;
        let median = *s.select_nth_unstable_by(n / 2, f32::total_cmp).1;
        for x in s.iter_mut() {
            *x = (*x - median).abs();
        }
        let mad = *s.select_nth_unstable_by(n / 2, f32::total_cmp).1;
        (median + (k * mad).max(rel * median)).max(mean_ratio * mean)
    }

    fn learn(&mut self, x: f32) {
        self.history[self.pos] = x;
        self.pos = (self.pos + 1) % self.history.len();
        self.filled = (self.filled + 1).min(self.history.len());
    }

    /// Map a detection value to 0..1 strength above `thr`.
    fn strength_of(&self, x: f32, thr: f32) -> f32 {
        ((x - thr) / (self.strength.hi() - thr).max(1e-6)).clamp(0.0, 1.0)
    }
}

/// A sub/bass group counts as rising for the kick's breadth when its log level rose by more than
/// this in one hop (≈1 dB at full level). A kick lifts the whole low end at once; a bass note lifts
/// only the groups around its partials.
const KICK_GROUP_RISE: f32 = 0.1;

/// A sub/bass group has headroom for the kick's breadth when it sits this far below its recent peak.
/// Log-level units (≈3 dB at full level).
const KICK_HEADROOM: f32 = 0.35;

/// The recent peak falls by `KICK_HEADROOM` over this long. Seconds.
const KICK_PEAK_HOLD_S: f64 = 0.25;

/// A kick is dated from the start of its rise when that is at most this long before its peak.
/// Seconds.
const KICK_MAX_BACKDATE_S: f64 = 0.06;

/// Stream index (priority order) of an onset kind.
pub(crate) fn stream_index(kind: EventKind) -> usize {
    KINDS.iter().position(|&k| k == kind).unwrap_or(3)
}

/// A candidate onset waiting for its ownership decision.
#[derive(Debug, Clone, Copy)]
struct Pending {
    stream: usize,
    frame: u64,
    time: f64,
    strength: f32,
    dominance: f32,
}

/// A detected onset before it becomes an `Event`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Onset {
    pub kind: EventKind,
    pub strength: f32,
    /// Stream time at the end of the frame whose flux peaked. Seconds.
    pub frame_time: f64,
}

pub(crate) struct OnsetDetector {
    prev_group_level: Vec<f32>,
    /// Recent peak of each group's log level, decaying by `peak_decay` per hop (kick breadth).
    group_peak: Vec<f32>,
    peak_decay: f32,
    prev_band_power: [f32; NUM_BANDS],
    band_flux: [f32; NUM_BANDS],
    /// Group counts of the presence and air bands (hat stream weights).
    hat_groups: (f32, f32),
    streams: [Stream; 4],
    cfg: OnsetConfig,
    /// Per-hop decay factor of the masking peak.
    mask_decay: f32,
    /// Dominance per stream for the most recent frames (ring), for ownership decisions.
    dominance: Vec<[f32; 4]>,
    /// Frame index of the latest processed frame (frame n).
    frame: u64,
    /// Frames to wait before deciding a candidate (`coincidence_ms` in hops).
    wait: u64,
    /// Earliest decision, in frames after the candidate's own (Phase 10D), and the margin it needs.
    early: [u64; 4],
    early_margin: f32,
    pending: Vec<Pending>,
    primed: bool,
    /// Detection function and threshold of the latest frame, per stream (kick, snare, hat, broadband).
    pub(crate) last_odf: [f32; 4],
    pub(crate) last_thr: [f32; 4],
    /// New-power share of each stream's bands in the latest frame.
    pub(crate) last_share: [f32; 4],
}

impl OnsetDetector {
    pub(crate) fn new(
        spec: &Spectrum,
        hop_s: f64,
        cfg: &OnsetConfig,
        norm: &NormalisationConfig,
    ) -> OnsetDetector {
        let hops_per_s = (1.0 / hop_s) as f32;
        let n = ((cfg.threshold_window_s * hops_per_s).round() as usize).max(3);
        let strength_hops = (norm.window_s * hops_per_s).round() as usize;
        let make = || Stream {
            history: vec![0.0; n],
            pos: 0,
            filled: 0,
            scratch: vec![0.0; n],
            prev: 0.0,
            prev2: 0.0,
            prev_thr: f32::INFINITY,
            mask: 0.0,
            rise_start: 0.0,
            last_onset: f64::NEG_INFINITY,
            strength: Normaliser::new(
                strength_hops,
                0.5,
                cfg.strength_percentile,
                cfg.flux_floor,
                Scale::Zero,
                norm.update_every_hops,
            ),
        };
        let wait = (f64::from(cfg.coincidence_ms) / 1000.0 / hop_s).ceil() as u64;
        let count = |b: Band| spec.groups.iter().filter(|g| g.0 == b as usize).count() as f32;
        OnsetDetector {
            prev_group_level: vec![0.0; spec.groups.len()],
            group_peak: vec![0.0; spec.groups.len()],
            peak_decay: KICK_HEADROOM * (hop_s / KICK_PEAK_HOLD_S) as f32,
            prev_band_power: [0.0; NUM_BANDS],
            band_flux: [0.0; NUM_BANDS],
            hat_groups: (count(Band::Presence), count(Band::Air)),
            streams: [make(), make(), make(), make()],
            mask_decay: (-(hop_s as f32) * 1000.0 / cfg.mask_decay_ms.max(1e-3)).exp(),
            cfg: cfg.clone(),
            dominance: vec![[0.0; 4]; 2 * wait as usize + 2],
            frame: 0,
            wait,
            early: cfg.early_hops.map(|h| u64::from(h.max(1)).min(wait)),
            early_margin: cfg.early_margin.max(1.0),
            pending: Vec::with_capacity(16),
            primed: false,
            last_odf: [0.0; 4],
            last_thr: [0.0; 4],
            last_share: [0.0; 4],
        }
    }

    /// The four detection functions for the frame just analysed by `spec`.
    /// Returns (detection function, new-power share) per stream.
    fn detection_functions(&mut self, spec: &Spectrum) -> ([f32; 4], [f32; 4]) {
        let mut sum = [0.0f32; NUM_BANDS];
        let mut count = [0usize; NUM_BANDS];
        // Of the sub+bass groups that had headroom (sat below their recent peak, or rose), how many
        // rose by more than `KICK_GROUP_RISE` this frame. Groups held up by a sustained tone can't
        // rise and don't count against a kick.
        let (mut low_rose, mut low_groups) = (0usize, 0usize);
        for (((&(band, _, _), &lvl), prev), peak) in spec
            .groups
            .iter()
            .zip(&spec.group_level)
            .zip(&mut self.prev_group_level)
            .zip(&mut self.group_peak)
        {
            sum[band] += (lvl - *prev).max(0.0);
            count[band] += 1;
            if band <= Band::Bass as usize {
                let rose = lvl - *prev > KICK_GROUP_RISE;
                if rose || *prev < *peak - KICK_HEADROOM {
                    low_groups += 1;
                    low_rose += usize::from(rose);
                }
            }
            *peak = lvl.max(*peak - self.peak_decay);
            *prev = lvl;
        }
        for ((f, s), c) in self.band_flux.iter_mut().zip(sum).zip(count) {
            *f = s / c.max(1) as f32;
        }

        // Power per band and the positive change of it ("new power") since the previous hop.
        let mut power = [0.0f32; NUM_BANDS];
        let mut new_power = [0.0f32; NUM_BANDS];
        for (b, &(s, e)) in spec.band_bins.iter().enumerate() {
            power[b] = spec.power[s..e].iter().sum();
            new_power[b] = (power[b] - self.prev_band_power[b]).max(0.0);
        }
        let new_total: f32 = new_power.iter().sum();
        let share = |bands: &[Band]| -> f32 {
            if new_total > 0.0 {
                (bands.iter().map(|&b| new_power[b as usize]).sum::<f32>() / new_total).min(1.0)
            } else {
                0.0
            }
        };
        let gain = spec.gain();
        let level = |p: f32| (self.cfg.compression * gain * (2.0 * p).sqrt()).ln_1p();
        let (bass, prev_bass) = (
            power[Band::Bass as usize],
            self.prev_band_power[Band::Bass as usize],
        );
        let breadth = low_rose as f32 / low_groups.max(1) as f32;
        let kick = (level(bass) - level(prev_bass)).max(0.0)
            * share(&[Band::Sub, Band::Bass])
            * breadth
            * breadth;
        let snare_share = share(&[Band::LowMid, Band::HighMid]);
        let hat_share = share(&[Band::Presence, Band::Air]).sqrt();
        self.prev_band_power = power;

        if !std::mem::replace(&mut self.primed, true) {
            // The first frame's "rise" is from nothing: not an onset.
            return ([0.0; 4], [0.0; 4]);
        }
        let shares = [
            share(&[Band::Sub, Band::Bass]),
            snare_share,
            hat_share * hat_share,
            share(&[Band::Mid]),
        ];
        let bf = &self.band_flux;
        let (pa, ai) = self.hat_groups;
        let odf = [
            kick,
            (bf[Band::LowMid as usize] * bf[Band::HighMid as usize]).sqrt() * snare_share,
            (bf[Band::Presence as usize] * pa + bf[Band::Air as usize] * ai) / (pa + ai).max(1.0)
                * hat_share,
            bf.iter().sum::<f32>() / NUM_BANDS as f32,
        ];
        (odf, shares)
    }

    /// Onset envelope of the latest frame for tempo estimation: each stream's detection value over its
    /// typical peak (`strength_percentile`), capped at 2, weighted by `weights`. ≥ 0.
    pub(crate) fn envelope(&self, weights: &[f32; 4]) -> f32 {
        self.streams
            .iter()
            .zip(self.last_odf)
            .zip(weights)
            .map(|((st, x), w)| w * (x / st.strength.hi().max(1e-6)).min(2.0))
            .sum()
    }

    /// Process the frame just analysed by `spec`, which ends at stream time `time`.
    /// `learn` is false during silence. Pushes onsets (for the *previous* frame) into `out`
    /// and returns the continuous strengths of this frame.
    pub(crate) fn process(
        &mut self,
        spec: &Spectrum,
        time: f64,
        hop_s: f64,
        learn: bool,
        out: &mut Vec<Onset>,
    ) -> OnsetStrengths {
        let (odf, shares) = self.detection_functions(spec);
        let c = &self.cfg;
        let min_interval = f64::from(c.min_interval_ms) / 1000.0;
        let prev_time = time - hop_s;

        self.frame += 1;
        let n = self.frame;
        let ring = self.dominance.len() as u64;

        // Thresholds, strengths and dominance of this frame for every stream.
        let mut thr = [0.0f32; 4];
        let mut strengths = [0.0f32; 4];
        let mut dom = [0.0f32; 4];
        for (i, st) in self.streams.iter_mut().enumerate() {
            st.mask *= self.mask_decay;
            thr[i] = st
                .statistical_threshold(c.threshold_k, c.threshold_rel, c.threshold_mean_ratio)
                .max(c.flux_floor)
                .max(c.min_peak_ratio * st.strength.hi())
                .max(c.mask_ratio * st.mask);
            st.strength.process(odf[i], learn);
            if odf[i] > thr[i] {
                strengths[i] = st.strength_of(odf[i], thr[i]);
                dom[i] = shares[i] * c.priority_weights[i];
            }
        }
        self.dominance[(n % ring) as usize] = dom;

        // Peak-pick frame n−1 now that frame n is known; candidates wait for their decision.
        for (i, (st, &odf_i)) in self.streams.iter_mut().zip(&odf).enumerate() {
            let is_peak = st.prev > st.prev_thr && st.prev >= st.prev2 && st.prev > odf_i;
            if !is_peak {
                continue;
            }
            st.mask = st.mask.max(st.prev);
            if prev_time - st.last_onset < min_interval {
                continue;
            }
            st.last_onset = prev_time;
            // A kick's low end builds over tens of ms after its click, so its flux peaks late:
            // date it from the start of its rise (bounded). On modern productions the rise itself
            // still trails the click by ~10–25 ms; dating from the broadband rise instead picks up
            // the hat or snare just before the kick in busy patterns, so that is left to the
            // beat clock (Phase 3).
            let time = if i == 0 && prev_time - st.rise_start <= KICK_MAX_BACKDATE_S {
                st.rise_start
            } else {
                prev_time
            };
            let prev_dom = self.dominance[((n - 1) % ring) as usize][i];
            self.pending.push(Pending {
                stream: i,
                frame: n - 1,
                time,
                strength: st.strength_of(st.prev, st.prev_thr).max(0.05),
                dominance: prev_dom,
            });
        }

        // Decide candidates whose window [frame − wait, frame + wait] is complete, or, early, those
        // that already win clearly in the part of it seen so far.
        let (dominance, wait, early, margin) =
            (&self.dominance, self.wait, self.early, self.early_margin);
        self.pending.retain(|p| {
            if n < p.frame + early[p.stream] {
                return true;
            }
            let complete = n >= p.frame + wait;
            let window = p.frame.saturating_sub(wait)..=(p.frame + wait).min(n);
            let mut rival = [0.0f32; 4];
            for f in window.filter(|&f| f > 0 && n - f < ring) {
                for (r, d) in rival.iter_mut().zip(dominance[(f % ring) as usize]) {
                    *r = r.max(d);
                }
            }
            let i = p.stream;
            let owned_elsewhere = (0..4)
                .filter(|&j| j != i)
                .any(|j| rival[j] > p.dominance || (rival[j] == p.dominance && j < i));
            // A kick needs a broadband attack nearby (sub beating has none).
            let uncorroborated = i == 0 && rival[3] == 0.0;
            if !complete {
                // Rivals only grow: a candidate that lost already has lost for good.
                if owned_elsewhere {
                    return false;
                }
                let best_rival = (0..4)
                    .filter(|&j| j != i)
                    .map(|j| rival[j])
                    .fold(0.0f32, f32::max);
                if uncorroborated || p.dominance < margin * best_rival {
                    return true; // a close call (or no broadband yet): wait for the whole window
                }
            }
            if !owned_elsewhere && !uncorroborated {
                out.push(Onset {
                    kind: KINDS[i],
                    strength: p.strength,
                    frame_time: p.time,
                });
            }
            false
        });

        for (i, st) in self.streams.iter_mut().enumerate() {
            if odf[i] > 0.0 && st.prev <= 0.0 {
                st.rise_start = time;
            }
            st.prev2 = st.prev;
            st.prev = odf[i];
            st.prev_thr = thr[i];
            if learn {
                st.learn(odf[i]);
            }
        }
        self.last_odf = odf;
        self.last_thr = thr;
        self.last_share = shares;
        OnsetStrengths {
            kick: strengths[0],
            snare: strengths[1],
            hat: strengths[2],
            broadband: strengths[3],
        }
    }
}
