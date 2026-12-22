//! Small vector maths for the builder.

use std::ops::{Add, Mul, Neg, Sub};

/// A 3-vector.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct V(pub f32, pub f32, pub f32);

/// Shorthand.
pub const fn v(x: f32, y: f32, z: f32) -> V {
    V(x, y, z)
}
/// Up.
pub const Y: V = V(0.0, 1.0, 0.0);

impl Add for V {
    type Output = V;
    fn add(self, o: V) -> V {
        V(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}
impl Sub for V {
    type Output = V;
    fn sub(self, o: V) -> V {
        V(self.0 - o.0, self.1 - o.1, self.2 - o.2)
    }
}
impl Neg for V {
    type Output = V;
    fn neg(self) -> V {
        V(-self.0, -self.1, -self.2)
    }
}
impl Mul<f32> for V {
    type Output = V;
    fn mul(self, s: f32) -> V {
        V(self.0 * s, self.1 * s, self.2 * s)
    }
}

impl V {
    pub fn dot(self, o: V) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    pub fn cross(self, o: V) -> V {
        V(
            self.1 * o.2 - self.2 * o.1,
            self.2 * o.0 - self.0 * o.2,
            self.0 * o.1 - self.1 * o.0,
        )
    }
    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    /// Unit vector (up when it has no direction).
    pub fn unit(self) -> V {
        let l = self.len();
        if l > 1e-9 { self * (1.0 / l) } else { Y }
    }
    pub fn lerp(self, o: V, t: f32) -> V {
        self + (o - self) * t
    }
    pub fn mul(self, o: V) -> V {
        V(self.0 * o.0, self.1 * o.1, self.2 * o.2)
    }
    pub fn arr(self) -> [f32; 3] {
        [self.0, self.1, self.2]
    }
}

impl From<[f32; 3]> for V {
    fn from(a: [f32; 3]) -> V {
        V(a[0], a[1], a[2])
    }
}

/// A rigid placement: rotate by `q`, then move by `o`.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub q: [f32; 4],
    pub o: V,
}

impl Frame {
    /// Move only.
    pub fn at(o: V) -> Frame {
        Frame {
            q: [0.0, 0.0, 0.0, 1.0],
            o,
        }
    }
    /// Turn about Y by `a` (local +X turns towards −Z), then move.
    pub fn yaw(a: f32, o: V) -> Frame {
        let (s, c) = (a / 2.0).sin_cos();
        Frame {
            q: [0.0, s, 0.0, c],
            o,
        }
    }
    /// Local axes x, y, z (orthonormal, right-handed) and origin.
    pub fn axes(x: V, y: V, z: V, o: V) -> Frame {
        let t = x.0 + y.1 + z.2;
        let q = if t > 0.0 {
            let s = (t + 1.0).sqrt() * 2.0;
            [(y.2 - z.1) / s, (z.0 - x.2) / s, (x.1 - y.0) / s, s / 4.0]
        } else if x.0 > y.1 && x.0 > z.2 {
            let s = (1.0 + x.0 - y.1 - z.2).sqrt() * 2.0;
            [s / 4.0, (y.0 + x.1) / s, (z.0 + x.2) / s, (y.2 - z.1) / s]
        } else if y.1 > z.2 {
            let s = (1.0 + y.1 - x.0 - z.2).sqrt() * 2.0;
            [(y.0 + x.1) / s, s / 4.0, (z.1 + y.2) / s, (z.0 - x.2) / s]
        } else {
            let s = (1.0 + z.2 - x.0 - y.1).sqrt() * 2.0;
            [(z.0 + x.2) / s, (z.1 + y.2) / s, s / 4.0, (x.1 - y.0) / s]
        };
        let l = q.iter().map(|x| x * x).sum::<f32>().sqrt();
        Frame {
            q: q.map(|x| x / l),
            o,
        }
    }
    /// Local +Z along `z`, +Y as close to up as possible.
    pub fn facing(z: V, o: V) -> Frame {
        let z = z.unit();
        let hint = if z.1.abs() > 0.99 {
            v(0.0, 0.0, 1.0)
        } else {
            Y
        };
        let x = hint.cross(z).unit();
        Frame::axes(x, z.cross(x), z, o)
    }
    /// First `o`, then `self`.
    pub fn of(&self, o: Frame) -> Frame {
        let ([ax, ay, az, aw], [bx, by, bz, bw]) = (self.q, o.q);
        Frame {
            q: [
                aw * bx + ax * bw + ay * bz - az * by,
                aw * by - ax * bz + ay * bw + az * bx,
                aw * bz + ax * by - ay * bx + az * bw,
                aw * bw - ax * bx - ay * by - az * bz,
            ],
            o: self.pt(o.o),
        }
    }
    pub fn rot(&self, p: V) -> V {
        let u = v(self.q[0], self.q[1], self.q[2]);
        let t = u.cross(p) * 2.0;
        p + t * self.q[3] + u.cross(t)
    }
    pub fn pt(&self, p: V) -> V {
        self.rot(p) + self.o
    }
}

/// Deterministic hash of an integer, 0..1.
pub fn hash(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.0
}

/// `n + 1` even steps from `a` to `b`.
pub fn steps(a: f32, b: f32, n: usize) -> Vec<f32> {
    (0..=n).map(|i| a + (b - a) * i as f32 / n as f32).collect()
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
