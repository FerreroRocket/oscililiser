//! Closed-form animation: values that depend on times, not on the frame rate.

use std::f32::consts::TAU;

/// Easing of a [`Tween`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Ease {
    /// Smooth start and end.
    #[default]
    Smooth,
    /// Fast start (bursts).
    Out,
    /// Slow start, hard landing (stones flying home).
    In,
    /// A blast with weight: a hard start, then a long glide.
    Blast,
}

impl Ease {
    pub fn at(self, x: f32) -> f32 {
        match self {
            Ease::Smooth => x * x * (3.0 - 2.0 * x),
            Ease::Out => 1.0 - (1.0 - x) * (1.0 - x) * (1.0 - x),
            Ease::In => x * x * x,
            Ease::Blast => {
                let y = 1.0 - (x * 22.0).min(1.0);
                0.48 * (1.0 - y * y * y) + 0.52 * x * (2.0 - x)
            }
        }
    }
}

/// A value on its way from `from` to `to`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub start: f64,
    pub dur: f64,
    pub ease: Ease,
}

impl Tween {
    pub fn at(v: f32) -> Tween {
        Tween {
            from: v,
            to: v,
            ..Tween::default()
        }
    }

    pub fn value(&self, t: f64) -> f32 {
        if t < self.start {
            return self.from;
        }
        let x = if self.dur > 0.0 {
            ((t - self.start) / self.dur) as f32
        } else {
            1.0
        };
        if x >= 1.0 {
            self.to
        } else {
            self.from + (self.to - self.from) * self.ease.at(x)
        }
    }

    /// Head for `to` from wherever the value is at `start`.
    pub fn go(&mut self, to: f32, start: f64, dur: f64, ease: Ease) {
        *self = Tween {
            from: self.value(start),
            to,
            start,
            dur,
            ease,
        };
    }

    /// After a seek: carry on from the value at `then`, starting at `now`.
    pub fn rebase(&mut self, then: f64, now: f64) {
        self.from = self.value(then);
        self.start = now;
    }
}

/// A hit: quick attack, exponential decay.
#[derive(Debug, Clone, Copy, Default)]
pub struct Env {
    t0: f64,
    from: f32,
    peak: f32,
    attack: f32,
    tau: f32,
}

impl Env {
    pub fn value(&self, t: f64) -> f32 {
        let age = (t - self.t0) as f32;
        if self.peak <= 0.0 || age < 0.0 {
            return self.from;
        }
        if age < self.attack {
            return self.from + (self.peak - self.from) * (age / self.attack);
        }
        let v = self.peak * (-(age - self.attack) / self.tau.max(1e-3)).exp();
        if v < 1e-3 { 0.0 } else { v }
    }

    pub fn hit(&mut self, t: f64, strength: f32, attack: f32, tau: f32) {
        let from = self.value(t);
        *self = Env {
            t0: t,
            from,
            peak: strength.max(from),
            attack,
            tau,
        };
    }
}

/// Move `x` towards `target` with time constant `tau` (exact, so frame-rate independent).
pub fn approach(x: &mut f32, target: f32, tau: f32, dt: f32) -> f32 {
    *x = target + (*x - target) * (-dt / tau.max(1e-3)).exp();
    if (*x - target).abs() < 2e-3 {
        *x = target;
    }
    *x
}

/// 0..1 from a counter and a salt.
pub fn hash(n: u32, salt: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// Index drawn by weight. All weights 0 gives 0.
pub fn pick(weights: &[f32], r: f32) -> usize {
    let total: f32 = weights.iter().sum();
    let mut left = r * total;
    let mut last = 0;
    for (i, &w) in weights.iter().enumerate() {
        if w > 0.0 {
            last = i;
            left -= w;
            if left <= 0.0 {
                return i;
            }
        }
    }
    last
}

pub fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|x| x * k)
}

/// Smooth 0..1 wave of period 1.
pub fn wave(x: f32) -> f32 {
    0.5 + 0.5 * (x * TAU).sin()
}

/// Finite and inside `lo..=hi`; anything else becomes `lo` (NaN) or the nearest bound.
pub fn clean(x: f32, lo: f32, hi: f32) -> f32 {
    if x.is_nan() { lo } else { x.clamp(lo, hi) }
}
