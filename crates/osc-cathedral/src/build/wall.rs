//! The high walls: arcade arches, triforium, clerestory.

use super::church::{Church, Id};
use super::gothic::{
    ArchWall, Plane, Tracery, arc, arch_path, foils, glass, jamb_path, leaf, ring, sites, stroke,
    window_outline,
};
use super::math::{Frame, V, Y, steps, v};
use super::mesh::{Mesh, Pt};
use super::profile::{Arch, Pen, Prof, bar, orders, reveal, string};
use super::{ARCADE_SPRING, Bay, FACE, Walls};
use crate::model::material;
use crate::plan;

/// Looking out of the vessel at its wall.
pub fn face(o: f32) -> Plane {
    Plane::new(v(o, 0.0, 0.0), v(0.0, 0.0, 1.0), v(-1.0, 0.0, 0.0))
}

/// Top of the arcade wall, under the gallery floor.
const ARCADE_WALL: f32 = 11.75;
const TRI_FLOOR: f32 = plan::TRIFORIUM.0;
const TRI_SPRING: f32 = 13.60;
const TRI_TOP: f32 = 15.75;
/// Spacing of the triforium's arches.
const TRI: f32 = 1.5;
/// The clerestory window's clear opening.
const LIGHT: Arch = Arch { w: 2.2, h: 3.8 };
const LIGHT_SPRING: f32 = plan::CLERESTORY.1 - 3.8;

/// A moulded string course from z = 0 to `len`, on the wall face at `o`, with a row of little leaves.
pub fn string_part(
    c: &mut Church,
    name: &'static str,
    o: f32,
    y: f32,
    len: f32,
    h: f32,
    d: f32,
) -> Id {
    c.part(name, move |m| {
        let side = v(-1.0, 0.0, 0.0);
        let path = [
            Pt::new(v(o, y, -0.004), side, Y).flow(y),
            Pt::new(v(o, y, len + 0.004), side, Y).flow(y),
        ];
        m.sweep(&string(h, d), &path, false);
        m.wire_path(&path, d, h * 0.7);
        if !m.lod {
            let n = (len / 0.29).round() as usize;
            for i in 0..n {
                let z = (i as f32 + 0.5) * len / n as f32;
                let f = Frame::facing(side, v(o - d * 0.22, y + h * 0.10, z));
                leaf(m, f, 0.22, h * 0.52, d * 0.55);
            }
        }
    })
}

/// Every stone of a wall with an arched opening; one part per stone.
pub fn arch_wall(c: &mut Church, name: &'static str, w: &ArchWall, pl: Plane) -> Vec<Id> {
    let mut out = Vec::new();
    for st in w.stones() {
        for g in [1.0, -1.0] {
            out.push(c.part(name, |m| w.draw(m, &pl, g, st)));
        }
    }
    out
}

/// The surround of a window or niche as separate stones: jambs, then arch halves in `n` pieces.
#[allow(clippy::too_many_arguments)]
pub fn surround(
    c: &mut Church,
    name: &'static str,
    prof: &Prof,
    pl: Plane,
    outer: Arch,
    (foot, spring): (f32, f32),
    jambs: usize,
    n: usize,
    lines: &[(f32, f32)],
) -> Vec<Id> {
    let mut out = Vec::new();
    for g in [1.0f32, -1.0] {
        for w in steps(foot, spring, jambs).windows(2) {
            out.push(c.part(name, |m| {
                let path = jamb_path(&pl, g * outer.w, w[0] - 0.003, w[1] + 0.003);
                m.sweep(prof, &path, false);
                for l in lines {
                    m.wire_path(&path, l.0, l.1);
                }
            }));
        }
        for w in steps(0.0, 1.0, n).windows(2) {
            out.push(c.part(name, |m| {
                let path = arch_path(
                    &pl,
                    outer,
                    spring,
                    (w[0], w[1]),
                    (9 / n).max(3),
                    g > 0.0,
                    spring,
                    1.0,
                );
                m.sweep(prof, &path, false);
                for l in lines {
                    m.wire_path(&path, l.0, l.1);
                }
            }));
        }
    }
    out
}

/// Glass of a window in pieces.
#[allow(clippy::too_many_arguments)]
pub fn panes(
    c: &mut Church,
    name: &'static str,
    pl: Plane,
    a: Arch,
    sill: f32,
    spring: f32,
    lights: usize,
    size: f32,
    seed: u32,
) -> Vec<Id> {
    let outline = window_outline(a, sill, spring, 9);
    let top = spring + a.h;
    let s = sites(a.w, sill, top, lights, size, seed);
    let mid = (sill + spring) / 2.0;
    let mut out = Vec::new();
    for g in [-1.0f32, 1.0] {
        for (lo, hi) in [(f32::MIN, mid), (mid, f32::MAX)] {
            out.push(c.part(name, |m| {
                glass(m, &pl, &outline, &s, &|p| {
                    p.0 * g > 0.0 && p.1 >= lo && p.1 < hi
                });
            }));
        }
    }
    for id in &out {
        c.no_shadow(*id);
    }
    out
}

/// A slim column `h` high on `at`, with base and leafy cap.
pub fn colonnette(m: &mut Mesh, at: V, r: f32, h: f32) {
    let k = r / 0.07;
    if r < 0.04 {
        // Tiny ones: a shaft between two rings.
        let p = Prof::poly(&[
            (0.0, 0.0),
            (r * 1.8, 0.0),
            (r, r * 2.0),
            (r, h - r * 4.0),
            (r * 2.0, h - r),
            (r * 2.0, h),
            (0.0, h),
        ]);
        m.lathe(at, &p, 6, false);
        m.wire_y(&[at, at + Y * h]);
        return;
    }
    let p = Pen::new(0.0, 0.0)
        .to(r + 0.05 * k, 0.0)
        .to(r + 0.05 * k, 0.05 * k)
        .to(r + 0.012 * k, 0.10 * k)
        .vein(true)
        .to(r + 0.026 * k, 0.125 * k)
        .vein(false)
        .to(r, 0.15 * k)
        .to(r, h - 0.26 * k)
        .vein(true)
        .to(r + 0.02 * k, h - 0.24 * k)
        .vein(false)
        .to(r + 0.004 * k, h - 0.21 * k)
        .to(r + 0.075 * k, h - 0.06 * k)
        .vein(true)
        .to(r + 0.075 * k, h)
        .vein(false)
        .to(0.0, h)
        .close();
    m.lathe(at, &p, if r < 0.08 { 7 } else { 12 }, false);
    if !m.lod {
        m.with(material::GOLD, |m| {
            for i in 0..6 {
                let (s, c) = (i as f32 * std::f32::consts::TAU / 6.0).sin_cos();
                let d = v(c, 0.0, s);
                leaf(
                    m,
                    Frame::facing(d, at + d * r + Y * (h - 0.21 * k)),
                    r * 0.95,
                    0.15 * k,
                    0.06 * k,
                );
            }
        });
    }
    m.wire_y(&[at, at + Y * h]);
}

struct Clerestory {
    parts: Vec<Id>,
}

fn clerestory(c: &mut Church) -> Clerestory {
    let pl = face(FACE);
    let outer = LIGHT.offset(0.42);
    let mut parts = arch_wall(
        c,
        "clerestory wall",
        &ArchWall {
            arch: outer.offset(-0.05),
            spring: LIGHT_SPRING,
            y: (15.65, 27.5),
            half: 3.5,
            thick: 0.9,
            course: 2.75,
        },
        pl,
    );
    let prof = reveal(&[(0.09, 0.14), (-0.13, 0.28), (-0.35, 0.42)], 0.052, -0.78);
    parts.extend(surround(
        c,
        "clerestory surround",
        &prof,
        pl,
        outer,
        (15.64, LIGHT_SPRING),
        2,
        2,
        &[(0.09, 0.12), (-0.35, 0.42)],
    ));
    // Sloping sill, in two halves.
    for g in [-1.0f32, 1.0] {
        parts.push(c.part("clerestory sill", |m| {
            let f = |u: f32, t: f32, d: f32| {
                v(
                    FACE - 0.05 + 0.72 * t + d,
                    15.70 + 0.50 * t - d * 0.5,
                    g * 2.75 * u,
                )
            };
            m.slab(
                &steps(0.0, 1.0, 4),
                &[0.0, 0.5, 1.0],
                &|u, t| f(u, t, 0.0),
                &|u, t| f(u, t, 0.4),
                0.018,
            );
        }));
    }
    let gp = pl.out(-0.56);
    let t = Tracery {
        sill: 16.0,
        spring: LIGHT_SPRING,
        arch: LIGHT,
        levels: 2,
        foils: 6,
        bar: (0.075, 0.13),
    };
    parts.push(c.part("clerestory tracery", |m| t.draw(m, &gp, 0.0)));
    parts.extend(panes(
        c,
        "clerestory glass",
        gp,
        LIGHT.offset(0.03),
        16.0,
        LIGHT_SPRING,
        4,
        0.62,
        1,
    ));
    Clerestory { parts }
}

struct Triforium {
    /// Everything in front, with offsets.
    front: Vec<(Id, V)>,
    deep: Vec<(Id, V)>,
    shallow: Vec<(Id, V)>,
}

fn triforium(c: &mut Church) -> Triforium {
    let mid = FACE + 0.15;
    let pl = face(mid);
    let open = Arch { w: 0.56, h: 0.92 };
    let outer = open.offset(0.15);
    let arch = c.part("triforium arch", |m| {
        let prof = orders(&[(0.20, 0.07), (0.11, 0.15)], 0.026);
        for g in [true, false] {
            let p = arch_path(&pl, outer, TRI_SPRING, (0.0, 1.0), 4, g, TRI_SPRING, 1.0);
            m.sweep(&prof, &p, false);
            m.wire_path(&p, 0.19, 0.06);
        }
        let w = ArchWall {
            arch: outer.offset(-0.03),
            spring: TRI_SPRING,
            y: (TRI_SPRING, TRI_TOP),
            half: TRI / 2.0,
            thick: 0.30,
            course: 3.0,
        };
        for st in w.stones() {
            for g in [1.0, -1.0] {
                w.draw(m, &pl.out(0.15), g, st);
            }
        }
        // Cusps, and a little trefoil in the spandrel over the column.
        for g in [-1.0f32, 1.0] {
            // A side lobe, then half the top one: they meet in a point.
            let side = arc((0.22, 0.16), 0.36, 0.0, 100.0, 3);
            let top = arc((0.0, 0.60), 0.179, -28.0, 60.0, 3);
            let pts: Vec<_> = side[..3]
                .iter()
                .chain(&top)
                .map(|p| (g * p.0, TRI_SPRING + p.1))
                .collect();
            stroke(m, &pl, &pts, false, 0.03, 0.06);
        }
        let q = pl.out(0.15);
        m.relief = true;
        stroke(m, &q, &ring((0.0, 15.18), 0.21, 10), true, 0.028, 0.045);
        foils(m, &q, (0.0, 15.18), 0.18, 3, 90.0, 0.02, 0.035);
    });
    let column = c.part("triforium column", |m| {
        for o in [-0.10, 0.10] {
            colonnette(m, v(mid + o, TRI_FLOOR, 0.0), 0.062, TRI_SPRING - TRI_FLOOR);
        }
    });
    let rail = c.part("triforium rail", |m| {
        let (y0, y1) = (TRI_FLOOR, TRI_FLOOR + 0.78);
        let b = bar(0.05, 0.07);
        for y in [y0 + 0.05, y1] {
            let p = [
                Pt::new(v(mid, y, -TRI / 2.0 + 0.1), Y, v(-1.0, 0.0, 0.0)).flow(y),
                Pt::new(v(mid, y, TRI / 2.0 - 0.1), Y, v(-1.0, 0.0, 0.0)).flow(y),
            ];
            m.sweep(&b, &p, false);
            m.wire_path(&p, 0.0, 0.07);
        }
        let r = (y1 - y0 - 0.05) / 2.0 - 0.04;
        for z in [-0.35, 0.35] {
            let k = (z, (y0 + y1) / 2.0 + 0.025);
            stroke(m, &pl, &ring(k, r, 10), true, 0.026, 0.045);
            foils(m, &pl, k, r - 0.015, 4, 45.0, 0.02, 0.035);
        }
    });
    let post = c.part("triforium post", |m| {
        m.block(
            v(FACE, 11.9, -0.5),
            v(FACE + 0.95, TRI_TOP, 0.0),
            v(-1.0, 0.0, 0.0),
            0.6,
            0.018,
        );
    });
    let mut front = vec![];
    for i in 0..4 {
        let z = (i as f32 - 1.5) * TRI;
        front.push((arch, v(0.0, 0.0, z)));
        front.push((rail, v(0.0, 0.0, z)));
    }
    for i in 0..5 {
        front.push((column, v(0.0, 0.0, (i as f32 - 2.0) * TRI * 0.985)));
    }
    front.push((post, v(0.0, 0.0, 3.5)));
    front.push((post, v(0.0, 0.0, -3.0)));

    // The gallery: a closed box behind.
    let mut deep = vec![];
    let mut shallow = vec![];
    let third = 7.0 / 3.0;
    let back = c.part("gallery back", |m| {
        m.block(
            v(0.0, 11.85, -third / 2.0),
            v(0.3, 15.6, third / 2.0),
            v(-1.0, 0.0, 0.0),
            0.6,
            0.015,
        );
        // Blind tracery.
        m.relief = true;
        let q = face(0.0);
        for g in [-0.5, 0.5] {
            let x = g * third * 0.86;
            let a = Arch { w: 0.42, h: 0.75 };
            stroke(
                m,
                &q,
                &window_outline(a, 12.0, 13.7, 4)
                    .iter()
                    .map(|p| (p.0 + x, p.1))
                    .collect::<Vec<_>>(),
                false,
                0.045,
                0.07,
            );
        }
    });
    for i in 0..3 {
        let z = (i as f32 - 1.0) * third;
        deep.push((back, v(8.5, 0.0, z)));
        shallow.push((back, v(6.85, 0.0, z)));
    }
    for (list, x1, name) in [
        (&mut deep, 8.7, "gallery slab"),
        (&mut shallow, 7.05, "ledge slab"),
    ] {
        let floor = c.part(name, |m| {
            m.block(
                v(FACE + 0.02, 11.70, -1.75),
                v(x1, TRI_FLOOR + 0.02, 1.75),
                Y,
                0.6,
                0.012,
            );
        });
        let ceil = c.part(name, |m| {
            m.block(
                v(FACE + 0.2, 15.25, -1.75),
                v(x1, 15.60, 1.75),
                -Y,
                0.6,
                0.012,
            );
        });
        for z in [-1.75, 1.75] {
            list.push((floor, v(0.0, 0.0, z)));
            list.push((ceil, v(0.0, 0.0, z)));
        }
    }
    let side = c.part("gallery side", |m| {
        m.block(
            v(FACE + 0.9, 11.9, 0.0),
            v(8.7, 15.6, 0.25),
            v(0.0, 0.0, -1.0),
            0.7,
            0.015,
        );
    });
    deep.push((side, v(0.0, 0.0, 3.23)));
    // Turned round it closes the other end.
    let side2 = c.part("gallery side", |m| {
        m.block(
            v(FACE + 0.9, 11.9, 0.0),
            v(8.7, 15.6, 0.25),
            v(0.0, 0.0, 1.0),
            0.7,
            0.015,
        );
    });
    deep.push((side2, v(0.0, 0.0, -3.48)));
    Triforium {
        front,
        deep,
        shallow,
    }
}

pub fn build(c: &mut Church, w: &Walls) {
    // Arcade.
    let clear = Arch { w: 2.52, h: 4.0 };
    let outer = clear.offset(0.55);
    let pl = face(6.5);
    let prof = orders(&[(0.62, 0.18), (0.44, 0.37), (0.25, 0.55)], 0.055);
    let mut vouss = vec![];
    for k in steps(0.0, 1.0, 4).windows(2) {
        vouss.push(c.part("arcade voussoirs", |m| {
            let p = arch_path(
                &pl,
                outer,
                ARCADE_SPRING,
                (k[0], k[1]),
                3,
                true,
                ARCADE_SPRING,
                1.0,
            );
            m.sweep(&prof, &p, false);
            let p = arch_path(
                &pl,
                outer,
                ARCADE_SPRING,
                (k[0], k[1]),
                6,
                true,
                ARCADE_SPRING,
                1.0,
            );
            for a in [-1.0, 1.0] {
                m.wire_path(&p, a * 0.6, 0.16);
                m.wire_path(&p, a * 0.22, 0.52);
            }
        }));
    }
    let wall = arch_wall(
        c,
        "arcade spandrel",
        &ArchWall {
            arch: outer.offset(-0.05),
            spring: ARCADE_SPRING,
            y: (ARCADE_SPRING, ARCADE_WALL),
            half: 3.5,
            thick: 1.1,
            course: 3.0,
        },
        face(FACE),
    );
    let roundel = c.part("spandrel roundel", |m| {
        m.relief = true;
        let q = face(FACE);
        let k = (0.0, 10.55);
        stroke(m, &q, &ring(k, 0.50, 22), true, 0.06, 0.09);
        foils(m, &q, k, 0.46, 3, 90.0, 0.04, 0.07);
        m.with(material::GOLD, |m| {
            for i in 0..6 {
                let t = std::f32::consts::TAU * i as f32 / 6.0;
                let up = v(0.0, t.cos(), t.sin());
                let n = v(-1.0, 0.0, 0.0);
                leaf(
                    m,
                    Frame::axes(up.cross(n), up, n, q.at(k.0, k.1)),
                    0.13,
                    0.19,
                    0.06,
                );
            }
        });
    });
    let string1 = string_part(c, "string course", FACE, 11.50, 3.5, 0.46, 0.26);
    let string2 = string_part(c, "string course", FACE, 15.36, 3.5, 0.42, 0.24);
    let tri = triforium(c);
    let cler = clerestory(c);

    let upper = |c: &mut Church, bay: &Bay, deep: bool| {
        for z in [-3.5, 0.0] {
            bay.put(c, string1, v(0.0, 0.0, z));
            bay.put(c, string2, v(0.0, 0.0, z));
        }
        for (id, d) in &tri.front {
            bay.put(c, *id, *d);
        }
        for (id, d) in if deep { &tri.deep } else { &tri.shallow } {
            bay.put(c, *id, *d);
        }
        for id in &cler.parts {
            bay.put(c, *id, V::default());
        }
    };
    let lower = |c: &mut Church, bay: &Bay| {
        for id in &vouss {
            bay.put(c, *id, V::default());
            bay.put_turned(c, *id, 6.5);
        }
        for id in &wall {
            bay.put(c, *id, V::default());
        }
        for z in [-2.42, 2.42] {
            bay.put(c, roundel, v(0.0, 0.0, z));
        }
    };
    for bay in &w.nave {
        lower(c, bay);
        upper(c, bay, true);
    }
    for bay in w.choir.iter().chain(&w.transept_open) {
        lower(c, bay);
        upper(c, bay, false);
    }
    // Blind arcades low in the transept.
    let blind = blind_wall(c);
    for bay in &w.transept_blind {
        upper(c, bay, false);
        for (id, d) in &blind {
            bay.put(c, *id, *d);
        }
        // Its collider.
        let (a, b) = (bay.f.pt(v(5.9, 0.0, -3.5)), bay.f.pt(v(6.9, 0.0, 3.5)));
        c.wall(a, b, bay.zone);
    }
}

/// A closed lower wall with two rows of blind arches.
fn blind_wall(c: &mut Church) -> Vec<(Id, V)> {
    let mut out = vec![];
    let third = 7.0 / 3.0;
    let q = face(FACE);
    let low = c.part("blind arcade", |m| {
        m.block(
            v(FACE, -0.1, -third / 2.0),
            v(FACE + 0.7, 4.4, third / 2.0),
            v(-1.0, 0.0, 0.0),
            0.6,
            0.018,
        );
        m.relief = true;
        let a = Arch { w: 0.46, h: 0.8 };
        for x in [-0.55, 0.55] {
            let pts: Vec<_> = window_outline(a, 0.9, 2.9, 7)
                .iter()
                .map(|p| (p.0 + x, p.1))
                .collect();
            stroke(m, &q, &pts, false, 0.07, 0.13);
            foils(m, &q, (x, 3.05), 0.36, 3, 90.0, 0.035, 0.06);
        }
        for x in [-1.1, 0.0, 1.1] {
            colonnette(m, v(FACE - 0.10, 0.5, x), 0.055, 2.4);
        }
        // Bench.
        m.block(
            v(FACE - 0.40, -0.05, -third / 2.0),
            v(FACE + 0.1, 0.5, third / 2.0),
            Y,
            0.6,
            0.03,
        );
    });
    let high = c.part("blind lancets", |m| {
        m.block(
            v(FACE, 4.4, -third / 2.0),
            v(FACE + 0.7, ARCADE_WALL, third / 2.0),
            v(-1.0, 0.0, 0.0),
            0.7,
            0.018,
        );
        m.relief = true;
        let t = Tracery {
            sill: 5.4,
            spring: 8.8,
            arch: Arch { w: 0.92, h: 1.7 },
            levels: 1,
            foils: 4,
            bar: (0.05, 0.10),
        };
        t.draw(m, &q, 0.0);
        stroke(
            m,
            &q,
            &window_outline(t.arch, 5.4, 8.8, 9),
            true,
            0.08,
            0.15,
        );
    });
    for i in 0..3 {
        let z = (i as f32 - 1.0) * third;
        out.push((low, v(0.0, 0.0, z)));
        out.push((high, v(0.0, 0.0, z)));
    }
    let s = string_part(c, "string course", FACE, 4.2, 3.5, 0.4, 0.2);
    out.push((s, v(0.0, 0.0, -3.5)));
    out.push((s, v(0.0, 0.0, 0.0)));
    out
}
