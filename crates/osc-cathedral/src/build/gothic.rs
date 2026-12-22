//! The Gothic vocabulary: arches, walls round arches, tracery, glass, leaves, gables, figures.

use super::math::{Frame, V, Y, hash, mix, steps, v};
use super::mesh::{Mesh, Pt};
use super::profile::{Arch, Prof, bar, blade, half_bar};
use crate::model::material;
use std::f32::consts::{PI, TAU};

type P2 = (f32, f32);

/// An upright drawing plane. The viewer is on the side of `n`.
#[derive(Debug, Clone, Copy)]
pub struct Plane {
    pub o: V,
    pub x: V,
    pub n: V,
}

impl Plane {
    pub const fn new(o: V, x: V, n: V) -> Plane {
        Plane { o, x, n }
    }
    pub fn at(&self, x: f32, y: f32) -> V {
        self.o + self.x * x + Y * y
    }
    /// The same plane `d` nearer to the viewer.
    pub fn out(self, d: f32) -> Plane {
        Plane {
            o: self.o + self.n * d,
            ..self
        }
    }
}

/// Stations along half an arch from `s0` to `s1` (0 = springing, 1 = apex); `right` = the +x half. The
/// profile's a is the plane's normal, b points into the opening. Flow runs on from `flow` at the springing
/// at `rate` per metre.
#[allow(clippy::too_many_arguments)]
pub fn arch_path(
    pl: &Plane,
    a: Arch,
    spring: f32,
    (s0, s1): (f32, f32),
    n: usize,
    right: bool,
    flow: f32,
    rate: f32,
) -> Vec<Pt> {
    let g = if right { 1.0 } else { -1.0 };
    let len = a.len() * rate;
    steps(s0, s1, n)
        .into_iter()
        .map(|s| {
            let (x, y) = a.at(s);
            let (nx, ny) = a.normal(s);
            let inw = -(pl.x * (nx * g) + Y * ny);
            // Mitre at the apex.
            let up = if s > 0.9999 { Y * (-1.0 / ny) } else { inw };
            Pt {
                nup: inw,
                ..Pt::new(pl.at(x * g, spring + y), pl.n, up)
            }
            .flow(flow + s * len)
        })
        .collect()
}

/// Stations up a jamb at ±x (b into the opening).
pub fn jamb_path(pl: &Plane, x: f32, y0: f32, y1: f32) -> Vec<Pt> {
    let inw = pl.x * -x.signum();
    vec![
        Pt::new(pl.at(x, y0), pl.n, inw),
        Pt::new(pl.at(x, y1), pl.n, inw),
    ]
}

/// Stations along a flat curve in the plane: a = across it, b = towards the viewer. Corners are mitred.
pub fn flat_path(pl: &Plane, pts: &[P2], ring: bool) -> Vec<Pt> {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let prev = if i > 0 {
                Some(pts[i - 1])
            } else {
                ring.then(|| pts[n - 1])
            };
            let next = if i + 1 < n {
                Some(pts[i + 1])
            } else {
                ring.then(|| pts[0])
            };
            let p = pts[i];
            let dir = |a: P2, b: P2| {
                let (x, y) = (b.0 - a.0, b.1 - a.1);
                let l = x.hypot(y).max(1e-6);
                (x / l, y / l)
            };
            let (a, b) = match (prev, next) {
                (Some(a), Some(b)) => (dir(a, p), dir(p, b)),
                (Some(a), None) => (dir(a, p), dir(a, p)),
                (None, Some(b)) => (dir(p, b), dir(p, b)),
                _ => ((1.0, 0.0), (1.0, 0.0)),
            };
            let (tx, ty) = (a.0 + b.0, a.1 + b.1);
            let l = tx.hypot(ty).max(1e-6);
            let (tx, ty) = (tx / l, ty / l);
            let c = (tx * a.0 + ty * a.1).max(0.3);
            let side = pl.x * -ty + Y * tx;
            Pt {
                nside: side,
                ..Pt::new(pl.at(p.0, p.1), side * (1.0 / c), pl.n)
            }
        })
        .collect()
}

/// Points of an arc (degrees).
pub fn arc(c: P2, r: f32, a0: f32, a1: f32, n: usize) -> Vec<P2> {
    steps(a0, a1, n)
        .into_iter()
        .map(|a| {
            let (s, k) = a.to_radians().sin_cos();
            (c.0 + r * k, c.1 + r * s)
        })
        .collect()
}

/// A tracery bar along a flat curve, with its neon line.
pub fn stroke(m: &mut Mesh, pl: &Plane, pts: &[P2], ring: bool, w: f32, d: f32) {
    if m.lod && m.relief && w < 0.035 {
        return;
    }
    let path = flat_path(pl, pts, ring);
    // The slim ones are plain blades.
    let p = match (m.relief, w < 0.06) {
        (half, true) => blade(w, d, half),
        (true, _) => half_bar(w, d),
        _ => bar(w, d),
    };
    m.sweep_open(&p, &path, ring);
    m.wire_path(&path, 0.0, 0.0);
    if ring {
        m.wire_path(&[path[path.len() - 1], path[0]], 0.0, 0.0);
    }
}

/// A thin cusp bar, without neon.
fn cusp(m: &mut Mesh, pl: &Plane, pts: &[P2], w: f32, d: f32) {
    if m.lod && w < 0.045 {
        return;
    }
    let p = blade(w, d, m.relief);
    m.sweep_open(&p, &flat_path(pl, pts, false), false);
}

/// `n` foils inside a circle.
#[allow(clippy::too_many_arguments)]
pub fn foils(m: &mut Mesh, pl: &Plane, c: P2, r: f32, n: usize, turn: f32, w: f32, d: f32) {
    let h = PI / n as f32;
    let rf = r * h.sin() / (1.0 + h.sin()) * 1.03;
    let e = r - rf;
    let rho = e * h.cos() - (rf * rf - (e * h.sin()).powi(2)).max(0.0).sqrt();
    // Angle of the cusp seen from the foil's centre.
    let a = (rho * h.sin()).atan2(rho * h.cos() - e).to_degrees();
    for i in 0..n {
        let t = turn + 360.0 * i as f32 / n as f32;
        let (s, k) = t.to_radians().sin_cos();
        let pts = arc(
            (c.0 + e * k, c.1 + e * s),
            rf,
            t - a,
            t + a,
            ((2.0 * a
                / if r < 0.3 {
                    58.0
                } else if r < 0.6 {
                    48.0
                } else {
                    36.0
                })
            .ceil() as usize)
                .max(3),
        );
        cusp(m, pl, &pts, w, d);
    }
}

/// Everything about a window's bars.
#[derive(Debug, Clone, Copy)]
pub struct Tracery {
    pub sill: f32,
    pub spring: f32,
    pub arch: Arch,
    /// How often it divides in two.
    pub levels: u32,
    /// Foils in the big circle.
    pub foils: usize,
    /// Bar half width and half depth.
    pub bar: P2,
}

/// The largest circle above two sub-arches inside an arch: (height above the springing, radius).
fn crown_circle(a: Arch, sub: Arch, drop: f32) -> P2 {
    let circ = |a: Arch| (a.w * a.w + a.h * a.h) / (2.0 * a.w);
    let (r, r2) = (circ(a), circ(sub));
    let (mut lo, mut hi) = (sub.h * 0.3, a.h);
    for _ in 0..30 {
        let y = (lo + hi) / 2.0;
        let inside = r - (r - a.w).hypot(y);
        // The right sub-arch's left arc is centred at x = r2.
        let above = r2.hypot(y + drop) - r2;
        if above > inside { hi = y } else { lo = y }
    }
    (lo, r - (r - a.w).hypot(lo))
}

impl Tracery {
    /// Bars of the whole window about x = `cx`; the outermost arch is left to the surround.
    pub fn draw(&self, m: &mut Mesh, pl: &Plane, cx: f32) {
        self.part(m, pl, cx, self.arch, self.spring, self.levels, self.bar);
    }
    #[allow(clippy::too_many_arguments)]
    fn part(&self, m: &mut Mesh, pl: &Plane, cx: f32, a: Arch, spring: f32, lv: u32, b: P2) {
        if lv == 0 {
            // A cusped lancet head.
            let r = a.w * 0.62;
            for g in [-1.0, 1.0] {
                let mut pts = arc(
                    (cx + g * (a.w - r), spring + a.h * 0.12),
                    r,
                    if g > 0.0 { -40.0 } else { 220.0 },
                    if g > 0.0 { 75.0 } else { 105.0 },
                    4,
                );
                let top = a.h * 0.93;
                pts.push((cx + g * a.w * 0.2, spring + mix(a.h * 0.55, top, 0.62)));
                pts.push((cx, spring + top));
                cusp(m, pl, &pts, b.0 * 0.6, b.1 * 0.55);
            }
            return;
        }
        let drop = a.h * 0.10;
        let sub = Arch {
            w: a.w / 2.0,
            h: a.h * 0.5,
        };
        let s2 = spring - drop;
        // Mullion, sub-arches.
        stroke(m, pl, &[(cx, self.sill), (cx, s2)], false, b.0, b.1);
        for g in [-1.0, 1.0] {
            let c = cx + g * a.w / 2.0;
            for h in [-1.0f32, 1.0] {
                let pts: Vec<P2> = steps(0.0, 1.0, if lv > 1 { 8 } else { 5 })
                    .into_iter()
                    .map(|s| {
                        let (x, y) = sub.at(s);
                        (c + h * x, s2 + y)
                    })
                    .collect();
                stroke(m, pl, &pts, false, b.0, b.1);
            }
            self.part(m, pl, c, sub, s2, lv - 1, (b.0 * 0.78, b.1 * 0.8));
        }
        let (y, r) = crown_circle(a, sub, drop);
        let r = r - b.0 * 0.4;
        let c = (cx, spring + y);
        let n = if lv == self.levels { 24 } else { 14 };
        stroke(m, pl, &ring(c, r, n), true, b.0, b.1);
        let k = if lv == self.levels {
            self.foils
        } else {
            [3, 4, 5][(lv as usize + self.foils) % 3]
        };
        foils(m, pl, c, r - b.0 * 0.7, k, 90.0, b.0 * 0.66, b.1 * 0.6);
        if lv == self.levels && r > 0.9 {
            // A small rose in the middle, held by spokes.
            stroke(m, pl, &ring(c, r * 0.24, 12), true, b.0 * 0.7, b.1 * 0.7);
            for i in 0..k {
                let t = (90.0 + 360.0 * (i as f32 + 0.5) / k as f32).to_radians();
                let q = |d: f32| (c.0 + d * t.cos(), c.1 + d * t.sin());
                stroke(
                    m,
                    pl,
                    &[q(r * 0.24), q(r * 0.56)],
                    false,
                    b.0 * 0.6,
                    b.1 * 0.6,
                );
            }
        }
    }
}

/// Points of a circle.
pub fn ring(c: P2, r: f32, n: usize) -> Vec<P2> {
    let mut p = arc(c, r, 0.0, 360.0, n);
    p.pop();
    p
}

/// Outline of a pointed window, anticlockwise from the bottom right.
pub fn window_outline(a: Arch, sill: f32, spring: f32, n: usize) -> Vec<P2> {
    let mut p = vec![(a.w, sill)];
    for s in steps(0.0, 1.0, n) {
        let (x, y) = a.at(s);
        p.push((x, spring + y));
    }
    for s in steps(1.0, 0.0, n).into_iter().skip(1) {
        let (x, y) = a.at(s);
        p.push((-x, spring + y));
    }
    p.push((-a.w, sill));
    p
}

/// Keep the part of a convex polygon where (p − o)·d ≤ 0.
fn clip(p: &[P2], o: P2, d: P2) -> Vec<P2> {
    let f = |q: P2| (q.0 - o.0) * d.0 + (q.1 - o.1) * d.1;
    let mut out = Vec::with_capacity(p.len() + 1);
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        let (x, y) = (f(a), f(b));
        if x <= 0.0 {
            out.push(a);
        }
        if (x < 0.0 && y > 0.0) || (x > 0.0 && y < 0.0) {
            let t = x / (x - y);
            out.push((mix(a.0, b.0, t), mix(a.1, b.1, t)));
        }
    }
    out
}

/// Leaded glass: one pane per site (Voronoi cells of `sites`) filling the convex `outline`, seen from both
/// sides. Only the cells of `take` sites are drawn, so that a window can come apart.
pub fn glass(m: &mut Mesh, pl: &Plane, outline: &[P2], sites: &[P2], take: &dyn Fn(P2) -> bool) {
    let base = m.cell;
    m.with(material::GLASS, |m| {
        for (i, &s) in sites.iter().enumerate() {
            if !take(s) {
                continue;
            }
            let mut p = outline.to_vec();
            for (j, &q) in sites.iter().enumerate() {
                let d = (q.0 - s.0, q.1 - s.1);
                if j != i && d.0.hypot(d.1) < 3.0 {
                    p = clip(&p, ((s.0 + q.0) / 2.0, (s.1 + q.1) / 2.0), d);
                }
            }
            // Drop slivers' doubled corners.
            p.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 0.01);
            if p.len() < 3 {
                continue;
            }
            m.cell = base + i as u32 + 1;
            let k = p.len() as f32;
            let c = p
                .iter()
                .fold((0.0, 0.0), |a, b| (a.0 + b.0 / k, a.1 + b.1 / k));
            for (g, n) in [(1.0, pl.n), (-1.0, -pl.n)] {
                let q = pl.out(0.012 * g);
                if m.lod || g < 0.0 {
                    let pts: Vec<V> = p.iter().map(|p| q.at(p.0, p.1)).collect();
                    m.face(&pts, n);
                    continue;
                }
                let rim: Vec<u32> = p.iter().map(|p| m.push(q.at(p.0, p.1), n)).collect();
                let inner: Vec<u32> = p
                    .iter()
                    .map(|p| {
                        let d = (c.0 - p.0, c.1 - p.1);
                        let l = d.0.hypot(d.1).max(1e-5);
                        let t = (0.055 / l).min(0.6);
                        m.push(q.at(p.0 + d.0 * t, p.1 + d.1 * t) + n * 0.004, n)
                    })
                    .collect();
                for r in &rim {
                    m.verts[*r as usize].edge = 1.0;
                }
                let k = rim.len();
                for j in 0..k {
                    let l = (j + 1) % k;
                    m.quad(rim[j], rim[l], inner[l], inner[j]);
                }
                for j in 1..k - 1 {
                    m.tri(inner[0], inner[j], inner[j + 1]);
                }
            }
        }
    });
    m.cell = base;
}

/// Sites for a window of `lights` lancets: mirrored about every mullion, so the leads follow the stone.
pub fn sites(w: f32, sill: f32, top: f32, lights: usize, size: f32, seed: u32) -> Vec<P2> {
    let lw = 2.0 * w / lights as f32;
    let cols = ((lw / size).round() as usize).max(1);
    let rows = ((top - sill) / size).ceil() as usize;
    let mut out = Vec::new();
    for l in 0..lights {
        for r in 0..rows {
            for c in 0..cols {
                let h = |k: u32| hash(seed * 977 + (r * 31 + c * 7) as u32 * 13 + k) - 0.5;
                let mut x = (c as f32 + 0.5 + 0.55 * h(1)) / cols as f32;
                if l % 2 == 1 {
                    x = 1.0 - x;
                }
                let y = sill + (r as f32 + 0.5 + 0.6 * h(2) + 0.25 * (c % 2) as f32) * size;
                out.push((-w + lw * (l as f32 + x), y));
            }
        }
    }
    out
}

/// A curling leaf: the frame's +Y is up, +Z out of the stone.
pub fn leaf(m: &mut Mesh, at: Frame, w: f32, h: f32, curl: f32) {
    let f = move |u: f32, t: f32, d: f32| {
        let x = u * 2.0 - 1.0;
        let wide =
            (0.5 + 1.1 * t) * (1.0 - t.powi(3)).max(0.05).sqrt() * (1.0 + 0.16 * (t * 19.0).sin());
        let out = curl * (t * t * 1.25 - 0.35 * t.powi(6));
        let up = h * (t - 0.22 * t.powi(5));
        let ridge = (1.0 - x.abs()) * w * 0.16 - x * x * w * 0.10;
        at.pt(v(x * wide * w / 2.0, up, out + ridge - d))
    };
    if m.lod || h < 0.26 {
        // Small ones: one folded skin, its back against the stone.
        let (us, vs): (&[f32], &[f32]) = if m.lod {
            (&[0.0, 1.0], &[0.0, 0.7, 1.0])
        } else {
            (&[0.0, 0.5, 1.0], &[0.0, 0.45, 0.8, 1.0])
        };
        m.sheet(us, vs, &|u, t| f(u, t, 0.0), at.rot(v(0.0, 0.0, 1.0)));
        return;
    }
    let n = at.rot(v(0.0, 0.0, 1.0));
    m.sheet(
        &[0.0, 0.25, 0.5, 0.75, 1.0],
        &[0.0, 0.35, 0.7, 1.0],
        &|u, t| f(u, t, 0.0),
        n,
    );
    m.sheet(
        &[0.0, 0.5, 1.0],
        &[0.0, 0.35, 0.7, 1.0],
        &|u, t| f(u, t, w * 0.5 * u * (1.0 - u)),
        -n,
    );
}

/// A bud on a curled stem: the frame's +Y points along the edge it grows on, +Z away from it.
pub fn crocket(m: &mut Mesh, at: Frame, s: f32) {
    if m.lod {
        let p = [(v(0.0, -0.1, 0.0), 0.3), (v(0.0, 0.7, 1.1), 0.22)];
        m.limb(&p.map(|(p, r)| (at.pt(p * s), r * s)), 3);
        return;
    }
    if s < 0.07 {
        let p = [
            (v(0.0, 0.0, 0.0), 0.28),
            (v(0.0, 0.7, 0.8), 0.17),
            (v(0.0, 0.95, 1.15), 0.32),
            (v(0.0, 0.6, 1.3), 0.12),
        ];
        m.limb(
            &p.map(|(p, r)| (at.pt(p * s), r * s)),
            if s < 0.045 { 3 } else { 4 },
        );
        return;
    }
    let p = [
        (v(0.0, -0.3, -0.2), 0.34),
        (v(0.0, 0.25, 0.45), 0.20),
        (v(0.0, 0.7, 0.75), 0.17),
        (v(0.0, 0.95, 1.05), 0.34),
        (v(0.0, 0.75, 1.32), 0.28),
        (v(0.0, 0.5, 1.36), 0.08),
    ];
    m.limb(&p.map(|(p, r)| (at.pt(p * s), r * s)), 5);
}

/// A fleuron standing on `at`, about 3.4 `s` high.
pub fn finial(m: &mut Mesh, at: V, s: f32) {
    if s < 0.06 || m.lod {
        let p = [
            (0.0, 0.2),
            (0.8, 0.14),
            (1.0, 0.36),
            (1.3, 0.14),
            (2.0, 0.13),
            (2.5, 0.42),
            (3.4, 0.02),
        ];
        let p = p.map(|(y, r)| (at + Y * (y * s), r * s));
        m.limb(if m.lod { &p[3..] } else { &p }, 5);
        m.wire_y(&[at, at + Y * (3.5 * s)]);
        return;
    }
    let p = Prof::poly(&[
        (0.0, -0.2 * s),
        (0.24 * s, -0.2 * s),
        (0.16 * s, 0.7 * s),
        (0.36 * s, 0.85 * s),
        (0.16 * s, 1.05 * s),
        (0.13 * s, 1.9 * s),
        (0.34 * s, 2.3 * s),
        (0.40 * s, 2.6 * s),
        (0.16 * s, 3.05 * s),
        (0.0, 3.5 * s),
    ]);
    m.lathe(at, &p, 8, false);
    if !m.lod {
        for i in 0..4 {
            let (z, x) = (TAU * i as f32 / 4.0).sin_cos();
            crocket(m, Frame::facing(v(x, 0.0, z), at + Y * (1.0 * s)), 0.55 * s);
        }
    }
    m.wire_y(&[at, at + Y * (3.5 * s)]);
}

/// A square pinnacle: shaft with little gables, crocketed spire and finial. `r` = half width at the foot.
pub fn pinnacle(m: &mut Mesh, at: V, r: f32, shaft: f32, spire: f32) {
    let q = r * 2f32.sqrt();
    let p = Prof::poly(&[
        (0.0, 0.0),
        (q * 1.2, 0.0),
        (q * 1.2, r * 0.3),
        (q, r * 0.6),
        (q, shaft),
        (0.0, shaft),
    ]);
    m.lathe(at, &p, 4, true);
    for i in 0..4 {
        let a = TAU * i as f32 / 4.0;
        let n = v(a.cos(), 0.0, a.sin());
        let pl = Plane::new(at + n * (r * 1.02), n.cross(Y), n);
        // Gablet over each face, sunk panel lines below.
        stroke(
            m,
            &pl,
            &[
                (-r, shaft - r * 0.2),
                (0.0, shaft + r * 1.9),
                (r, shaft - r * 0.2),
            ],
            false,
            r * 0.13,
            r * 0.2,
        );
        m.face(
            &[
                pl.at(-r, shaft - r * 0.1),
                pl.at(r, shaft - r * 0.1),
                pl.at(0.0, shaft + r * 1.8),
            ],
            n,
        );
        if !m.lod {
            stroke(
                m,
                &pl,
                &[(0.0, r * 0.7), (0.0, shaft - r * 0.2)],
                false,
                r * 0.10,
                r * 0.12,
            );
        }
    }
    m.spire(at + Y * shaft, q * 0.92, 0.02, spire, 4);
    let n = ((spire / (r * 1.1)) as usize).clamp(3, if r < 0.1 { 5 } else { 8 });
    for i in 0..4 {
        let a = TAU * (i as f32 + 0.5) / 4.0;
        let d = v(a.cos(), 0.0, a.sin());
        for k in 0..n {
            if m.lod && k % 2 == 1 {
                continue;
            }
            let t = (k as f32 + 0.7) / (n as f32 + 0.6);
            let p = at + Y * (shaft + spire * t) + d * (q * 0.92 * (1.0 - t));
            crocket(m, Frame::facing(d, p), r * mix(0.42, 0.26, t));
        }
        m.wire_y(&[at + d * q, at + d * q + Y * shaft, at + Y * (shaft + spire)]);
    }
    finial(m, at + Y * (shaft + spire * 0.94), r * 0.45);
}

/// A steep crocketed gable: half width `w`, foot at `y0`, `h` high. From the height `fill` up it is a solid
/// panel with blind tracery; `None` leaves it open, with a cusped circle.
pub fn gable(m: &mut Mesh, pl: &Plane, w: f32, y0: f32, h: f32, bar_w: f32, fill: Option<f32>) {
    let d = bar_w * 1.3;
    let pts = [(-w, y0), (0.0, y0 + h), (w, y0)];
    let path = flat_path(pl, &pts, false);
    m.sweep(&bar(bar_w, d), &path, false);
    m.wire_path(&path, 0.0, d);
    // The triangle above `fill`.
    let f0 = fill.unwrap_or(y0).max(y0);
    let (fw, fh) = (w * (y0 + h - f0) / h, y0 + h - f0);
    m.wire_y(&[pl.at(-fw, f0), pl.at(fw, f0)]);
    if fill.is_some() {
        let e = d * 0.35;
        for g in [1.0, -1.0] {
            let q = pl.out(e * g);
            m.face(&[q.at(-fw, f0), q.at(fw, f0), q.at(0.0, y0 + h)], pl.n * g);
        }
        let (q, k) = (pl.out(-e), pl.out(e));
        m.face(
            &[q.at(-fw, f0), q.at(fw, f0), k.at(fw, f0), k.at(-fw, f0)],
            -Y,
        );
        let foot = [
            Pt::new(k.at(-fw, f0), Y, pl.n),
            Pt::new(k.at(fw, f0), Y, pl.n),
        ];
        m.sweep_open(&bar(bar_w * 0.7, d * 0.8), &foot, false);
    }
    // In-circle, and smaller ones in the corners.
    let fl = fw.hypot(fh);
    let ri = fw * fh / (fw + fl);
    let q = if fill.is_some() {
        pl.out(d * 0.35)
    } else {
        *pl
    };
    let old = std::mem::replace(&mut m.relief, fill.is_some());
    let mut round = |c: P2, r: f32, n: usize| {
        stroke(
            m,
            &q,
            &ring(c, r, if r < 0.2 { 9 } else { 18 }),
            true,
            bar_w * 0.5,
            d * 0.7,
        );
        foils(m, &q, c, r - bar_w * 0.35, n, 90.0, bar_w * 0.38, d * 0.55);
    };
    round((0.0, f0 + ri), ri * 0.86, if ri > 0.35 { 6 } else { 3 });
    if fill.is_some() && ri > 0.35 {
        // Tangent to the first along the bisectors.
        let half = (fh / fw).atan() / 2.0;
        let k = (1.0 - half.sin()) / (1.0 + half.sin());
        for g in [-1.0, 1.0] {
            let r = ri * k;
            round((g * (fw - r / half.tan()), f0 + r), r * 0.84, 3);
        }
        let half = PI / 2.0 - 2.0 * half;
        let k = (1.0 - half.sin()) / (1.0 + half.sin());
        let r = ri * k;
        round((0.0, y0 + h - r / half.sin()), r * 0.84, 3);
    }
    m.relief = old;
    let l = w.hypot(h);
    let n = ((l / (bar_w * 5.0)) as usize).clamp(3, 12);
    for g in [-1.0, 1.0] {
        let nn = (pl.x * (g * h) + Y * w).unit();
        let along = (pl.x * (-g * w) + Y * h).unit();
        for k in 0..n {
            if m.lod && k % 2 == 1 {
                continue;
            }
            let t = (k as f32 + 0.6) / (n as f32 + 0.3);
            let p = pl.at(g * w * (1.0 - t), y0 + h * t) + nn * (bar_w * 0.9);
            let f = Frame::axes(along.cross(nn), along, nn, p);
            crocket(m, f, bar_w * 1.15);
        }
    }
    finial(m, pl.at(0.0, y0 + h), bar_w * 1.5);
}

/// What a figure carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Book,
    Staff,
    Praying,
    Angel,
    Sword,
}

/// A robed figure facing the frame's +Z, `h` metres high.
pub fn figure(m: &mut Mesh, at: Frame, h: f32, kind: Kind, seed: u32) {
    let s = h / 1.8;
    let p = |x: f32, y: f32, z: f32| at.pt(v(x, y, z) * s);
    let rows: [(f32, f32, f32); 13] = [
        (0.0, 0.33, 0.27),
        (0.06, 0.315, 0.26),
        (0.25, 0.27, 0.225),
        (0.5, 0.235, 0.20),
        (0.75, 0.215, 0.185),
        (0.92, 0.195, 0.165),
        (1.02, 0.185, 0.155),
        (1.12, 0.20, 0.16),
        (1.28, 0.225, 0.165),
        (1.38, 0.235, 0.15),
        (1.45, 0.19, 0.125),
        (1.49, 0.10, 0.09),
        (1.56, 0.07, 0.07),
    ];
    // Large figures get deeper drapery.
    let (n, folds) = if h > 1.3 {
        (33, 3.5 + 0.5 * (seed % 3) as f32)
    } else {
        (18, 2.0)
    };
    let turn = hash(seed) * TAU;
    let sway = (hash(seed + 7) - 0.5) * 0.12;
    let lean = |y: f32| sway * (y * 2.2).sin();
    let body: Vec<Vec<V>> = rows
        .iter()
        .map(|&(y, a, b)| {
            let deep = (0.38 * (1.0 - y / 1.3)).max(0.02);
            (0..n)
                .map(|j| {
                    let t = TAU * j as f32 / n as f32;
                    // Round folds with narrow hollows, leaning a little.
                    let w = (folds * t + turn + y * 0.9 + 0.7 * (2.0 * t + turn).sin())
                        .sin()
                        .abs();
                    let k = 1.0 + 0.08 * deep - deep * (1.0 - w).powf(1.6);
                    p(
                        a * k * t.cos() + lean(y),
                        y,
                        b * k * t.sin() + 0.03 * (1.2 - y).max(0.0) * (t.sin() + 1.0),
                    )
                })
                .collect()
        })
        .collect();
    m.skin(&body, &|i, _| if i == 0 { 1.0 } else { 0.0 });
    // A mantle over it: hanging in swags from the shoulders, higher on one side.
    if !m.lod {
        let side = if seed % 2 == 0 { 1.0 } else { -1.0 };
        let mantle: Vec<Vec<V>> = [0.0, 0.015, 0.2, 0.4, 0.6, 0.8, 1.0]
            .into_iter()
            .map(|r| {
                (0..n)
                    .map(|j| {
                        let t = TAU * j as f32 / n as f32;
                        let hem = 0.62 - 0.26 * side * t.cos()
                            + 0.20 * t.sin()
                            + 0.04 * (4.0 * t + turn).sin();
                        let y = mix(hem, 1.40, r);
                        let (mut a, mut b) = (0.235, 0.165);
                        for w in rows.windows(2) {
                            if y >= w[0].0 && y <= w[1].0 {
                                let k = (y - w[0].0) / (w[1].0 - w[0].0);
                                (a, b) = (mix(w[0].1, w[1].1, k), mix(w[0].2, w[1].2, k));
                            }
                        }
                        // Swags: folds run across the body, not down.
                        let f = (y * 17.0 + side * 2.6 * t.cos() + turn).sin().abs();
                        let k = 1.03
                            + 0.06 * f * (1.0 - r * 0.8)
                            + if r == 0.0 { -0.09 } else { 0.03 * (1.0 - r) };
                        p(
                            a * k * t.cos() + lean(y),
                            y,
                            (b * k + 0.006) * t.sin() + 0.03 * (1.2 - y).max(0.0) * (t.sin() + 1.0),
                        )
                    })
                    .collect()
            })
            .collect();
        m.skin(&mantle, &|i, _| if i == 1 { 1.0 } else { 0.0 });
    }
    let hx = sway * 0.5;
    let tilt = if kind == Kind::Praying { 0.05 } else { 0.015 };
    m.ball(
        p(hx, 1.665, 0.02 + tilt),
        v(0.080, 0.118, 0.095) * s,
        if h > 1.3 { 12 } else { 8 },
    );
    // Hair or hood.
    m.ball(p(hx, 1.70, -0.03 + tilt), v(0.100, 0.118, 0.098) * s, 8);
    m.limb(
        &[
            (p(hx, 1.70, -0.05 + tilt), 0.085 * s),
            (p(hx, 1.55, -0.07), 0.095 * s),
            (p(hx, 1.40, -0.09), 0.07 * s),
        ],
        6,
    );
    if !m.lod && h > 1.3 {
        // Nose and brow catch the light.
        m.limb(
            &[
                (p(hx, 1.70, 0.108 + tilt), 0.010 * s),
                (p(hx, 1.655, 0.124 + tilt), 0.014 * s),
                (p(hx, 1.64, 0.110 + tilt), 0.010 * s),
            ],
            5,
        );
        for g in [-1.0, 1.0] {
            m.limb(
                &[
                    (p(hx + g * 0.012, 1.70, 0.107 + tilt), 0.008 * s),
                    (p(hx + g * 0.058, 1.702, 0.078 + tilt), 0.010 * s),
                ],
                4,
            );
        }
        m.ball(p(hx, 1.612, 0.093 + tilt), v(0.026, 0.009, 0.016) * s, 6);
    }
    // Beard or veil.
    if seed % 2 == 0 {
        m.ball(p(hx, 1.545, 0.065 + tilt), v(0.050, 0.080, 0.045) * s, 8);
    }
    let mut arm = |pts: &[(f32, f32, f32, f32)]| {
        let q: Vec<(V, f32)> = pts
            .iter()
            .map(|&(x, y, z, r)| (p(x, y, z), r * s))
            .collect();
        m.limb(&q, 6);
    };
    let bent = |g: f32, hx: f32, hy: f32, hz: f32| {
        [
            (g * 0.17, 1.40, 0.0, 0.075),
            (g * 0.27, 1.26, 0.02, 0.085),
            (g * 0.29, 1.08, 0.08, 0.095),
            (
                mix(g * 0.29, hx, 0.6),
                mix(1.05, hy, 0.6),
                mix(0.10, hz, 0.6),
                0.085,
            ),
            (hx, hy, hz, 0.055),
            (mix(g * 0.29, hx, 1.25), hy + 0.05, hz + 0.02, 0.03),
        ]
    };
    match kind {
        Kind::Book => {
            arm(&bent(1.0, 0.10, 1.16, 0.26));
            arm(&bent(-1.0, -0.10, 1.02, 0.26));
            let f = Frame::axes(
                at.rot(v(1.0, 0.0, 0.0)),
                at.rot(Y),
                at.rot(v(0.0, 0.0, 1.0)),
                p(0.02, 1.0, 0.25),
            );
            m.placed(f, v(s, s, s), |m| {
                m.block(
                    v(-0.10, 0.0, 0.0),
                    v(0.10, 0.26, 0.06),
                    v(0.0, 0.0, 1.0),
                    1.0,
                    0.008,
                );
            });
        }
        Kind::Praying | Kind::Angel => {
            arm(&bent(1.0, 0.03, 1.22, 0.27));
            arm(&bent(-1.0, -0.03, 1.22, 0.27));
        }
        Kind::Staff | Kind::Sword => {
            arm(&bent(1.0, 0.30, 1.15, 0.24));
            arm(&bent(-1.0, -0.08, 1.12, 0.25));
            let (y0, y1, r) = if kind == Kind::Staff {
                (0.02, 1.95, 0.017)
            } else {
                (0.25, 1.35, 0.022)
            };
            m.with(material::GOLD, |m| {
                m.limb(&[(p(0.31, y0, 0.27), r * s), (p(0.31, y1, 0.25), r * s)], 6);
                if kind == Kind::Staff {
                    m.ball(p(0.31, y1, 0.25), v(0.05, 0.07, 0.05) * s, 8);
                } else {
                    m.limb(
                        &[(p(0.21, 1.10, 0.25), r * s), (p(0.41, 1.10, 0.25), r * s)],
                        6,
                    );
                }
            });
        }
    }
    if kind == Kind::Angel {
        for g in [-1.0f32, 1.0] {
            let w = move |u: f32, t: f32, d: f32| {
                // Root at the shoulder blade, sweeping up and out, feathers down.
                let y = mix(1.35, 1.95 - 0.2 * (1.0 - u), t) - (1.0 - t) * (0.35 + 0.75 * u);
                let x = 0.05 + 0.50 * u * (0.6 + 0.4 * (t * PI).sin());
                let z = -0.16 - 0.16 * u + 0.05 * (u * 26.0).sin().abs() * (1.0 - t);
                p(g * x, y, z - d)
            };
            m.slab(
                &steps(0.0, 1.0, 9),
                &steps(0.0, 1.0, 4),
                &|u, t| w(u, t, 0.0),
                &|u, t| w(u, t, 0.035),
                0.0,
            );
            m.wire_y(&[
                w(0.0, 0.0, 0.0),
                w(1.0, 0.0, 0.0),
                w(1.0, 1.0, 0.0),
                w(0.4, 1.0, 0.0),
            ]);
        }
    }
    // Halo.
    m.with(material::GOLD, |m| {
        let pl = Plane::new(
            p(hx, 0.0, -0.09),
            at.rot(v(1.0, 0.0, 0.0)),
            at.rot(v(0.0, 0.0, 1.0)),
        );
        let c = (0.0, 1.69 * s);
        let path = flat_path(&pl, &ring(c, 0.18 * s, 14), true);
        m.sweep(&blade(0.022 * s, 0.018 * s, false), &path, true);
        m.wire_path(&path, 0.0, 0.0);
    });
    // Neon: silhouette, hem, belt.
    let side = |g: f32| -> Vec<V> {
        rows.iter()
            .map(|&(y, a, _)| p(g * a + sway * (y * 2.2).sin(), y, 0.0))
            .collect()
    };
    m.wire_y(&side(1.0));
    m.wire_y(&side(-1.0));
    let hem: Vec<V> = arc((0.0, 0.0), 1.0, 0.0, 180.0, 8)
        .into_iter()
        .map(|(x, z)| p(x * 0.33, 0.02, z * 0.29))
        .collect();
    m.wire_y(&hem);
    m.wire_y(&[p(0.05, 0.05, 0.27), p(0.0, 0.95, 0.17)]);
}

/// A bracket and foot for a figure: its top is at `at`, it leans on a wall behind (−Z).
pub fn corbel(m: &mut Mesh, at: Frame, r: f32, h: f32) {
    m.placed(at, v(1.0, 1.0, 1.0), |m| {
        let p = Prof::poly(&[
            (0.0, -h),
            (r * 0.18, -h),
            (r * 0.30, -h * 0.9),
            (r * 0.16, -h * 0.78),
            (r * 0.34, -h * 0.62),
            (r * 0.70, -h * 0.34),
            (r * 0.78, -h * 0.30),
            (r * 0.74, -h * 0.24),
            (r, -h * 0.16),
            (r, 0.0),
            (0.0, 0.0),
        ]);
        m.lathe(V::default(), &p, 8, true);
        for i in 0..5 {
            let a = PI * i as f32 / 4.0;
            let d = v(a.cos(), 0.0, a.sin());
            leaf(
                m,
                Frame::facing(d, d * (r * 0.32) - Y * (h * 0.66)),
                r * 0.55,
                h * 0.5,
                r * 0.5,
            );
        }
        let a: Vec<V> = (0..=8)
            .map(|i| {
                let t = TAU * (i as f32 + 0.5) / 8.0;
                v(t.cos() * r, 0.0, t.sin() * r)
            })
            .collect();
        m.wire_y(&a);
        m.wire_y(&[a[1], v(0.0, -h, 0.0), a[2]]);
    });
}

/// A canopy over a figure: a hexagon of little gables under a crocketed spirelet, underside at `at`.
pub fn canopy(m: &mut Mesh, at: Frame, r: f32, h: f32) {
    m.placed(at, v(1.0, 1.0, 1.0), |m| {
        let p = Prof::poly(&[
            (0.0, r * 0.45),
            (r * 0.8, r * 0.2),
            (r * 0.9, 0.0),
            (r * 1.0, 0.0),
            (r * 1.0, r * 0.7),
            (r * 0.72, r * 0.9),
            (0.0, r * 0.9),
        ]);
        m.lathe(V::default(), &p, 6, true);
        let q = r * 30f32.to_radians().cos();
        for i in 0..6 {
            let a = TAU * i as f32 / 6.0;
            let d = v(a.cos(), 0.0, a.sin());
            let pl = Plane::new(d * (q * 1.03), d.cross(Y), d);
            if d.2 > -0.6 {
                gable(m, &pl, r * 0.5, r * 0.1, r * 1.35, r * 0.07, None);
            }
            let a = TAU * (i as f32 + 0.5) / 6.0;
            let c = v(a.cos(), 0.0, a.sin());
            m.spire(c * r - Y * (r * 0.25), 0.07 * r, 0.05 * r, r * 1.0, 4);
            m.spire(c * r + Y * (r * 0.7), 0.10 * r, 0.005, r * 0.9, 4);
        }
        let top = r * 0.85;
        m.spire(Y * top, r * 0.55, r * 0.42, h * 0.3, 6);
        m.spire(Y * (top + h * 0.3), r * 0.5, 0.01, h * 0.6, 6);
        for i in 0..6 {
            let a = TAU * (i as f32 + 0.5) / 6.0;
            let d = v(a.cos(), 0.0, a.sin());
            for k in 0..4 {
                if m.lod {
                    break;
                }
                let t = (k as f32 + 0.3) / 4.0;
                let c = Y * (top + h * (0.3 + 0.6 * t)) + d * (r * 0.5 * (1.0 - t));
                crocket(m, Frame::facing(d, c), r * 0.13);
            }
            if i % 2 == 0 {
                m.wire_y(&[d * r, d * r + Y * top, Y * (top + h * 0.9)]);
            }
        }
        finial(m, Y * (top + h * 0.86), r * 0.12);
    });
}

/// How wide a plan is towards angle `t`.
pub fn reach(plan: &[P2], t: f32) -> f32 {
    let (s, c) = t.sin_cos();
    let mut far = 0.0f32;
    for i in 0..plan.len() {
        let (a, b) = (plan[i], plan[(i + 1) % plan.len()]);
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let det = c * ey - s * ex;
        if det.abs() > 1e-9 {
            let r = (a.0 * ey - a.1 * ex) / det;
            let u = (a.0 * s - a.1 * c) / det;
            if r > 0.0 && (-0.001..=1.001).contains(&u) {
                far = far.max(r);
            }
        }
    }
    far
}

/// A leafy capital on a plan (see `profile::cluster`), from `y0` to `y1`, flaring by `f`. It covers the
/// angles `from`..`to` (radians; a full turn closes on itself) and grows `n` leaves in each tier.
#[allow(clippy::too_many_arguments)]
pub fn capital(
    m: &mut Mesh,
    plan: &(Vec<super::profile::ProfPt>, Vec<P2>),
    y0: f32,
    y1: f32,
    f: f32,
    n: usize,
    (from, to): (f32, f32),
    gold: bool,
) {
    let h = y1 - y0;
    let round = to - from > TAU - 0.01;
    let k = if m.lod { n } else { n * 3 };
    let angles = steps(from, to, k);
    let far = angles
        .iter()
        .map(|&t| reach(&plan.1, t))
        .fold(0.0, f32::max);
    // Outwards, height, how far the shafts have melted into one bell.
    let rows: &[(f32, f32, f32)] = &[
        (0.0, -0.03, 0.0),
        (0.034, 0.02, 0.0),
        (0.034, 0.07, 0.0),
        (0.004, 0.12, 0.05),
        (f * 0.12, 0.45, 0.35),
        (f * 0.55, 0.74, 0.75),
        (f * 0.90, 0.78, 0.9),
        (f, 0.85, 1.0),
        (f, 0.93, 1.0),
        (f * 0.86, 1.0, 1.0),
    ];
    let at = |t: f32, (off, y, melt): (f32, f32, f32)| {
        let r = mix(reach(&plan.1, t), far, melt * 0.6) + off;
        v(t.cos() * r, y0 + h * y, t.sin() * r)
    };
    let rows: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(i, _)| !m.lod || [0, 4, 7, 9].contains(i))
        .map(|(_, r)| *r)
        .collect();
    for w in rows.windows(2) {
        let first = m.verts.len() as u32;
        for &t in angles.iter() {
            let e = 0.05;
            for r in w {
                let along = at(t + e, *r) - at(t - e, *r);
                let nn = (at(t, w[1]) - at(t, w[0])).cross(along).unit();
                let p = at(t, *r);
                let nn = if nn.dot(v(t.cos(), 0.0, t.sin())) < -0.2 {
                    -nn
                } else {
                    nn
                };
                let q = m.push(p, nn);
                // The abacus edges glint.
                m.verts[q as usize].edge = f32::from(u8::from(r.1 > 0.8 && r.1 < 0.96));
            }
        }
        let c = angles.len() as u32;
        for i in 0..c - 1 {
            let a = first + i * 2;
            m.quad(a, a + 1, a + 3, a + 2);
        }
        if !round {
            // The flat back, inside the wall.
            let p = [(0, 0), (0, 1), (c - 1, 1), (c - 1, 0)]
                .map(|(i, j)| m.verts[(first + i * 2 + j) as usize].p);
            let a = (from + to) / 2.0;
            m.face(&p, -v(a.cos(), 0.0, a.sin()));
        }
    }
    for (r, up) in [(rows[0], -Y), (rows[rows.len() - 1], Y)] {
        let mut ring: Vec<V> = angles.iter().map(|&t| at(t, r)).collect();
        if round {
            ring.pop();
        }
        m.face(&ring, up);
    }
    let mat = if gold {
        material::GOLD
    } else {
        material::STONE
    };
    m.with(mat, |m| {
        for tier in 0..2 {
            if m.lod && tier == 0 {
                continue;
            }
            for i in 0..n {
                let t = from + (to - from) * (i as f32 + 0.5 * tier as f32 + 0.25) / n as f32;
                let d = v(t.cos(), 0.0, t.sin());
                let row = [(0.004, 0.10, 0.05), (f * 0.10, 0.36, 0.3)][tier];
                let wide = (to - from) * (far - 0.05) / n as f32 * [1.0, 1.05][tier];
                leaf(
                    m,
                    Frame::facing(d, at(t, row) - d * 0.01),
                    wide,
                    h * [0.46, 0.44][tier],
                    f * [0.75, 1.0][tier],
                );
            }
        }
    });
    // Neon: the top edge.
    let top: Vec<V> = steps(from, to, 16)
        .into_iter()
        .map(|t| at(t, (f, 1.0, 1.0)))
        .collect();
    m.wire_y(&top);
}

/// Walls round an arched opening, both sides and over it, as separate stones.
pub struct ArchWall {
    /// Extrados (hidden a little under the arch's own mouldings).
    pub arch: Arch,
    pub spring: f32,
    /// Foot and top of the wall.
    pub y: P2,
    /// Half width of the wall.
    pub half: f32,
    pub thick: f32,
    /// Height of one course of blocks.
    pub course: f32,
}

/// One stone of an [`ArchWall`]: its rows and, over the arch, which part of the half width.
#[derive(Debug, Clone, Copy)]
pub struct WallStone {
    y: P2,
    over: Option<P2>,
}

impl ArchWall {
    /// The stones of one side, from the foot up.
    pub fn stones(&self) -> Vec<WallStone> {
        let split = self.spring + self.arch.h * 0.62;
        let mut out = Vec::new();
        let mut run = |a: f32, b: f32| {
            let n = ((b - a) / self.course).round().max(1.0) as usize;
            for w in steps(a, b, n).windows(2) {
                out.push(WallStone {
                    y: (w[0], w[1]),
                    over: None,
                });
            }
        };
        if self.spring - self.y.0 > 0.05 {
            run(self.y.0, self.spring);
        }
        run(self.spring, split);
        let n = (self.half / 3.2).ceil() as usize;
        for w in steps(0.0, 1.0, n).windows(2) {
            out.push(WallStone {
                y: (split, self.y.1),
                over: Some((w[0], w[1])),
            });
        }
        out
    }
    /// Draw a stone on side `g` (±1) of the opening.
    pub fn draw(&self, m: &mut Mesh, pl: &Plane, g: f32, st: WallStone) {
        let a = self.arch;
        let (sp, half) = (self.spring, self.half);
        let n = pl.n * self.thick;
        let nx = |w: f32| ((w / 0.45).round() as usize).clamp(1, 6);
        let (y0, y1) = st.y;
        let rows = (((y1 - y0) / 0.6).round() as usize).clamp(2, 5);
        if let Some((u0, u1)) = st.over {
            let f = move |u: f32, t: f32| {
                let x = mix(u0, u1, u) * half;
                let b = sp + a.height(x).max(y0 - sp);
                pl.at(g * x, mix(b, y1, t))
            };
            // Follow the arch closely, then plain wall.
            let edge = ((a.width(y0 - sp) / half - u0) / (u1 - u0)).clamp(0.0, 1.0);
            let mut us = vec![0.0];
            if edge > 0.02 {
                us = steps(0.0, edge.min(0.98), 6);
            }
            us.extend(
                steps(edge.min(0.98), 1.0, nx(half * (u1 - u0) * (1.0 - edge)))
                    .into_iter()
                    .skip(1),
            );
            m.slab(
                &us,
                &steps(0.0, 1.0, rows),
                &f,
                &|u, t| f(u, t) - n,
                if half < 1.0 { 0.0 } else { 0.018 },
            );
        } else {
            let f = move |u: f32, t: f32| {
                let y = mix(y0, y1, t);
                pl.at(g * mix(a.width(y - sp), half, u), y)
            };
            m.slab(
                &steps(0.0, 1.0, nx(half - a.w)),
                &steps(0.0, 1.0, rows),
                &f,
                &|u, t| f(u, t) - n,
                if half < 1.0 { 0.0 } else { 0.018 },
            );
        }
    }
}
