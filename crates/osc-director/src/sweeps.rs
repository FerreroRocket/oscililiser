//! Phase 9: sound-driven sweeps.
//!
//! The sweeping beams are OFF unless a sweeping *sound* plays (a riser, dive, whip, scratch, "peow" —
//! `EventKind::SweepStart` .. `EventKind::SweepEnd`). On a start they snap on (no spring) with a brightness,
//! beam count, swing speed and spread taken from the event's strength, and a swing direction from
//! `rising` (speed > 0 = up / outward, < 0 = down / inward). While the sound holds they build a little;
//! on its end they snap off. Safety nets: an end that comes sooner than `sweep_min_on_s` after the switch-on
//! waits until then (the shortest flash), and a start without an end switches off after `sweep_max_s`.
//! A new start during an active sweep retriggers it (the direction may flip).
//!
//! Deterministic: decided from event times and the frame time only.

use osc_core::config::AccentConfig;
use osc_core::scene::Sweeps;

/// Sweep memory between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct SweepState {
    /// The active sweep, if any.
    active: Option<Active>,
}

#[derive(Debug, Clone, Copy)]
struct Active {
    /// Stream time the sound started (≤ the frame it was switched on in).
    start: f64,
    /// Frame time it was switched on.
    on_at: f64,
    /// Event strength 0..1.
    strength: f32,
    rising: bool,
    /// Pending switch-off time (an end arrived before the shortest flash was over).
    off_at: Option<f64>,
}

impl SweepState {
    /// A `SweepStart` at stream time `at` (may be up to ~0.1 s in the past), seen in the frame at `time`.
    pub fn start(&mut self, at: f64, time: f64, strength: f32, rising: bool) {
        // Late starts switch on now; their age (for the build) counts from the real start, but never
        // from further back than one second (a stale or nonsense time).
        let start = if at.is_finite() {
            at.clamp(time - 1.0, time)
        } else {
            time
        };
        let strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.active = Some(Active {
            start,
            on_at: time,
            strength,
            rising,
            off_at: None,
        });
    }

    /// A `SweepEnd` seen in the frame at `time`: off now, or once the shortest flash is over.
    pub fn end(&mut self, c: &AccentConfig, time: f64) {
        if let Some(a) = &mut self.active {
            let earliest = a.on_at + c.sweep_min_on_s.max(0.0) as f64;
            if time >= earliest {
                self.active = None;
            } else {
                a.off_at = Some(earliest);
            }
        }
    }

    /// Forget the active sweep (silence).
    pub fn stop(&mut self) {
        self.active = None;
    }

    /// This frame's sweep parameters. `calm` is the calm mood weight 0..1. Off = `Sweeps::default()`.
    pub fn frame(&mut self, c: &AccentConfig, time: f64, calm: f32) -> Sweeps {
        let Some(a) = self.active else {
            return Sweeps::default();
        };
        let age = (time - a.start).max(0.0);
        let expired = age > c.sweep_max_s.max(1e-3) as f64;
        let ended = a.off_at.is_some_and(|t| time >= t);
        if expired || ended {
            self.active = None;
            return Sweeps::default();
        }
        let s = a.strength;
        let lerp = |lo: f32, hi: f32| lo + (hi - lo) * s;
        let build =
            1.0 + c.sweep_build.max(0.0) * (age as f32 / c.sweep_build_s.max(1e-3)).min(1.0);
        let calm_gain = 1.0 - (1.0 - c.sweep_calm_gain.clamp(0.0, 1.0)) * calm.clamp(0.0, 1.0);
        let intensity = (lerp(c.sweep_intensity_min, c.sweep_intensity_max) * build * calm_gain)
            .clamp(0.0, 1.0);
        let sign = if a.rising { 1.0 } else { -1.0 };
        Sweeps {
            // Never exactly 0 while on: 0 means off.
            intensity: intensity.max(0.01),
            count: lerp(c.sweep_count_min, c.sweep_count_max)
                .round()
                .clamp(1.0, 8.0),
            speed: sign * lerp(c.sweep_speed_min, c.sweep_speed_max).max(1e-3) * build,
            spread: lerp(c.sweep_spread_min, c.sweep_spread_max).clamp(0.0, std::f32::consts::PI),
        }
    }
}
