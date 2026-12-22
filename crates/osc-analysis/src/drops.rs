//! Phase 15A drops: the low end slams back in, also in mixes so dense that the loudness never moves.
//!
//! The 30 s-normalised sub presence of [`crate::character`] never releases in a loud, dense mix, and the
//! impacts of [`crate::impact`] need the hit to be louder than the recent bars or the whole mix to stop.
//! A drop often has neither: only the low end is cut, for a beat or more, while vocals, risers and fills
//! stay loud, and the hit is no louder than the build. This detector looks for that on the **raw** band
//! levels (relative dB, no adaptive normalisation).
//!
//! A *candidate* is a hop whose low end (`L` = sub + bass power) rises over the mean of the 250 ms before.
//! It is judged 60 ms later on `hit`, the mean of `L` since then. Every kind of hit must reach the
//! *full level*: at most `full_level_db` below the loud end (90th percentile) of `L` over `window_s`.
//! Then it is a **drop** by either rule:
//!
//! - **cut and slam**: `L` was `void_db` lower over the last `void_ms`, for at least `min_void_beats`, while
//!   the top (mid and up) stayed within `rest_db` of its own loud end over the last bar, and the evidence
//!   adds up: octaves the centroid rose over the last half bar + void / `void_scale_db` + how far the hit
//!   tops the last 2 bars / `contrast_scale_db` ≥ `min_score`;
//! - **lift**: the low end was thin for most (`lift_absent`) of the last `lift_bars`, and the hit tops all of
//!   them by `lift_db`.
//!
//! A cut at least as deep as any in the last bars that isn't a drop is a **hit** (`SubReturn` only). Drops
//! need `history_bars` of music first (a groove's first entrance isn't a drop) and are `min_gap_bars`
//! apart. No allocation per hop: fixed rings sized at construction.

use osc_core::config::DropConfig;

/// Bar length used before the tempo is known. Seconds.
const DEFAULT_BAR_S: f64 = 2.0;
/// Rise of the low end over the previous [`PRE_S`] that makes a candidate. dB.
const RISE_DB: f32 = 10.0;
/// Window before a candidate; also the resolution at which earlier voids are compared. Seconds.
const PRE_S: f64 = 0.25;
/// Hops this close before a candidate are skipped: the hit is already entering the FFT window. Seconds.
const SKIP_S: f64 = 0.03;
/// The hit's level is averaged over this long (report lag). Seconds.
const POST_S: f64 = 0.06;
/// Longest void measured. Seconds.
const MAX_VOID_S: f64 = 6.0;
/// While the low end is this far below the hit it counts as gone. dB.
const GONE_DB: f32 = 10.0;
/// A hit may be this much below the last 2 bars' loud end. dB.
const NEAR_DB: f32 = 4.0;
/// …and this much below the top's loud end: a real bass, not leakage. dB.
const AUDIBLE_DB: f32 = 25.0;
/// Bars of music needed before a hit counts, and the span it is compared with.
const HIT_BARS: f64 = 4.0;
/// The candidate's time is this fraction of the FFT window before the hop.
const DELAY_FRACTION: f64 = 0.25;
const FLOOR: f32 = 1e-12;

/// One detected slam.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Slam {
    /// Stream time of the hit. Seconds.
    pub time: f64,
    /// A drop, not just a hit.
    pub drop: bool,
    /// 0..1.
    pub strength: f32,
}

#[derive(Clone, Copy)]
struct Hop {
    /// Sub + bass power.
    low: f32,
    /// Mid and up, power.
    top: f32,
    /// Centroid. log2 Hz.
    bright: f32,
}

pub(crate) struct DropDetector {
    cfg: DropConfig,
    hop_s: f64,
    delay_s: f64,
    ring: Vec<Hop>,
    pos: usize,
    /// Hops since the last reset.
    history: usize,
    scratch: Vec<f32>,
    armed: bool,
    /// Pending candidate: (time, hops until it is judged).
    pending: Option<(f64, usize)>,
    last_drop: f64,
    last_hit: f64,
    /// Loud end of the low end over `window_s`, refreshed now and then. Power.
    low_ref: f32,
    low_out: bool,
}

fn db(p: f32) -> f32 {
    10.0 * p.max(FLOOR).log10()
}

fn power(x: f32) -> f32 {
    if x.is_finite() {
        10f32.powf(x / 10.0)
    } else {
        0.0
    }
}

impl DropDetector {
    pub fn new(cfg: &DropConfig, hop_s: f64, fft_s: f64) -> DropDetector {
        let cap = (((f64::from(cfg.window_s) + 1.0) / hop_s).ceil() as usize).max(16);
        DropDetector {
            cfg: cfg.clone(),
            hop_s,
            delay_s: DELAY_FRACTION * fft_s,
            ring: vec![
                Hop {
                    low: 0.0,
                    top: 0.0,
                    bright: 0.0
                };
                cap
            ],
            pos: 0,
            history: 0,
            scratch: vec![0.0; cap],
            armed: true,
            pending: None,
            last_drop: f64::NEG_INFINITY,
            last_hit: f64::NEG_INFINITY,
            low_ref: 0.0,
            low_out: false,
        }
    }

    /// Forget the history (a new song).
    pub fn reset(&mut self) {
        self.history = 0;
        self.pending = None;
        self.armed = true;
        self.low_ref = 0.0;
        self.low_out = false;
    }

    pub fn enabled(&self) -> bool {
        self.cfg.enabled
    }

    /// The low end is well below its usual level right now, whatever the rest of the mix does.
    pub fn low_out(&self) -> bool {
        self.low_out
    }

    fn hops(&self, s: f64) -> usize {
        ((s / self.hop_s).round() as usize).max(1)
    }

    /// The hop `back` hops ago (0 = this one).
    fn at(&self, back: usize) -> Hop {
        let n = self.ring.len();
        self.ring[(self.pos + n - 1 - back) % n]
    }

    /// Mean of `f` over the hops from `from` to `to` (exclusive) hops ago, as far as there is history.
    fn mean(&self, from: usize, to: usize, f: impl Fn(&Hop) -> f32) -> f32 {
        let to = to.min(self.history).min(self.ring.len());
        if to <= from {
            return 0.0;
        }
        let s: f64 = (from..to).map(|b| f64::from(f(&self.at(b)))).sum();
        (s / (to - from) as f64) as f32
    }

    /// Loud end (90th percentile) of `f` from `from` to `to` hops ago.
    fn loud(&mut self, from: usize, to: usize, f: impl Fn(&Hop) -> f32) -> f32 {
        let to = to.min(self.history).min(self.ring.len());
        if to <= from {
            return 0.0;
        }
        let m = to - from;
        for i in 0..m {
            self.scratch[i] = f(&self.at(from + i));
        }
        let k = (0.9 * (m - 1) as f32) as usize;
        *self.scratch[..m]
            .select_nth_unstable_by(k, f32::total_cmp)
            .1
    }

    /// One hop. `band_db`: raw band levels. `bar_s`: bar length when known.
    pub fn update(
        &mut self,
        time: f64,
        band_db: &[f32],
        centroid_hz: f32,
        silent: bool,
        bar_s: Option<f64>,
    ) -> Option<Slam> {
        if !self.cfg.enabled {
            return None;
        }
        let bright = if !silent && centroid_hz > 20.0 {
            centroid_hz.log2()
        } else {
            self.at(0).bright // hold
        };
        let hop = if silent {
            Hop {
                low: 0.0,
                top: 0.0,
                bright,
            }
        } else {
            Hop {
                low: band_db.iter().take(2).map(|&x| power(x)).sum(),
                top: band_db.iter().skip(3).map(|&x| power(x)).sum(),
                bright,
            }
        };
        let n = self.ring.len();
        self.ring[self.pos] = hop;
        self.pos = (self.pos + 1) % n;
        self.history += 1;

        let bar = bar_s
            .filter(|b| b.is_finite() && *b > 0.5)
            .unwrap_or(DEFAULT_BAR_S);
        let (pre, skip, post) = (self.hops(PRE_S), self.hops(SKIP_S), self.hops(POST_S));

        // Is the low end out? (For the section machine.)
        if self.history % self.hops(0.5) == 0 && self.history > self.hops(HIT_BARS * bar) {
            self.low_ref = self.loud(0, self.hops(f64::from(self.cfg.window_s)), |h| h.low);
        }
        if self.low_ref > FLOOR {
            let down = |x: f32| db(self.low_ref) - db(x);
            let span = self.hops(f64::from(self.cfg.void_ms) / 1000.0);
            if down(self.mean(0, span, |h| h.low)) > self.cfg.out_db {
                self.low_out = true;
            } else if down(self.mean(0, post, |h| h.low)) < 0.5 * self.cfg.out_db {
                self.low_out = false;
            }
        }

        if self.pending.is_none() && !silent && self.history > self.hops(HIT_BARS * bar) {
            let before = self.mean(skip, skip + pre, |h| h.low);
            if db(hop.low) - db(before) < RISE_DB {
                self.armed = true;
            } else if self.armed {
                self.armed = false;
                self.pending = Some(((time - self.delay_s).max(0.0), post));
            }
        }
        let (t, left) = self.pending?;
        if left > 1 {
            self.pending = Some((t, left - 1));
            return None;
        }
        self.pending = None;
        self.judge(t, bar, post - 1 + skip, skip)
    }

    /// Judge the candidate at `t`, now that its post window is complete. `c`: the last hop before the hit.
    fn judge(&mut self, t: f64, bar: f64, c: usize, skip: usize) -> Option<Slam> {
        let cfg = self.cfg.clone();
        let bars = |d: &DropDetector, b: f64| d.hops(b * bar);
        let window = self.hops(f64::from(cfg.window_s));
        let hit = db(self.mean(0, c - skip + 1, |h| h.low));
        // At full level, and really bass?
        let usual = db(self.loud(c, c + window, |h| h.low));
        let top_usual = db(self.loud(c, c + window, |h| h.top));
        if hit < usual - cfg.full_level_db || hit < top_usual - AUDIBLE_DB {
            return None;
        }
        let two = bars(self, 2.0);
        let contrast = hit - db(self.loud(c, c + two, |h| h.low));
        let void =
            hit - db(self.mean(c, c + self.hops(f64::from(cfg.void_ms) / 1000.0), |h| h.low));

        // cut: deep, long enough, with the rest of the mix still loud
        let gone = 10f32.powf((hit - GONE_DB) / 10.0);
        let longest = self
            .hops(MAX_VOID_S)
            .min(self.history.saturating_sub(c + 4));
        let gone_hops = (0..longest)
            .take_while(|&b| self.mean(c + b, c + b + 4, |h| h.low) < gone)
            .count();
        let void_beats = gone_hops as f64 * self.hop_s / (bar / 4.0);
        let one = bars(self, 1.0);
        let rest = self.mean(c, c + one, |h| db(h.top)) - top_usual;
        let cut = void >= cfg.void_db
            && void_beats >= f64::from(cfg.min_void_beats)
            && rest >= -cfg.rest_db
            && contrast >= -NEAR_DB;
        let half = bars(self, 0.5);
        let rise = self.mean(c, c + half, |h| h.bright)
            - self.mean(c + half, c + bars(self, 8.0), |h| h.bright);
        let score = rise + void / cfg.void_scale_db + contrast.max(0.0) / cfg.contrast_scale_db;

        // lift: a long thin stretch, then louder than all of it
        let span = bars(self, f64::from(cfg.lift_bars)).min(self.ring.len() - c - 1);
        let thin = self.mean(c, c + span, |h| f32::from(u8::from(h.low < gone)));
        let lift = hit - db(self.loud(c, c + span, |h| h.low));

        let settled = self.history as f64 * self.hop_s >= f64::from(cfg.history_bars) * bar;
        if settled
            && t - self.last_drop >= f64::from(cfg.min_gap_bars) * bar - 0.1
            && ((cut && score >= cfg.min_score) || (thin >= cfg.lift_absent && lift >= cfg.lift_db))
        {
            self.last_drop = t;
            self.last_hit = t;
            return Some(Slam {
                time: t,
                drop: true,
                strength: 1.0,
            });
        }
        // A cut as deep as any in the last bars, but not a drop.
        if cut && t - self.last_hit >= f64::from(cfg.hit_gap_bars) * bar - 0.1 {
            let (w, from) = (self.hops(PRE_S), c + self.hops(0.55));
            let to = (c + bars(self, HIT_BARS))
                .min(self.history)
                .min(self.ring.len());
            let now = db(self.mean(c, c + w, |h| h.low));
            let mut sum: f64 = (from..from + w).map(|b| f64::from(self.at(b).low)).sum();
            let mut deepest = f64::INFINITY;
            for b in from + w..to {
                deepest = deepest.min(sum);
                sum += f64::from(self.at(b).low) - f64::from(self.at(b - w).low);
            }
            if deepest.is_finite() && now <= db((deepest / w as f64) as f32) + cfg.unusual_db {
                self.last_hit = t;
                return Some(Slam {
                    time: t,
                    drop: false,
                    strength: 0.6 + 0.3 * ((void - cfg.void_db) / cfg.void_db).clamp(0.0, 1.0),
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: f64 = 256.0 / 48_000.0;
    const BEAT: f64 = 60.0 / 174.0;
    const BAR: f64 = 4.0 * BEAT;

    /// Feed (low dB, top dB, centroid Hz) as functions of time; return the slams.
    fn run(bars: f64, f: impl Fn(f64) -> (f32, f32, f32)) -> Vec<Slam> {
        let mut d = DropDetector::new(&DropConfig::default(), HOP, 2048.0 / 48_000.0);
        (1..(bars * BAR / HOP) as usize)
            .filter_map(|i| {
                let t = i as f64 * HOP;
                let (low, top, hz) = f(t);
                let bands = [low, low, top, top, top, top, top];
                let s = d.update(t, &bands, hz, false, Some(BAR))?;
                assert!(t - s.time < 0.08, "reported {} s late", t - s.time);
                Some(s)
            })
            .collect()
    }

    /// A kick every beat, 6 dB over a held bass.
    fn groove(t: f64) -> f32 {
        if t % BEAT < 0.08 { -6.0 } else { -12.0 }
    }

    #[test]
    fn masked_low_end_cut_in_a_dense_mix_is_a_drop() {
        // The low end leaves for 3 beats before bar 32; the rest stays at full level and gets brighter.
        let at = 32.0 * BAR;
        let s = run(40.0, |t| {
            if (at - 3.0 * BEAT..at).contains(&t) {
                (-45.0, -8.0, 4000.0)
            } else {
                (groove(t), -8.0, 1500.0)
            }
        });
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(s[0].drop && (s[0].time - at).abs() < 0.03, "{s:?} vs {at}");
    }

    #[test]
    fn a_cut_without_a_build_is_only_a_hit() {
        let at = 32.0 * BAR;
        let s = run(40.0, |t| {
            let cut = (at - 2.0 * BEAT..at).contains(&t);
            (if cut { -35.0 } else { groove(t) }, -8.0, 1500.0)
        });
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(!s[0].drop, "{s:?}");
    }

    #[test]
    fn steady_groove_and_one_beat_gaps_do_not_fire() {
        assert!(run(60.0, |t| (groove(t), -8.0, 1500.0)).is_empty());
        // The bass rests on the last beat of every bar, the top opens up there.
        let s = run(60.0, |t| {
            if (t / BEAT) % 4.0 >= 3.0 {
                (-45.0, -8.0, 3000.0)
            } else {
                (groove(t), -8.0, 1500.0)
            }
        });
        assert!(s.is_empty(), "{s:?}");
    }

    #[test]
    fn long_thin_stretch_then_full_bass_is_a_drop_but_a_first_entrance_is_not() {
        let at = 40.0 * BAR;
        let s = run(48.0, |t| {
            let on = (8.0 * BAR..24.0 * BAR).contains(&t) || t >= at;
            (if on { groove(t) } else { -40.0 }, -10.0, 1500.0)
        });
        let d: Vec<f64> = s.iter().filter(|x| x.drop).map(|x| x.time).collect();
        assert_eq!(d.len(), 1, "{s:?}");
        assert!((d[0] - at).abs() < 0.03, "{d:?} vs {at}");
    }

    #[test]
    fn low_out_follows_the_cut() {
        let mut d = DropDetector::new(&DropConfig::default(), HOP, 2048.0 / 48_000.0);
        let mut seen = [false; 3];
        for i in 1..(24.0 * BAR / HOP) as usize {
            let t = i as f64 * HOP;
            let out = (16.0 * BAR..20.0 * BAR).contains(&t);
            let low = if out { -40.0 } else { groove(t) };
            d.update(
                t,
                &[low, low, -8.0, -8.0, -8.0, -8.0, -8.0],
                1500.0,
                false,
                Some(BAR),
            );
            for (k, b) in [15.0, 18.0, 22.0].into_iter().enumerate() {
                if (t - b * BAR).abs() < HOP {
                    seen[k] = d.low_out();
                }
            }
        }
        assert_eq!(seen, [false, true, false]);
    }
}
