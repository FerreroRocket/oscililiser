//! Adaptive running-percentile normalisation (CLAUDE.md rule 4, PLAN §2.2).
//!
//! Each feature keeps a history of its raw values over `window_s`. Every `update_every_hops` hops the low
//! and high percentiles are recomputed (`select_nth_unstable`, O(n), no allocation), and every value is
//! mapped linearly from `[lo, hi]` to `[0, 1]` and clamped. A minimum range stops steady signals from being
//! stretched until noise fills the whole 0..1 range. How that minimum range is placed depends on the
//! feature's [`Scale`].

/// How a feature's range is anchored when it is narrower than the minimum range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Scale {
    /// Levels (dB) and log-frequencies: the top is anchored at the high percentile, so a steady
    /// signal reads near 1 ("present at its usual level"). Values below `floor` (absolute: digital
    /// silence) or more than `span` below the learned top (relative: "empty" whatever the mastering level)
    /// map to 0 and are not learned.
    Top { floor: f32, span: f32 },
    /// Ratios with a meaningful zero (flatness, width, flux): `lo` never exceeds 0, so 0 always maps to 0.
    Zero,
}

/// One feature's normaliser.
#[derive(Debug, Clone)]
pub(crate) struct Normaliser {
    history: Vec<f32>,
    pos: usize,
    filled: usize,
    scratch: Vec<f32>,
    low_p: f32,
    high_p: f32,
    min_range: f32,
    scale: Scale,
    update_every: usize,
    since_update: usize,
    lo: f32,
    hi: f32,
    /// True until the first percentile computation.
    fresh: bool,
    /// Extra floor set from outside each hop (e.g. relative to the loudest band). −∞ = none.
    floor_extra: f32,
}

impl Normaliser {
    /// `capacity` is the window length in hops.
    pub(crate) fn new(
        capacity: usize,
        low_p: f32,
        high_p: f32,
        min_range: f32,
        scale: Scale,
        update_every: usize,
    ) -> Normaliser {
        let capacity = capacity.max(1);
        Normaliser {
            history: vec![0.0; capacity],
            pos: 0,
            filled: 0,
            scratch: vec![0.0; capacity],
            low_p,
            high_p,
            min_range,
            scale,
            update_every: update_every.max(1),
            since_update: 0,
            lo: 0.0,
            hi: 1.0,
            fresh: true,
            floor_extra: f32::NEG_INFINITY,
        }
    }

    /// Learn `raw` (unless `learn` is false, e.g. during silence) and return it normalised to 0..1.
    pub(crate) fn process(&mut self, raw: f32, learn: bool) -> f32 {
        let below_floor = match self.scale {
            Scale::Top { floor, span } => {
                raw < floor || raw < self.floor_extra || (!self.fresh && raw < self.hi - span)
            }
            Scale::Zero => false,
        };
        if learn && !below_floor && raw.is_finite() {
            self.history[self.pos] = raw;
            self.pos = (self.pos + 1) % self.history.len();
            self.filled = (self.filled + 1).min(self.history.len());
            self.since_update += 1;
            // Recompute often while the history is short, so the first seconds adapt quickly.
            if self.fresh || self.since_update >= self.update_every.min(self.filled) {
                self.recompute();
            }
        }
        if below_floor || self.fresh {
            return 0.0;
        }
        self.map(raw)
    }

    /// Forget the history (a new song): the next value learned starts afresh, as in a new normaliser.
    pub(crate) fn reset(&mut self) {
        self.pos = 0;
        self.filled = 0;
        self.since_update = 0;
        self.lo = 0.0;
        self.hi = 1.0;
        self.fresh = true;
    }

    /// The current mapping, without learning.
    pub(crate) fn map(&self, raw: f32) -> f32 {
        if !raw.is_finite() {
            return 0.0;
        }
        ((raw - self.lo) / (self.hi - self.lo)).clamp(0.0, 1.0)
    }

    /// Set an additional floor for `Top` features (values below it map to 0 and are not learned).
    pub(crate) fn set_floor_extra(&mut self, floor: f32) {
        self.floor_extra = floor;
    }

    /// True once a percentile has been computed (before that, `hi` is a placeholder).
    pub(crate) fn learned(&self) -> bool {
        !self.fresh
    }

    /// The raw value that currently maps to 1.
    pub(crate) fn hi(&self) -> f32 {
        self.hi
    }

    /// Current `(lo, hi)` in raw units.
    #[cfg(test)]
    pub(crate) fn range(&self) -> (f32, f32) {
        (self.lo, self.hi)
    }

    fn percentile(&mut self, p: f32) -> f32 {
        let n = self.filled;
        let k = ((p * (n - 1) as f32).round() as usize).min(n - 1);
        *self.scratch[..n]
            .select_nth_unstable_by(k, f32::total_cmp)
            .1
    }

    fn recompute(&mut self) {
        self.since_update = 0;
        self.fresh = false;
        let n = self.filled;
        self.scratch[..n].copy_from_slice(&self.history[..n]);
        let p_lo = self.percentile(self.low_p);
        let p_hi = self.percentile(self.high_p);
        (self.lo, self.hi) = match self.scale {
            Scale::Top { .. } => {
                let hi = p_hi;
                (p_lo.min(hi - self.min_range), hi)
            }
            Scale::Zero => {
                let lo = p_lo.min(0.0);
                (lo, p_hi.max(lo + self.min_range))
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_percentiles_to_unit_range() {
        let mut n = Normaliser::new(
            1000,
            0.05,
            0.95,
            1.0,
            Scale::Top {
                floor: -100.0,
                span: f32::INFINITY,
            },
            1,
        );
        for i in 0..1000 {
            n.process(i as f32 / 10.0, true); // 0..100
        }
        let (lo, hi) = n.range();
        assert!(
            (lo - 5.0).abs() < 0.2 && (hi - 95.0).abs() < 0.2,
            "{lo} {hi}"
        );
        assert!((n.map(50.0) - 0.5).abs() < 0.01);
        assert_eq!(n.map(200.0), 1.0);
    }

    #[test]
    fn steady_level_reads_high_and_is_not_stretched() {
        let mut n = Normaliser::new(
            100,
            0.05,
            0.95,
            12.0,
            Scale::Top {
                floor: -80.0,
                span: f32::INFINITY,
            },
            4,
        );
        let mut v = 0.0;
        for i in 0..200 {
            v = n.process(-20.0 + 0.1 * (i % 3) as f32, true);
        }
        assert!(v > 0.98, "{v}");
        // A 6 dB dip reads as half the minimum range down.
        assert!((n.map(-26.0) - 0.5).abs() < 0.02);
    }

    #[test]
    fn below_floor_is_zero_and_not_learned() {
        let mut n = Normaliser::new(
            100,
            0.05,
            0.95,
            12.0,
            Scale::Top {
                floor: -80.0,
                span: f32::INFINITY,
            },
            1,
        );
        for _ in 0..50 {
            n.process(-10.0, true);
        }
        let before = n.range();
        assert_eq!(n.process(-120.0, true), 0.0);
        assert_eq!(n.range(), before);
    }

    #[test]
    fn zero_scale_keeps_zero() {
        let mut n = Normaliser::new(100, 0.05, 0.95, 0.25, Scale::Zero, 1);
        for _ in 0..100 {
            n.process(0.0, true);
        }
        assert_eq!(n.map(0.0), 0.0);
        assert!((n.map(0.125) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn gain_invariant_in_db() {
        // The same signal 20 dB quieter maps to the same normalised values.
        let make = |offset: f32| {
            let mut n = Normaliser::new(
                500,
                0.05,
                0.95,
                12.0,
                Scale::Top {
                    floor: -80.0,
                    span: f32::INFINITY,
                },
                8,
            );
            (0..500)
                .map(|i| n.process(-30.0 + 20.0 * ((i as f32) * 0.05).sin() + offset, true))
                .collect::<Vec<_>>()
        };
        let (a, b) = (make(0.0), make(-20.0));
        for (x, y) in a.iter().zip(&b).skip(50) {
            assert!((x - y).abs() < 1e-4);
        }
    }
}
