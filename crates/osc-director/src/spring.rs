//! Critically damped springs (PLAN §2.4): per-parameter smoothing with its own stiffness.
//!
//! Integrated exactly (closed form), so the result does not depend on the frame rate beyond
//! the sampling of the target.

/// One critically damped spring: position and velocity.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spring {
    /// Current value.
    pub x: f32,
    /// Current velocity, units per second.
    pub v: f32,
}

impl Spring {
    /// A spring at rest at `x`.
    pub fn at(x: f32) -> Spring {
        Spring { x, v: 0.0 }
    }

    /// Advance by `dt` seconds towards `target` with angular frequency `omega` (1/s).
    /// `omega ≤ 0` snaps to the target.
    pub fn step(&mut self, target: f32, omega: f32, dt: f32) -> f32 {
        if !target.is_finite() {
            return self.x;
        }
        if omega <= 0.0 || !self.x.is_finite() || !self.v.is_finite() {
            *self = Spring::at(target);
            return self.x;
        }
        let dt = dt.clamp(0.0, 0.25);
        let y0 = self.x - target;
        let e = (-omega * dt).exp();
        let c = self.v + omega * y0;
        self.x = target + (y0 + c * dt) * e;
        self.v = (self.v - omega * c * dt) * e;
        self.x
    }
}

/// A bank of springs addressed in a fixed order each frame, so call sites stay readable:
/// `let mut b = bank.frame(dt); let a = b.go(target_a, w); let c = b.go(target_c, w);`.
/// Springs are created at their first target, so nothing glides in from zero at start-up.
#[derive(Debug, Clone, Default)]
pub struct SpringBank {
    springs: Vec<Spring>,
}

/// One frame's cursor over a [`SpringBank`].
pub struct BankFrame<'a> {
    springs: &'a mut Vec<Spring>,
    next: usize,
    dt: f32,
}

impl SpringBank {
    /// Start a frame.
    pub fn frame(&mut self, dt: f32) -> BankFrame<'_> {
        BankFrame {
            springs: &mut self.springs,
            next: 0,
            dt,
        }
    }

    /// Forget all state (springs re-initialise at their next target).
    pub fn reset(&mut self) {
        self.springs.clear();
    }
}

impl BankFrame<'_> {
    /// Step the next spring towards `target` with stiffness `omega` and return its value.
    pub fn go(&mut self, target: f32, omega: f32) -> f32 {
        let i = self.next;
        self.next += 1;
        if i == self.springs.len() {
            self.springs.push(Spring::at(target));
        }
        self.springs[i].step(target, omega, self.dt)
    }

    /// Like [`BankFrame::go`], but a rise is instant (the spring jumps to a higher target and stops)
    /// and only the release is smoothed: for hit-driven quantities whose peak must land on the hit.
    /// `instant = false` is plain [`BankFrame::go`].
    pub fn hit(&mut self, target: f32, omega: f32, instant: bool) -> f32 {
        let i = self.next;
        if instant && i < self.springs.len() && target.is_finite() && target >= self.springs[i].x {
            self.next += 1;
            self.springs[i] = Spring::at(target);
            return target;
        }
        self.go(target, omega)
    }

    /// [`BankFrame::go`] for an RGB triple.
    pub fn go3(&mut self, target: [f32; 3], omega: f32) -> [f32; 3] {
        [
            self.go(target[0], omega),
            self.go(target[1], omega),
            self.go(target[2], omega),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converges_without_overshoot() {
        let mut s = Spring::at(0.0);
        let mut max: f32 = 0.0;
        for _ in 0..600 {
            max = max.max(s.step(1.0, 20.0, 1.0 / 120.0));
        }
        assert!((s.x - 1.0).abs() < 1e-4);
        assert!(
            max <= 1.0 + 1e-5,
            "critically damped spring overshot: {max}"
        );
    }

    #[test]
    fn frame_rate_independent() {
        let run = |fps: f32| {
            let mut s = Spring::at(0.0);
            let n = (fps * 0.2) as usize;
            for _ in 0..n {
                s.step(1.0, 15.0, 1.0 / fps);
            }
            s.x
        };
        assert!((run(60.0) - run(240.0)).abs() < 1e-4);
    }

    #[test]
    fn hit_rises_at_once_and_springs_back() {
        let mut bank = SpringBank::default();
        bank.frame(0.01).hit(0.0, 20.0, true);
        assert_eq!(bank.frame(0.01).hit(1.0, 20.0, true), 1.0, "instant rise");
        let down = bank.frame(0.01).hit(0.0, 20.0, true);
        assert!(down > 0.9 && down < 1.0, "smoothed release: {down}");
        // Without `instant` the rise is smoothed.
        let mut b2 = SpringBank::default();
        b2.frame(0.01).hit(0.0, 20.0, false);
        assert!(b2.frame(0.01).hit(1.0, 20.0, false) < 0.1);
    }

    #[test]
    fn non_finite_inputs_are_contained() {
        let mut s = Spring::at(0.5);
        s.step(f32::NAN, 10.0, 0.01);
        assert_eq!(s.x, 0.5);
        s.v = f32::INFINITY;
        s.step(0.2, 10.0, 0.01);
        assert_eq!(s.x, 0.2);
    }
}
