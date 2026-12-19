//! Confidence-gated beat clock (PLAN §2.4): extrapolates the analyser's beat clock to the frame time.

use osc_core::MusicState;
use osc_core::scene::BeatClock;

/// Smoothstep from `a` to `b`.
pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    if b <= a {
        return if x >= a { 1.0 } else { 0.0 };
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Seconds per beat used when the tempo is unknown (keeps `beat_period` finite and > 0).
pub const FALLBACK_PERIOD: f32 = 0.5;

/// Build the beat clock for stream time `t` from the latest analyser state.
///
/// `min_conf`: `tempo_conf` below which beat-locked behaviour is off (`lock` fades in over
/// the next 0.25 of confidence). `beats_per_bar` ≥ 1.
pub fn clock(state: &MusicState, t: f64, min_conf: f32, beats_per_bar: u32) -> BeatClock {
    let known = state.tempo_bpm.is_finite() && state.tempo_bpm > 1.0;
    let period = if known {
        60.0 / state.tempo_bpm
    } else {
        FALLBACK_PERIOD
    };
    let lock = if state.silent || !known {
        0.0
    } else {
        smoothstep(min_conf, min_conf + 0.25, state.tempo_conf)
    };
    let bar_beats = beats_per_bar.max(1) as f64;
    let p = period as f64;
    let ahead = t - state.time; // how far the frame is past the state (≥ 0 normally)

    if known && state.next_beat_at > 0.0 && state.next_beat_at.is_finite() {
        // Beats lie on next_beat_at + k·period.
        let k = ((t - state.next_beat_at) / p).ceil().max(0.0);
        let next_beat_at = state.next_beat_at + k * p;
        let beat_phase = (((t - state.next_beat_at) / p).rem_euclid(1.0)) as f32;
        let bar_phase = (state.bar_phase as f64 + ahead / (p * bar_beats)).rem_euclid(1.0) as f32;
        BeatClock {
            beat_phase,
            bar_phase,
            beat_period: period,
            next_beat_at,
            lock,
        }
    } else {
        let beat_phase = (state.beat_phase as f64 + ahead / p).rem_euclid(1.0) as f32;
        let bar_phase = (state.bar_phase as f64 + ahead / (p * bar_beats)).rem_euclid(1.0) as f32;
        BeatClock {
            beat_phase,
            bar_phase,
            beat_period: period,
            next_beat_at: 0.0,
            lock: if state.next_beat_at > 0.0 { lock } else { 0.0 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrapolates_to_frame_time() {
        let s = MusicState {
            time: 10.0,
            tempo_bpm: 120.0,
            tempo_conf: 1.0,
            next_beat_at: 10.25,
            bar_phase: 0.5,
            ..Default::default()
        };
        let c = clock(&s, 10.25, 0.4, 4);
        assert!(c.beat_phase.abs() < 1e-5 || (c.beat_phase - 1.0).abs() < 1e-5);
        assert!((c.next_beat_at - 10.25).abs() < 1e-9);
        let c = clock(&s, 10.5, 0.4, 4);
        assert!((c.next_beat_at - 10.75).abs() < 1e-9);
        assert!((c.beat_phase - 0.5).abs() < 1e-5);
        assert!((c.bar_phase - (0.5 + 0.5 / 2.0)).abs() < 1e-5);
        assert!((c.lock - 1.0).abs() < 1e-6);
    }

    #[test]
    fn unknown_tempo_is_unlocked_and_finite() {
        let c = clock(&MusicState::default(), 3.0, 0.4, 4);
        assert_eq!(c.lock, 0.0);
        assert!(c.beat_period > 0.0 && c.beat_period.is_finite());
        assert_eq!(c.next_beat_at, 0.0);
    }

    #[test]
    fn low_confidence_gates_lock() {
        let mut s = MusicState {
            tempo_bpm: 174.0,
            next_beat_at: 1.0,
            tempo_conf: 0.3,
            ..Default::default()
        };
        assert_eq!(clock(&s, 0.9, 0.4, 4).lock, 0.0);
        s.tempo_conf = 0.9;
        assert_eq!(clock(&s, 0.9, 0.4, 4).lock, 1.0);
        s.silent = true;
        assert_eq!(clock(&s, 0.9, 0.4, 4).lock, 0.0);
    }
}
