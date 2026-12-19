//! Phase 8 accents: busyness, per-kind spawn rate limits and pattern-stable seeds.
//!
//! - **Busyness**: an exponentially smoothed hit rate (every percussive event and pattern hit), in hits
//!   per second, normalised by the beat period to hits per beat and mapped to 0..1 against
//!   `director.accents.busy_hits_per_beat`. Frame-rate independent: each hit adds `1/window`, the rate
//!   decays with `exp(-dt/window)`, so the steady state is the hit rate.
//! - **Rate limits**: a spotlight / split laser is only spawned when enough time has passed since the
//!   previous one of its kind (gaps in beats that shrink as the music gets busier, plus a hard per-second
//!   cap). Deterministic: decided from event times only.
//! - **Seeds**: pattern-driven spawns take their seed from the 16th-note slot of the bar they land on,
//!   so the same groove lights the same spots every bar; motifs take theirs from the motif id.

use osc_core::config::AccentConfig;
use osc_core::scene::BeatClock;

/// Number of motif ids tracked for per-motif gaps (`EventKind::Motif::id` is 0..16).
const MOTIFS: usize = 16;

/// Accent memory between frames.
#[derive(Debug, Clone)]
pub(crate) struct Accents {
    /// Smoothed hit rate. Hits per second.
    rate: f32,
    last_spot: f64,
    last_split: f64,
    last_beam: f64,
    last_anchor_beam: f64,
    last_motif: [f64; MOTIFS],
}

impl Default for Accents {
    fn default() -> Accents {
        Accents {
            rate: 0.0,
            last_spot: f64::NEG_INFINITY,
            last_split: f64::NEG_INFINITY,
            last_beam: f64::NEG_INFINITY,
            last_anchor_beam: f64::NEG_INFINITY,
            last_motif: [f64::NEG_INFINITY; MOTIFS],
        }
    }
}

impl Accents {
    /// Advance the hit-rate smoother by `dt` and add `hits` new hits. Returns busyness 0..1.
    pub fn update(&mut self, c: &AccentConfig, dt: f32, hits: usize, beat_period: f32) -> f32 {
        let w = c.busy_window_s.max(0.05);
        self.rate *= (-dt / w).exp();
        self.rate += hits as f32 / w;
        if !self.rate.is_finite() {
            self.rate = 0.0;
        }
        self.busyness(c, beat_period)
    }

    /// Current busyness 0..1 (hits per beat over `busy_hits_per_beat`, smoothstepped).
    pub fn busyness(&self, c: &AccentConfig, beat_period: f32) -> f32 {
        let per_beat = self.rate * beat_period.clamp(0.1, 2.0);
        let x = (per_beat / c.busy_hits_per_beat.max(1e-3)).clamp(0.0, 1.0);
        let b = x * x * (3.0 - 2.0 * x);
        if b.is_finite() { b } else { 0.0 }
    }

    /// May a spotlight appear at `at`? `gap` in seconds. Records it if so.
    pub fn take_spot(&mut self, at: f64, gap: f64) -> bool {
        take(&mut self.last_spot, at, gap)
    }

    /// May a split laser appear at `at`? Records it if so.
    pub fn take_split(&mut self, at: f64, gap: f64) -> bool {
        take(&mut self.last_split, at, gap)
    }

    /// May a spot beam appear at `at`? Records it if so.
    pub fn take_beam(&mut self, at: f64, gap: f64) -> bool {
        take(&mut self.last_beam, at, gap)
    }

    /// May the groove's anchor (a backbeat snare) fire its spot beam at `at`? Phase 10D: anchors have
    /// their own rate limit, so a stray strong hit just before can't take the backbeat's beam; they still
    /// count as the latest beam for everything else.
    pub fn take_anchor_beam(&mut self, at: f64, gap: f64) -> bool {
        if take(&mut self.last_anchor_beam, at, gap) {
            if at.is_finite() {
                self.last_beam = self.last_beam.max(at);
            }
            true
        } else {
            false
        }
    }

    /// May motif `id` fire a split laser at `at`? Per-motif gap `gap`, then the shared split-laser cap
    /// `cap_gap` (only the cap, so a motif isn't starved by hat split lasers).
    pub fn take_motif(&mut self, id: u8, at: f64, gap: f64, cap_gap: f64) -> bool {
        let i = id as usize % MOTIFS;
        if !ready(self.last_motif[i], at, gap) || !ready(self.last_split, at, cap_gap) {
            return false;
        }
        self.last_motif[i] = at;
        self.last_split = at;
        true
    }
}

fn ready(last: f64, at: f64, gap: f64) -> bool {
    // A small tolerance so a stream of hits exactly `gap` apart is not thinned by rounding.
    !at.is_finite() || !last.is_finite() || (at - last).abs() >= gap - 1e-3
}

fn take(last: &mut f64, at: f64, gap: f64) -> bool {
    if ready(*last, at, gap) {
        if at.is_finite() {
            *last = at;
        }
        true
    } else {
        false
    }
}

/// Gap in seconds for a kind whose gap is `idle`..`busy` beats, stretched by `stretch` (≥ 1) and floored
/// at `1 / max_per_s`.
pub(crate) fn gap_s(
    idle: f32,
    busy_gap: f32,
    busyness: f32,
    stretch: f32,
    beat_period: f32,
    max_per_s: f32,
) -> f64 {
    let beats = (idle + (busy_gap - idle) * busyness).max(0.0) * stretch.max(1.0);
    let floor = 1.0 / max_per_s.max(1e-3);
    (beats * beat_period.clamp(0.1, 2.0)).max(floor) as f64
}

/// The 16th-note slot (0..4·beats_per_bar) of the bar that stream time `at` falls on, from the frame's
/// beat clock at `time`. `None` when the beat clock is not locked (no reliable grid).
pub(crate) fn slot(at: f64, time: f64, beat: &BeatClock, beats_per_bar: u32) -> Option<u32> {
    if beat.lock < 0.5 || !at.is_finite() {
        return None;
    }
    let slots = 4 * beats_per_bar.max(1);
    let bar_len = beat.beat_period as f64 * beats_per_bar.max(1) as f64;
    let ph = (beat.bar_phase as f64 - (time - at) / bar_len).rem_euclid(1.0);
    if !ph.is_finite() {
        return None;
    }
    Some(((ph * slots as f64).round() as u32) % slots)
}

/// What a seed is for; keeps spotlights and split lasers on the same slot apart.
#[derive(Debug, Clone, Copy)]
pub(crate) enum SeedTag {
    Spot = 0x51,
    Split = 0x5a,
    Motif = 0x3c,
    Beam = 0xbe,
}

/// Seed from a tag, a stream / id and a slot: identical inputs give identical seeds.
pub(crate) fn pattern_seed(tag: SeedTag, stream: u32, slot: u32) -> u32 {
    let mut z =
        ((tag as u64) << 40) ^ ((stream as u64) << 20) ^ slot as u64 ^ 0xACCE_7500_0000_0000;
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as u32
}
