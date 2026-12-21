//! Fixture motion physics: eased point-to-point moves ([`Glide`], Phase 14F: what heads and laser beams use),
//! a damped spring axis with speed and acceleration limits ([`Axis`], never underdamped), galvo-smoothed
//! pattern parameters, and dimmers with a fast attack and a configurable release.

/// An eased point-to-point move: a cubic Hermite from the position and velocity at the moment it starts to
/// rest at the target, in `dur` seconds. The start velocity is clamped so the move is monotone: it never
/// overshoots and never oscillates. With no start velocity it is a smoothstep (ease in, ease out); its
/// peak speed is 1.5 × distance / duration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    from: f32,
    to: f32,
    m0: f32,
    t: f32,
    dur: f32,
}

impl Default for Glide {
    fn default() -> Self {
        Glide::at(0.0)
    }
}

impl Glide {
    /// At rest at `x`.
    pub fn at(x: f32) -> Glide {
        Glide {
            from: x,
            to: x,
            m0: 0.0,
            t: 1.0,
            dur: 1.0,
        }
    }

    /// Where the move is heading.
    pub fn target(&self) -> f32 {
        self.to
    }

    /// Still moving?
    pub fn moving(&self) -> bool {
        self.t < self.dur
    }

    fn s(&self) -> f32 {
        (self.t / self.dur).clamp(0.0, 1.0)
    }

    /// Position now.
    pub fn value(&self) -> f32 {
        let s = self.s();
        let (s2, s3) = (s * s, s * s * s);
        (2.0 * s3 - 3.0 * s2 + 1.0) * self.from
            + (s3 - 2.0 * s2 + s) * self.m0
            + (3.0 * s2 - 2.0 * s3) * self.to
    }

    /// Velocity now (units per second).
    pub fn velocity(&self) -> f32 {
        if !self.moving() {
            return 0.0;
        }
        let s = self.s();
        let s2 = s * s;
        ((6.0 * s2 - 6.0 * s) * self.from
            + (3.0 * s2 - 4.0 * s + 1.0) * self.m0
            + (6.0 * s - 6.0 * s2) * self.to)
            / self.dur
    }

    /// Start a move to `to` lasting `dur` seconds, from wherever it is now (keeping its velocity when that
    /// points the right way). A target within `eps` of the current one is ignored.
    pub fn go(&mut self, to: f32, dur: f32, eps: f32) {
        if !to.is_finite() || (to - self.to).abs() <= eps {
            return;
        }
        let (x, v) = (self.value(), self.velocity());
        if !x.is_finite() || !v.is_finite() {
            *self = Glide::at(to);
            return;
        }
        let dur = if dur.is_finite() { dur.max(1e-3) } else { 0.1 };
        let d = to - x;
        // Monotone (no overshoot) for m0 / d in 0..=3.
        let m0 = if d.abs() < 1e-6 {
            0.0
        } else {
            (v * dur / d).clamp(0.0, 3.0) * d
        };
        *self = Glide {
            from: x,
            to,
            m0,
            t: 0.0,
            dur,
        };
    }

    /// Phase 14G: start a fresh eased move to `to` lasting `dur` seconds from wherever it is now, from rest
    /// (no velocity carried over from an interrupted move): a smoothstep, ease in and ease out.
    pub fn ease(&mut self, to: f32, dur: f32) {
        if !to.is_finite() {
            return;
        }
        let x = self.value();
        if !x.is_finite() {
            *self = Glide::at(to);
            return;
        }
        let dur = if dur.is_finite() { dur.max(1e-3) } else { 0.1 };
        *self = Glide {
            from: x,
            to,
            m0: 0.0,
            t: 0.0,
            dur,
        };
    }

    /// Jump to `x` and stop.
    pub fn snap(&mut self, x: f32) {
        *self = Glide::at(x);
    }

    /// Advance `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            self.t = (self.t + dt).min(self.dur);
        }
    }
}

/// Limits and spring constants of one motor axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisParams {
    /// Natural angular frequency ω, rad/s.
    pub omega: f32,
    /// Damping ratio ζ (1 = critical). Phase 14F: [`Axis::step`] never runs underdamped (ζ < 1 is
    /// treated as 1), so it never oscillates.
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
        let c = 2.0 * p.zeta.max(1.0) * p.omega;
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
    fn axis_respects_speed_limit_and_does_not_overshoot() {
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
        assert!(peak < 1.0 + 1e-3, "overshoot {peak}");
        assert!((a.x - 1.0).abs() < 0.01, "settles: {}", a.x);
    }

    #[test]
    fn glide_is_monotone_eased_and_keeps_velocity() {
        let mut g = Glide::at(0.0);
        g.go(1.0, 0.2, 1e-4);
        let dt = 1.0 / 240.0;
        let mut prev = 0.0;
        let mut vmax: f32 = 0.0;
        for _ in 0..60 {
            g.step(dt);
            let x = g.value();
            assert!(x >= prev - 1e-6 && x <= 1.0 + 1e-6, "{x}");
            vmax = vmax.max((x - prev) / dt);
            prev = x;
        }
        assert!((g.value() - 1.0).abs() < 1e-6 && !g.moving());
        assert!((vmax - 7.5).abs() < 0.2, "peak speed 1.5·d/dur: {vmax}");
        // Retarget mid-move: continuous position, no reversal past the new target.
        let mut g = Glide::at(0.0);
        g.go(1.0, 0.2, 1e-4);
        for _ in 0..24 {
            g.step(dt);
        }
        let (x, v) = (g.value(), g.velocity());
        g.go(0.5, 0.2, 1e-4);
        assert!((g.value() - x).abs() < 1e-6);
        assert!(v > 0.0);
        let mut peak: f32 = 0.0;
        for _ in 0..60 {
            g.step(dt);
            peak = peak.max(g.value());
        }
        assert!(peak <= x.max(0.5) + 1e-4, "{peak} {x}");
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
