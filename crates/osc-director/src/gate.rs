//! Phase 10D density gate for accents (flares, spotlights, spot beams, split lasers).
//!
//! Dense music produces far more hits than accents can follow, and when every hit fires one the
//! picture reads as random. So, as the music gets busier:
//! - **Relative strength.** Each stream keeps its last `gate_history` hit strengths; an accent needs a
//!   strength above the running percentile `density × gate_percentile` of its stream: only the top hits fire.
//! - **Grid priority.** With a locked beat clock, a hit more than `grid_tol_ms` from a beat or an 8th
//!   needs the percentile `density × offgrid_percentile` (exceptionally strong). Scattered off-grid hits
//!   then drive only the subtle things (zigzag, laser flicks, beam jitter), not accents.
//! - **Cap.** At most `max_active_sparse` → `max_active_dense` accents may be on screen at once (each
//!   counts for `active_s`).
//! - **Anchors** (a kick on a beat, a snare on a backbeat) skip all three, so the groove's backbone
//!   stays reliable; their per-kind rate limits still apply.
//!
//! `density` = smoothstep of busyness over `gate_busy_min..1`: 0 for sparse music (Halcyon), which is
//! therefore not gated at all apart from the sparse cap. Deterministic: event times and strengths only.

use osc_core::config::AccentConfig;
use osc_core::scene::BeatClock;

/// Most strengths kept per stream.
const MAX_HISTORY: usize = 64;
/// Most accents remembered for the on-screen cap.
const MAX_ACTIVE: usize = 16;

#[derive(Debug, Clone)]
pub(crate) struct Gate {
    hist: [[f32; MAX_HISTORY]; 4],
    pos: [usize; 4],
    filled: [usize; 4],
    /// Start times of recent accents (for the on-screen cap); `NEG_INFINITY` = empty.
    active: [f64; MAX_ACTIVE],
    /// Groove-slot hit counts per stream and 16th slot of the bar, forgetting over `scatter_bars`.
    slot_rate: [[f32; 16]; 4],
    /// Smoothed share of recent real hits that land on slots *not* hit regularly. 0..1.
    pub scatter: f32,
    /// This frame's density 0..1.
    pub density: f32,
}

impl Default for Gate {
    fn default() -> Gate {
        Gate {
            hist: [[0.0; MAX_HISTORY]; 4],
            pos: [0; 4],
            filled: [0; 4],
            active: [f64::NEG_INFINITY; MAX_ACTIVE],
            slot_rate: [[0.0; 16]; 4],
            scatter: 0.0,
            density: 0.0,
        }
    }
}

/// How a hit sits on the beat grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Grid {
    /// No locked clock: the grid is unknown, so it isn't used.
    Unknown,
    /// Within `grid_tol_ms` of a beat or an 8th.
    On,
    Off,
}

impl Gate {
    /// Set this frame's density from busyness and scatter; forget slot rates over `dt` (bar length `bar_s`).
    pub fn frame(&mut self, c: &AccentConfig, busy: f32, dt: f32, bar_s: f32) {
        let k = (-dt / (c.scatter_bars.max(0.5) * bar_s.max(0.1))).exp();
        for r in self.slot_rate.iter_mut().flatten() {
            *r *= k;
        }
        let b = smoothstep(c.gate_busy_min, 1.0, busy);
        let s = smoothstep(c.scatter_min, c.scatter_max, self.scatter);
        let d = b * s;
        self.density = if d.is_finite() { d } else { 0.0 };
    }

    /// A real onset of `stream` on 16th `slot` of the bar (locked clock): update the scatter and the slot
    /// counts. A hit is scattered when it lands on a slot its stream hits less than half as often as
    /// its most-hit slot.
    pub fn groove_hit(&mut self, stream: usize, slot: u32) {
        let s = stream.min(3);
        let k = slot as usize % 16;
        // Regular = hit at least half as often as the stream's most-hit slot (relative, so a groove
        // that is still being learned, all slots growing together, is not called scattered).
        let rates = &self.slot_rate[s];
        let top = rates.iter().copied().fold(0.0f32, f32::max);
        let learned = rates.iter().sum::<f32>() >= 2.0;
        let irregular = if learned && rates[k] < 0.5 * top {
            1.0
        } else {
            0.0
        };
        self.scatter += 0.03 * (irregular - self.scatter);
        if !self.scatter.is_finite() {
            self.scatter = 0.0;
        }
        self.slot_rate[s][k] += 1.0;
    }

    /// Remember a hit of `stream` (0 kick, 1 snare, 2 hat, 3 other) for its running percentile.
    pub fn record(&mut self, c: &AccentConfig, stream: usize, strength: f32) {
        let s = stream.min(3);
        let n = c.gate_history.clamp(4, MAX_HISTORY);
        self.hist[s][self.pos[s] % n] = strength;
        self.pos[s] = (self.pos[s] + 1) % n;
        self.filled[s] = (self.filled[s] + 1).min(n);
    }

    /// Running `q` percentile of `stream`'s recent strengths (0 while there are too few).
    fn percentile(&self, stream: usize, q: f32) -> f32 {
        let s = stream.min(3);
        let n = self.filled[s];
        if n < 4 || q <= 0.0 {
            return 0.0;
        }
        let mut v = self.hist[s];
        let v = &mut v[..n];
        let k = ((n - 1) as f32 * q.clamp(0.0, 1.0)).round() as usize;
        *v.select_nth_unstable_by(k, f32::total_cmp).1
    }

    /// Accents on screen at `now`.
    fn on_screen(&self, c: &AccentConfig, now: f64) -> usize {
        let life = f64::from(c.active_s.max(0.0));
        self.active
            .iter()
            .filter(|&&a| a.is_finite() && now - a < life && a - now < life)
            .count()
    }

    /// Current cap on accents on screen.
    pub fn cap(&self, c: &AccentConfig) -> usize {
        let (s, d) = (c.max_active_sparse as f32, c.max_active_dense as f32);
        (s + (d - s) * self.density).round().max(1.0) as usize
    }

    /// May an accent of `stream` with `strength` at `at` (shown at frame time `now`) fire? `anchor`
    /// hits skip the gate and the cap. Doesn't record anything: call [`Gate::commit`] when it fires.
    pub fn allows(
        &self,
        c: &AccentConfig,
        stream: usize,
        strength: f32,
        grid: Grid,
        anchor: bool,
        now: f64,
    ) -> bool {
        if anchor {
            return true;
        }
        let mut q = self.density * c.gate_percentile;
        if grid == Grid::Off {
            q = q.max(self.density * c.offgrid_percentile);
        }
        if q > 0.0 && strength <= self.percentile(stream, q) {
            return false;
        }
        self.on_screen(c, now) < self.cap(c)
    }

    /// An accent fired at `at`.
    pub fn commit(&mut self, at: f64) {
        if let Some(slot) = self.active.iter_mut().min_by(|a, b| a.total_cmp(b)) {
            *slot = at;
        }
    }
}

/// Where stream time `at` sits on the frame's beat grid (beats and 8ths), within `tol_s`.
pub(crate) fn grid(at: f64, beat: &BeatClock, tol_s: f64) -> Grid {
    if beat.lock < 0.5 || beat.next_beat_at <= 0.0 || !at.is_finite() {
        return Grid::Unknown;
    }
    let p = f64::from(beat.beat_period.max(1e-3));
    let x = ((at - beat.next_beat_at) / p * 2.0).rem_euclid(1.0);
    if x.min(1.0 - x) * p / 2.0 <= tol_s {
        Grid::On
    } else {
        Grid::Off
    }
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo).max(1e-3)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
