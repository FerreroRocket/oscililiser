//! Aisles, side chapels off them, and the choir's chapels.

use super::church::{Church, Id};
use super::gothic::{
    ArchWall, Kind, Plane, Tracery, arch_path, canopy, capital, figure, gable, pinnacle, stroke,
    window_outline,
};
use super::math::{Frame, V, Y, steps, v};
use super::mesh::Mesh;
use super::piers::{Plan, cut};
use super::profile::{Arch, Prof, Shaft, cluster, reveal, rib};
use super::vault::{Cell, Vault};
use super::wall::{arch_wall, colonnette, face, string_part, surround};
use super::{Bay, OUTER, Walls};
use crate::model::material;
use crate::plan;
use osc_core::cathedral::Zone;
use std::f32::consts::PI;

const SPRING: f32 = plan::AISLE_VAULT.0;
/// Inner corner line of the aisle vault on the nave side.
const INNER: f32 = 7.07;
/// The chapel's opening.
const OPEN: Arch = Arch { w: 2.35, h: 3.5 };
const OPEN_SPRING: f32 = 4.9;

fn cell() -> Cell {
    Cell {
        w: (OUTER - INNER) / 2.0,
        l: 3.5,
        spring: SPRING,
        t: Arch {
            w: (OUTER - INNER) / 2.0,
            h: 3.7,
        },
        tz: 3.5,
        wall: Arch { w: 3.5, h: 3.75 },
        crown: plan::AISLE_VAULT.1 - SPRING,
        billow: 0.12,
        flow: 5.0,
    }
}

fn respond(lod: bool) -> Plan {
    let s = |at: f32, d: f32, r: f32| Shaft {
        at,
        d,
        r,
        lit: r > 0.07,
    };
    let shafts = [
        s(180.0, 0.32, 0.12),
        s(140.0, 0.31, 0.085),
        s(220.0, 0.31, 0.085),
        s(105.0, 0.30, 0.10),
        s(255.0, 0.30, 0.10),
        s(75.0, 0.28, 0.06),
        s(285.0, 0.28, 0.06),
    ];
    cut(cluster(0.27, &shafts, lod), 0.12, -1.0)
}

/// An altar table with a carved front, a reredos and a figure, standing against a wall behind (−Z).
fn small_altar(m: &mut Mesh, kind: Kind, seed: u32) {
    let n = v(0.0, 0.0, 1.0);
    m.block(v(-1.35, -0.05, -0.1), v(1.35, 0.16, 1.35), Y, 0.6, 0.02);
    m.block(v(-1.0, 0.1, 0.05), v(1.0, 1.02, 0.80), n, 0.4, 0.015);
    m.with(material::MARBLE, |m| {
        m.block(v(-1.1, 1.02, 0.0), v(1.1, 1.12, 0.90), Y, 0.5, 0.02);
    });
    let q = Plane::new(v(0.0, 0.0, 0.80), v(1.0, 0.0, 0.0), n);
    m.relief = true;
    for i in 0..5 {
        let x = (i as f32 - 2.0) * 0.39;
        let a = Arch { w: 0.15, h: 0.22 };
        let p: Vec<_> = window_outline(a, 0.22, 0.66, 5)
            .iter()
            .map(|p| (p.0 + x, p.1))
            .collect();
        stroke(m, &q, &p, true, 0.028, 0.04);
    }
    m.relief = false;
    // Reredos: three gabled niches with gold figures.
    m.block(v(-1.05, 1.12, 0.0), v(1.05, 1.36, 0.42), n, 0.5, 0.015);
    for (i, h) in [(-1.0f32, 1.0f32), (0.0, 1.45), (1.0, 1.0)] {
        let x = i * 0.68;
        m.block(
            v(x - 0.32, 1.3, 0.0),
            v(x + 0.32, 1.36 + h, 0.10),
            n,
            0.5,
            0.01,
        );
        for g in [-1.0, 1.0] {
            colonnette(m, v(x + g * 0.29, 1.36, 0.30), 0.028, h);
        }
        let pl = Plane::new(v(x, 0.0, 0.30), v(1.0, 0.0, 0.0), n);
        gable(m, &pl, 0.32, 1.36 + h, 0.62, 0.032, Some(0.0));
        m.with(material::GOLD, |m| {
            let k = if i == 0.0 {
                kind
            } else {
                [Kind::Book, Kind::Praying][(seed as usize) % 2]
            };
            figure(
                m,
                Frame::at(v(x, 1.36, 0.22)),
                h * 0.80,
                k,
                seed + (i + 1.0) as u32,
            );
        });
    }
    for g in [-1.0, 1.0] {
        pinnacle(m, v(g * 1.04, 1.2, 0.2), 0.075, 1.3, 0.75);
    }
}

/// A large figure on a pedestal under a canopy, against a wall behind (−Z).
fn shrine(m: &mut Mesh, kind: Kind, seed: u32) {
    let p = Prof::poly(&[
        (0.0, -0.05),
        (0.92, -0.05),
        (0.92, 0.18),
        (0.80, 0.24),
        (0.66, 0.32),
        (0.60, 0.42),
        (0.60, 0.95),
        (0.66, 1.05),
        (0.76, 1.12),
        (0.76, 1.24),
        (0.0, 1.24),
    ]);
    m.lathe(v(0.0, 0.0, 0.8), &p, 8, true);
    figure(m, Frame::at(v(0.0, 1.24, 0.8)), 2.25, kind, seed);
    canopy(m, Frame::at(v(0.0, 3.95, 0.65)), 0.68, 2.6);
}

struct Chapel {
    walls: Vec<Id>,
    /// Drawn half; placed twice.
    room: Vec<(Id, Option<f32>)>,
    altars: Vec<Id>,
}

fn room(c: &mut Church) -> Vec<(Id, Option<f32>)> {
    let mut out = vec![];
    let arch = Arch { w: 2.9, h: 4.1 };
    let sp = 5.0;
    let (o0, o1) = (OUTER + 0.55, plan::CHAPEL_BACK + 0.1);
    for g in [1.0f32, -1.0] {
        for (y0, y1) in [(-0.1, 2.5), (2.5, sp)] {
            for w in steps(o0, o1, 1).windows(2) {
                out.push((
                    c.part("chapel side", |m| {
                        let (a, b) = if g > 0.0 { (2.9, 3.48) } else { (-3.48, -2.9) };
                        m.block(v(w[0], y0, a), v(w[1], y1, b), v(0.0, 0.0, -g), 0.6, 0.018);
                        m.relief = true;
                        // A blind arch on each upper stone, a panel below.
                        let q = Plane::new(v(0.0, 0.0, 2.9 * g), v(1.0, 0.0, 0.0), v(0.0, 0.0, -g));
                        for mid in [w[0] * 0.75 + w[1] * 0.25, w[0] * 0.25 + w[1] * 0.75] {
                            let pts: Vec<_> = if y0 < 0.0 {
                                vec![
                                    (mid - 0.7, 0.5),
                                    (mid + 0.7, 0.5),
                                    (mid + 0.7, 2.2),
                                    (mid - 0.7, 2.2),
                                ]
                            } else {
                                window_outline(Arch { w: 0.7, h: 1.0 }, 2.75, 3.75, 7)
                                    .iter()
                                    .map(|p| (p.0 + mid, p.1))
                                    .collect()
                            };
                            stroke(m, &q, &pts, true, 0.045, 0.07);
                        }
                    }),
                    None,
                ));
            }
        }
        // Pointed barrel.
        for s in steps(0.0, 1.0, 3).windows(2) {
            out.push((
                c.part("chapel vault", |m| {
                    let f = |u: f32, t: f32, d: f32| {
                        let (x, y) = arch.offset(d).at(s[0] + (s[1] - s[0]) * u);
                        v(o0 + (o1 - o0) * t, sp + y, x * g)
                    };
                    m.slab(
                        &steps(0.0, 1.0, 4),
                        &steps(0.0, 1.0, 5),
                        &|u, t| f(u, t, 0.0),
                        &|u, t| f(u, t, 0.22),
                        0.018,
                    );
                }),
                None,
            ));
        }
        for o in [o0 + 0.15, 15.3, plan::CHAPEL_BACK - 0.1] {
            out.push((
                c.part("chapel rib", |m| {
                    let pl = Plane::new(v(o, 0.0, 0.0), v(0.0, 0.0, 1.0), v(-1.0, 0.0, 0.0));
                    let prof = rib(0.10, 0.22);
                    let p = arch_path(&pl, arch, sp, (0.0, 1.0), 6, g > 0.0, sp, 1.0);
                    m.sweep(&prof, &p, false);
                    m.wire_path(&p, 0.0, 0.22);
                    let j = super::gothic::jamb_path(&pl, g * arch.w, 0.0, sp);
                    m.sweep(&prof, &j, false);
                    m.wire_path(&j, 0.0, 0.22);
                }),
                None,
            ));
        }
    }
    // Back wall: blocks with a tall blind window.
    let q = face(plan::CHAPEL_BACK);
    for (y0, y1) in [(-0.1, 2.4), (2.4, 4.9), (4.9, 7.2), (7.2, 9.6)] {
        for g in [-1.0f32, 1.0] {
            out.push((
                c.part("chapel back", |m| {
                    let (a, b) = if g > 0.0 { (0.0, 3.2) } else { (-3.2, 0.0) };
                    m.block(
                        v(plan::CHAPEL_BACK, y0, a),
                        v(plan::CHAPEL_BACK + 0.5, y1, b),
                        v(-1.0, 0.0, 0.0),
                        0.6,
                        0.018,
                    );
                }),
                None,
            ));
        }
    }
    out.push((
        c.part("chapel tracery", |m| {
            let t = Tracery {
                sill: 2.7,
                spring: 5.4,
                arch: Arch { w: 1.7, h: 2.8 },
                levels: 2,
                foils: 5,
                bar: (0.06, 0.12),
            };
            m.relief = true;
            t.draw(m, &q, 0.0);
            stroke(
                m,
                &q,
                &window_outline(t.arch, t.sill, t.spring, 10),
                true,
                0.10,
                0.20,
            );
        }),
        None,
    ));
    out
}

fn chapel(c: &mut Church) -> Chapel {
    let pl = face(OUTER);
    let outer = OPEN.offset(0.5);
    let mut walls = arch_wall(
        c,
        "aisle wall",
        &ArchWall {
            arch: outer.offset(-0.05),
            spring: OPEN_SPRING,
            y: (-0.1, 11.4),
            half: 3.5,
            thick: 0.6,
            course: 2.5,
        },
        pl,
    );
    let prof = reveal(&[(0.12, 0.17), (-0.12, 0.33), (-0.34, 0.5)], 0.055, -0.62);
    walls.extend(surround(
        c,
        "chapel surround",
        &prof,
        pl,
        outer,
        (0.42, OPEN_SPRING),
        2,
        2,
        &[(0.12, 0.15), (-0.34, 0.5)],
    ));
    for g in [-1.0f32, 1.0] {
        walls.push(c.part("chapel plinth", |m| {
            let (a, b) = if g > 0.0 {
                (OPEN.w - 0.06, 3.1)
            } else {
                (-3.1, -OPEN.w + 0.06)
            };
            m.block(
                v(OUTER - 0.18, -0.1, a),
                v(OUTER + 0.66, 0.36, b),
                Y,
                0.4,
                0.03,
            );
            let (a, b) = if g > 0.0 {
                (OPEN.w - 0.02, 3.0)
            } else {
                (-3.0, -OPEN.w + 0.02)
            };
            m.block(
                v(OUTER - 0.15, 0.3, a),
                v(OUTER + 0.64, 0.46, b),
                Y,
                0.4,
                0.04,
            );
        }));
    }
    let room = room(c);
    let mut altars = vec![];
    // Drawn facing +Z against z = 0; turned to stand at the chapel's back.
    let turn = Frame::yaw(-PI / 2.0, v(plan::CHAPEL_BACK - 0.02, 0.0, 0.0));
    for (i, kind) in [Kind::Book, Kind::Angel, Kind::Staff]
        .into_iter()
        .enumerate()
    {
        altars.push(c.part("chapel altar", |m| {
            m.placed(turn, v(1.0, 1.0, 1.0), |m| small_altar(m, kind, i as u32))
        }));
        altars.push(c.part("shrine", |m| {
            m.placed(turn, v(1.0, 1.0, 1.0), |m| shrine(m, kind, 5 + i as u32))
        }));
    }
    Chapel {
        walls,
        room,
        altars,
    }
}

pub fn build(c: &mut Church, w: &Walls) {
    let vault = Vault::new(c, cell(), 3, 0.62);
    let ch = chapel(c);
    let sp = c.part("aisle respond", |m| {
        let p = respond(m.lod);
        let foot = Prof::poly(&[
            (0.0, -0.05),
            (0.54, -0.05),
            (0.54, 0.16),
            (0.48, 0.24),
            (0.48, 0.36),
            (0.0, 0.36),
        ]);
        m.lathe(V::default(), &foot, 8, true);
        m.loft(
            &p,
            &[
                (0.05, 0.34),
                (0.06, 0.42),
                (0.02, 0.48),
                (0.035, 0.55),
                (0.0, 0.62),
                (0.0, 3.4),
            ],
        );
        m.wire_y(&[v(-0.44, 0.4, 0.0), v(-0.44, 3.4, 0.0)]);
    });
    let sp2 = c.part("aisle respond", |m| {
        let p = respond(m.lod);
        m.loft(&p, &[(0.0, 3.4), (0.0, 6.45)]);
        m.wire_y(&[v(-0.44, 3.4, 0.0), v(-0.44, 6.45, 0.0)]);
        let a = 100f32.to_radians();
        capital(m, &p, 6.4, SPRING + 0.03, 0.13, 8, (PI - a, PI + a), true);
    });
    let string = string_part(c, "aisle string", OUTER, 2.35, 3.5, 0.3, 0.16);
    let _ = string;
    let centre = (OUTER + INNER) / 2.0;
    let mid = v(centre, 0.0, 0.0);
    let shut = shut_wall(c);
    for (i, bay) in w.nave.iter().enumerate() {
        let left = i >= plan::NAVE_BAYS;
        let zone = if left { Zone::AisleL } else { Zone::AisleR };
        let bay = Bay { zone, ..*bay };
        vault.bay(c, bay.f.of(Frame::at(mid)), 1.0, zone);
        // The transverse arch and respond on the bay's west side; the last bay has one on both.
        let west = if left { -3.5 } else { 3.5 };
        let mut sides = vec![west];
        if i % plan::NAVE_BAYS == plan::NAVE_BAYS - 1 {
            sides.push(-west);
        }
        for z in sides {
            vault.arch(c, bay.f.of(Frame::at(mid + v(0.0, 0.0, z))), zone);
            for id in [sp, sp2] {
                bay.put(c, id, v(OUTER + 0.10, 0.0, z));
            }
            c.round(bay.f.pt(v(OUTER, 0.0, z)), 0.5);
        }
        for id in &ch.walls {
            bay.put(c, *id, V::default());
        }
        for (id, turn) in &ch.room {
            match turn {
                Some(x) => bay.put_turned(c, *id, *x),
                None => bay.put(c, *id, V::default()),
            }
        }
        let k = i % plan::NAVE_BAYS;
        let id = ch.altars[(k + usize::from(left) * 3) % ch.altars.len()];
        let b2 = Bay {
            zone: Zone::Furniture,
            ..bay
        };
        b2.put(c, id, V::default());
        // Colliders: the wall either side of the opening, the chapel's box, the altar.
        let mut wall = |a: V, b: V| c.wall(bay.f.pt(a), bay.f.pt(b));
        for g in [-1.0f32, 1.0] {
            wall(
                v(OUTER - 0.1, 0.0, g * OPEN.w),
                v(OUTER + 0.7, 0.0, g * 3.5),
            );
            wall(v(OUTER, 0.0, g * 2.8), v(plan::CHAPEL_BACK, 0.0, g * 3.5));
        }
        wall(
            v(plan::CHAPEL_BACK - 0.05, 0.0, -3.5),
            v(plan::CHAPEL_BACK + 0.8, 0.0, 3.5),
        );
        wall(v(15.62, 0.0, -1.3), v(plan::CHAPEL_BACK, 0.0, 1.3));
    }
    // Choir chapels: one bay deep, closed on three sides.
    for (i, bay) in w.choir.iter().enumerate() {
        vault.bay(c, bay.f.of(Frame::at(mid)), 1.0, bay.zone);
        for z in [-3.5, 3.5] {
            vault.arch(
                c,
                bay.f.of(Frame::at(mid + v(0.0, 0.0, z * 0.93))),
                bay.zone,
            );
        }
        for (id, d) in &shut {
            bay.put(c, *id, *d);
        }
        let id = ch.altars[(i * 2 + usize::from(i > 1)) % ch.altars.len()];
        let b2 = Bay {
            zone: Zone::Furniture,
            ..*bay
        };
        b2.put(c, id, v(OUTER - plan::CHAPEL_BACK, 0.0, 0.0));
        let mut wall = |a: V, b: V| c.wall(bay.f.pt(a), bay.f.pt(b));
        for g in [-1.0f32, 1.0] {
            wall(v(6.9, 0.0, g * 3.2), v(OUTER, 0.0, g * 3.5));
        }
        wall(v(OUTER - 0.05, 0.0, -3.5), v(OUTER + 0.6, 0.0, 3.5));
        wall(v(OUTER - 1.38, 0.0, -1.3), v(OUTER, 0.0, 1.3));
    }
}

/// Side and back walls of a choir chapel.
fn shut_wall(c: &mut Church) -> Vec<(Id, V)> {
    let mut out = vec![];
    for g in [1.0f32, -1.0] {
        for (y0, y1) in [(-0.1, 2.7), (2.7, 5.6), (5.6, 8.4), (8.4, 11.4)] {
            for w in steps(7.0, OUTER + 0.1, 2).windows(2) {
                out.push((
                    c.part("choir chapel side", |m| {
                        let (a, b) = if g > 0.0 {
                            (3.24, 3.49)
                        } else {
                            (-3.49, -3.24)
                        };
                        m.block(v(w[0], y0, a), v(w[1], y1, b), v(0.0, 0.0, -g), 0.7, 0.018);
                        m.relief = true;
                        if y0 < 5.0 {
                            let q = Plane::new(
                                v(0.0, 0.0, 3.24 * g),
                                v(1.0, 0.0, 0.0),
                                v(0.0, 0.0, -g),
                            );
                            let mid = (w[0] + w[1]) / 2.0;
                            for x in [-0.72, 0.72] {
                                let p: Vec<_> =
                                    window_outline(Arch { w: 0.55, h: 0.8 }, y0 + 0.4, y1 - 1.1, 6)
                                        .iter()
                                        .map(|p| (p.0 + mid + x, p.1))
                                        .collect();
                                stroke(m, &q, &p, true, 0.045, 0.07);
                            }
                        }
                    }),
                    V::default(),
                ));
            }
        }
    }
    for (y0, y1) in [(-0.1, 2.7), (2.7, 5.6), (5.6, 8.4), (8.4, 11.4)] {
        for g in [-1.0f32, 1.0] {
            out.push((
                c.part("choir chapel back", |m| {
                    let (a, b) = if g > 0.0 { (0.0, 3.5) } else { (-3.5, 0.0) };
                    m.block(
                        v(OUTER, y0, a),
                        v(OUTER + 0.5, y1, b),
                        v(-1.0, 0.0, 0.0),
                        0.7,
                        0.018,
                    );
                }),
                V::default(),
            ));
        }
    }
    out.push((
        c.part("choir chapel tracery", |m| {
            let q = face(OUTER);
            let t = Tracery {
                sill: 2.7,
                spring: 6.2,
                arch: Arch { w: 1.9, h: 3.0 },
                levels: 2,
                foils: 5,
                bar: (0.06, 0.12),
            };
            m.relief = true;
            t.draw(m, &q, 0.0);
            stroke(
                m,
                &q,
                &window_outline(t.arch, t.sill, t.spring, 10),
                true,
                0.10,
                0.20,
            );
        }),
        V::default(),
    ));
    out
}
