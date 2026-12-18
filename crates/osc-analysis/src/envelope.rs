//! Fast/slow/delta envelope follower (PLAN §2.1).

use osc_core::Envelope;
use osc_core::config::EnvelopeConfig;

/// One-pole envelope follower producing an [`Envelope`] per update.
///
/// `fast` uses separate attack/release time constants, `slow` a single one;
/// `delta = fast − slow`. Updated once per hop, so the coefficients are derived from the hop duration.
#[derive(Debug, Clone)]
pub struct EnvelopeFollower {
    fast_attack: f32,
    fast_release: f32,
    slow: f32,
    env: Envelope,
}

/// Per-update smoothing coefficient for time constant `tau_s` at update interval `dt_s`.
fn coef(tau_s: f32, dt_s: f32) -> f32 {
    if tau_s <= 0.0 {
        1.0
    } else {
        1.0 - (-dt_s / tau_s).exp()
    }
}

impl EnvelopeFollower {
    /// `dt_s` is the time between updates (one hop). Seconds.
    pub fn new(cfg: &EnvelopeConfig, dt_s: f32) -> EnvelopeFollower {
        EnvelopeFollower {
            fast_attack: coef(cfg.fast_attack_ms / 1000.0, dt_s),
            fast_release: coef(cfg.fast_release_ms / 1000.0, dt_s),
            slow: coef(cfg.slow_ms / 1000.0, dt_s),
            env: Envelope::default(),
        }
    }

    /// Feed the next value and return the updated envelope.
    pub fn update(&mut self, value: f32) -> Envelope {
        let e = &mut self.env;
        let k = if value > e.fast {
            self.fast_attack
        } else {
            self.fast_release
        };
        e.value = value;
        e.fast += k * (value - e.fast);
        e.slow += self.slow * (value - e.slow);
        e.delta = e.fast - e.slow;
        *e
    }

    /// The current envelope.
    pub fn get(&self) -> Envelope {
        self.env
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn follower() -> EnvelopeFollower {
        let cfg = EnvelopeConfig {
            fast_attack_ms: 5.0,
            fast_release_ms: 60.0,
            slow_ms: 1000.0,
        };
        EnvelopeFollower::new(&cfg, 256.0 / 48_000.0)
    }

    #[test]
    fn step_response_matches_time_constants() {
        let mut f = follower();
        let hop: f32 = 256.0 / 48_000.0;
        // After ~one slow time constant of a unit step, slow ≈ 1 − 1/e.
        let n = (1.0 / hop).round() as usize;
        let mut e = Envelope::default();
        for _ in 0..n {
            e = f.update(1.0);
        }
        assert!((e.slow - (1.0 - (-1.0f32).exp())).abs() < 0.01, "{e:?}");
        assert!(e.fast > 0.999);
        assert!((e.delta - (e.fast - e.slow)).abs() < 1e-6);
        // Release: fast falls with the 60 ms constant, so after 60 ms it is near 1/e.
        let m = (0.060 / hop).round() as usize;
        for _ in 0..m {
            e = f.update(0.0);
        }
        assert!((e.fast - (-1.0f32).exp()).abs() < 0.05, "{e:?}");
        assert!(e.delta < 0.0);
    }
}
