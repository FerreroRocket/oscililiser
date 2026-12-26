//! Rib vaults: curved webs in several stones, moulded ribs, carved bosses.

use super::church::{Church, Id};
use super::gothic::{Plane, arch_path, leaf};
use super::math::{Frame, V, Y, steps, v};
use super::mesh::{Mesh, Pt};
use super::profile::{Arch, Prof, rib};
use super::{Bay, CROSS, RIB_FLOW, Walls};
use crate::model::material;
use crate::plan;
use osc_core::cathedral::Zone;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Centre line of the high transverse arches.
pub const T: Arch = Arch { w: 6.05, h: 8.2 };

/// One quarter of a rib vault: from the corner (`w`, `l`) to the crown over the origin.
#[derive(Debug, Clone, Copy)]
pub struct Cell {
    pub w: f32,
    pub l: f32,
    pub spring: f32,
    /// Arch across the vessel, in the plane z = `tz`.
    pub t: Arch,
    pub tz: f32,
    /// Arch along the wall, at x = w.
    pub wall: Arch,
    /// Height of the crown over the springing.
    pub crown: f32,
    /// How far the webs billow.
    pub billow: f32,
    /// Flow from the springing to the crown.
    pub flow: f32,
}

/// The high vault over a 7 m bay.
pub const HIGH: Cell = Cell {
    w: 6.05,
    l: 3.5,
    spring: plan::SPRING,
    t: T,
    tz: 3.5,
    wall: Arch { w: 3.5, h: 7.8 },
    crown: plan::CROWN - plan::SPRING,
    billow: 0.22,
    flow: RIB_FLOW,
};

impl Cell {
    pub fn diag(&self) -> Arch {
        Arch {
            w: self.w.hypot(self.l),
            h: self.crown,
        }
    }
    /// On the diagonal.
    fn d(&self, s: f32) -> V {
        let a = self.diag();
        let (x, y) = a.at(s);
        v(self.w * x / a.w, self.spring + y, self.l * x / a.w)
    }
    fn billowed(&self, a: V, b: V, s: f32, t: f32) -> V {
        a.lerp(b, t) + Y * (self.billow * (PI * t).sin() * s.clamp(0.0, 1.0))
    }
    /// The web between the transverse arch (t = 0) and the diagonal (t = 1); s runs from springing to ridge.
    pub fn across(&self, s: f32, t: f32) -> V {
        let (x, y) = self.t.at(s);
        self.billowed(v(x, self.spring + y, self.tz), self.d(s), s, t)
    }
    /// The web between the wall arch and the diagonal.
    pub fn along(&self, s: f32, t: f32) -> V {
        let (x, y) = self.wall.at(s);
        self.billowed(v(self.w, self.spring + y, x), self.d(s), s, t)
    }
}

type Web<'a> = &'a dyn Fn(f32, f32) -> V;

/// A web in stones: `bands` from springing to ridge, the upper ones split in two. `g` mirrors it in z.
#[allow(clippy::too_many_arguments)]
pub fn web(
    c: &mut Church,
    name: &'static str,
    f: Web,
    g: f32,
    bands: usize,
    split: bool,
    spring: f32,
    flow: f32,
) -> Vec<Id> {
    let mut out = vec![];
    for (i, w) in steps(0.0, 1.0, bands).windows(2).enumerate() {
        let halves: &[(f32, f32)] = if split && i >= 2 {
            &[(0.0, 0.5), (0.5, 1.0)]
        } else {
            &[(0.0, 1.0)]
        };
        for &(t0, t1) in halves {
            out.push(c.part(name, |m| {
                let front = |s: f32, t: f32| {
                    let p = f(w[0] + (w[1] - w[0]) * s, t0 + (t1 - t0) * t);
                    v(p.0, p.1, p.2 * g)
                };
                let centre = v(0.0, spring - 1.0, 0.0);
                let back = |s: f32, t: f32| {
                    let p = front(s, t);
                    p + (p - centre).unit() * 0.24
                };
                let k = m.mark();
                let nt = if t1 - t0 > 0.9 { 4 } else { 2 };
                m.slab(
                    &steps(0.0, 1.0, 3),
                    &steps(0.0, 1.0, nt),
                    &front,
                    &back,
                    0.02,
                );
                m.flow_uv(k, |s, _| spring + flow * (w[0] + (w[1] - w[0]) * s));
            }));
        }
    }
    out
}

/// Half an arch of ribs in the plane x-y through `z`, from +x to the apex, in `n` stones.
#[allow(clippy::too_many_arguments)]
pub fn rib_half(
    c: &mut Church,
    name: &'static str,
    prof: &Prof,
    a: Arch,
    spring: f32,
    z: f32,
    n: usize,
    flow: f32,
    nose: &[(f32, f32)],
) -> Vec<Id> {
    let pl = Plane::new(v(0.0, 0.0, z), v(1.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
    steps(0.0, 1.0, n)
        .windows(2)
        .map(|w| {
            c.part(name, |m| {
                let p = arch_path(
                    &pl,
                    a,
                    spring,
                    (w[0], w[1]),
                    if n == 4 && w[1] > 0.6 { 2 } else { 4 },
                    true,
                    spring,
                    flow / a.len(),
                );
                m.sweep(prof, &p, false);
                // The neon line is finer than the stone.
                let p = arch_path(
                    &pl,
                    a,
                    spring,
                    (w[0], w[1]),
                    7,
                    true,
                    spring,
                    flow / a.len(),
                );
                for q in nose {
                    m.wire_path(&p, q.0, q.1);
                }
            })
        })
        .collect()
}

/// A straight-ish rib on a ridge or web, through `pts` with flow.
pub fn rib_line(m: &mut Mesh, prof: &Prof, pts: &[(V, f32)], nose: f32) {
    let n = pts.len();
    let path: Vec<Pt> = (0..n)
        .map(|i| {
            let t = (pts[(i + 1).min(n - 1)].0 - pts[i.saturating_sub(1)].0).unit();
            let side = t.cross(Y).unit();
            let mut down = side.cross(t);
            if down.1 > 0.0 {
                down = -down;
            }
            Pt::new(pts[i].0, side, down).flow(pts[i].1)
        })
        .collect();
    m.sweep(prof, &path, false);
    m.wire_path(&path, 0.0, nose);
}

/// A hanging carved boss, its top at the origin.
pub fn boss(c: &mut Church, r: f32, flow: f32) -> Id {
    c.part("boss", |m| {
        let k = m.mark();
        m.with(material::GOLD, |m| {
            let p = Prof::poly(&[
                (0.0, -r * 1.02),
                (r * 0.16, -r * 1.0),
                (r * 0.24, -r * 0.86),
                (r * 0.40, -r * 0.84),
                (r * 0.62, -r * 0.76),
                (r * 0.66, -r * 0.66),
                (r * 0.86, -r * 0.62),
                (r * 1.0, -r * 0.48),
                (r * 1.0, -r * 0.34),
                (r * 0.84, -r * 0.20),
                (r * 0.8, 0.1),
                (0.0, 0.1),
            ]);
            m.lathe(V::default(), &p, if r > 0.7 { 24 } else { 14 }, false);
            for (n, a, y, w, h) in [(8, 0.12, -0.90, 0.36, 0.46), (12, 0.50, -0.74, 0.36, 0.52)] {
                for i in 0..n {
                    let t = TAU * i as f32 / n as f32;
                    let d = v(t.cos(), 0.0, t.sin());
                    // Lying on the underside, pointing outwards.
                    let f = Frame::axes(d.cross(-Y), d, -Y, d * (r * a) + Y * (r * y));
                    leaf(m, f, r * w, r * h, r * 0.10);
                }
            }
        });
        let rim: Vec<V> = (0..=16)
            .map(|i| {
                let t = TAU * i as f32 / 16.0;
                v(t.cos() * r, -r * 0.45, t.sin() * r)
            })
            .collect();
        m.wire_y(&rim);
        m.flow(k, |_| flow);
    })
}

/// Everything that repeats in a bay of a vault.
pub struct Vault {
    /// Webs of the quarters (+x, +z) and (+x, −z).
    webs: Vec<Id>,
    diag: Vec<Id>,
    pub trans: Vec<Id>,
    ridge: Vec<Id>,
    boss: Id,
    small: Id,
    cell: Cell,
}

impl Vault {
    pub fn new(c: &mut Church, cell: Cell, bands: usize, size: f32) -> Vault {
        let mut webs = vec![];
        for g in [1.0, -1.0] {
            webs.extend(web(
                c,
                "vault web",
                &|s, t| cell.across(s, t),
                g,
                bands,
                size > 0.9,
                cell.spring,
                cell.flow,
            ));
            webs.extend(web(
                c,
                "vault web",
                &|s, t| cell.along(s, t),
                g,
                bands,
                size > 0.9,
                cell.spring,
                cell.flow,
            ));
        }
        let n = if size > 0.9 { 4 } else { 2 };
        let deep = 0.42 * size;
        let diag = rib_half(
            c,
            "diagonal rib",
            &rib(0.17 * size, deep),
            cell.diag(),
            cell.spring,
            0.0,
            n,
            cell.flow,
            &[(0.0, deep)],
        );
        let deep_t = 0.50 * size;
        let trans = rib_half(
            c,
            "transverse rib",
            &rib(0.25 * size, deep_t),
            cell.t,
            cell.spring,
            0.0,
            n,
            cell.flow,
            &[(0.0, deep_t)],
        );
        let thin = rib(0.10 * size, 0.24 * size);
        let top = cell.spring + cell.flow;
        let mut ridge = vec![];
        for along in [false, true] {
            ridge.push(c.part("ridge rib", |m| {
                let pts: Vec<(V, f32)> = steps(0.0, 1.0, 4)
                    .into_iter()
                    .map(|t| {
                        (
                            if along {
                                cell.along(1.0, t)
                            } else {
                                cell.across(1.0, t)
                            },
                            top,
                        )
                    })
                    .collect();
                rib_line(m, &thin, &pts, 0.24 * size);
            }));
        }
        Vault {
            webs,
            diag,
            trans,
            ridge,
            boss: boss(c, 0.52 * size, top),
            small: boss(c, 0.36 * size, top),
            cell,
        }
    }
    /// Ribs of the transverse arch at the frame's origin plane.
    pub fn arch(&self, c: &mut Church, f: Frame, zone: Zone) {
        for id in &self.trans {
            c.put(*id, f, zone);
            c.put(*id, f.of(Frame::yaw(PI, V::default())), zone);
        }
        c.put(
            self.small,
            f.of(Frame::at(Y * (self.cell.spring + self.cell.t.h))),
            zone,
        );
    }
    /// One bay (frame at the centre of the bay on the floor), without transverse arches.
    pub fn bay(&self, c: &mut Church, f: Frame, st: f32, zone: Zone) {
        let s = v(1.0, 1.0, st);
        for turn in [0.0, PI] {
            let g = f.of(Frame::yaw(turn, V::default()));
            for id in self.webs.iter().chain(&self.ridge) {
                c.put_scaled(*id, g, s, (0.0, 1.0), zone);
            }
        }
        let a = (self.cell.l * st).atan2(self.cell.w);
        // The diagonal is a touch shorter in a shorter bay.
        let k = self.cell.w.hypot(self.cell.l * st) / self.cell.diag().w;
        for turn in [a, -a, PI + a, PI - a] {
            for id in &self.diag {
                c.put_scaled(
                    *id,
                    f.of(Frame::yaw(turn, V::default())),
                    v(k, 1.0, 1.0),
                    (0.0, 1.0),
                    zone,
                );
            }
        }
        c.put(
            self.boss,
            f.of(Frame::at(Y * (self.cell.spring + self.cell.crown))),
            zone,
        );
    }
}

pub fn build(c: &mut Church, w: &Walls) {
    let high = Vault::new(c, HIGH, 4, 1.0);
    // Wall ribs, by bay side.
    let wall_rib = {
        let prof = rib(0.13, 0.26);
        let mut out = vec![];
        for g in [1.0f32, -1.0] {
            for k in steps(0.0, 1.0, 2).windows(2) {
                out.push(c.part("wall rib", |m| {
                    let pl = Plane::new(v(6.0, 0.0, 0.0), v(0.0, 0.0, 1.0), v(1.0, 0.0, 0.0));
                    let a = HIGH.wall;
                    let p = arch_path(
                        &pl,
                        a,
                        plan::SPRING,
                        (k[0], k[1]),
                        4,
                        g > 0.0,
                        plan::SPRING,
                        RIB_FLOW / a.len(),
                    );
                    m.sweep(&prof, &p, false);
                    m.wire_path(&p, 0.0, 0.26);
                }));
            }
        }
        out
    };
    for (bay, zone) in w
        .nave
        .iter()
        .map(|b| (b, Zone::NaveVault))
        .chain(w.choir.iter().map(|b| (b, Zone::Apse)))
        .chain(
            w.transept_open
                .iter()
                .chain(&w.transept_blind)
                .map(|b| (b, Zone::Crossing)),
        )
    {
        let b = Bay { zone, ..*bay };
        for id in &wall_rib {
            b.put(c, *id, V::default());
        }
    }
    let at = |z: f32| Frame::at(v(0.0, 0.0, z));
    for b in 0..plan::NAVE_BAYS {
        let z = -(b as f32) * plan::BAY;
        high.arch(c, at(z - if b == 0 { 0.12 } else { 0.0 }), Zone::NaveVault);
        high.bay(c, at(z - plan::BAY / 2.0), 1.0, Zone::NaveVault);
    }
    for b in 0..plan::CHOIR_BAYS {
        let z = plan::CROSSING_Z1 - b as f32 * plan::BAY;
        high.bay(c, at(z - plan::BAY / 2.0), 1.0, Zone::Apse);
        high.arch(c, at(z - plan::BAY), Zone::Apse);
    }
    let len = (plan::TRANSEPT_END - plan::NAVE_HALF) / 2.0;
    for g in [-1.0, 1.0] {
        for k in 0..2 {
            let x = plan::NAVE_HALF + len * (k as f32 + 0.5);
            let f = |x: f32| Frame::yaw(FRAC_PI_2, v(g * x, 0.0, CROSS));
            high.bay(c, f(x), len / plan::BAY, Zone::Crossing);
            let end = x + len / 2.0 - if k == 1 { 0.12 } else { 0.0 };
            high.arch(c, f(end), Zone::Crossing);
        }
    }
    crossing(c);
}

/// The star vault over the crossing, and its four great arches.
fn crossing(c: &mut Church) {
    let cell = Cell {
        w: 6.05,
        l: 6.05,
        spring: plan::SPRING,
        t: T,
        tz: 6.5,
        wall: T,
        crown: plan::CROSSING_CROWN - plan::SPRING,
        billow: 0.15,
        flow: RIB_FLOW,
    };
    let top = plan::FLOW_CROWN;
    let mut parts = vec![];
    for g in [1.0, -1.0] {
        parts.extend(web(
            c,
            "star web",
            &|s, t| cell.across(s, t),
            g,
            6,
            true,
            cell.spring,
            cell.flow,
        ));
    }
    // Tiercerons to the ridge, liernes from there to the diagonal: the star.
    let tier = rib(0.13, 0.32);
    let slim = rib(0.10, 0.24);
    for g in [1.0f32, -1.0] {
        let on = |s: f32, t: f32| {
            let p = cell.across(s, t);
            (v(p.0, p.1, p.2 * g), plan::SPRING + RIB_FLOW * s)
        };
        for k in steps(0.06, 1.0, 3).windows(2) {
            parts.push(c.part("tierceron", |m| {
                let pts: Vec<_> = steps(k[0], k[1], 5)
                    .into_iter()
                    .map(|s| on(s, 0.5))
                    .collect();
                rib_line(m, &tier, &pts, 0.32);
            }));
        }
        for (a, b) in [((1.0, 0.5), (0.70, 1.0)), ((1.0, 0.5), (0.74, 0.0))] {
            parts.push(c.part("lierne", |m| {
                let pts: Vec<_> = steps(0.0, 1.0, 5)
                    .into_iter()
                    .map(|t| on(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t))
                    .collect();
                rib_line(m, &slim, &pts, 0.24);
            }));
        }
    }
    parts.push(c.part("ridge rib", |m| {
        let pts: Vec<_> = steps(0.0, 1.0, 8)
            .into_iter()
            .map(|t| (cell.across(1.0, t), top))
            .collect();
        rib_line(m, &slim, &pts, 0.24);
    }));
    let small = boss(c, 0.34, top);
    let diag = rib_half(
        c,
        "diagonal rib",
        &rib(0.21, 0.5),
        cell.diag(),
        cell.spring,
        0.0,
        5,
        cell.flow,
        &[(0.0, 0.5)],
    );
    let great = {
        let prof = super::profile::orders(&[(0.95, 0.24), (0.68, 0.48), (0.38, 0.74)], 0.075);
        rib_half(
            c,
            "crossing arch",
            &prof,
            T,
            cell.spring,
            0.0,
            5,
            cell.flow,
            &[(0.9, 0.2), (-0.9, 0.2), (0.0, 0.76)],
        )
    };
    let mid = Frame::at(v(0.0, 0.0, CROSS));
    for i in 0..4 {
        let turn = Frame::yaw(i as f32 * FRAC_PI_2, V::default());
        let f = mid.of(turn);
        for id in &parts {
            c.put(*id, f, Zone::Crossing);
        }
        for id in &diag {
            c.put(
                *id,
                mid.of(Frame::yaw(i as f32 * FRAC_PI_2 + PI / 4.0, V::default())),
                Zone::Crossing,
            );
        }
        let arch = f.of(Frame::at(v(0.0, 0.0, 6.5)));
        for id in &great {
            c.put(*id, arch, Zone::Crossing);
            c.put(*id, arch.of(Frame::yaw(PI, V::default())), Zone::Crossing);
        }
        let p = cell.across(1.0, 0.5);
        c.put(small, f.of(Frame::at(p)), Zone::Crossing);
    }
    let big = boss(c, 0.95, top);
    c.put(
        big,
        mid.of(Frame::at(Y * plan::CROSSING_CROWN)),
        Zone::Crossing,
    );
}
