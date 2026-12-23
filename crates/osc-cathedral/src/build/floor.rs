//! Marble slabs with brass inlay.

use super::church::Church;
use super::gothic::{arc, ring};
use super::math::{Frame, V, Y, v};
use super::mesh::Mesh;
use crate::model::material;
use crate::plan;
use osc_core::cathedral::Zone;

/// Slab size.
const S: f32 = 2.0;

/// A brass strip along points on the floor. Its cell tells the renderer how it lies: the direction across it in
/// 1/1024 of a half turn from x to z, and above that its width in 0.1 mm.
fn strip(m: &mut Mesh, pts: &[(f32, f32)], ringed: bool, w: f32) {
    if m.lod {
        return;
    }
    let n = pts.len();
    m.with(material::GOLD, |m| {
        for i in 0..if ringed { n } else { n - 1 } {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            let (a, b) = (v(a.0, 0.003, a.1), v(b.0, 0.003, b.1));
            let d = (b - a).unit();
            let s = d.cross(Y) * (w / 2.0);
            let e = d * (w * 0.25);
            let across = s.2.atan2(s.0).rem_euclid(std::f32::consts::PI) / std::f32::consts::PI;
            let lies = ((across * 1024.0) as u32 % 1024) | (((w * 1e4) as u32) << 10);
            let k = [a - s - e, a + s - e, b + s + e, b - s + e].map(|p| m.push(p, Y));
            for q in k {
                m.verts[q as usize].vein = 1.0;
                m.verts[q as usize].cell = lies;
            }
            m.quad(k[0], k[1], k[2], k[3]);
        }
    });
}

pub fn build(c: &mut Church) {
    let h = S / 2.0;
    let body = |m: &mut Mesh| {
        m.with(material::MARBLE, |m| {
            m.block(v(-h, -0.25, -h), v(h, 0.0, h), Y, 0.9, 0.0);
            // Wider below, so that neighbours close the joint without sharing a surface.
            for x in m.verts.iter_mut().filter(|x| x.p.1 < -0.2) {
                x.p = x.p.mul(v(1.004, 1.0, 1.004));
            }
        });
    };
    let e = h - 0.10;
    let border = [(-e, -e), (e, -e), (e, e), (-e, e)];
    let start = Mesh::default().mark();
    let done = |m: &mut Mesh| m.flow(start, |p| p.2);
    let star = c.part("floor star", |m| {
        body(m);
        strip(m, &border, true, 0.035);
        strip(m, &ring((0.0, 0.0), 0.78, 24), true, 0.035);
        for i in 0..8 {
            let a = 45.0 * i as f32;
            let p = |r: f32, a: f32| {
                let (s, k) = a.to_radians().sin_cos();
                (r * k, r * s)
            };
            strip(
                m,
                &[p(0.78, a), p(0.30, a + 22.5), p(0.78, a + 45.0)],
                false,
                0.028,
            );
        }
        for x in [-e, e] {
            m.wire(&[(v(x, 0.01, -h), 0.0), (v(x, 0.01, h), 0.0)]);
        }
        let mut circle: Vec<_> = ring((0.0, 0.0), 0.78, 24)
            .iter()
            .map(|p| (v(p.0, 0.01, p.1), 0.0))
            .collect();
        circle.push(circle[0]);
        m.wire(&circle);
        done(m);
    });
    let diamond = c.part("floor diamond", |m| {
        body(m);
        strip(m, &border, true, 0.03);
        strip(m, &[(0.0, -e), (e, 0.0), (0.0, e), (-e, 0.0)], true, 0.03);
        m.wire(&[
            (v(0.0, 0.01, -h), 0.0),
            (v(h, 0.01, 0.0), 0.0),
            (v(0.0, 0.01, h), 0.0),
            (v(-h, 0.01, 0.0), 0.0),
            (v(0.0, 0.01, -h), 0.0),
        ]);
        done(m);
    });
    let quatre = c.part("floor quatrefoil", |m| {
        body(m);
        strip(m, &border, true, 0.03);
        for (x, y, a) in [
            (1.0, 1.0, 180.0),
            (-1.0, 1.0, 270.0),
            (-1.0, -1.0, 0.0),
            (1.0, -1.0, 90.0),
        ] {
            strip(m, &arc((x * e, y * e), 0.72, a, a + 90.0, 6), false, 0.03);
        }
        done(m);
    });
    let rows = 39;
    for j in -1i32..rows {
        let z = -(j as f32 + 0.5) * S;
        for i in -10i32..10 {
            let x = (i as f32 + 0.5) * S;
            let ax = x.abs();
            let inside = if j < 0 {
                ax < 2.0
            } else if z > plan::CROSSING_Z0 {
                ax < 18.0
            } else if z > plan::CROSSING_Z1 - S {
                true
            } else if z > plan::APSE_Z - 1.0 {
                ax < 14.0
            } else {
                ax < 9.5 && x.hypot(z - plan::APSE_Z) < 10.0
            };
            if !inside {
                continue;
            }
            let odd = (i + j).rem_euclid(2) == 0;
            let id = if ax < S {
                star
            } else if odd {
                diamond
            } else {
                quatre
            };
            let d = v(x, 0.0, z - plan::ALTAR_Z);
            let l = V::len(d).max(0.5);
            c.put_flow(id, Frame::at(v(x, 0.0, z)), (l, d.2 / l), Zone::Floor);
        }
    }
}
