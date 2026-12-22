//! The high altar under its openwork ciborium.

use super::church::Church;
use super::gothic::{
    ArchWall, Kind, Plane, arch_path, crocket, figure, finial, foils, gable, pinnacle, ring,
    stroke, window_outline,
};
use super::math::{Frame, V, Y, steps, v};
use super::mesh::Mesh;
use super::profile::{Arch, orders, rib};
use super::vault::{boss, rib_line};
use super::wall::colonnette;
use crate::model::material;
use crate::plan;
use osc_core::cathedral::Zone;
use std::f32::consts::{FRAC_PI_2, TAU};

/// Floor of the canopy.
const Y0: f32 = 0.9;
/// Half distance between the columns.
const C: f32 = 1.75;
const SPRING: f32 = 5.7;

pub fn build(c: &mut Church) {
    let z = Zone::Altar;
    let mid = Frame::at(v(0.0, 0.0, plan::ALTAR_Z));
    // Three steps, each in four stones round a core.
    for (i, (half, y)) in [(3.3f32, 0.3f32), (2.95, 0.6), (2.6, 0.9)]
        .into_iter()
        .enumerate()
    {
        let id = c.part("altar step", |m| {
            m.with(material::MARBLE, |m| {
                m.block(v(-half, y - 0.42, 0.0), v(0.0, y, half), Y, 0.7, 0.035);
            });
            m.wire_y(&[v(-half, y, 0.0), v(-half, y, half), v(0.0, y, half)]);
        });
        let _ = i;
        for k in 0..4 {
            c.put(
                id,
                mid.of(Frame::yaw(k as f32 * FRAC_PI_2, V::default())),
                z,
            );
        }
    }
    c.wall(
        v(-3.3, 0.0, plan::ALTAR_Z - 3.3),
        v(3.3, 0.0, plan::ALTAR_Z + 3.3),
    );

    // Corner piers: four shafts round one, a pinnacle over them.
    let column = c.part("ciborium column", |m| {
        m.block(
            v(-0.34, Y0 - 0.02, -0.34),
            v(0.34, Y0 + 0.30, 0.34),
            Y,
            0.4,
            0.03,
        );
        let h = SPRING - Y0 - 0.28;
        colonnette(m, v(0.0, Y0 + 0.28, 0.0), 0.15, h);
        for i in 0..4 {
            let (s, k) = (TAU * (i as f32 + 0.5) / 4.0).sin_cos();
            colonnette(m, v(k * 0.22, Y0 + 0.28, s * 0.22), 0.055, h);
        }
    });
    let pin = c.part("ciborium pinnacle", |m| {
        m.block(
            v(-0.40, SPRING - 0.02, -0.40),
            v(0.40, SPRING + 0.22, 0.40),
            Y,
            0.4,
            0.04,
        );
        pinnacle(m, v(0.0, SPRING + 0.2, 0.0), 0.24, 2.3, 3.0);
    });
    let saint = c.part("ciborium figure", |m| {
        let f = Frame::facing(v(1.0, 0.0, 1.0), v(0.36, SPRING + 0.25, 0.36));
        figure(m, f, 1.5, Kind::Praying, 41);
    });
    // One side: arch with cusps, spandrels, great gable.
    let clear = Arch { w: 1.38, h: 2.2 };
    let outer = clear.offset(0.24);
    let front = Plane::new(v(0.0, 0.0, C), v(1.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
    let arch = c.part("ciborium arch", |m| {
        let prof = orders(&[(0.20, 0.09), (0.12, 0.17), (0.06, 0.24)], 0.026);
        for g in [true, false] {
            let p = arch_path(&front, outer, SPRING, (0.0, 1.0), 10, g, SPRING, 1.0);
            m.sweep(&prof, &p, false);
            m.wire_path(&p, 0.19, 0.08);
            m.wire_path(&p, 0.0, 0.24);
        }
        let w = ArchWall {
            arch: outer.offset(-0.03),
            spring: SPRING,
            y: (SPRING, 8.25),
            half: C,
            thick: 0.28,
            course: 3.0,
        };
        for st in w.stones() {
            for g in [1.0, -1.0] {
                w.draw(m, &front.out(0.14), g, st);
            }
        }
        // Hanging cusps with buds along the arch.
        for g in [-1.0f32, 1.0] {
            for k in 0..4 {
                let s = 0.16 + 0.22 * k as f32;
                let (x, y) = clear.at(s);
                let (nx, ny) = clear.normal(s);
                let r = 0.27;
                let q = (g * (x - nx * r * 0.62), SPRING + y - ny * r * 0.62);
                foils(
                    m,
                    &front,
                    q,
                    r,
                    3,
                    (ny.atan2(g * nx)).to_degrees(),
                    0.03,
                    0.07,
                );
            }
        }
        // Roundels in the spandrels.
        m.relief = true;
        for g in [-1.0, 1.0] {
            for f in [1.0, -1.0] {
                let q = Plane {
                    n: front.n * f,
                    ..front
                }
                .out(0.14);
                let k = (g * 1.38, 7.62);
                stroke(m, &q, &ring(k, 0.27, 16), true, 0.03, 0.05);
                foils(m, &q, k, 0.24, 4, 45.0, 0.022, 0.04);
            }
        }
    });
    let gab = c.part("ciborium gable", |m| {
        m.with(material::GOLD, |m| {
            gable(m, &front.out(0.17), 1.72, 6.9, 3.9, 0.085, Some(8.2))
        });
    });
    // The little vault inside.
    let web = c.part("ciborium vault", |m| {
        let f = |u: f32, t: f32, d: f32| {
            // From the arch on the side to the middle.
            let x = (u * 2.0 - 1.0) * C;
            let y = clear.offset(0.06).height(x);
            let p = v(x, SPRING + y + d, C - 0.1);
            let k = v(x * 0.02, SPRING + 2.75 + d, 0.0);
            let q = p.lerp(k, t);
            // Diagonal hips.
            v(q.0 * (1.0 - t) / (1.0 - t * 0.98), q.1, q.2)
        };
        m.slab(
            &steps(0.0, 1.0, 12),
            &steps(0.0, 1.0, 5),
            &|u, t| f(u, t, 0.0),
            &|u, t| f(u, t, 0.08),
            0.0,
        );
        let pts: Vec<(V, f32)> = steps(0.0, 1.0, 6)
            .into_iter()
            .map(|t| {
                let a = Arch { w: C, h: 2.72 }.at(t);
                let p = v(a.0, SPRING + a.1, a.0);
                (p, p.1)
            })
            .collect();
        m.with(material::GOLD, |m| {
            rib_line(m, &rib(0.05, 0.12), &pts, 0.12)
        });
    });
    let key = boss(c, 0.24, 8.4);
    // Openwork spire: a lantern, then a ribbed spire in two stones.
    let lantern = c.part("ciborium lantern", |m| spire_stage(m, 8.25, 11.0, 0.95));
    let lower = c.part("ciborium spire", |m| {
        spire_net(m, 11.0, 13.4, 0.86, 0.38, false)
    });
    let upper = c.part("ciborium spire", |m| {
        spire_net(m, 13.4, 15.5, 0.38, 0.05, true)
    });
    for k in 0..4 {
        let f = mid.of(Frame::yaw(k as f32 * FRAC_PI_2, V::default()));
        let corner = f.of(Frame::at(v(C, 0.0, C)));
        c.put(column, corner, z);
        c.put(pin, corner, z);
        c.put(saint, corner, z);
        for id in [arch, gab, web] {
            c.put(id, f, z);
        }
    }
    c.put(key, mid.of(Frame::at(Y * 8.42)), z);
    for id in [lantern, lower, upper] {
        c.put(id, mid, z);
    }
    altar_table(c, mid);
}

/// Eight open arches under little gables.
fn spire_stage(m: &mut Mesh, y0: f32, y1: f32, r: f32) {
    m.spire(Y * (y0 - 0.1), r + 0.16, r + 0.10, 0.3, 8);
    let ap = r * (TAU / 16.0).cos();
    let w = r * (TAU / 16.0).sin();
    for i in 0..8 {
        let a = TAU * i as f32 / 8.0;
        let d = v(a.cos(), 0.0, a.sin());
        let pl = Plane::new(d * ap, d.cross(Y), d);
        let sp = y0 + 1.25;
        let p = window_outline(
            Arch {
                w: w * 0.92,
                h: 0.62,
            },
            y0 + 0.2,
            sp,
            7,
        );
        stroke(m, &pl, &p, false, 0.035, 0.06);
        foils(m, &pl, (0.0, sp + 0.12), w * 0.75, 3, 90.0, 0.02, 0.04);
        m.with(material::GOLD, |m| {
            gable(m, &pl, w * 0.98, y1 - 1.0, 0.95, 0.03, None)
        });
        let b = TAU * (i as f32 + 0.5) / 8.0;
        let e = v(b.cos(), 0.0, b.sin()) * r;
        colonnette(m, e + Y * (y0 + 0.18), 0.045, y1 - y0 - 1.0);
        m.spire(e + Y * (y1 - 0.85), 0.07, 0.005, 0.95, 4);
    }
    // Figure inside.
    m.with(material::GOLD, |m| {
        figure(m, Frame::at(Y * (y0 + 0.2)), 1.55, Kind::Angel, 51)
    });
}

/// An eight-ribbed openwork spire between two radii.
fn spire_net(m: &mut Mesh, y0: f32, y1: f32, r0: f32, r1: f32, top: bool) {
    let at = |a: f32, t: f32| {
        let r = r0 + (r1 - r0) * t;
        v(a.cos() * r, y0 + (y1 - y0) * t, a.sin() * r)
    };
    for t in [0.0, 0.33, 0.66, 1.0] {
        let r = r0 + (r1 - r0) * t;
        if r > 0.1 {
            m.spire(Y * (y0 + (y1 - y0) * t - 0.03), r + 0.05, r + 0.03, 0.08, 8);
        }
    }
    for i in 0..8 {
        let a = TAU * (i as f32 + 0.5) / 8.0;
        let b = a + TAU / 8.0;
        m.limb(&[(at(a, 0.0), 0.045), (at(a, 1.0), 0.03)], 5);
        m.wire_y(&[at(a, 0.0), at(a, 1.0)]);
        let d = v(a.cos(), 0.0, a.sin());
        m.with(material::GOLD, |m| {
            for k in 0..5 {
                let t = (k as f32 + 0.5) / 5.0;
                crocket(m, Frame::facing(d, at(a, t)), 0.085 - 0.03 * t);
            }
        });
        if !m.lod {
            for t in [0.0, 0.33, 0.66] {
                m.limb(&[(at(a, t), 0.018), (at(b, t + 0.33), 0.016)], 4);
                m.limb(&[(at(b, t), 0.018), (at(a, t + 0.33), 0.016)], 4);
            }
        }
    }
    if top {
        m.with(material::GOLD, |m| finial(m, Y * (y1 - 0.12), 0.17));
    }
}

/// Altar table, and the gilded reredos behind it with two rows of figures.
fn altar_table(c: &mut Church, mid: Frame) {
    let z = Zone::Altar;
    let n = v(0.0, 0.0, 1.0);
    let table = c.part("altar table", |m| {
        m.block(v(-1.15, Y0, -0.35), v(1.15, Y0 + 0.98, 0.45), n, 0.4, 0.02);
        m.with(material::MARBLE, |m| {
            m.block(
                v(-1.3, Y0 + 0.98, -0.5),
                v(1.3, Y0 + 1.10, 0.58),
                Y,
                0.5,
                0.025,
            );
        });
        let q = Plane::new(v(0.0, 0.0, 0.45), v(1.0, 0.0, 0.0), n);
        m.relief = true;
        m.with(material::GOLD, |m| {
            for i in 0..5 {
                let x = (i as f32 - 2.0) * 0.44;
                let p: Vec<_> = window_outline(Arch { w: 0.18, h: 0.26 }, Y0 + 0.1, Y0 + 0.55, 6)
                    .iter()
                    .map(|p| (p.0 + x, p.1))
                    .collect();
                stroke(m, &q, &p, true, 0.03, 0.05);
                foils(m, &q, (x, Y0 + 0.40), 0.13, 4, 45.0, 0.018, 0.03);
            }
        });
        for i in 0..6 {
            let x = [-1.1, -0.85, -0.6, 0.6, 0.85, 1.1][i];
            candle(m, v(x, Y0 + 1.10, -0.1), 0.55 + 0.1 * (i % 3) as f32);
        }
    });
    c.put(table, mid, z);
    let back = c.part("reredos", |m| {
        m.block(v(-1.5, Y0, -1.35), v(1.5, Y0 + 1.25, -0.75), n, 0.5, 0.02);
        m.with(material::GOLD, |m| {
            m.block(
                v(-1.45, Y0 + 1.25, -1.35),
                v(1.45, Y0 + 3.5, -1.15),
                n,
                0.5,
                0.015,
            );
        });
    });
    c.put(back, mid, z);
    for row in 0..2 {
        let y = Y0 + 1.27 + 1.08 * row as f32;
        for part in 0..3 {
            let id = c.part("reredos figures", |m| {
                let q = Plane::new(v(0.0, 0.0, -0.92), v(1.0, 0.0, 0.0), n);
                m.with(material::GOLD, |m| {
                    let range = [0..2, 2..5, 5..7][part].clone();
                    for i in range {
                        let x = (i as f32 - 3.0) * 0.40;
                        let tall = row == 1 && i == 3;
                        let h = if tall { 1.25 } else { 0.76 };
                        m.block(
                            v(x - 0.2, y - 0.02, -1.16),
                            v(x + 0.2, y + 0.05, -0.85),
                            Y,
                            0.4,
                            0.01,
                        );
                        let k = if tall {
                            Kind::Angel
                        } else {
                            [Kind::Book, Kind::Praying, Kind::Staff][(i + row) % 3]
                        };
                        figure(
                            m,
                            Frame::at(v(x, y + 0.05, -1.0)),
                            h,
                            k,
                            60 + (i + 7 * row) as u32,
                        );
                        let top = y + if tall { 1.5 } else { 0.86 };
                        gable(
                            m,
                            &Plane {
                                o: v(x, 0.0, q.o.2),
                                ..q
                            },
                            0.18,
                            top,
                            if tall { 0.42 } else { 0.2 },
                            0.014,
                            Some(0.0),
                        );
                        for g in [-1.0, 1.0] {
                            colonnette(m, v(x + g * 0.19, y + 0.05, -0.93), 0.014, top - y - 0.02);
                        }
                    }
                });
            });
            c.put(id, mid, z);
        }
    }
    let crest = c.part("reredos crest", |m| {
        m.with(material::GOLD, |m| {
            for i in 0..7 {
                let x = (i as f32 - 3.0) * 0.46;
                if i != 3 {
                    pinnacle(m, v(x, Y0 + 3.45, -1.24), 0.055, 0.25, 0.75);
                }
            }
        });
    });
    c.put(crest, mid, z);
}

/// A candle on a turned stick, with its flame.
pub fn candle(m: &mut Mesh, at: V, h: f32) {
    let p = super::profile::Prof::poly(&[
        (0.0, 0.0),
        (0.07, 0.0),
        (0.06, 0.03),
        (0.02, 0.06),
        (0.03, h * 0.25),
        (0.018, h * 0.3),
        (0.05, h * 0.42),
        (0.05, h * 0.45),
        (0.0, h * 0.45),
    ]);
    m.with(material::GOLD, |m| m.lathe(at, &p, 8, false));
    m.limb(&[(at + Y * (h * 0.44), 0.022), (at + Y * h, 0.02)], 6);
    m.with(material::FLAME, |m| {
        m.ball(at + Y * (h + 0.05), v(0.018, 0.055, 0.018), 6)
    });
    m.wire_y(&[at, at + Y * (h + 0.1)]);
}
