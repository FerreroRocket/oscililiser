//! Clustered piers, the shafts that rise from them to the vault, and the crossing piers.

use super::church::Church;
use super::gothic::capital;
use super::math::{Frame, V, Y, v};
use super::mesh::Mesh;
use super::profile::{Prof, ProfPt, Shaft, cluster, cluster_with};
use super::{ARCADE_SPRING, Walls};
use crate::model::material;
use crate::plan;
use osc_core::cathedral::Zone;
use std::f32::consts::PI;

pub type Plan = (Vec<ProfPt>, Vec<(f32, f32)>);

const fn sh(at: f32, d: f32, r: f32, lit: bool) -> Shaft {
    Shaft { at, d, r, lit }
}

/// A nave pier; −x is the nave.
const NAVE: [Shaft; 16] = [
    sh(180.0, 0.78, 0.17, true),
    sh(156.0, 0.77, 0.105, true),
    sh(204.0, 0.77, 0.105, true),
    sh(0.0, 0.78, 0.17, true),
    sh(24.0, 0.77, 0.105, true),
    sh(-24.0, 0.77, 0.105, true),
    sh(90.0, 0.76, 0.17, true),
    sh(66.0, 0.77, 0.105, true),
    sh(114.0, 0.77, 0.105, true),
    sh(-90.0, 0.76, 0.17, true),
    sh(-66.0, 0.77, 0.105, true),
    sh(-114.0, 0.77, 0.105, true),
    sh(45.0, 0.72, 0.13, true),
    sh(135.0, 0.72, 0.13, true),
    sh(-45.0, 0.72, 0.13, true),
    sh(-135.0, 0.72, 0.13, true),
];

/// Cut a plan off at x ≤ `k` (or ≥ when `keep` < 0): the rest is inside a wall.
pub fn cut(mut p: Plan, k: f32, keep: f32) -> Plan {
    for q in &mut p.0 {
        if (q.p.0 - k) * keep < 0.0 {
            q.p.0 = k;
            q.n = (-keep, 0.0);
            q.vein = 0.0;
            q.edge = 0.0;
        }
    }
    for q in &mut p.1 {
        if (q.0 - k) * keep < 0.0 {
            q.0 = k;
        }
    }
    p
}

/// Without fillets, for mouldings that run round it.
fn round(core: f32, s: &[Shaft], lod: bool) -> Plan {
    cluster_with(core, s, if lod { 90.0 } else { 45.0 }, true)
}

fn nave_plan(lod: bool) -> Plan {
    cluster(0.62, &NAVE, lod)
}

/// The three nave shafts with a flat back buried in the wall.
pub fn wall_plan(lod: bool) -> Plan {
    cut(cluster(0.62, &NAVE[..3], lod), -0.30, -1.0)
}

fn crossing_shafts() -> Vec<Shaft> {
    (0..24)
        .map(|i| {
            let big = i % 3 == 0;
            sh(
                i as f32 * 15.0,
                if big { 1.08 } else { 1.05 },
                if big { 0.185 } else { 0.105 },
                true,
            )
        })
        .collect()
}

/// Neon up the lit shafts.
fn lines(m: &mut Mesh, s: &[Shaft], y0: f32, y1: f32, min: f32) {
    for s in s.iter().filter(|s| s.r > min) {
        let (a, c) = s.at.to_radians().sin_cos();
        let d = v(c, 0.0, a) * (s.d + s.r);
        m.wire_y(&[d + Y * y0, d + Y * y1]);
    }
}

/// Moulded foot of a cluster over an octagonal plinth.
fn foot(m: &mut Mesh, plan: &Plan, round: &Plan, r: f32, top: f32) {
    let p = Prof::poly(&[
        (0.0, -0.1),
        (r + 0.10, -0.1),
        (r + 0.10, 0.14),
        (r + 0.04, 0.20),
        (r + 0.04, 0.38),
        (r - 0.02, 0.44),
        (0.0, 0.44),
    ]);
    m.lathe(V::default(), &p, 8, true);
    m.loft(
        round,
        &[
            (0.10, 0.40),
            (0.13, 0.51),
            (0.10, 0.56),
            (0.045, 0.60),
            (0.03, 0.655),
            (0.075, 0.735),
            (0.04, 0.79),
            (0.0, 0.86),
        ],
    );
    m.loft(plan, &[(0.0, 0.85), (0.0, top)]);
}

/// A length of shaft with a ring round it in the middle.
fn ringed(m: &mut Mesh, plan: &Plan, round: &Plan, y0: f32, y1: f32) {
    let c = (y0 + y1) / 2.0;
    m.loft_with(plan, &[(0.0, y0), (0.0, c - 0.13)], true);
    m.loft_with(plan, &[(0.0, c + 0.13), (0.0, y1)], true);
    m.loft_with(
        round,
        &[
            (0.0, c - 0.14),
            (0.035, c - 0.10),
            (0.062, c - 0.02),
            (0.07, c + 0.02),
            (0.035, c + 0.10),
            (0.0, c + 0.14),
        ],
        true,
    );
    // Its two beds.
    m.loft(plan, &[(0.0, y0), (0.0, y0 + 0.01)]);
    m.loft(plan, &[(0.0, y1 - 0.01), (0.0, y1)]);
}

pub fn build(c: &mut Church, w: &Walls) {
    let big = crossing_shafts();
    let drum = 1.75;
    // Nave piers.
    let base = c.part("pier foot", |m| {
        foot(m, &nave_plan(m.lod), &round(0.62, &NAVE, m.lod), 0.98, 1.3);
        lines(m, &NAVE, 0.44, 1.3, 0.15);
        lines(m, &NAVE[1..3], 0.44, 1.3, 0.0);
    });
    let mid = c.part("pier drum", |m| {
        m.loft(&nave_plan(m.lod), &[(0.0, 0.0), (0.0, drum)]);
        lines(m, &NAVE, 0.0, drum, 0.15);
        lines(m, &NAVE[1..3], 0.0, drum, 0.0);
    });
    let ring = c.part("pier ring", |m| {
        ringed(m, &nave_plan(m.lod), &round(0.62, &NAVE, m.lod), 0.0, drum);
        lines(m, &NAVE, 0.0, drum, 0.15);
        lines(m, &NAVE[1..3], 0.0, drum, 0.0);
    });
    let top = 1.3 + 2.0 * drum;
    let cap = c.part("pier capital", |m| {
        let y0 = ARCADE_SPRING - 0.85;
        m.loft(&nave_plan(m.lod), &[(0.0, top), (0.0, y0)]);
        let p = nave_plan(true);
        let a = 141f32.to_radians();
        capital(m, &p, y0, ARCADE_SPRING, 0.20, 15, (-a, a), true);
    });
    // Shafts up the wall.
    let from = ARCADE_SPRING - 0.85;
    let shaft_h = (18.30 - from) / 5.0;
    let shaft = c.part("wall shaft", |m| {
        m.loft(&wall_plan(m.lod), &[(0.0, 0.0), (0.0, shaft_h)]);
        lines(m, &NAVE[..3], 0.0, shaft_h, 0.0);
    });
    let shaft_ring = c.part("wall shaft ring", |m| {
        ringed(
            m,
            &wall_plan(m.lod),
            &cut(round(0.62, &NAVE[..3], m.lod), -0.30, -1.0),
            0.0,
            shaft_h,
        );
        lines(m, &NAVE[..3], 0.0, shaft_h, 0.0);
    });
    let shaft_cap = c.part("vault capital", |m| {
        let a = 72f32.to_radians();
        capital(
            m,
            &wall_plan(true),
            18.30,
            plan::SPRING + 0.05,
            0.19,
            6,
            (PI - a, PI + a),
            true,
        );
    });
    let mut pier = |f: Frame, lower: bool, zone: Zone, wall: Zone| {
        if lower {
            c.put(base, f, zone);
            c.put_flow(mid, f.of(Frame::at(Y * 1.3)), (1.3, 1.0), zone);
            c.put_flow(
                ring,
                f.of(Frame::at(Y * (1.3 + drum))),
                (1.3 + drum, 1.0),
                zone,
            );
            c.put(cap, f, zone);
            c.round(f.o, 1.02);
        }
        for i in 0..5 {
            let y = from + shaft_h * i as f32;
            let id = if i == 3 { shaft_ring } else { shaft };
            c.put_flow(
                id,
                f.of(Frame::at(Y * y)),
                (y, 1.0),
                if i == 0 { zone } else { wall },
            );
        }
        c.put(shaft_cap, f, wall);
    };
    let half = plan::NAVE_HALF;
    for (g, turn, wall) in [(1.0, 0.0, Zone::NaveWallR), (-1.0, PI, Zone::NaveWallL)] {
        for i in 0..plan::NAVE_BAYS {
            let z = -(i as f32) * plan::BAY;
            pier(
                Frame::yaw(turn, v(g * half, 0.0, z)),
                true,
                Zone::Piers,
                wall,
            );
        }
        for i in 1..=plan::CHOIR_BAYS {
            let z = plan::CROSSING_Z1 - i as f32 * plan::BAY;
            pier(
                Frame::yaw(turn, v(g * half, 0.0, z)),
                true,
                Zone::Apse,
                Zone::Apse,
            );
        }
        // Transept: the middle and the end of each arm.
        for bay in w.transept_open.iter().filter(|b| b.f.o.0 * g > 0.0) {
            let len = plan::BAY * bay.st;
            for (k, east) in [(0, false), (1, false), (0, true), (1, true)] {
                let turn = if east { PI / 2.0 } else { -PI / 2.0 };
                let z = if east {
                    plan::CROSSING_Z1
                } else {
                    plan::CROSSING_Z0
                };
                let x = g * (half + len * (k + 1) as f32);
                pier(
                    Frame::yaw(turn, v(x, 0.0, z)),
                    true,
                    Zone::Crossing,
                    Zone::Crossing,
                );
            }
        }
    }

    // Crossing piers: one great cluster from the floor to the vault.
    let foot_c = c.part("crossing foot", |m| {
        let s = crossing_shafts();
        foot(
            m,
            &cluster(0.93, &s, m.lod),
            &round(0.93, &s, m.lod),
            1.32,
            1.3,
        );
        lines(m, &crossing_shafts(), 0.44, 1.3, 0.15);
    });
    let h = (18.2 - 1.3) / 8.0;
    let half_drum = |ring: bool| {
        let big = big.clone();
        move |m: &mut Mesh| {
            let p = cluster(0.93, &big, m.lod);
            if ring {
                ringed(m, &p, &round(0.93, &big, m.lod), 0.0, h);
            } else {
                m.loft(&p, &[(0.0, 0.0), (0.0, h)]);
            }
            lines(m, &big, 0.0, h, 0.15);
        }
    };
    let drum_c = c.part("crossing drum", half_drum(false));
    let ring_c = c.part("crossing ring", half_drum(true));
    let cap_c = c.part("crossing capital", |m| {
        let p = cluster(0.93, &crossing_shafts(), true);
        capital(
            m,
            &p,
            18.2,
            plan::SPRING + 0.05,
            0.24,
            26,
            (0.0, 2.0 * PI),
            true,
        );
    });
    for x in [-half, half] {
        for z in [plan::CROSSING_Z0, plan::CROSSING_Z1] {
            let f = Frame::at(v(x, 0.0, z));
            c.put(foot_c, f, Zone::Crossing);
            for i in 0..8 {
                let y = 1.3 + h * i as f32;
                let id = if i == 2 || i == 5 { ring_c } else { drum_c };
                c.put_flow(id, f.of(Frame::at(Y * y)), (y, 1.0), Zone::Crossing);
            }
            c.put(cap_c, f, Zone::Crossing);
            c.round(f.o, 1.36);
        }
    }
    let _ = material::STONE;
}
