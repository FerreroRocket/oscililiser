//! The west wall with portal, organ and rose; the ends of the transept.

use super::church::{Church, Id};
use super::gothic::{
    ArchWall, Kind, Plane, Tracery, canopy, figure, foils, gable, glass, pinnacle, ring, stroke,
    window_outline,
};
use super::math::{Frame, V, Y, mix, steps, v};
use super::mesh::{Mesh, Pt};
use super::profile::{Arch, Prof, bar, reveal, string};
use super::wall::{arch_wall, colonnette, face, panes, surround};
use super::{Bay, CROSS};
use crate::model::material;
use crate::plan;
use osc_core::cathedral::Zone;
use std::f32::consts::{PI, TAU};

/// The west wall's inner face, seen from the nave.
const WEST: Plane = Plane::new(v(0.0, 0.0, -0.06), v(1.0, 0.0, 0.0), v(0.0, 0.0, -1.0));
const ROSE: (f32, f32) = (0.0, 20.6);
const ROSE_R: f32 = 4.0;

pub fn build(c: &mut Church) {
    west(c);
    organ(c);
    transept(c);
}

/// A plain wall stone in a plane, `thick` deep, face at the plane.
fn stone(m: &mut Mesh, pl: &Plane, (x0, x1): (f32, f32), (y0, y1): (f32, f32), thick: f32) {
    let n = pl.n * thick;
    let f = |u: f32, t: f32| pl.at(mix(x0, x1, u), mix(y0, y1, t));
    let k = |l: f32| steps(0.0, 1.0, ((l / 0.6).round() as usize).max(1));
    m.slab(&k(x1 - x0), &k(y1 - y0), &f, &|u, t| f(u, t) - n, 0.018);
}

fn west(c: &mut Church) {
    let z = Zone::West;
    let mut ids: Vec<Id> = vec![];
    // Portal.
    let open = Arch { w: 1.55, h: 2.9 };
    let outer = open.offset(0.75);
    ids.extend(arch_wall(
        c,
        "portal wall",
        &ArchWall {
            arch: outer.offset(-0.05),
            spring: 3.3,
            y: (-0.1, 8.0),
            half: 3.3,
            thick: 1.0,
            course: 2.6,
        },
        WEST,
    ));
    let prof = reveal(
        &[
            (0.14, 0.15),
            (-0.06, 0.30),
            (-0.26, 0.45),
            (-0.46, 0.60),
            (-0.66, 0.75),
        ],
        0.05,
        -0.95,
    );
    ids.extend(surround(
        c,
        "portal surround",
        &prof,
        WEST,
        outer,
        (-0.05, 3.3),
        2,
        2,
        &[(0.14, 0.13), (-0.26, 0.45), (-0.66, 0.75)],
    ));
    let q = WEST.out(-0.78);
    for g in [-1.0f32, 1.0] {
        ids.push(c.part("door", |m| {
            m.with(material::WOOD, |m| {
                let (a, b) = if g > 0.0 { (0.0, 1.62) } else { (-1.62, 0.0) };
                stone(m, &q, (a, b), (-0.05, 3.5), 0.12);
                for (y0, y1) in [(0.2, 1.5), (1.65, 3.2)] {
                    let mid = g * 0.8;
                    let p: Vec<_> = window_outline(Arch { w: 0.52, h: 0.5 }, y0, y1 - 0.5, 5)
                        .iter()
                        .map(|p| (p.0 + mid, p.1))
                        .collect();
                    stroke(m, &q, &p, true, 0.05, 0.05);
                }
            });
            m.with(material::GOLD, |m| {
                for y in [0.12, 1.58, 3.3] {
                    let p = [q.at(g * 0.05, y), q.at(g * 1.5, y)].map(|p| Pt::new(p, Y, q.n));
                    m.sweep(&bar(0.035, 0.03), &p, false);
                }
                m.ball(q.at(g * 0.16, 1.45) + q.n * 0.06, v(0.05, 0.05, 0.05), 8);
            });
        }));
    }
    ids.push(c.part("tympanum", |m| {
        let a = Arch { w: 1.62, h: 3.0 };
        let p = window_outline(a, 3.42, 3.42, 8);
        for (d, n) in [(0.0, q.n), (-0.3, -q.n)] {
            let pts: Vec<V> = p.iter().map(|p| q.out(d).at(p.0, p.1)).collect();
            m.face(&pts, n);
        }
        m.relief = true;
        stroke(m, &q, &[(-1.6, 3.5), (1.6, 3.5)], false, 0.09, 0.10);
        stroke(m, &q, &ring((0.0, 4.95), 0.62, 20), true, 0.05, 0.08);
        foils(m, &q, (0.0, 4.95), 0.58, 6, 90.0, 0.035, 0.06);
        m.with(material::GOLD, |m| {
            for (x, h, k) in [
                (0.0, 1.25, Kind::Praying),
                (-0.62, 0.95, Kind::Angel),
                (0.62, 0.95, Kind::Angel),
            ] {
                figure(m, Frame::facing(q.n, q.at(x, 3.6) + q.n * 0.12), h, k, 11);
            }
        });
    }));
    // Either side of the portal, and the wall behind the organ.
    let cols = [-6.4, -3.3, 0.0, 3.3, 6.4];
    for y in [(-0.1, 2.6), (2.6, 5.3), (5.3, 8.0)] {
        for x in [(-6.4, -3.3), (3.3, 6.4)] {
            ids.push(c.part("west wall", |m| {
                stone(m, &WEST, x, y, 0.9);
                let mid = (x.0 + x.1) / 2.0 - x.0.signum() * 0.35;
                m.relief = true;
                if y.0 < 5.0 {
                    for g in [-0.55, 0.55] {
                        let p: Vec<_> = window_outline(
                            Arch { w: 0.45, h: 0.7 },
                            y.0.max(0.0) + 0.35,
                            y.1 - 1.0,
                            6,
                        )
                        .iter()
                        .map(|p| (p.0 + mid + g, p.1))
                        .collect();
                        stroke(m, &WEST, &p, true, 0.05, 0.09);
                    }
                }
            }));
        }
    }
    for y in steps(8.0, 15.3, 3).windows(2) {
        for x in cols.windows(2) {
            ids.push(c.part("west wall", |m| {
                stone(m, &WEST, (x[0], x[1]), (y[0], y[1]), 0.9)
            }));
        }
    }
    // Round the rose: from the ring to a rectangle.
    let (x, y0, y1) = (6.4, 15.3, 27.7);
    let mut rim = vec![];
    for (a, b) in [
        ((-x, y0), (x, y0)),
        ((x, y0), (x, y1)),
        ((x, y1), (-x, y1)),
        ((-x, y1), (-x, y0)),
    ] {
        for t in [0.0, 1.0 / 3.0, 2.0 / 3.0] {
            rim.push((mix(a.0, b.0, t), mix(a.1, b.1, t)));
        }
    }
    for i in 0..rim.len() {
        let (a, b) = (rim[i], rim[(i + 1) % rim.len()]);
        ids.push(c.part("rose wall", |m| {
            let f = |u: f32, t: f32| {
                let o = (mix(a.0, b.0, u), mix(a.1, b.1, u));
                let d = (o.0 - ROSE.0, o.1 - ROSE.1);
                let l = d.0.hypot(d.1);
                let k = (ROSE_R + 0.55) / l;
                WEST.at(mix(ROSE.0 + d.0 * k, o.0, t), mix(ROSE.1 + d.1 * k, o.1, t))
            };
            m.slab(
                &steps(0.0, 1.0, 7),
                &steps(0.0, 1.0, 4),
                &f,
                &|u, t| f(u, t) + v(0.0, 0.0, 0.9),
                0.018,
            );
        }));
    }
    for id in ids {
        c.put(id, Frame::at(V::default()), z);
    }
    rose(c);
    // West ends of the aisles, each with a window.
    let pl = WEST;
    let light = Arch { w: 1.3, h: 2.3 };
    let outer = light.offset(0.36);
    let mut side = arch_wall(
        c,
        "aisle end wall",
        &ArchWall {
            arch: outer.offset(-0.05),
            spring: 6.0,
            y: (-0.1, 11.6),
            half: 3.62,
            thick: 0.8,
            course: 2.6,
        },
        pl,
    );
    let prof = reveal(&[(0.09, 0.13), (-0.11, 0.25), (-0.30, 0.36)], 0.045, -0.62);
    side.extend(surround(
        c,
        "aisle window surround",
        &prof,
        pl,
        outer,
        (3.0, 6.0),
        1,
        1,
        &[(0.09, 0.11), (-0.30, 0.36)],
    ));
    side.push(c.part("aisle window sill", |m| {
        let half = outer.w - 0.06;
        stone(m, &pl, (-half, half), (-0.1, 3.0), 0.8);
        let s = v(0.0, 0.0, -1.0);
        let p = [-half - 0.1, half + 0.1].map(|x| Pt::new(pl.at(x, 2.86), s, Y).flow(2.9));
        m.sweep(&string(0.3, 0.2), &p, false);
        m.wire_path(&p, 0.2, 0.2);
        m.relief = true;
        for x in [-0.8, 0.0, 0.8] {
            let q: Vec<_> = window_outline(Arch { w: 0.33, h: 0.55 }, 0.4, 1.8, 6)
                .iter()
                .map(|p| (p.0 + x, p.1))
                .collect();
            stroke(m, &pl, &q, true, 0.045, 0.08);
        }
    }));
    let gp = pl.out(-0.45);
    let t = Tracery {
        sill: 2.95,
        spring: 6.0,
        arch: light,
        levels: 1,
        foils: 5,
        bar: (0.06, 0.11),
    };
    side.push(c.part("aisle window tracery", |m| t.draw(m, &gp, 0.0)));
    side.extend(panes(
        c,
        "aisle window glass",
        gp,
        light.offset(0.03),
        2.95,
        6.0,
        2,
        0.5,
        4,
    ));
    for g in [-1.0, 1.0] {
        for id in &side {
            c.put(*id, Frame::at(v(g * 10.05, 0.0, 0.0)), z);
        }
        c.wall(v(g * 6.0, 0.0, -0.1), v(g * 14.0, 0.0, 1.0), z);
        c.wall(v(g * 1.5, 0.0, -0.1), v(g * 6.5, 0.0, 1.0), z);
    }
    c.wall(v(-1.6, 0.0, 0.5), v(1.6, 0.0, 1.5), z);
}

/// The rose window: twelve petals round a hexafoil, all from one sector.
fn rose(c: &mut Church) {
    let z = Zone::West;
    let n = 12;
    let pl = Plane::new(v(0.0, 0.0, -0.06), v(1.0, 0.0, 0.0), v(0.0, 0.0, -1.0));
    let half = 180.0 / n as f32;
    let prof = reveal(
        &[(0.13, 0.15), (-0.08, 0.31), (-0.30, 0.45), (-0.44, 0.58)],
        0.05,
        -0.8,
    );
    let frame = c.part("rose ring", |m| {
        let r = ROSE_R + 0.6;
        let path: Vec<Pt> = steps(-half - 0.05, half + 0.05, 6)
            .into_iter()
            .map(|a| {
                let (s, k) = a.to_radians().sin_cos();
                let d = pl.x * s + Y * k;
                Pt::new(pl.o + d * r, pl.n, -d)
            })
            .collect();
        m.sweep(&prof, &path, false);
        m.wire_path(&path, 0.13, 0.13);
        m.wire_path(&path, -0.44, 0.58);
    });
    let gp = pl.out(-0.50);
    let polar = |r: f32, a: f32| {
        let (s, k) = a.to_radians().sin_cos();
        (r * s, r * k)
    };
    let sector = c.part("rose tracery", |m| {
        let w = 0.075;
        // Spoke on the seam, petal arch, circle with foils, inner arch.
        stroke(
            m,
            &gp,
            &[polar(1.0, -half), polar(2.62, -half)],
            false,
            w,
            0.12,
        );
        let a = half.to_radians();
        for g in [-1.0f32, 1.0] {
            let p: Vec<_> = steps(0.0, 1.0, 7)
                .into_iter()
                .map(|t| {
                    let b = (t * PI / 2.0).sin();
                    let r = 2.62 + 0.62 * (1.0 - (1.0 - t).powi(2)).sqrt();
                    (g * r * (a * (1.0 - b)).sin(), r * (a * (1.0 - b)).cos())
                })
                .collect();
            stroke(m, &gp, &p, false, w * 0.9, 0.11);
        }
        stroke(
            m,
            &gp,
            &ring(polar(3.50, half), 0.40, 16),
            true,
            w * 0.8,
            0.11,
        );
        foils(m, &gp, polar(3.50, half), 0.35, 4, 45.0 - half, 0.035, 0.07);
        foils(m, &gp, polar(2.50, 0.0), 0.50, 3, 90.0, 0.04, 0.07);
        foils(m, &gp, (0.0, 3.55), 0.24, 3, 90.0, 0.03, 0.06);
        let inner: Vec<_> = steps(-half, half, 5)
            .into_iter()
            .map(|a| polar(1.0, a))
            .collect();
        stroke(m, &gp, &inner, false, w, 0.13);
        let mid: Vec<_> = [(-half, 1.62), (-half * 0.45, 1.76), (0.0, 1.98)]
            .iter()
            .map(|&(a, r)| polar(r, a))
            .collect();
        stroke(m, &gp, &mid, false, w * 0.6, 0.08);
        let mid: Vec<_> = [(half, 1.62), (half * 0.45, 1.76), (0.0, 1.98)]
            .iter()
            .map(|&(a, r)| polar(r, a))
            .collect();
        stroke(m, &gp, &mid, false, w * 0.6, 0.08);
    });
    let pane = c.part("rose glass", |m| {
        let r = ROSE_R + 0.06;
        let mut out: Vec<_> = steps(half, -half, 4)
            .into_iter()
            .map(|a| polar(r, a))
            .collect();
        out.push(polar(0.98, -half));
        out.push(polar(0.98, half));
        let mut s = vec![];
        for (r, a) in [
            (1.25, 0.0),
            (1.7, -8.0),
            (1.7, 8.0),
            (2.25, 0.0),
            (2.75, -8.0),
            (2.75, 8.0),
            (3.0, 0.0),
            (3.5, -10.5),
            (3.5, 10.5),
            (3.55, 0.0),
            (3.9, -5.0),
            (3.9, 5.0),
        ] {
            s.push(polar(r, a));
        }
        glass(m, &gp, &out, &s, &|_| true);
    });
    c.no_shadow(pane);
    let hub = c.part("rose hub", |m| {
        foils(m, &gp, (0.0, 0.0), 0.96, 6, 90.0, 0.06, 0.10);
        stroke(m, &gp, &ring((0.0, 0.0), 0.30, 14), true, 0.05, 0.10);
        let mut s: Vec<_> = (0..6).map(|i| polar(0.62, 60.0 * i as f32)).collect();
        s.push((0.0, 0.0));
        glass(m, &gp, &ring((0.0, 0.0), 1.02, 18), &s, &|_| true);
    });
    let centre = v(ROSE.0, ROSE.1, 0.0);
    for i in 0..n {
        let a = TAU * i as f32 / n as f32;
        let (s, k) = a.sin_cos();
        let f = Frame::axes(v(k, s, 0.0), v(-s, k, 0.0), v(0.0, 0.0, 1.0), centre);
        for id in [frame, sector, pane] {
            // Flow is the height: near enough from the sector's middle.
            c.put_flow(id, f, (ROSE.1, 0.35), z);
        }
    }
    c.put_flow(hub, Frame::at(centre), (ROSE.1, 1.0), z);
}

/// A pipe standing at `at`.
fn pipe(m: &mut Mesh, at: V, r: f32, h: f32) {
    let p = Prof::poly(&[
        (0.0, 0.0),
        (r * 0.25, 0.0),
        (r * 0.98, r * 4.0),
        (r * 1.06, r * 4.1),
        (r * 1.0, r * 4.4),
        (r, h - r * 0.4),
        (r * 1.08, h - r * 0.3),
        (r * 1.08, h),
        (0.0, h),
    ]);
    m.lathe(at, &p, 8, false);
    if !m.lod {
        // The mouth.
        let f = Frame::at(at);
        m.placed(f, v(1.0, 1.0, 1.0), |m| {
            m.block(
                v(-r * 0.6, r * 4.8, -r * 1.12),
                v(r * 0.6, r * 6.4, -r * 0.7),
                v(0.0, 0.0, -1.0),
                1.0,
                r * 0.1,
            );
        });
    }
}

fn organ(c: &mut Church) {
    let z = Zone::West;
    let put = |c: &mut Church, id: Id| c.put(id, Frame::at(V::default()), z);
    let front = Plane::new(v(0.0, 0.0, -2.55), v(1.0, 0.0, 0.0), v(0.0, 0.0, -1.0));
    // Gallery.
    for x in steps(-5.35, 5.35, 4).windows(2) {
        let id = c.part("organ gallery", |m| {
            m.block(v(x[0], 7.45, -2.5), v(x[1], 7.95, 0.0), -Y, 0.7, 0.02);
            let s = v(0.0, 0.0, -1.0);
            let p =
                [x[0] - 0.004, x[1] + 0.004].map(|x| Pt::new(v(x, 7.42, -2.48), s, Y).flow(7.6));
            m.sweep(&string(0.55, 0.32), &p, false);
            m.wire_path(&p, 0.32, 0.38);
            let p = [x[0] - 0.004, x[1] + 0.004].map(|x| Pt::new(v(x, 9.02, -2.5), Y, s).flow(9.0));
            m.sweep(&bar(0.07, 0.10), &p, false);
            m.wire_path(&p, 0.0, 0.1);
            let w = (x[1] - x[0]) / 3.0;
            for i in 0..3 {
                let k = (x[0] + w * (i as f32 + 0.5), 8.46);
                let q = front.out(-0.05);
                stroke(m, &q, &ring(k, 0.40, 18), true, 0.035, 0.06);
                foils(m, &q, k, 0.37, 4, 45.0, 0.028, 0.045);
                stroke(
                    m,
                    &q,
                    &[(k.0 - w / 2.0, 7.95), (k.0 - w / 2.0, 9.0)],
                    false,
                    0.035,
                    0.06,
                );
            }
        });
        put(c, id);
        // A pointed arch under the edge.
        let id = c.part("organ arch", |m| {
            let mid = (x[0] + x[1]) / 2.0;
            let a = Arch {
                w: (x[1] - x[0]) / 2.0,
                h: 1.9,
            };
            for g in [-1.0, 1.0] {
                let p: Vec<_> = steps(0.0, 1.0, 8)
                    .into_iter()
                    .map(|s| {
                        let (x, y) = a.at(s);
                        (mid + g * x, 5.55 + y)
                    })
                    .collect();
                stroke(m, &front.out(-0.12), &p, false, 0.09, 0.17);
                foils(
                    m,
                    &front.out(-0.12),
                    (mid + g * a.w * 0.72, 7.05),
                    0.28,
                    3,
                    90.0,
                    0.04,
                    0.08,
                );
            }
        });
        put(c, id);
    }
    let column = c.part("organ column", |m| {
        colonnette(m, V::default(), 0.17, 5.65);
    });
    for x in steps(-5.35, 5.35, 4) {
        c.put(column, Frame::at(v(x * 0.985, 0.0, -2.42)), z);
        c.round(v(x * 0.985, 0.0, -2.42), 0.3, z);
    }
    // The case: tall towers outside, falling towards the middle so that the rose stays open.
    for g in [-1.0f32, 1.0] {
        for (x0, x1, lo, hi, d) in [
            (4.0f32, 5.3f32, 6.6f32, 7.4f32, 0.35f32),
            (2.55, 4.0, 4.6, 6.4, 0.0),
            (1.2, 2.55, 3.4, 4.6, 0.0),
            (0.0, 1.2, 3.9, 3.3, 0.2),
        ] {
            let id = c.part("organ case", |m| {
                let (a, b) = if g > 0.0 { (x0, x1) } else { (-x1, -x0) };
                let top = lo.max(hi) + 8.2;
                let zf = -1.2 - d;
                m.with(material::WOOD, |m| {
                    m.block(v(a, 7.9, zf), v(b, 9.2, -0.1), v(0.0, 0.0, -1.0), 0.5, 0.02);
                    m.block(
                        v(a, 9.2, -0.62),
                        v(b, 9.2 + lo.min(hi) - 1.0, -0.1),
                        v(0.0, 0.0, -1.0),
                        0.7,
                        0.02,
                    );
                    let q = Plane::new(v(0.0, 0.0, zf), v(1.0, 0.0, 0.0), v(0.0, 0.0, -1.0));
                    let p = [
                        (a + 0.1, 8.05),
                        (b - 0.1, 8.05),
                        (b - 0.1, 9.05),
                        (a + 0.1, 9.05),
                    ];
                    stroke(m, &q, &p, true, 0.04, 0.05);
                    foils(m, &q, ((a + b) / 2.0, 8.55), 0.42, 4, 45.0, 0.03, 0.045);
                    for x in [a + 0.04, b - 0.04] {
                        m.block(
                            v(x - 0.05, 9.2, zf),
                            v(x + 0.05, top - 1.2, -0.1),
                            v(0.0, 0.0, -1.0),
                            2.0,
                            0.015,
                        );
                        pinnacle(m, v(x, top - 1.25, zf + 0.1), 0.07, 0.5, 0.9);
                    }
                });
                let n = 7;
                m.with(material::GOLD, |m| {
                    for i in 0..n {
                        let t = (i as f32 + 0.5) / n as f32;
                        let x = mix(x0 + 0.1, x1 - 0.1, t);
                        let arch = 1.0 - (2.0 * t - 1.0).abs();
                        let h = mix(lo, hi, (x - x0) / (x1 - x0)) - 1.2 + arch * 0.5;
                        let bow = if d > 0.0 {
                            0.22 * (arch * PI / 2.0).sin()
                        } else {
                            0.0
                        };
                        let r = (x1 - x0) * 0.40 / n as f32;
                        pipe(m, v(g * x, 9.2, zf + 0.25 - bow), r, h);
                    }
                });
                let at = Plane::new(
                    v((a + b) / 2.0, 0.0, zf + 0.1),
                    v(1.0, 0.0, 0.0),
                    v(0.0, 0.0, -1.0),
                );
                m.with(material::WOOD, |m| {
                    gable(m, &at, (b - a) / 2.0 - 0.06, top - 1.35, 1.0, 0.045, None)
                });
            });
            put(c, id);
        }
    }
}

fn transept(c: &mut Church) {
    let o = plan::TRANSEPT_END - 0.1;
    let pl = face(o);
    let big = Arch { w: 4.1, h: 7.6 };
    let spring = 17.4;
    let outer = big.offset(0.6);
    let mut ids = arch_wall(
        c,
        "transept end wall",
        &ArchWall {
            arch: outer.offset(-0.06),
            spring,
            y: (9.2, 27.6),
            half: 6.6,
            thick: 1.1,
            course: 2.7,
        },
        pl,
    );
    let prof = reveal(
        &[(0.13, 0.16), (-0.08, 0.32), (-0.30, 0.46), (-0.46, 0.60)],
        0.055,
        -0.95,
    );
    ids.extend(surround(
        c,
        "transept surround",
        &prof,
        pl,
        outer,
        (9.5, spring),
        3,
        3,
        &[(0.13, 0.14), (-0.46, 0.60)],
    ));
    let gp = pl.out(-0.62);
    let t = Tracery {
        sill: 9.6,
        spring,
        arch: big,
        levels: 3,
        foils: 8,
        bar: (0.11, 0.18),
    };
    ids.push(c.part("transept tracery", |m| t.draw(m, &gp, 0.0)));
    ids.extend(panes(
        c,
        "transept glass",
        gp,
        big.offset(0.04),
        9.6,
        spring,
        8,
        0.52,
        21,
    ));
    for g in [-1.0f32, 1.0] {
        ids.push(c.part("transept sill", |m| {
            let f = |u: f32, t: f32, d: f32| {
                v(
                    o - 0.05 + 0.8 * t + d,
                    9.2 + 0.5 * t - d * 0.5,
                    g * 4.85 * u,
                )
            };
            m.slab(
                &steps(0.0, 1.0, 6),
                &[0.0, 0.5, 1.0],
                &|u, t| f(u, t, 0.0),
                &|u, t| f(u, t, 0.4),
                0.018,
            );
        }));
    }
    for y in steps(-0.1, 9.2, 3).windows(2) {
        for x in steps(-6.6, 6.6, 5).windows(2) {
            ids.push(c.part("transept lower wall", |m| {
                stone(m, &pl, (x[0], x[1]), (y[0], y[1]), 0.9);
                let mid = (x[0] + x[1]) / 2.0;
                m.relief = true;
                if mid.abs() > 2.0 {
                    for k in [-0.62, 0.62] {
                        let p: Vec<_> =
                            window_outline(Arch { w: 0.5, h: 0.8 }, y[0] + 0.45, y[1] - 1.15, 6)
                                .iter()
                                .map(|p| (p.0 + mid + k, p.1))
                                .collect();
                        stroke(m, &pl, &p, true, 0.055, 0.10);
                    }
                }
            }));
        }
    }
    for w in steps(-6.6, 6.6, 4).windows(2) {
        ids.push(c.part("transept string", |m| {
            let p =
                [w[0] - 0.004, w[1] + 0.004].map(|x| Pt::new(pl.at(x, 8.95), pl.n, Y).flow(9.0));
            m.sweep(&string(0.45, 0.28), &p, false);
            m.wire_path(&p, 0.28, 0.3);
        }));
    }
    // The shrine: a gabled porch over a great figure, with the lamp inside.
    let (o0, sp) = (17.55, 4.9);
    let q = face(o0 + 0.22);
    let a = Arch { w: 1.55, h: 2.5 };
    let porch = a.offset(0.35);
    ids.push(c.part("shrine front", |m| {
        let prof = super::profile::orders(&[(0.22, 0.12), (0.14, 0.24), (0.07, 0.35)], 0.032);
        for g in [true, false] {
            let p = super::gothic::arch_path(&q, porch, sp, (0.0, 1.0), 10, g, sp, 1.0);
            m.sweep(&prof, &p, false);
            m.wire_path(&p, 0.2, 0.1);
            m.wire_path(&p, 0.0, 0.35);
        }
        let w = ArchWall {
            arch: porch.offset(-0.04),
            spring: sp,
            y: (sp, 7.9),
            half: 2.05,
            thick: 0.34,
            course: 3.0,
        };
        for st in w.stones() {
            for g in [1.0, -1.0] {
                w.draw(m, &q.out(0.17), g, st);
            }
        }
    }));
    ids.push(c.part("shrine gable", |m| {
        gable(m, &q.out(0.2), 2.1, 6.3, 4.7, 0.10, Some(7.85))
    }));
    for g in [-1.0f32, 1.0] {
        ids.push(c.part("shrine pier", |m| {
            for (dx, dz) in [(0.0, 0.0), (0.16, 0.12), (-0.16, 0.12)] {
                colonnette(m, v(o0 + 0.15 + dz, 0.0, g * 1.82 + dx), 0.10, sp);
            }
            let p = v(o0 + 0.2, sp, g * 2.0);
            pinnacle(m, p, 0.19, 2.6, 2.6);
        }));
        ids.push(c.part("shrine side", |m| {
            let (a, b) = if g > 0.0 {
                (1.75, 2.05)
            } else {
                (-2.05, -1.75)
            };
            m.block(
                v(o0 + 0.45, -0.1, a),
                v(o + 0.05, sp + 0.1, b),
                v(0.0, 0.0, -g),
                0.6,
                0.02,
            );
        }));
        ids.push(c.part("shrine roof", |m| {
            let f = |u: f32, t: f32, d: f32| {
                let (x, y) = Arch { w: 1.75, h: 2.75 }.offset(d).at(u);
                v(mix(o0 + 0.3, o + 0.05, t), sp + y, x * g)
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
    let porch_ids = ids;
    let figures = c.part("shrine figures", |m| {
        m.block(
            v(18.7, -0.05, -1.7),
            v(o + 0.1, 1.1, 1.7),
            v(-1.0, 0.0, 0.0),
            0.5,
            0.03,
        );
        let f = |x: f32, y: f32| Frame::facing(v(-1.0, 0.0, 0.0), v(19.25, y, x));
        figure(m, f(0.0, 1.1), 3.1, Kind::Angel, 21);
        figure(m, f(-1.05, 1.1), 2.1, Kind::Staff, 22);
        figure(m, f(1.05, 1.1), 2.1, Kind::Book, 23);
    });
    let side_fig = c.part("transept figure", |m| {
        let f = Frame::facing(v(-1.0, 0.0, 0.0), v(o - 0.55, 1.5, 0.0));
        super::gothic::corbel(m, f, 0.45, 1.5);
        figure(m, f, 2.4, Kind::Sword, 31);
        canopy(
            m,
            Frame::facing(v(-1.0, 0.0, 0.0), v(o - 0.45, 4.3, 0.0)),
            0.6,
            2.6,
        );
    });
    for (turn, _) in [(0.0, 1), (PI, -1)] {
        let b = Bay {
            f: Frame::yaw(turn, v(0.0, 0.0, CROSS)),
            st: 1.0,
            zone: Zone::Crossing,
        };
        for id in &porch_ids {
            b.put(c, *id, V::default());
        }
        let f = Bay {
            zone: Zone::Furniture,
            ..b
        };
        f.put(c, figures, V::default());
        for x in [-4.0, 4.0] {
            f.put(c, side_fig, v(0.0, 0.0, x));
            c.round(b.f.pt(v(o - 0.5, 0.0, x)), 0.5, Zone::Furniture);
        }
        c.wall(
            b.f.pt(v(o - 0.05, 0.0, -6.6)),
            b.f.pt(v(o + 1.0, 0.0, 6.6)),
            b.zone,
        );
        c.wall(b.f.pt(v(18.65, 0.0, -1.7)), b.f.pt(v(o, 0.0, 1.7)), b.zone);
        for g in [-1.0, 1.0] {
            c.wall(
                b.f.pt(v(o0 - 0.1, 0.0, g * 1.65)),
                b.f.pt(v(o, 0.0, g * 2.15)),
                b.zone,
            );
        }
    }
}
