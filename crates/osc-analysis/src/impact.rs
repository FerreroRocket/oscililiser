//! Phase 10E impacts: a big, sudden jump in low-end level against the recent bars, reported as
//! `EventKind::SubReturn` ("the sub comes back after being absent… usually *the* moment").
//!
//! The structural `SubReturn` of [`crate::character`] needs the sub gone for ≥ `sub_return_min_bars`
//! on the 30 s-normalised level, so it never sees the short stops of a drop ("beat stops … massive
//! bass drop" 0.3 s later) and it drifts with the normalisers. This detector works on **relative dB**
//! of the raw, gain-compensated band levels:
//!
//! - `L` = sub + bass power, `B` = broadband power, per hop.
//! - A *candidate* is a hop where `L` rises `rise_db` over the power mean of the previous `pre_ms`.
//! - `post_ms` later it is judged on `post` = the power mean of `L` over those hops:
//!   - `void` = post − the pre-gap mean (≥ `min_void_db`: there *was* a gap or a dip before it), and
//!   - `contrast` = post − the 90th percentile of `L` over the previous `baseline_bars` (≥
//!     `min_contrast_db`: louder than anything in the recent bars, so plain groove kicks never count), or
//!   - `stop` = the 90th percentile of `B` over the baseline − the broadband mean in the gap
//!     (≥ `min_stop_db`, with the hit about as loud as the recent bars: the whole mix stopped and the
//!     beat resumes).
//! - Strength 0.5..1 from the larger of contrast and stop, reaching 1 at `extreme_db`.
//! - At most one per `min_gap_bars` unless extreme.
//!
//! No allocation per hop: fixed rings sized at construction.

use osc_core::config::ImpactConfig;
use osc_core::{Event, EventKind};

/// Level used for silent hops. dB.
const FLOOR_DB: f32 = -120.0;
/// Longest baseline kept. Seconds (2 bars at 60 BPM… 4 bars at 120).
const MAX_BASELINE_S: f64 = 8.0;
/// Bar length used before the tempo is known. Seconds.
const DEFAULT_BAR_S: f64 = 2.0;
/// The candidate's time is this fraction of the FFT window before the hop (the hit enters the window's
/// leading edge).
const DELAY_FRACTION: f64 = 0.25;

pub(crate) struct ImpactDetector {
    cfg: ImpactConfig,
    hop_s: f64,
    delay_s: f64,
    /// Ring of (low, broadband) dB per hop.
    ring: Vec<(f32, f32)>,
    pos: usize,
    /// Hops seen since the history was last cleared (non-silent or short-gap).
    history: usize,
    scratch: Vec<f32>,
    armed: bool,
    /// Pending candidate: (time, post hops still to come, pre-gap mean L, pre-gap mean B).
    pending: Option<(f64, usize, f32, f32)>,
    last: f64,
}

fn power_mean(it: impl Iterator<Item = f32>) -> f32 {
    let (mut s, mut n) = (0.0f64, 0usize);
    for x in it {
        s += 10f64.powf(f64::from(x) / 10.0);
        n += 1;
    }
    if n == 0 || s <= 0.0 {
        return FLOOR_DB;
    }
    (10.0 * (s / n as f64).log10()) as f32
}

/// 90th percentile (reorders `v`).
fn p90(v: &mut [f32]) -> f32 {
    let k = ((0.9 * (v.len() - 1) as f32).round() as usize).min(v.len() - 1);
    *v.select_nth_unstable_by(k, f32::total_cmp).1
}

impl ImpactDetector {
    pub fn new(cfg: &ImpactConfig, hop_s: f64, fft_s: f64) -> ImpactDetector {
        let cap = ((MAX_BASELINE_S / hop_s).ceil() as usize).max(8);
        ImpactDetector {
            cfg: cfg.clone(),
            hop_s,
            delay_s: DELAY_FRACTION * fft_s,
            ring: vec![(FLOOR_DB, FLOOR_DB); cap],
            pos: 0,
            history: 0,
            scratch: vec![0.0; cap],
            armed: true,
            pending: None,
            last: f64::NEG_INFINITY,
        }
    }

    /// Forget the history (a new song): the next impact needs `baseline_bars` of the new music first.
    pub fn reset(&mut self) {
        self.history = 0;
        self.pending = None;
        self.armed = true;
    }

    fn hops(&self, ms: f32) -> usize {
        ((f64::from(ms.max(0.0)) / 1000.0 / self.hop_s).round() as usize).max(1)
    }

    /// The value `back` hops ago (0 = this hop).
    fn at(&self, back: usize) -> (f32, f32) {
        let n = self.ring.len();
        self.ring[(self.pos + n - 1 - back) % n]
    }

    /// One hop. `band_db` are the raw band levels with the onset gain removed. `bar_s`: bar length when
    /// the tempo is known.
    pub fn update(
        &mut self,
        time: f64,
        band_db: &[f32],
        silent: bool,
        bar_s: Option<f64>,
        out: &mut Vec<Event>,
    ) {
        if !self.cfg.enabled {
            return;
        }
        let pw = |x: f32| {
            if x.is_finite() {
                10f64.powf(f64::from(x.max(FLOOR_DB)) / 10.0)
            } else {
                0.0
            }
        };
        let db = |p: f64| {
            if p > 0.0 {
                ((10.0 * p.log10()) as f32).max(FLOOR_DB)
            } else {
                FLOOR_DB
            }
        };
        let (low, broad) = if silent {
            (FLOOR_DB, FLOOR_DB)
        } else {
            let low = band_db.iter().take(2).map(|&x| pw(x)).sum::<f64>();
            let broad = band_db.iter().map(|&x| pw(x)).sum::<f64>();
            (db(low), db(broad))
        };
        let n = self.ring.len();
        self.ring[self.pos] = (low, broad);
        self.pos = (self.pos + 1) % n;
        self.history += 1;

        let bar = bar_s
            .filter(|b| b.is_finite() && *b > 0.5)
            .unwrap_or(DEFAULT_BAR_S);
        let base_hops = (f64::from(self.cfg.baseline_bars.max(0.5)) * bar / self.hop_s) as usize;
        let pre = self.hops(self.cfg.pre_ms);
        let skip = self.hops(30.0);
        let post = self.hops(self.cfg.post_ms);
        // Everything looked at must still be in the ring.
        let base_hops = base_hops.min(n.saturating_sub(post + 2));
        let pre = pre.min(n.saturating_sub(skip + 2));

        // A new candidate: needs a full baseline of history (a new song gets no impact on its first hit).
        let mut fresh = false;
        if !silent && self.history > base_hops + 1 && self.pending.is_none() {
            let pre_low = power_mean((skip..skip + pre).map(|b| self.at(b).0));
            if low - pre_low < self.cfg.rise_db {
                self.armed = true;
            } else if self.armed {
                self.armed = false;
                let pre_broad = power_mean((skip..skip + pre).map(|b| self.at(b).1));
                let t = (time - self.delay_s).max(0.0);
                self.pending = Some((t, post - 1, pre_low, pre_broad));
                fresh = true;
            }
        }

        // Judge the pending candidate once its post window (the candidate hop and the `post − 1` after
        // it) is complete.
        let Some((t, left, pre_low, pre_broad)) = self.pending else {
            return;
        };
        let left = if fresh { left } else { left.saturating_sub(1) };
        if left > 0 {
            self.pending = Some((t, left, pre_low, pre_broad));
            return;
        }
        self.pending = None;
        let post_low = power_mean((0..post).map(|b| self.at(b).0));
        // Baseline: from `skip` before the candidate back to `base_hops` before it.
        let c = post - 1; // the candidate is this many hops back
        let m = base_hops.saturating_sub(skip).max(1);
        let (ring, pos) = (&self.ring, self.pos);
        let at = |back: usize| ring[(pos + n - 1 - back) % n];
        for (j, x) in self.scratch[..m].iter_mut().enumerate() {
            *x = at(c + skip + j).0;
        }
        let base_low = p90(&mut self.scratch[..m]);
        for (j, x) in self.scratch[..m].iter_mut().enumerate() {
            *x = at(c + skip + j).1;
        }
        let base_broad = p90(&mut self.scratch[..m]);
        let void = post_low - pre_low;
        let contrast = post_low - base_low;
        let stop = base_broad - pre_broad;
        let near_loud = contrast >= -3.0;
        let ok = void >= self.cfg.min_void_db
            && (contrast >= self.cfg.min_contrast_db
                || (near_loud && stop >= self.cfg.min_stop_db));
        let score = if near_loud {
            contrast.max(stop)
        } else {
            contrast
        };
        let extreme = score >= self.cfg.extreme_db;
        let gap = f64::from(self.cfg.min_gap_bars.max(0.0)) * bar;
        if ok && (t - self.last >= gap || extreme) {
            self.last = t;
            let span = (self.cfg.extreme_db - self.cfg.min_contrast_db).max(1.0);
            let strength = 0.5 + 0.5 * ((score - self.cfg.min_contrast_db) / span).clamp(0.0, 1.0);
            out.push(Event {
                kind: EventKind::SubReturn,
                strength,
                time: t,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: f64 = 256.0 / 48_000.0;
    const BAR: f64 = 240.0 / 174.0;

    fn det() -> ImpactDetector {
        ImpactDetector::new(&ImpactConfig::default(), HOP, 2048.0 / 48_000.0)
    }

    /// Feed `low(t)` dB (sub and bass both) with a steady −20 dB top end; return the impacts.
    fn run(d: &mut ImpactDetector, dur: f64, low: impl Fn(f64) -> f32) -> Vec<Event> {
        let mut out = Vec::new();
        let n = (dur / HOP) as usize;
        for k in 0..n {
            let t = k as f64 * HOP;
            let l = low(t);
            let bands = [l, l, -20.0, -20.0, -25.0, -30.0, -40.0];
            d.update(t, &bands, false, Some(BAR), &mut out);
        }
        out
    }

    /// A groove: a −8 dB kick body for 80 ms on every beat over a −28 dB bassline.
    fn groove(t: f64) -> f32 {
        let beat = BAR / 4.0;
        if t.rem_euclid(beat) < 0.08 {
            -8.0
        } else {
            -28.0
        }
    }

    #[test]
    fn stop_then_bass_drop_is_an_impact() {
        let stop = 8.0 * BAR;
        let drop = stop + 0.4;
        let mut d = det();
        let ev = run(&mut d, drop + 2.0, |t| {
            if t < stop {
                groove(t)
            } else if t < drop {
                -90.0
            } else {
                -3.0
            }
        });
        assert_eq!(ev.len(), 1, "{ev:?}");
        assert_eq!(ev[0].kind, EventKind::SubReturn);
        assert!((ev[0].time - drop).abs() < 0.03, "{} vs {drop}", ev[0].time);
        assert!(ev[0].strength > 0.7, "{}", ev[0].strength);
    }

    #[test]
    fn steady_groove_has_no_impacts() {
        let mut d = det();
        assert!(run(&mut d, 32.0 * BAR, groove).is_empty());
        // Nor does a sparse kick pattern over silence (every kick follows a "gap").
        let mut d = det();
        let sparse = |t: f64| {
            if t.rem_euclid(BAR / 2.0) < 0.08 {
                -10.0
            } else {
                -90.0
            }
        };
        assert!(run(&mut d, 32.0 * BAR, sparse).is_empty());
    }

    #[test]
    fn impacts_are_rate_limited_unless_extreme() {
        // A short stop every bar, each followed by a moderately louder hit (+8 dB over the groove's
        // kicks: an impact, but not extreme).
        let moderate = |t: f64| {
            let p = t.rem_euclid(BAR);
            if t < 4.0 * BAR {
                groove(t)
            } else if p > BAR - 0.4 {
                -90.0
            } else if p < 0.1 {
                0.0
            } else {
                groove(t)
            }
        };
        let mut d = det();
        let ev = run(&mut d, 20.0 * BAR, moderate);
        assert!(!ev.is_empty());
        for w in ev.windows(2) {
            assert!(w[1].time - w[0].time >= 2.0 * BAR - 1e-6, "{ev:?}");
        }
    }

    #[test]
    fn reset_needs_a_new_baseline() {
        let mut d = det();
        run(&mut d, 8.0 * BAR, groove);
        d.reset();
        // Right after the reset, even a huge hit has no history to stand out from.
        let mut out = Vec::new();
        for k in 0..((0.5 / HOP) as usize) {
            let l = if k < 20 { -90.0 } else { 0.0 };
            d.update(10.0 + k as f64 * HOP, &[l; 7], false, Some(BAR), &mut out);
        }
        assert!(out.is_empty());
    }

    #[test]
    fn deterministic() {
        let f = |t: f64| if t > 6.0 && t < 6.4 { -90.0 } else { groove(t) };
        let a = run(&mut det(), 12.0, f);
        let b = run(&mut det(), 12.0, f);
        assert_eq!(a, b);
    }
}
