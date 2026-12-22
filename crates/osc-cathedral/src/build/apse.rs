//! The five-sided apse: niches, blind gallery, tall windows, radiating ribs.

use super::church::{Church, Id};
use super::gothic::{
    ArchWall, Kind, Plane, Tracery, arch_path, capital, figure, foils, ring, stroke, window_outline,
};
use super::math::{Frame, V, Y, steps, v};
use super::piers::{Plan, cut};
use super::profile::{Arch, Shaft, cluster, reveal, rib};
use super::vault::{Cell, T, boss, rib_half, web};
use super::wall::{arch_wall, colonnette, face, panes, string_part, surround};
use super::{Bay, RIB_FLOW};
use crate::crumble::Role;
use crate::plan;
use osc_core::cathedral::Zone;
use std::f32::consts::{FRAC_PI_2, PI};

/// Half the angle of a side.
const HALF: f32 = PI / 10.0;
/// Radius of the vault's corners.
const R: f32 = 6.05;
const NICHE: Arch = Arch { w: 1.15, h: 2.1 };
const NICHE_SPRING: f32 = 5.7;
const LIGHT: Arch = Arch { w: 1.28, h: 3.0 };
const LIGHT_SPRING: f32 = 22.0;

fn slim(lod: bool) -> Plan {
    let s = |at: f32, d: f32, r: f32| Shaft {
        at,
        d,
        r,
        lit: true,
    };
    cut(
        cluster(
            0.27,
            &[
                s(180.0, 0.30, 0.13),
                s(135.0, 0.29, 0.085),
                s(225.0, 0.29, 0.085),
                s(98.0, 0.29, 0.07),
                s(262.0, 0.29, 0.07),
            ],
            lod,
        ),
        0.05,
        -1.0,
    )
}

pub fn build(c: &mut Church) {
    let z = Zone::Apse;
    let wall_o = R * HALF.cos() - 0.05;
    let half = (wall_o + 0.35) * HALF.tan();
    let pl = face(wall_o);
    let mut parts: Vec<Id> = vec![];
    // Niche storey.
    let outer = NICHE.offset(0.34);
    parts.extend(arch_wall(
        c,
        "apse lower wall",
        &ArchWall {
            arch: outer.offset(-0.04),
            spring: NICHE_SPRING,
            y: (-0.1, 9.0),
            half,
            thick: 0.5,
            course: 2.9,
        },
        pl,
    ));
    let prof = reveal(&[(0.10, 0.12), (-0.10, 0.23), (-0.28, 0.34)], 0.04, -0.52);
    parts.extend(surround(
        c,
        "niche surround",
        &prof,
        pl,
        outer,
        (0.9, NICHE_SPRING),
        2,
        1,
        &[(0.1, 0.1), (-0.28, 0.34)],
    ));
    // Inside the niche: half a barrel on plain sides, a carved back.
    let (o0, o1) = (wall_o + 0.45, plan::APSE_R + 1.9);
    for g in [1.0f32, -1.0] {
        for (y0, y1) in [(-0.1, 2.9), (2.9, NICHE_SPRING)] {
            parts.push(c.part("niche side", |m| {
                let (a, b) = if g > 0.0 {
                    (1.32, 1.72)
                } else {
                    (-1.72, -1.32)
                };
                m.block(v(o0, y0, a), v(o1, y1, b), v(0.0, 0.0, -g), 0.6, 0.015);
            }));
        }
        parts.push(c.part("niche vault", |m| {
            let a = Arch { w: 1.32, h: 2.4 };
            let f = |u: f32, t: f32, d: f32| {
                let (x, y) = a.offset(d).at(u);
                v(o0 + (o1 - o0) * t, NICHE_SPRING + y, x * g)
            };
            m.slab(
                &steps(0.0, 1.0, 9),
                &steps(0.0, 1.0, 4),
                &|u, t| f(u, t, 0.0),
                &|u, t| f(u, t, 0.2),
                0.015,
            );
        }));
    }
    parts.push(c.part("niche foot", |m| {
        m.block(v(wall_o + 0.02, -0.1, -1.4), v(o1, 0.9, 1.4), Y, 0.5, 0.03);
        let q = face(wall_o + 0.02);
        m.relief = true;
        for x in [-0.72, 0.0, 0.72] {
            stroke(m, &q, &ring((x, 0.45), 0.29, 14), true, 0.04, 0.05);
            foils(m, &q, (x, 0.45), 0.26, 4, 45.0, 0.028, 0.04);
        }
    }));
    let back = c.part("niche back", |m| {
        m.block(
            v(o1 - 0.05, -0.1, -1.45),
            v(o1 + 0.25, 8.4, 1.45),
            v(-1.0, 0.0, 0.0),
            0.6,
            0.015,
        );
        let t = Tracery {
            sill: 1.1,
            spring: 5.6,
            arch: Arch { w: 1.15, h: 2.0 },
            levels: 1,
            foils: 5,
            bar: (0.05, 0.10),
        };
        let q = face(o1 - 0.05);
        m.relief = true;
        t.draw(m, &q, 0.0);
    });
    parts.push(back);
    // String, blind gallery, string.
    let len = half;
    for (y, h) in [(8.95, 0.4), (11.05, 0.42)] {
        for g in [0.0, -len] {
            let id = string_part(c, "apse string", wall_o, y, len, h, 0.22);
            for b in sides() {
                b.put(c, id, v(0.0, 0.0, g));
            }
        }
    }
    parts.push(c.part("apse gallery", |m| {
        m.block(
            v(wall_o + 0.30, 8.95, -half),
            v(wall_o + 0.55, 11.5, half),
            v(-1.0, 0.0, 0.0),
            0.5,
            0.01,
        );
        let q = face(wall_o + 0.12);
        for i in 0..4 {
            let x = (i as f32 - 1.5) * 0.86;
            let a = Arch { w: 0.40, h: 0.62 };
            let p: Vec<_> = window_outline(a, 9.35, 10.2, 7)
                .iter()
                .map(|p| (p.0 + x, p.1))
                .collect();
            stroke(m, &q, &p, false, 0.07, 0.16);
            foils(m, &q, (x, 10.32), 0.32, 3, 90.0, 0.035, 0.06);
        }
        for i in 0..5 {
            colonnette(
                m,
                v(wall_o + 0.06, 9.33, (i as f32 - 2.0) * 0.86 * 0.97),
                0.05,
                0.98,
            );
        }
        m.block(
            v(wall_o + 0.05, 10.85, -half),
            v(wall_o + 0.5, 11.6, half),
            v(-1.0, 0.0, 0.0),
            0.5,
            0.01,
        );
    }));
    // The tall windows.
    let outer = LIGHT.offset(0.36);
    parts.extend(arch_wall(
        c,
        "apse wall",
        &ArchWall {
            arch: outer.offset(-0.04),
            spring: LIGHT_SPRING,
            y: (11.4, 27.3),
            half,
            thick: 0.7,
            course: 2.8,
        },
        pl,
    ));
    let prof = reveal(&[(0.09, 0.13), (-0.11, 0.25), (-0.30, 0.36)], 0.045, -0.62);
    parts.extend(surround(
        c,
        "apse surround",
        &prof,
        pl,
        outer,
        (11.6, LIGHT_SPRING),
        4,
        2,
        &[(0.09, 0.11), (-0.30, 0.36)],
    ));
    parts.push(c.part("apse sill", |m| {
        let f = |u: f32, t: f32, d: f32| {
            v(
                wall_o - 0.04 + 0.6 * t + d,
                11.42 + 0.5 * t - d * 0.5,
                (u * 2.0 - 1.0) * 1.72,
            )
        };
        m.slab(
            &steps(0.0, 1.0, 5),
            &[0.0, 0.5, 1.0],
            &|u, t| f(u, t, 0.0),
            &|u, t| f(u, t, 0.35),
            0.018,
        );
    }));
    let gp = pl.out(-0.45);
    let t = Tracery {
        sill: 11.7,
        spring: LIGHT_SPRING,
        arch: LIGHT,
        levels: 1,
        foils: 6,
        bar: (0.065, 0.12),
    };
    parts.push(c.part("apse tracery", |m| {
        t.draw(m, &gp, 0.0);
        // Transoms: small arches halfway up.
        for g in [-1.0, 1.0] {
            let a = Arch {
                w: LIGHT.w / 2.0,
                h: 0.75,
            };
            for y in [14.9, 18.4] {
                let p: Vec<_> = window_outline(a, y, y, 6)
                    .iter()
                    .map(|p| (p.0 + g * LIGHT.w / 2.0, p.1))
                    .collect();
                stroke(m, &gp, &p[1..p.len() - 1], false, 0.045, 0.09);
                foils(
                    m,
                    &gp,
                    (g * LIGHT.w / 2.0, y + 0.18),
                    LIGHT.w * 0.4,
                    3,
                    90.0,
                    0.03,
                    0.06,
                );
            }
        }
    }));
    parts.extend(panes(
        c,
        "apse glass",
        gp,
        LIGHT.offset(0.03),
        11.7,
        LIGHT_SPRING,
        2,
        0.55,
        9,
    ));

    // Vault cells.
    let cell = Cell {
        w: R * HALF.cos(),
        l: R * HALF.sin(),
        spring: plan::SPRING,
        t: T,
        tz: 0.0,
        wall: Arch {
            w: R * HALF.sin(),
            h: 7.0,
        },
        crown: T.h,
        billow: 0.15,
        flow: RIB_FLOW,
    };
    for g in [1.0, -1.0] {
        parts.extend(web(
            c,
            "apse web",
            &|s, t| cell.along(s, t),
            g,
            6,
            false,
            cell.spring,
            cell.flow,
        ));
        for k in steps(0.0, 1.0, 2).windows(2) {
            parts.push(c.part("wall rib", |m| {
                let q = Plane::new(
                    v(cell.w - 0.02, 0.0, 0.0),
                    v(0.0, 0.0, 1.0),
                    v(1.0, 0.0, 0.0),
                );
                let p = arch_path(
                    &q,
                    cell.wall,
                    plan::SPRING,
                    (k[0], k[1]),
                    6,
                    g > 0.0,
                    plan::SPRING,
                    RIB_FLOW / cell.wall.len(),
                );
                m.sweep(&rib(0.12, 0.24), &p, false);
                m.wire_path(&p, 0.0, 0.24);
            }));
        }
    }
    for b in sides() {
        for id in &parts {
            b.put(c, *id, V::default());
        }
        let (a, e) = (b.f.pt(v(5.75, 0.0, -1.2)), b.f.pt(v(5.75, 0.0, 1.2)));
        // Slanted sides: a row of circles.
        for i in 0..7 {
            let p = a.lerp(e, i as f32 / 6.0)
                + (a.lerp(e, 0.5) - v(0.0, 0.0, plan::APSE_Z)).unit() * 0.35;
            c.round(p, 0.42, b.zone);
            // Part of the wall, not a pillar.
            c.colliders.last_mut().expect("just added").role = Role::Panel;
        }
    }

    // Corner shafts, ribs, the great boss.
    let foot = c.part("apse shaft foot", |m| {
        let p = slim(m.lod);
        let q = super::profile::Prof::poly(&[
            (0.0, -0.05),
            (0.52, -0.05),
            (0.52, 0.16),
            (0.46, 0.24),
            (0.46, 0.4),
            (0.0, 0.4),
        ]);
        m.lathe(V::default(), &q, 8, true);
        m.loft(
            &p,
            &[
                (0.05, 0.38),
                (0.06, 0.46),
                (0.02, 0.52),
                (0.03, 0.6),
                (0.0, 0.66),
                (0.0, 3.0),
            ],
        );
        m.wire_y(&[v(-0.43, 0.4, 0.0), v(-0.43, 3.0, 0.0)]);
    });
    let h = (18.45 - 3.0) / 6.0;
    let shaft = c.part("apse shaft", |m| {
        m.loft(&slim(m.lod), &[(0.0, 0.0), (0.0, h)]);
        m.wire_y(&[v(-0.43, 0.0, 0.0), v(-0.43, h, 0.0)]);
    });
    let cap = c.part("apse capital", |m| {
        let a = 95f32.to_radians();
        capital(
            m,
            &slim(m.lod),
            18.45,
            plan::SPRING + 0.05,
            0.14,
            8,
            (PI - a, PI + a),
            true,
        );
    });
    let ribs = rib_half(
        c,
        "apse rib",
        &rib(0.17, 0.42),
        T,
        plan::SPRING,
        0.0,
        4,
        RIB_FLOW,
        &[(0.0, 0.42)],
    );
    let statue = c.part("apse figure", |m| {
        let f = Frame::facing(v(-1.0, 0.0, 0.0), v(-0.62, 6.6, 0.0));
        super::gothic::corbel(m, f, 0.30, 0.8);
        figure(m, f, 1.7, Kind::Praying, 3);
    });
    let canopy = c.part("canopy", |m| {
        let f = Frame::facing(v(-1.0, 0.0, 0.0), v(-0.55, 8.55, 0.0));
        super::gothic::canopy(m, f, 0.36, 1.7);
    });
    for i in 0..4 {
        let a = (i as f32 - 1.5) * 2.0 * HALF;
        let f = Frame::yaw(FRAC_PI_2 - a, v(0.0, 0.0, plan::APSE_Z));
        let corner = f.of(Frame::at(v(R + 0.12, 0.0, 0.0)));
        c.put(foot, corner, z);
        for k in 0..6 {
            let y = 3.0 + h * k as f32;
            c.put_flow(shaft, corner.of(Frame::at(Y * y)), (y, 1.0), z);
        }
        c.put(cap, corner, z);
        for id in &ribs {
            c.put(*id, f, z);
        }
        c.put(statue, corner, Zone::Furniture);
        c.put(canopy, corner, Zone::Furniture);
        c.round(corner.o, 0.5, z);
    }
    let b = boss(c, 0.8, plan::FLOW_CROWN);
    c.put(
        b,
        Frame::at(v(0.0, plan::SPRING + T.h - 0.05, plan::APSE_Z)),
        z,
    );
}

/// The five sides, left to right.
fn sides() -> Vec<Bay> {
    (0..5)
        .map(|i| {
            let a = (i as f32 - 2.0) * 2.0 * HALF;
            Bay {
                f: Frame::yaw(FRAC_PI_2 - a, v(0.0, 0.0, plan::APSE_Z)),
                st: 1.0,
                zone: Zone::Apse,
            }
        })
        .collect()
}
