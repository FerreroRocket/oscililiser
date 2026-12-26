//! The koi, at rest: straight, nose at the origin, +X its right, +Y up, +Z towards the tail. Metres.
//!
//! Vertex data: `p.w` = part (0 body, 1 eye, 2 barbel, 3 fin). Body: `d` = angle from the back (−π..π),
//! scale rows passed since the nose, radius here, 0. Eye: `d.xyz` = position on the unit ball looking out.
//! Barbel: `d.x` = 0 root .. 1 tip. Fins: `d` = across 0..1, out 0..1, seed, softness; `n.w` = kind.

use super::{Mesh, Shape, Vertex};
use std::f32::consts::{PI, TAU};

/// Nose to the root of the tail.
const LENGTH: f32 = 54.0;
/// Scale rows round the body (even, so the pattern closes).
const ROWS: f32 = 28.0;
/// (z / LENGTH, half width, height above the axis, depth below it).
const PROFILE: [[f32; 4]; 15] = [
    [0.000, 0.95, 0.70, 0.85],
    [0.010, 1.55, 1.15, 1.35],
    [0.035, 2.15, 2.05, 2.00],
    [0.070, 2.75, 3.00, 2.65],
    [0.120, 3.35, 3.90, 3.30],
    [0.170, 3.75, 4.50, 3.75],
    [0.230, 4.05, 5.00, 4.15],
    [0.320, 4.30, 5.40, 4.55],
    [0.430, 4.25, 5.45, 4.60],
    [0.560, 3.65, 4.75, 4.00],
    [0.700, 2.60, 3.50, 2.95],
    [0.820, 1.70, 2.50, 2.10],
    [0.910, 1.10, 2.05, 1.85],
    [0.965, 0.70, 2.10, 2.00],
    [1.000, 0.30, 2.25, 2.15],
];

type V3 = [f32; 3];

fn add(a: V3, b: V3, k: f32) -> V3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V3) -> V3 {
    let l = a.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    a.map(|x| x / l)
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Half width, height and depth at `s` 0..1 (Catmull–Rom through the profile).
fn profile(s: f32) -> V3 {
    let last = PROFILE.len() - 1;
    let i = PROFILE
        .iter()
        .rposition(|p| p[0] <= s)
        .unwrap_or(0)
        .min(last - 1);
    let at = |k: usize| PROFILE[k.min(last)];
    let (a, b, c, d) = (at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2));
    let t = ((s - b[0]) / (c[0] - b[0])).clamp(0.0, 1.0);
    std::array::from_fn(|j| {
        let j = j + 1;
        let h = c[0] - b[0];
        let m0 = (c[j] - a[j]) / (c[0] - a[0]).max(1e-4) * h;
        let m1 = (d[j] - b[j]) / (d[0] - b[0]).max(1e-4) * h;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * b[j]
            + (t3 - 2.0 * t2 + t) * m0
            + (3.0 * t2 - 2.0 * t3) * c[j]
            + (t3 - t2) * m1
    })
}

/// Where the gill cover ends, by angle from the back. In `s`.
pub fn gill(angle: f32) -> f32 {
    let a = angle.abs() / PI;
    0.176 + 0.062 * (1.0 - ((a - 0.56) / 0.46).powi(2)).max(0.0).sqrt()
}

/// A point of the skin. `a` = angle from the back, positive to the right.
fn skin(s: f32, a: f32) -> V3 {
    let [w, top, low] = profile(s);
    let (sin, cos) = a.sin_cos();
    // A little squarer than an ellipse.
    let soft = |v: f32| v.signum() * v.abs().powf(0.90);
    let mut k = 1.0;
    // The gill cover is an armour plate: it stands proud and drops at its edge.
    let g = gill(a);
    k += 0.055 * smooth(0.10, 0.19, s) * (1.0 - smooth(g - 0.002, g + 0.004, s));
    // Brow over the eye, hollow of the cheek, lips.
    let side = a.abs();
    let blob = |s0: f32, a0: f32, rs: f32, ra: f32| {
        (-((s - s0) / rs).powi(2) - ((side - a0) / ra).powi(2)).exp()
    };
    k += 0.16 * blob(0.098, 0.70, 0.038, 0.22) - 0.05 * blob(0.100, 1.75, 0.03, 0.25);
    k += 0.10 * blob(0.016, 1.45, 0.010, 0.30) + 0.10 * blob(0.018, 2.1, 0.011, 0.35);
    // The mouth: a cut that opens to the front.
    k -= 0.24 * smooth(0.045, 0.0, s) * (-((side - 1.75) / 0.13).powi(2)).exp();
    // A ridge along the back and one along each side.
    k += 0.035 * (-(side / 0.10).powi(2)).exp() * smooth(0.02, 0.10, s);
    k += 0.012 * (-((side - 1.62) / 0.05).powi(2)).exp() * smooth(0.22, 0.26, s);
    let h = if cos > 0.0 { top } else { low };
    [w * soft(sin) * k, h * soft(cos) * k, s * LENGTH]
}

fn grid(m: &mut Mesh, base: u32, nu: u32, nv: u32) {
    for i in 0..nu {
        for j in 0..nv {
            let a = base + i * (nv + 1) + j;
            let b = a + nv + 1;
            m.index.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
}

fn body(m: &mut Mesh, along: u32, round: u32) {
    let base = m.verts.len() as u32;
    let mut flow = 0.0;
    let mut before = 0.0;
    for i in 0..=along {
        // Denser towards the head, where the relief is.
        let t = i as f32 / along as f32;
        let s = t * (0.45 + 0.55 * t);
        let [w, top, low] = profile(s);
        let r = 0.5 * w + 0.25 * (top + low);
        // Rows of scales are as long as they are wide.
        flow += (s - before) * LENGTH / (TAU * r.max(0.6) / ROWS);
        before = s;
        for j in 0..=round {
            let a = (j as f32 / round as f32 * 2.0 - 1.0) * PI;
            let e = 0.002;
            let (s0, s1) = ((s - e).max(0.0), (s + e).min(1.0));
            let du = add(skin(s1, a), skin(s0, a), -1.0);
            let dv = add(skin(s, a + 0.01), skin(s, a - 0.01), -1.0);
            let mut n = unit(cross(dv, du));
            let p = skin(s, a);
            if n[0] * p[0] + n[1] * p[1] < 0.0 {
                n = n.map(|x| -x);
            }
            m.verts.push(Vertex {
                p: [p[0], p[1], p[2], 0.0],
                n: [n[0], n[1], n[2], gill(a) * LENGTH],
                d: [a, flow, r, 0.0],
            });
        }
    }
    grid(m, base, along, round);
}

fn eyes(m: &mut Mesh, n: u32) {
    for side in [-1.0f32, 1.0] {
        let at = skin(0.098, 1.16 * side);
        let out = unit([side, 0.20, -0.22]);
        let fwd = unit(cross(out, [0.0, 1.0, 0.0]));
        let up = cross(fwd, out);
        let base = m.verts.len() as u32;
        for i in 0..=n {
            let b = i as f32 / n as f32 * PI * 0.62;
            for j in 0..=n * 2 {
                let a = j as f32 / (n * 2) as f32 * TAU;
                let q = [b.sin() * a.cos(), b.sin() * a.sin(), b.cos()];
                let dir: V3 = std::array::from_fn(|k| fwd[k] * q[0] + up[k] * q[1] + out[k] * q[2]);
                let p = add(add(at, out, -0.75), dir, 1.75);
                m.verts.push(Vertex {
                    p: [p[0], p[1], p[2], 1.0],
                    n: [dir[0], dir[1], dir[2], side],
                    d: [q[0], q[1], q[2], 0.0],
                });
            }
        }
        grid(m, base, n, n * 2);
    }
}

fn barbels(m: &mut Mesh, along: u32) {
    const ROUND: u32 = 6;
    for (side, s, a, len, seed) in [
        (-1.0f32, 0.020, 1.55, 25.0, 0.1),
        (1.0, 0.020, 1.55, 25.0, 0.6),
        (-1.0, 0.034, 1.95, 14.0, 0.3),
        (1.0, 0.034, 1.95, 14.0, 0.8),
    ] {
        let root = skin(s, a * side);
        let line = |t: f32| -> V3 {
            // Out past the cheek at once, then back along the body in a long wave.
            let z = len * t;
            let clear = 4.6 * (1.0 - (-z / 3.6).exp());
            [
                root[0] + side * (clear + 0.05 * z + 0.7 * (t * 6.0 + seed * 9.0).sin() * t),
                root[1] - 0.10 * z + 0.9 * (t * 5.0 + seed * 5.0).sin() * t,
                root[2] - 0.8 * (t * 12.0).min(PI).sin() + z,
            ]
        };
        let base = m.verts.len() as u32;
        for i in 0..=along {
            let t = i as f32 / along as f32;
            let p = line(t);
            let tan = unit(add(line(t + 0.02), line(t - 0.02), -1.0));
            let x = unit(cross(tan, [0.0, 1.0, 0.1]));
            let y = cross(x, tan);
            let r = 0.30 * (1.0 - 0.85 * t);
            for j in 0..=ROUND {
                let (sin, cos) = (j as f32 / ROUND as f32 * TAU).sin_cos();
                let n: V3 = std::array::from_fn(|k| x[k] * cos + y[k] * sin);
                let q = add(p, n, r);
                m.verts.push(Vertex {
                    p: [q[0], q[1], q[2], 2.0],
                    n: [n[0], n[1], n[2], 0.0],
                    d: [t, seed, 0.0, 0.0],
                });
            }
        }
        grid(m, base, along, ROUND);
    }
}

/// One fin: `ray(q)` gives a ray's root, its direction, its length and how far it droops.
fn fin(m: &mut Mesh, kind: f32, seed: f32, n: [u32; 2], ray: impl Fn(f32) -> (V3, V3, f32, V3)) {
    let point = |q: f32, t: f32| {
        let (root, dir, len, droop) = ray(q.clamp(0.0, 1.0));
        add(add(root, unit(dir), len * t), droop, len * t * t)
    };
    let base = m.verts.len() as u32;
    for i in 0..=n[0] {
        let q = i as f32 / n[0] as f32;
        for j in 0..=n[1] {
            let t = j as f32 / n[1] as f32;
            let p = point(q, t);
            let dq = add(point(q + 0.01, t), point(q - 0.01, t), -1.0);
            let dt = add(point(q, t + 0.01), point(q, t - 0.01), -1.0);
            let nrm = unit(cross(dq, dt));
            m.verts.push(Vertex {
                p: [p[0], p[1], p[2], 3.0],
                n: [nrm[0], nrm[1], nrm[2], kind],
                d: [q, t, seed, 1.0],
            });
        }
    }
    grid(m, base, n[0], n[1]);
}

fn fins(m: &mut Mesh, n: [u32; 2]) {
    let mixf = |a: f32, b: f32, t: f32| a + (b - a) * t;
    // The sail on its back.
    fin(m, 0.0, 0.1, n, |q| {
        let s = mixf(0.29, 0.66, q);
        let mut root = skin(s, 0.0);
        root[1] -= 0.3;
        let len = (7.6 * (1.0 - q).powf(0.55) + 2.6) * smooth(-0.10, 0.12, q);
        (
            root,
            [0.0, 1.0, mixf(0.45, 1.5, q)],
            len,
            [0.0, -0.10, 0.28],
        )
    });
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let seed = 0.2 + 0.4 * i as f32;
        // Pectorals: great fans.
        fin(m, 1.0, seed, n, |q| {
            let root = skin(0.245 + 0.030 * q, side * mixf(2.02, 2.32, q));
            let turn = mixf(0.35, 1.35, q);
            let dir = [side * turn.cos(), -0.55 + 0.25 * q, turn.sin()];
            let len = 13.0 * (1.0 - 0.45 * q * q) * smooth(-0.35, 0.10, q);
            (root, dir, len, [0.0, -0.16, 0.22])
        });
        // Pelvics.
        fin(m, 1.0, seed + 0.13, n, |q| {
            let root = skin(0.50 + 0.045 * q, side * mixf(2.55, 2.75, q));
            let turn = mixf(0.5, 1.45, q);
            let dir = [side * 0.8 * turn.cos(), -0.85, 0.35 + turn.sin()];
            let len = 7.5 * (1.0 - 0.4 * q * q) * smooth(-0.35, 0.10, q);
            (root, dir, len, [side * 0.05, 0.05, 0.25])
        });
    }
    // Under the tail.
    fin(m, 0.0, 0.75, n, |q| {
        let mut root = skin(mixf(0.72, 0.84, q), PI);
        root[1] += 0.2;
        let len = (6.5 * (1.0 - q).powf(0.5) + 1.5) * smooth(-0.12, 0.12, q);
        (root, [0.0, -1.0, mixf(0.6, 1.6, q)], len, [0.0, 0.08, 0.25])
    });
    // The tail: two long veils from one fan.
    fin(m, 2.0, 0.9, [n[0] * 2, n[1] * 2], |q| {
        let v = q * 2.0 - 1.0;
        let root = [0.0, 2.15 * v, LENGTH * 0.985];
        let a = 1.02 * v;
        let len = 9.0 + 12.0 * v.abs().powf(1.5);
        (
            root,
            [0.0, a.sin(), a.cos()],
            len,
            [0.0, -0.10 * v.signum() * v * v, 0.10],
        )
    });
}

/// Body and fins, detailed and simple.
pub fn build() -> Vec<(Shape, Mesh)> {
    let solid = |along, round, eye, barb| {
        let mut m = Mesh::default();
        body(&mut m, along, round);
        eyes(&mut m, eye);
        barbels(&mut m, barb);
        m
    };
    let sheet = |n| {
        let mut m = Mesh::default();
        fins(&mut m, n);
        m
    };
    vec![
        (Shape::Koi, solid(240, 96, 14, 40)),
        (Shape::KoiFar, solid(60, 28, 5, 8)),
        (Shape::KoiFins, sheet([28, 18])),
        (Shape::KoiFarFins, sheet([10, 8])),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn koi_is_whole() {
        for (shape, m) in build() {
            let n = m.verts.len() as u32;
            assert!(!m.index.is_empty() && m.index.iter().all(|&i| i < n));
            assert!(m.index.len() / 3 < 80_000);
            for v in &m.verts {
                assert!(v.p.iter().chain(&v.n).chain(&v.d).all(|x| x.is_finite()));
                let l = v.n[..3].iter().map(|x| x * x).sum::<f32>();
                assert!((l - 1.0).abs() < 0.01, "normal {:?}", v.n);
            }
            if shape == Shape::Koi {
                let far = m.verts.iter().map(|v| v.p[2]).fold(0.0, f32::max);
                assert!((LENGTH - 0.01..LENGTH + 0.01).contains(&far));
            }
        }
    }
}
