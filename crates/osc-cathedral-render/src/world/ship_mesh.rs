//! The dart ship: nose towards −Z, +Y up, 28 m long. A needle hull with a raised spine, two blades that sweep
//! *forward* from the tail, canted fins and a pair of engines.
//!
//! Vertex data: `p.w` = part (0 hull, 1 blade, 2 fin, 3 engine, 4 engine mouth, 5 canopy); `d.xyz` = the
//! resting place, `d.w` = distance from the ship's middle line.

use super::{Mesh, Vertex};

type V3 = [f32; 3];

fn face(m: &mut Mesh, part: f32, c: &[V3], out: V3) {
    // Flat shading: every face has its own corners.
    let sub = |a: V3, b: V3| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let (u, v) = (sub(c[1], c[0]), sub(c[c.len() - 1], c[0]));
    let mut n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let l = n.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    let mid = c.iter().fold([0.0; 3], |a: V3, b| {
        std::array::from_fn(|k| a[k] + b[k] / c.len() as f32)
    });
    let d = sub(mid, out);
    let s = if n[0] * d[0] + n[1] * d[1] + n[2] * d[2] < 0.0 {
        -1.0
    } else {
        1.0
    };
    n = n.map(|x| x * s / l);
    let base = m.verts.len() as u32;
    for p in c {
        m.verts.push(Vertex {
            p: [p[0], p[1], p[2], part],
            n: [n[0], n[1], n[2], 0.0],
            d: [p[0], p[1], p[2], p[0].abs()],
        });
    }
    for i in 1..c.len() as u32 - 1 {
        m.index.extend([base, base + i, base + i + 1]);
    }
}

/// Skin over cross-sections with the same number of corners, closed at both ends.
fn loft(m: &mut Mesh, part: f32, rings: &[Vec<V3>]) {
    let middle = |r: &[V3]| -> V3 {
        std::array::from_fn(|k| r.iter().map(|p| p[k]).sum::<f32>() / r.len() as f32)
    };
    for w in rings.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let (ca, cb) = (middle(a), middle(b));
        let c = std::array::from_fn(|k| 0.5 * (ca[k] + cb[k]));
        for i in 0..a.len() {
            let j = (i + 1) % a.len();
            face(m, part, &[a[i], a[j], b[j], b[i]], c);
        }
    }
    if let (Some(a), Some(b)) = (rings.first(), rings.last()) {
        let (ca, cb) = (middle(a), middle(b));
        face(m, part, a, cb);
        face(m, if part == 3.0 { 4.0 } else { part }, b, ca);
    }
}

pub fn build() -> Mesh {
    let mut m = Mesh::default();
    // Hull sections: (z, half width, top, waist, bottom).
    let hull = |z: f32, w: f32, top: f32, mid: f32, low: f32| -> Vec<V3> {
        vec![
            [0.0, top, z],
            [w * 0.45, top * 0.72, z],
            [w, mid, z],
            [w * 0.40, low, z],
            [-w * 0.40, low, z],
            [-w, mid, z],
            [-w * 0.45, top * 0.72, z],
        ]
    };
    loft(
        &mut m,
        0.0,
        &[
            hull(-17.0, 0.05, 0.05, 0.0, -0.05),
            hull(-11.0, 0.55, 0.42, 0.0, -0.35),
            hull(-4.5, 1.15, 1.00, 0.05, -0.65),
            hull(1.5, 1.75, 1.55, 0.05, -0.95),
            hull(7.0, 1.60, 1.45, 0.0, -0.90),
            hull(11.0, 0.70, 0.75, 0.0, -0.45),
        ],
    );
    let canopy = |z: f32, w: f32, h: f32, y: f32| -> Vec<V3> {
        vec![
            [w, y, z],
            [w * 0.5, y + h, z],
            [-w * 0.5, y + h, z],
            [-w, y, z],
        ]
    };
    loft(
        &mut m,
        5.0,
        &[
            canopy(-7.0, 0.10, 0.05, 0.60),
            canopy(-4.4, 0.42, 0.48, 0.78),
            canopy(-1.6, 0.42, 0.55, 1.05),
            canopy(1.8, 0.10, 0.08, 1.50),
        ],
    );
    for s in [-1.0f32, 1.0] {
        // A blade section: leading and trailing edge, thickness.
        let blade = |x: f32, y: f32, z0: f32, z1: f32, t: f32| -> Vec<V3> {
            let zm = z0 + (z1 - z0) * 0.4;
            vec![
                [s * x, y, z0],
                [s * x, y + t, zm],
                [s * x, y, z1],
                [s * x, y - t, zm],
            ]
        };
        loft(
            &mut m,
            1.0,
            &[
                blade(1.2, 0.05, 0.5, 9.5, 0.42),
                blade(4.6, -0.35, -0.5, 6.0, 0.24),
                blade(8.4, -0.55, -5.5, 0.4, 0.14),
                blade(10.2, -0.35, -11.5, -6.8, 0.03),
            ],
        );
        // Fins lean outwards.
        let fin = |x: f32, y: f32, z0: f32, z1: f32, t: f32| -> Vec<V3> {
            let zm = 0.5 * (z0 + z1);
            vec![
                [s * x, y, z0],
                [s * (x + t), y, zm],
                [s * x, y, z1],
                [s * (x - t), y, zm],
            ]
        };
        loft(
            &mut m,
            2.0,
            &[
                fin(1.1, 0.9, 5.0, 10.5, 0.16),
                fin(2.5, 3.9, 9.6, 12.8, 0.04),
            ],
        );
        loft(
            &mut m,
            2.0,
            &[
                fin(0.9, -0.5, 5.5, 10.0, 0.14),
                fin(1.9, -2.5, 9.0, 11.2, 0.03),
            ],
        );
        let pod = |z: f32, r: f32| -> Vec<V3> {
            (0..8)
                .map(|i| {
                    let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4 + 0.39).sin_cos();
                    [s * 2.05 + r * cos, 0.1 + r * sin, z]
                })
                .collect()
        };
        loft(
            &mut m,
            3.0,
            &[
                pod(1.5, 0.12),
                pod(3.6, 0.62),
                pod(8.6, 0.74),
                pod(10.6, 0.52),
            ],
        );
    }
    m
}

#[cfg(test)]
mod tests {
    #[test]
    fn ship_is_whole() {
        let m = super::build();
        let n = m.verts.len() as u32;
        assert!(m.index.len() > 300 && m.index.iter().all(|&i| i < n));
        for v in &m.verts {
            let l = v.n[..3].iter().map(|x| x * x).sum::<f32>();
            assert!((l - 1.0).abs() < 0.01);
            assert!(v.p[0].abs() < 12.0 && v.p[2].abs() < 18.0);
        }
    }
}
