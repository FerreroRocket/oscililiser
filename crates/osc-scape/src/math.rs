//! Small pure maths: vectors, seeded hashes, smooth noise, exact critically damped springs.

use osc_core::rig::Vec3;

pub const TAU: f32 = std::f32::consts::TAU;

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn mul(a: Vec3, k: f32) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// `a + b·k`.
pub fn mad(a: Vec3, b: Vec3, k: f32) -> Vec3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn len(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

/// Unit vector, or `or` for a (near) zero one.
pub fn unit(a: Vec3, or: Vec3) -> Vec3 {
    let l = len(a);
    if l > 1e-6 && l.is_finite() {
        mul(a, 1.0 / l)
    } else {
        or
    }
}

/// Two unit vectors perpendicular to the unit vector `d` and to each other.
pub fn frame(d: Vec3) -> (Vec3, Vec3) {
    let up = if d[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let s = unit(cross(up, d), [1.0, 0.0, 0.0]);
    (s, cross(d, s))
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}

pub fn unit01(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Smooth 0..1 step from `lo` to `hi` (either way round).
pub fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let t = unit01((x - lo) / (hi - lo));
    t * t * (3.0 - 2.0 * t)
}

/// Share of the way to go in `dt` with time constant `tau`.
pub fn ease(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau.max(1e-4)).exp()
}

/// `x` towards `to`, with its own time constants up and down.
pub fn follow(x: &mut f32, to: f32, dt: f32, up: f32, down: f32) {
    let tau = if to > *x { up } else { down };
    *x += (to - *x) * ease(dt, tau);
}

/// Seeded hash of two numbers.
pub fn hash(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B9) ^ b.wrapping_mul(0x85EB_CA6B).rotate_left(13);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 13;
    h = h.wrapping_mul(0x27D4_EB2F);
    h ^ (h >> 16)
}

/// Hash → 0..1.
pub fn h01(a: u32, b: u32) -> f32 {
    (hash(a, b) >> 8) as f32 / 16_777_215.0
}

/// Hash → −1..1.
pub fn h11(a: u32, b: u32) -> f32 {
    h01(a, b) * 2.0 - 1.0
}

/// Hash → a vector in the ±1 cube.
pub fn hvec(a: u32, b: u32) -> Vec3 {
    let h = hash(a, b);
    [h11(h, 1), h11(h, 2), h11(h, 3)]
}

/// Smooth 1D value noise, −1..1.
pub fn noise1(seed: u32, x: f64) -> f32 {
    let i = x.floor();
    let f = smooth(0.0, 1.0, (x - i) as f32);
    let k = i as i64 as u32;
    mix(h11(seed, k), h11(seed, k.wrapping_add(1)), f)
}

/// Fractional part of a long-running phase, 0..1.
pub fn fract(x: f64) -> f32 {
    (x - x.floor()) as f32
}

/// A divergence-free swirling flow at `p` (the curl of three slowly drifting sine potentials).
pub fn curl(p: Vec3, t: f64) -> Vec3 {
    let a = fract(t * 0.021) * TAU;
    let b = fract(t * 0.013) * TAU;
    let [x, y, z] = p;
    // curl of (sin(1.3y+a)+.5 sin(2.1z+b), sin(1.1z+b)+.5 sin(1.7x-a), sin(0.9x+a)+.5 sin(1.9y-b))
    [
        0.95 * (1.9 * y - b).cos() - 1.1 * (1.1 * z + b).cos(),
        1.05 * (2.1 * z + b).cos() - 0.9 * (0.9 * x + a).cos(),
        0.85 * (1.7 * x - a).cos() - 1.3 * (1.3 * y + a).cos(),
    ]
}

/// A critically damped 3D spring, integrated exactly (the same motion at any frame rate).
#[derive(Debug, Clone, Copy, Default)]
pub struct Spring3 {
    pub x: Vec3,
    pub v: Vec3,
}

impl Spring3 {
    pub fn step(&mut self, target: Vec3, omega: f32, dt: f32) {
        let e = (-omega * dt).exp();
        for ((x, v), to) in self.x.iter_mut().zip(&mut self.v).zip(target) {
            let y = *x - to;
            let c = *v + omega * y;
            *x = to + (y + c * dt) * e;
            *v = (*v - omega * c * dt) * e;
        }
    }
}

/// Rotation by yaw (about y), then pitch (about x), then roll (about z).
#[derive(Debug, Clone, Copy)]
pub struct Rot([Vec3; 3]);

impl Rot {
    pub fn new(yaw: f32, pitch: f32, roll: f32) -> Rot {
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let (sr, cr) = roll.sin_cos();
        let f = |v: Vec3| {
            let v = [cy * v[0] + sy * v[2], v[1], cy * v[2] - sy * v[0]];
            let v = [v[0], cp * v[1] - sp * v[2], sp * v[1] + cp * v[2]];
            [cr * v[0] - sr * v[1], sr * v[0] + cr * v[1], v[2]]
        };
        Rot([f([1.0, 0.0, 0.0]), f([0.0, 1.0, 0.0]), f([0.0, 0.0, 1.0])])
    }

    pub fn apply(&self, v: Vec3) -> Vec3 {
        mad(mad(mul(self.0[0], v[0]), self.0[1], v[1]), self.0[2], v[2])
    }
}
