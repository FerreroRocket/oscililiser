//! Fixture motion physics: moving-head axes (a spring with speed and acceleration limits), galvo-smoothed
//! pattern parameters, and dimmers with a fast attack and a configurable release.

/// Limits and spring constants of one motor axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisParams {
    /// Natural angular frequency ω, rad/s.
    pub omega: f32,
    /// Damping ratio ζ (1 = critical; slightly below overshoots a touch).
    pub zeta: f32,
    /// Max speed, units/s.
    pub vmax: f32,
    /// Max acceleration, units/s².
    pub amax: f32,
}

/// One motor axis (pan or tilt): a damped spring towards its target, speed- and acceleration-limited.
/// Sub-stepped at 240 Hz so the result barely depends on the frame rate.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Axis {
    /// Position (radians).
    pub x: f32,
    /// Velocity (rad/s).
    pub v: f32,
}

impl Axis {
    /// At rest at `x`.
    pub fn at(x: f32) -> Axis {
        Axis { x, v: 0.0 }
    }

    /// Advance `dt` seconds towards `target`.
    pub fn step(&mut self, target: f32, p: &AxisParams, dt: f32) {
        if !self.x.is_finite() || !self.v.is_finite() {
            *self = Axis::at(if target.is_finite() { target } else { 0.0 });
        }
        if !target.is_finite() || dt.is_nan() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.25);
        let n = (dt * 240.0).ceil().clamp(1.0, 64.0) as usize;
        let h = dt / n as f32;
        let w2 = p.omega * p.omega;
        let c = 2.0 * p.zeta * p.omega;
        for _ in 0..n {
            let a = (w2 * (target - self.x) - c * self.v).clamp(-p.amax, p.amax);
            self.v = (self.v + a * h).clamp(-p.vmax, p.vmax);
            self.x += self.v * h;
        }
    }
}

/// A critically damped smoother (closed form): galvo bandwidth for laser pattern parameters.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Galvo {
    /// Value.
    pub x: f32,
    /// Velocity per second.
    pub v: f32,
}

impl Galvo {
    /// At rest at `x`.
    pub fn at(x: f32) -> Galvo {
        Galvo { x, v: 0.0 }
    }

    /// Advance `dt` seconds towards `target` with angular frequency `omega`.
    pub fn step(&mut self, target: f32, omega: f32, dt: f32) -> f32 {
        if !self.x.is_finite() || !self.v.is_finite() {
            *self = Galvo::at(if target.is_finite() { target } else { 0.0 });
        }
        if !target.is_finite() || dt.is_nan() || dt <= 0.0 || omega.is_nan() || omega <= 0.0 {
            return self.x;
        }
        let dt = dt.min(0.25);
        let y0 = self.x - target;
        let e = (-omega * dt).exp();
        let c = self.v + omega * y0;
        self.x = target + (y0 + c * dt) * e;
        self.v = (self.v - omega * c * dt) * e;
        self.x
    }
}

/// One dimmer step: rise towards `target` with time constant `attack_s`, fall with `release_s`.
pub fn dimmer(level: f32, target: f32, attack_s: f32, release_s: f32, dt: f32) -> f32 {
    let level = if level.is_finite() { level } else { 0.0 };
    if !target.is_finite() || dt.is_nan() || dt <= 0.0 {
        return level;
    }
    let tau = if target > level { attack_s } else { release_s };
    if tau <= 1e-5 {
        return target;
    }
    level + (target - level) * (1.0 - (-dt / tau).exp())
}

/// Exponential decay factor for `dt` with time constant `tau`.
pub fn decay(tau: f32, dt: f32) -> f32 {
    if tau <= 1e-5 {
        0.0
    } else {
        (-dt.max(0.0) / tau).exp()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head() -> AxisParams {
        AxisParams {
            omega: std::f32::consts::TAU * 1.4,
            zeta: 0.78,
            vmax: 4.5,
            amax: 40.0,
        }
    }

    #[test]
    fn axis_respects_speed_limit_and_overshoots_a_touch() {
        let p = head();
        let mut a = Axis::at(0.0);
        let dt = 1.0 / 60.0;
        let mut prev = a.x;
        let mut peak: f32 = 0.0;
        for _ in 0..240 {
            a.step(1.0, &p, dt);
            assert!(
                (a.x - prev).abs() <= p.vmax * dt + 1e-5,
                "jump {}",
                a.x - prev
            );
            peak = peak.max(a.x);
            prev = a.x;
        }
        assert!(peak > 1.0, "a slightly underdamped head overshoots");
        assert!(peak < 1.08, "overshoot {peak}");
        assert!((a.x - 1.0).abs() < 0.01, "settles: {}", a.x);
    }

    #[test]
    fn galvo_and_dimmer_converge() {
        let mut g = Galvo::at(0.0);
        for _ in 0..120 {
            g.step(2.0, 40.0, 1.0 / 60.0);
        }
        assert!((g.x - 2.0).abs() < 1e-3);
        let up = dimmer(0.0, 1.0, 0.006, 0.2, 1.0 / 60.0);
        assert!(up > 0.9);
        let down = dimmer(1.0, 0.0, 0.006, 0.2, 1.0 / 60.0);
        assert!(down > 0.9 && down < 1.0);
    }
}
