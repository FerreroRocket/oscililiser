//! Statues on the piers, chandeliers, candle stands, pews, the choir rail.

use super::altar::candle;
use super::church::Church;
use super::gothic::{Kind, Plane, canopy, corbel, figure, finial, foils, ring, stroke};
use super::math::{Frame, V, Y, steps, v};
use super::mesh::Pt;
use super::profile::{Prof, bar};
use super::vault::HIGH;
use crate::model::material;
use crate::plan;
use osc_core::cathedral::Zone;
use std::f32::consts::{PI, TAU};

pub fn build(c: &mut Church) {
    let z = Zone::Furniture;
    // Figures on the nave side of the piers.
    let out = v(-1.0, 0.0, 0.0);
    let kinds = [
        Kind::Book,
        Kind::Staff,
        Kind::Angel,
        Kind::Sword,
        Kind::Praying,
    ];
    let figures: Vec<_> = kinds
        .iter()
        .enumerate()
        .map(|(i, k)| {
            c.part("pier figure", |m| {
                let f = Frame::facing(out, v(-1.24, 7.6, 0.0));
                corbel(m, f, 0.42, 1.15);
                figure(m, f, 2.05, *k, 70 + i as u32);
            })
        })
        .collect();
    let roof = c.part("canopy", |m| {
        canopy(m, Frame::facing(out, v(-1.22, 9.95, 0.0)), 0.46, 2.3)
    });
    let mut n = 0;
    for (g, turn) in [(1.0, 0.0), (-1.0, PI)] {
        for i in 1..=8 {
            let zz = match i {
                1..=5 => -(i as f32) * plan::BAY,
                7 => plan::CROSSING_Z1 - plan::BAY,
                _ => continue,
            };
            let f = Frame::yaw(turn, v(g * plan::NAVE_HALF, 0.0, zz));
            c.put(figures[n % figures.len()], f, z);
            c.put(roof, f, z);
            n += 1;
        }
    }
    chandeliers(c);
    // Candle stands.
    let stand = c.part("candle stand", |m| {
        let p = Prof::poly(&[
            (0.0, 0.0),
            (0.22, 0.0),
            (0.22, 0.05),
            (0.10, 0.12),
            (0.04, 0.2),
            (0.03, 0.8),
            (0.07, 0.86),
            (0.03, 0.92),
            (0.026, 1.5),
            (0.16, 1.62),
            (0.17, 1.66),
            (0.0, 1.66),
        ]);
        m.with(material::GOLD, |m| m.lathe(V::default(), &p, 10, false));
        m.wire_y(&[V::default(), Y * 1.66]);
        for i in 0..5 {
            let a = TAU * i as f32 / 5.0;
            candle(m, v(a.cos() * 0.12, 1.64, a.sin() * 0.12), 0.35);
        }
        candle(m, Y * 1.64, 0.55);
    });
    for (x, zz) in [
        (2.6, -61.9),
        (3.7, -61.9),
        (4.6, -44.6),
        (4.6, -52.4),
        (3.75, -68.4),
    ] {
        for g in [-1.0, 1.0] {
            let p = v(g * x, 0.0, zz);
            c.put(stand, Frame::at(p), z);
            c.round(p, 0.2, z);
        }
    }
    // Pews either side of the middle aisle, leaving every bay open to the aisles.
    let pew = c.part("pew", |m| {
        m.with(material::WOOD, |m| {
            let (a, b) = (-1.25, 1.25);
            m.block(v(a, 0.42, -0.02), v(b, 0.47, 0.42), Y, 1.3, 0.012);
            m.block(
                v(a, 0.42, 0.40),
                v(b, 0.95, 0.45),
                v(0.0, 0.0, -1.0),
                1.3,
                0.012,
            );
            m.block(v(a, 0.95, 0.36), v(b, 1.01, 0.49), Y, 1.3, 0.02);
            for x in [a, b] {
                m.block(
                    v(x - 0.045, -0.02, -0.06),
                    v(x + 0.045, 1.05, 0.50),
                    v(1.0, 0.0, 0.0),
                    1.0,
                    0.015,
                );
                m.limb(
                    &[
                        (v(x, 1.03, 0.42), 0.03),
                        (v(x, 1.10, 0.42), 0.065),
                        (v(x, 1.19, 0.42), 0.015),
                    ],
                    6,
                );
                m.relief = true;
                {
                    let g = x.signum();
                    let q =
                        Plane::new(v(x + 0.045 * g, 0.0, 0.0), v(0.0, 0.0, 1.0), v(g, 0.0, 0.0));
                    foils(m, &q, (0.22, 0.72), 0.17, 4, 45.0, 0.018, 0.02);
                }
            }
        });
        m.wire_y(&[
            v(-1.25, 0.0, 0.45),
            v(-1.25, 1.0, 0.45),
            v(1.25, 1.0, 0.45),
            v(1.25, 0.0, 0.45),
        ]);
    });
    for g in [-1.0, 1.0] {
        for i in 1..plan::NAVE_BAYS {
            let zz = -(i as f32) * plan::BAY;
            for d in [-1.6, -0.55, 0.5, 1.55] {
                c.put(pew, Frame::at(v(g * 3.35, 0.0, zz + d)), z);
            }
            c.wall(v(g * 2.0, 0.0, zz - 1.7), v(g * 4.7, 0.0, zz + 2.05), z);
        }
    }
    // Choir rail.
    let rail = c.part("choir rail", |m| {
        let q = Plane::new(V::default(), v(1.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        for (y, w) in [(0.08, 0.08), (0.92, 0.075)] {
            let p = [-0.8, 0.8].map(|x| Pt::new(v(x, y, 0.0), Y, q.n).flow(y));
            m.sweep(&bar(w, 0.12), &p, false);
            m.wire_path(&p, 0.0, 0.12);
        }
        for x in [-0.4, 0.4] {
            stroke(m, &q, &ring((x, 0.5), 0.35, 16), true, 0.03, 0.06);
            foils(m, &q, (x, 0.5), 0.32, 4, 45.0, 0.022, 0.045);
        }
        for x in [-0.8, 0.0, 0.8] {
            stroke(m, &q, &[(x, 0.0), (x, 0.95)], false, 0.045, 0.08);
        }
    });
    for g in [-1.0, 1.0] {
        for i in 0..2 {
            c.put(
                rail,
                Frame::at(v(g * (2.5 + 1.6 * i as f32), 0.0, -56.6)),
                z,
            );
        }
        c.wall(v(g * 1.7, 0.0, -56.75), v(g * 4.9, 0.0, -56.45), z);
    }
}

/// Crown-shaped chandeliers on long chains.
fn chandeliers(c: &mut Church) {
    let z = Zone::Furniture;
    let quarter = c.part("chandelier", |m| {
        let ring_at = |r: f32, y: f32, w: f32, m: &mut super::mesh::Mesh| {
            let p: Vec<Pt> = steps(-0.004, PI / 2.0 + 0.004, 8)
                .into_iter()
                .map(|a| {
                    let d = v(a.cos(), 0.0, a.sin());
                    Pt::new(d * r + Y * y, Y, d)
                })
                .collect();
            m.sweep(&bar(w, w * 0.6), &p, false);
            m.wire_path(&p, 0.0, w * 0.6);
        };
        m.with(material::GOLD, |m| {
            ring_at(1.55, 0.0, 0.10, m);
            ring_at(1.55, 0.30, 0.035, m);
            ring_at(0.85, 0.95, 0.06, m);
            for i in 0..4 {
                let a = PI / 2.0 * (i as f32 + 0.5) / 4.0;
                let d = v(a.cos(), 0.0, a.sin());
                m.limb(&[(d * 1.55, 0.02), (d * 1.55 + Y * 0.3, 0.02)], 5);
                if i % 2 == 0 {
                    m.limb(
                        &[
                            (d * 1.55 + Y * 0.3, 0.018),
                            (d * 0.85 + Y * 0.95, 0.018),
                            (d * 0.12 + Y * 2.6, 0.018),
                        ],
                        5,
                    );
                    m.wire_y(&[d * 1.55 + Y * 0.3, d * 0.85 + Y * 0.95, d * 0.12 + Y * 2.6]);
                }
            }
        });
        for i in 0..4 {
            let a = PI / 2.0 * (i as f32 + 0.5) / 4.0;
            let d = v(a.cos(), 0.0, a.sin());
            candle(m, d * 1.62 + Y * 0.08, 0.42);
            if i % 2 == 1 {
                candle(m, d * 0.88 + Y * 1.0, 0.36);
            }
        }
    });
    let hub = c.part("chandelier hub", |m| {
        m.with(material::GOLD, |m| {
            let p = Prof::poly(&[
                (0.0, 0.7),
                (0.05, 0.75),
                (0.14, 1.1),
                (0.06, 1.35),
                (0.05, 1.9),
                (0.16, 2.3),
                (0.16, 2.6),
                (0.05, 2.9),
                (0.0, 2.95),
            ]);
            m.lathe(V::default(), &p, 12, false);
            for i in 0..4 {
                let a = TAU * i as f32 / 4.0;
                let d = v(a.cos(), 0.0, a.sin());
                m.limb(
                    &[(d * 0.1 + Y * 0.95, 0.02), (d * 0.86 + Y * 0.95, 0.02)],
                    5,
                );
                m.limb(&[(d * 0.1 + Y * 0.9, 0.02), (d * 1.54, 0.02)], 5);
            }
            finial(m, Y * 2.85, 0.08);
        });
    });
    let link = c.part("chandelier chain", |m| {
        m.with(material::GOLD, |m| {
            m.limb(&[(V::default(), 0.016), (Y * 1.0, 0.016)], 5);
            for i in 0..3 {
                m.ball(Y * (0.17 + 0.33 * i as f32), v(0.035, 0.06, 0.035), 6);
            }
        });
        m.wire_y(&[V::default(), Y]);
    });
    for (zz, y) in [(-17.5, 9.6), (-31.5, 9.6), (-58.5, 10.4)] {
        let f = Frame::at(v(0.0, y, zz));
        for k in 0..4 {
            c.put_flow(
                quarter,
                f.of(Frame::yaw(k as f32 * PI / 2.0, V::default())),
                (y, 1.0),
                z,
            );
        }
        c.put_flow(hub, f, (y, 1.0), z);
        let top = plan::SPRING + HIGH.crown - 0.45;
        let from = y + 2.9;
        let n = ((top - from) / 2.4).round();
        let len = (top - from) / n;
        for i in 0..n as usize {
            let at = from + len * i as f32;
            c.put_scaled(
                link,
                Frame::at(v(0.0, at, zz)),
                v(1.0, len, 1.0),
                (at, len),
                z,
            );
        }
    }
}
