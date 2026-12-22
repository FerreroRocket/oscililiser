//! Mesh primitives: sweeps, slabs, skins. Every primitive knows how to draw itself simplified.

use super::math::{Frame, V, Y, v};
use super::profile::{Prof, ProfPt};
use crate::model::Seg;
use std::f32::consts::TAU;

/// A vertex while building.
#[derive(Debug, Clone, Copy)]
pub struct Vert {
    pub p: V,
    pub n: V,
    pub flow: f32,
    pub vein: f32,
    pub ao: f32,
    pub edge: f32,
    pub mat: u8,
    pub cell: u32,
    /// Place on a slab (u, v), for `flow_uv`.
    pub uv: (f32, f32),
}

/// One station of a sweep.
#[derive(Debug, Clone, Copy)]
pub struct Pt {
    pub p: V,
    /// Where the profile's a and b axes point (their length scales the profile).
    pub side: V,
    pub up: V,
    /// Axes for the normals.
    pub nside: V,
    pub nup: V,
    pub flow: f32,
    pub vein: f32,
    pub edge: f32,
    pub ao: f32,
    /// No surface between this station and the next.
    pub brk: bool,
}

impl Pt {
    pub fn new(p: V, side: V, up: V) -> Pt {
        Pt {
            p,
            side,
            up,
            nside: side.unit(),
            nup: up.unit(),
            flow: p.1,
            vein: 0.0,
            edge: 0.0,
            ao: 1.0,
            brk: false,
        }
    }
    pub fn flow(mut self, f: f32) -> Pt {
        self.flow = f;
        self
    }
}

/// A mesh under construction.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    /// Building the simplified version.
    pub lod: bool,
    /// Bars are drawn as reliefs: their backs are inside a wall.
    pub relief: bool,
    pub verts: Vec<Vert>,
    pub idx: Vec<u32>,
    pub segs: Vec<Seg>,
    pub mat: u8,
    pub cell: u32,
}

/// A place in a mesh (everything after it is "new").
#[derive(Debug, Clone, Copy)]
pub struct Mark(usize, usize);

impl Mesh {
    pub fn mark(&self) -> Mark {
        Mark(self.verts.len(), self.segs.len())
    }
    /// Set the flow of everything since `m`.
    pub fn flow(&mut self, m: Mark, f: impl Fn(V) -> f32) {
        for x in &mut self.verts[m.0..] {
            x.flow = f(x.p);
        }
        for s in &mut self.segs[m.1..] {
            s.flow_a = f(s.a.into());
            s.flow_b = f(s.b.into());
        }
    }
    /// Set the flow of slabs drawn since `m` from their grid coordinates.
    pub fn flow_uv(&mut self, m: Mark, f: impl Fn(f32, f32) -> f32) {
        for x in &mut self.verts[m.0..] {
            x.flow = f(x.uv.0, x.uv.1);
        }
    }
    /// Everything since `m` lights up as a vein by at least `level`.
    pub fn veined(&mut self, m: Mark, level: f32) {
        for x in &mut self.verts[m.0..] {
            x.vein = x.vein.max(level);
        }
    }
    /// Build with `f` in another place: scaled, turned and moved. Flow stays as `f` set it, shifted by the
    /// height for parts that use the default (their height).
    pub fn placed(&mut self, at: Frame, scale: V, f: impl FnOnce(&mut Mesh)) {
        let m = self.mark();
        f(self);
        let inv = v(1.0 / scale.0, 1.0 / scale.1, 1.0 / scale.2);
        for x in &mut self.verts[m.0..] {
            x.p = at.pt(x.p.mul(scale));
            x.n = at.rot(x.n.mul(inv)).unit();
            x.flow = x.p.1;
        }
        for s in &mut self.segs[m.1..] {
            let (a, b) = (
                at.pt(V::from(s.a).mul(scale)),
                at.pt(V::from(s.b).mul(scale)),
            );
            (s.a, s.b, s.flow_a, s.flow_b) = (a.arr(), b.arr(), a.1, b.1);
        }
    }
    /// Draw tracery that lies on a wall.
    pub fn on_wall(&mut self, f: impl FnOnce(&mut Mesh)) {
        let old = std::mem::replace(&mut self.relief, true);
        f(self);
        self.relief = old;
    }
    /// Build with another material.
    pub fn with(&mut self, mat: u8, f: impl FnOnce(&mut Mesh)) {
        let old = std::mem::replace(&mut self.mat, mat);
        f(self);
        self.mat = old;
    }

    pub fn push(&mut self, p: V, n: V) -> u32 {
        self.verts.push(Vert {
            p,
            n,
            flow: p.1,
            vein: 0.0,
            ao: 1.0,
            edge: 0.0,
            mat: self.mat,
            cell: self.cell,
            uv: (0.0, 0.0),
        });
        self.verts.len() as u32 - 1
    }
    /// A triangle, turned so that it faces its normals.
    pub fn tri(&mut self, a: u32, b: u32, c: u32) {
        let g = |i: u32| self.verts[i as usize];
        let (x, y, z) = (g(a), g(b), g(c));
        let f = (y.p - x.p).cross(z.p - x.p);
        if f.len() < 1e-8 {
            return;
        }
        if f.dot(x.n + y.n + z.n) >= 0.0 {
            self.idx.extend([a, b, c]);
        } else {
            self.idx.extend([a, c, b]);
        }
    }
    pub fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }
    /// A flat polygon.
    pub fn face(&mut self, pts: &[V], n: V) {
        let ids: Vec<u32> = pts.iter().map(|&p| self.push(p, n)).collect();
        let x = if n.0.abs() > 0.9 { Y } else { v(1.0, 0.0, 0.0) };
        let t = n.cross(x).unit();
        let b = n.cross(t);
        let flat: Vec<(f32, f32)> = pts.iter().map(|&p| (p.dot(t), p.dot(b))).collect();
        for [i, j, k] in ears(&flat) {
            self.tri(ids[i], ids[j], ids[k]);
        }
    }

    /// A neon line through `pts` (point, flow).
    pub fn wire(&mut self, pts: &[(V, f32)]) {
        if self.lod {
            return;
        }
        for w in pts.windows(2) {
            if (w[0].0 - w[1].0).len() > 1e-4 {
                self.segs.push(Seg {
                    a: w[0].0.arr(),
                    flow_a: w[0].1,
                    b: w[1].0.arr(),
                    flow_b: w[1].1,
                });
            }
        }
    }
    /// A neon line whose flow is the height.
    pub fn wire_y(&mut self, pts: &[V]) {
        let w: Vec<(V, f32)> = pts.iter().map(|&p| (p, p.1)).collect();
        self.wire(&w);
    }
    /// A neon line along a sweep, at (`a`, `b`) in its profile.
    pub fn wire_path(&mut self, path: &[Pt], a: f32, b: f32) {
        let w: Vec<(V, f32)> = path
            .iter()
            .map(|q| (q.p + q.side * a + q.up * b, q.flow))
            .collect();
        self.wire(&w);
    }

    /// Sweep a closed profile along `path`; `ring` joins the end to the start, otherwise both ends are capped.
    pub fn sweep(&mut self, prof: &Prof, path: &[Pt], ring: bool) {
        self.sweep_open(prof, path, ring);
        if ring {
            return;
        }
        let n = path.len();
        let cap = if self.lod { &prof.cap_lod } else { &prof.cap };
        for (e, o) in [(0, 1), (n - 1, n - 2)] {
            let q = path[e];
            let mut out = q.side.cross(q.up).unit();
            if out.dot(q.p - path[o].p) < 0.0 {
                out = -out;
            }
            let pts: Vec<V> = cap
                .iter()
                .map(|c| q.p + q.side * c.0 + q.up * c.1)
                .collect();
            let at = self.verts.len();
            self.face(&pts, out);
            for x in &mut self.verts[at..] {
                x.flow = q.flow;
                x.ao = 0.6;
            }
        }
    }
    /// The same without caps, for bars whose ends run into other stone.
    pub fn sweep_open(&mut self, prof: &Prof, path: &[Pt], ring: bool) {
        let thin;
        let path = if self.lod {
            thin = thin_path(path, 0.02);
            &thin[..]
        } else {
            path
        };
        let pp = if self.lod { &prof.lod } else { &prof.full };
        let first = self.verts.len() as u32;
        let k = pp.len() as u32;
        for q in path {
            for r in pp {
                let i = self.push(
                    q.p + q.side * r.p.0 + q.up * r.p.1,
                    (q.nside * r.n.0 + q.nup * r.n.1).unit(),
                );
                let x = &mut self.verts[i as usize];
                x.flow = q.flow;
                x.vein = r.vein.max(q.vein);
                x.edge = r.edge.max(q.edge);
                x.ao = r.ao * q.ao;
            }
        }
        let n = path.len();
        for i in 0..if ring { n } else { n - 1 } {
            if path[i].brk {
                continue;
            }
            let (a, b) = (first + i as u32 * k, first + ((i + 1) % n) as u32 * k);
            for j in 0..k {
                if !pp[j as usize].brk {
                    let l = (j + 1) % k;
                    self.quad(a + j, b + j, b + l, a + l);
                }
            }
        }
    }

    /// Turn a profile (a = radius, b = height) about the vertical through `c`. `n` sides; `flat` = a
    /// polygon with sharp corners. The profile must start and end on the axis.
    pub fn lathe(&mut self, c: V, prof: &Prof, n: usize, flat: bool) {
        let n = if self.lod && !flat { (n / 2).max(5) } else { n };
        let dir = |a: f32| v(a.cos(), 0.0, a.sin());
        let mut path = Vec::new();
        for i in 0..n {
            let (a, b) = (
                TAU * (i as f32 - 0.5) / n as f32,
                TAU * (i as f32 + 0.5) / n as f32,
            );
            let (p, q) = (Pt::new(c, dir(a), Y), Pt::new(c, dir(b), Y));
            if flat {
                let m = dir((a + b) / 2.0);
                path.push(Pt { nside: m, ..p });
                path.push(Pt {
                    nside: m,
                    brk: true,
                    ..q
                });
            } else {
                path.push(p);
            }
        }
        let m = self.mark();
        let lod = std::mem::replace(&mut self.lod, false);
        if lod {
            let p = Prof {
                full: prof.lod.clone(),
                ..prof.clone()
            };
            self.sweep(&p, &path, true);
        } else {
            self.sweep(prof, &path, true);
        }
        self.lod = lod;
        self.flow(m, |p| p.1);
    }

    /// Sweep a vertical profile (a = outwards, b = up) round a plan outline (x, z). Closed top and bottom.
    pub fn loft(&mut self, plan: &(Vec<ProfPt>, Vec<(f32, f32)>), rows: &[(f32, f32)]) {
        self.loft_with(plan, rows, false);
    }
    /// `open` leaves out the top and bottom, for parts that run on into others of the same stone.
    pub fn loft_with(
        &mut self,
        plan: &(Vec<ProfPt>, Vec<(f32, f32)>),
        rows: &[(f32, f32)],
        open: bool,
    ) {
        // rows: (outwards, height), from the bottom up.
        let thin;
        let rows = if self.lod {
            thin = thin_rows(rows, 0.035);
            &thin[..]
        } else {
            rows
        };
        let m = self.mark();
        let k = plan.0.len();
        // Creases must move as one: along the mean of their two normals.
        let mean: Vec<V> = (0..k)
            .map(|i| {
                let q = plan.0[i];
                let mut s = (q.n.0, q.n.1);
                for j in [(i + 1) % k, (i + k - 1) % k] {
                    let o = plan.0[j];
                    if (o.p.0 - q.p.0).hypot(o.p.1 - q.p.1) < 1e-4 {
                        s = (s.0 + o.n.0, s.1 + o.n.1);
                    }
                }
                let u = v(s.0, 0.0, s.1).unit();
                u * (1.0 / (u.0 * q.n.0 + u.2 * q.n.1).max(0.6))
            })
            .collect();
        for w in rows.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = dx.hypot(dy).max(1e-6);
            let sharp = |i: usize| -> f32 {
                // Glint where the outline turns outwards.
                let near = rows
                    .iter()
                    .position(|r| *r == w[i])
                    .filter(|&j| j > 0 && j + 1 < rows.len());
                near.map_or(0.0, |j| {
                    let (p, q, r) = (rows[j - 1], rows[j], rows[j + 1]);
                    let (ax, ay, bx, by) = (q.0 - p.0, q.1 - p.1, r.0 - q.0, r.1 - q.1);
                    let s = (ax * by - ay * bx) / (ax.hypot(ay) * bx.hypot(by)).max(1e-6);
                    f32::from(u8::from(s > 0.45))
                })
            };
            let ends = [(a, sharp(0)), (b, sharp(1))];
            let first = self.verts.len() as u32;
            for ((off, y), e) in ends {
                for (q, dir) in plan.0.iter().zip(&mean) {
                    let on = v(q.n.0, 0.0, q.n.1);
                    let i = self.push(
                        v(q.p.0, y, q.p.1) + *dir * off,
                        (on * (dy / l) - Y * (dx / l)).unit(),
                    );
                    let x = &mut self.verts[i as usize];
                    x.vein = q.vein;
                    x.edge = q.edge.max(e);
                    x.ao = q.ao;
                }
            }
            for (j, q) in plan.0.iter().enumerate() {
                if !q.brk {
                    let (j, l) = (j as u32, ((j + 1) % k) as u32);
                    let k = k as u32;
                    self.quad(first + j, first + l, first + k + l, first + k + j);
                }
            }
        }
        if !open {
            for (r, n) in [(rows[0], -Y), (rows[rows.len() - 1], Y)] {
                let every = if plan.1.len() > 60 { 2 } else { 1 };
                let c = self.push(v(0.0, r.1, 0.0), n);
                let ring: Vec<u32> = plan
                    .1
                    .iter()
                    .step_by(every)
                    .map(|p| {
                        let l = p.0.hypot(p.1).max(1e-6);
                        let s = (l + r.0.min(0.05)) / l;
                        self.push(v(p.0 * s, r.1, p.1 * s), n)
                    })
                    .collect();
                for i in 0..ring.len() {
                    self.tri(c, ring[i], ring[(i + 1) % ring.len()]);
                }
            }
        }
        self.flow(m, |p| p.1);
    }

    /// A stone with a (curved) front `front(u, v)` and back, u and v in 0..1 on the grid lines `us` × `vs`.
    /// The front's rim is bevelled by `ch` metres; it reaches a few mm into its neighbours.
    pub fn slab(
        &mut self,
        us: &[f32],
        vs: &[f32],
        front: &dyn Fn(f32, f32) -> V,
        back: &dyn Fn(f32, f32) -> V,
        ch: f32,
    ) {
        let lu = (0..4)
            .map(|i| (front((i + 1) as f32 / 4.0, 0.5) - front(i as f32 / 4.0, 0.5)).len())
            .sum::<f32>()
            .max(1e-3);
        let lv = (0..4)
            .map(|i| (front(0.5, (i + 1) as f32 / 4.0) - front(0.5, i as f32 / 4.0)).len())
            .sum::<f32>()
            .max(1e-3);
        let flip = |f: &dyn Fn(f32, f32) -> V, a: f32, b: f32, swap: bool| {
            if swap { f(b, a) } else { f(a, b) }
        };
        let base = |l: &[f32], swap: bool| -> Vec<f32> {
            if self.lod {
                thin_lines(l, &|a, b| flip(front, a, b, swap))
            } else {
                l.to_vec()
            }
        };
        let (bu, bv) = (base(us, false), base(vs, true));
        let full = !self.lod && ch > 0.0;
        // Rim, bevel, glint, inner lines.
        let lines = |l: &[f32], len: f32| -> Vec<(f32, bool, f32)> {
            let e = if ch > 0.0 { 0.004 / len } else { 0.0 };
            let mut o = Vec::new();
            for (i, &x) in l.iter().enumerate() {
                let (a, z) = (i == 0, i + 1 == l.len());
                if a {
                    o.push((x - e, true, 1.0));
                    if full {
                        o.push((x + ch / len, false, 1.0));
                    }
                } else if z {
                    if full {
                        o.push((x - ch / len, false, 1.0));
                    }
                    o.push((x + e, true, 1.0));
                } else {
                    o.push((x, false, 0.0));
                }
            }
            o
        };
        let (gu, gv) = (lines(&bu, lu), lines(&bv, lv));
        let nrm = |f: &dyn Fn(f32, f32) -> V, o: &dyn Fn(f32, f32) -> V, a: f32, b: f32| {
            let e = 0.01;
            let (a, b) = (a.clamp(0.002, 0.998), b.clamp(0.002, 0.998));
            let n = (f(a + e, b) - f(a - e, b))
                .cross(f(a, b + e) - f(a, b - e))
                .unit();
            if n.dot(f(a, b) - o(a, b)) < 0.0 {
                -n
            } else {
                n
            }
        };
        let m = self.mark();
        let (nu, nv) = (gu.len(), gv.len());
        let rim = |i: usize, j: usize| gu[i].1 || gv[j].1;
        let at = |i: usize, j: usize| {
            let (a, b) = (gu[i].0, gv[j].0);
            let (f, k) = (front(a, b), back(a, b));
            if full && rim(i, j) {
                f + (k - f).unit() * (ch * 1.1).min((k - f).len() * 0.5)
            } else {
                f
            }
        };
        if full {
            // Face (smooth) and bevels (flat).
            let first = self.verts.len() as u32;
            for i in 1..nu - 1 {
                for j in 1..nv - 1 {
                    let (a, b) = (gu[i], gv[j]);
                    let k = self.push(at(i, j), nrm(front, back, a.0, b.0));
                    let x = &mut self.verts[k as usize];
                    x.uv = (a.0, b.0);
                }
            }
            let w = (nv - 2) as u32;
            for i in 0..nu as u32 - 3 {
                for j in 0..w - 1 {
                    let a = first + i * w + j;
                    self.quad(a, a + w, a + w + 1, a + 1);
                }
            }
            let mut bevel = |i0: usize, j0: usize, i1: usize, j1: usize, di: isize, dj: isize| {
                let off = |i: usize, d: isize| (i as isize + d) as usize;
                // Outer pair is on the rim; the corner cells collapse to triangles.
                let clampi = |i: usize| if di == 0 { i.clamp(1, nu - 2) } else { i };
                let clampj = |j: usize| if dj == 0 { j.clamp(1, nv - 2) } else { j };
                let g = [
                    (i0, j0),
                    (i1, j1),
                    (off(clampi(i1), di), off(clampj(j1), dj)),
                    (off(clampi(i0), di), off(clampj(j0), dj)),
                ];
                let p = g.map(|(i, j)| at(i, j));
                let mut n = (p[2] - p[0]).cross(p[3] - p[1]).unit();
                let inn = nrm(front, back, 0.5, 0.5);
                if n.dot(nrm(front, back, gu[i0].0, gv[j0].0) + inn * 0.2) < 0.0 {
                    n = -n;
                }
                let k = p.map(|p| self.push(p, n));
                for (q, e) in k.iter().zip([0.5, 0.5, 1.0, 1.0]) {
                    self.verts[*q as usize].edge = e;
                }
                for (q, (i, j)) in k.iter().zip(g) {
                    self.verts[*q as usize].uv = (gu[i].0, gv[j].0);
                }
                self.quad(k[0], k[1], k[2], k[3]);
            };
            for i in 0..nu - 1 {
                bevel(i, 0, i + 1, 0, 0, 1);
                bevel(i, nv - 1, i + 1, nv - 1, 0, -1);
            }
            for j in 0..nv - 1 {
                bevel(0, j, 0, j + 1, 1, 0);
                bevel(nu - 1, j, nu - 1, j + 1, -1, 0);
            }
        } else {
            let first = self.verts.len() as u32;
            for a in &gu {
                for b in &gv {
                    let k = self.push(front(a.0, b.0), nrm(front, back, a.0, b.0));
                    self.verts[k as usize].uv = (a.0, b.0);
                }
            }
            let w = nv as u32;
            for i in 0..nu as u32 - 1 {
                for j in 0..w - 1 {
                    let a = first + i * w + j;
                    self.quad(a, a + w, a + w + 1, a + 1);
                }
            }
        }
        // Sides.
        let centre = {
            let c = front(0.5, 0.5);
            c.lerp(back(0.5, 0.5), 0.5)
        };
        let mut rims: Vec<(usize, usize, usize, usize)> = Vec::new();
        for i in 0..nu - 1 {
            rims.push((i, 0, i + 1, 0));
            rims.push((i, nv - 1, i + 1, nv - 1));
        }
        for j in 0..nv - 1 {
            rims.push((0, j, 0, j + 1));
            rims.push((nu - 1, j, nu - 1, j + 1));
        }
        for (i, j, k, l) in rims {
            let p = [
                at(i, j),
                at(k, l),
                back(gu[k].0, gv[l].0),
                back(gu[i].0, gv[j].0),
            ];
            let mut n = (p[2] - p[0]).cross(p[3] - p[1]).unit();
            // Outwards: away from the inside of the slab along the grid.
            let mid = (gu[i].0 + gu[k].0) / 2.0;
            let mjd = (gv[j].0 + gv[l].0) / 2.0;
            let inside = if i == k {
                front(mid + if i == 0 { 0.05 } else { -0.05 }, mjd)
            } else {
                front(mid, mjd + if j == 0 { 0.05 } else { -0.05 })
            };
            let q = front(mid, mjd);
            let out = if (q - inside).len() > 1e-5 {
                q - inside
            } else {
                q - centre
            };
            if n.dot(out) < 0.0 {
                n = -n;
            }
            let e = [(i, j), (k, l), (k, l), (i, j)];
            let k = p.map(|p| self.push(p, n));
            for (q, (i, j)) in k.iter().zip(e) {
                self.verts[*q as usize].ao = 0.55;
                self.verts[*q as usize].uv = (gu[i].0, gv[j].0);
            }
            self.quad(k[0], k[1], k[2], k[3]);
        }
        // Back: only as fine as its curve needs.
        let ends = |l: &[f32], len: f32| {
            let e = if ch > 0.0 { 0.004 / len } else { 0.0 };
            let mut l = l.to_vec();
            let n = l.len();
            l[0] -= e;
            l[n - 1] += e;
            l
        };
        let cu = ends(&thin_lines(&bu, &|a, b| back(a, b)), lu);
        let cv = ends(&thin_lines(&bv, &|a, b| back(b, a)), lv);
        let first = self.verts.len() as u32;
        for &a in &cu {
            for &b in &cv {
                let k = self.push(back(a, b), nrm(back, front, a, b));
                self.verts[k as usize].uv = (a, b);
            }
        }
        let w = cv.len() as u32;
        for i in 0..cu.len() as u32 - 1 {
            for j in 0..w - 1 {
                let a = first + i * w + j;
                self.quad(a, a + w, a + w + 1, a + 1);
            }
        }
        self.flow(m, |p| p.1);
    }

    /// A single-sided curved sheet, facing `n`.
    pub fn sheet(&mut self, us: &[f32], vs: &[f32], f: &dyn Fn(f32, f32) -> V, n: V) {
        let first = self.verts.len() as u32;
        let e = 0.02;
        for &a in us {
            for &b in vs {
                let (x, y) = (a.clamp(e, 1.0 - e), b.clamp(e, 1.0 - e));
                let mut q = (f(x + e, y) - f(x - e, y))
                    .cross(f(x, y + e) - f(x, y - e))
                    .unit();
                if q.dot(n) < 0.0 {
                    q = -q;
                }
                let k = self.push(f(a, b), q);
                self.verts[k as usize].edge = f32::from(u8::from(a <= 0.0 || a >= 1.0));
            }
        }
        let w = vs.len() as u32;
        for i in 0..us.len() as u32 - 1 {
            for j in 0..w - 1 {
                let a = first + i * w + j;
                self.quad(a, a + w, a + w + 1, a + 1);
            }
        }
    }

    /// A flat stone between two frames of an axis-aligned box: `lo`..`hi`, its face towards `n` (an axis).
    pub fn block(&mut self, lo: V, hi: V, n: V, grid: f32, ch: f32) {
        let pick = |s: bool| {
            v(
                if s { hi.0 } else { lo.0 },
                if s { hi.1 } else { lo.1 },
                if s { hi.2 } else { lo.2 },
            )
        };
        let (a, b) = (pick(false), pick(true));
        let (x, y) = if n.0 != 0.0 {
            (v(0.0, 0.0, 1.0), Y)
        } else if n.1 != 0.0 {
            (v(1.0, 0.0, 0.0), v(0.0, 0.0, 1.0))
        } else {
            (v(1.0, 0.0, 0.0), Y)
        };
        let d = b - a;
        let pos = n.0 + n.1 + n.2 > 0.0;
        let axis = v(n.0.abs(), n.1.abs(), n.2.abs());
        let near = a + axis * if pos { d.dot(axis) } else { 0.0 };
        let far = a + axis * if pos { 0.0 } else { d.dot(axis) };
        let (lx, ly) = (d.dot(x), d.dot(y));
        let l = |len: f32| super::math::steps(0.0, 1.0, ((len / grid).round() as usize).max(1));
        self.slab(
            &l(lx),
            &l(ly),
            &|u, w| near + x * (lx * u) + y * (ly * w),
            &|u, w| far + x * (lx * u) + y * (ly * w),
            ch,
        );
    }

    /// A closed smooth skin through rings of points, capped at both ends.
    pub fn skin(&mut self, rows: &[Vec<V>], vein: &dyn Fn(usize, usize) -> f32) {
        let thin: Vec<Vec<V>>;
        let rows = if self.lod {
            let n = rows.len();
            let sq = if rows[0].len() >= 10 { 2 } else { 1 };
            thin = rows
                .iter()
                .enumerate()
                .filter(|(i, _)| i % 2 == 0 || *i + 1 == n)
                .map(|(_, r)| r.iter().step_by(sq).copied().collect())
                .collect();
            &thin[..]
        } else {
            rows
        };
        let (n, k) = (rows.len(), rows[0].len());
        let mid = |i: usize| rows[i].iter().fold(V::default(), |a, &b| a + b) * (1.0 / k as f32);
        let first = self.verts.len() as u32;
        for i in 0..n {
            let c = mid(i);
            for j in 0..k {
                let p = rows[i][j];
                let du = rows[i][(j + 1) % k] - rows[i][(j + k - 1) % k];
                let dv = rows[(i + 1).min(n - 1)][j] - rows[i.saturating_sub(1)][j];
                let mut nn = du.cross(dv).unit();
                if nn.dot(p - c) < 0.0 {
                    nn = -nn;
                }
                let id = self.push(p, nn);
                if !self.lod {
                    self.verts[id as usize].vein = vein(i, j);
                }
            }
        }
        for i in 0..n as u32 - 1 {
            for j in 0..k as u32 {
                let l = (j + 1) % k as u32;
                let (a, b) = (first + i * k as u32, first + (i + 1) * k as u32);
                self.quad(a + j, a + l, b + l, b + j);
            }
        }
        for (e, o) in [(0usize, 1usize), (n - 1, n - 2)] {
            let (c, d) = (mid(e), mid(o));
            let nn = (c - d).unit();
            let ci = self.push(c, nn);
            let ring: Vec<u32> = rows[e].iter().map(|&p| self.push(p, nn)).collect();
            for j in 0..k {
                self.tri(ci, ring[j], ring[(j + 1) % k]);
            }
        }
    }

    /// An ellipsoid.
    pub fn ball(&mut self, c: V, r: V, n: usize) {
        let m = n / 2 + 1;
        let rows: Vec<Vec<V>> = (0..=m)
            .map(|i| {
                let a = std::f32::consts::PI * (i as f32 * 0.94 / m as f32 + 0.03);
                (0..n)
                    .map(|j| {
                        let t = TAU * j as f32 / n as f32;
                        c + v(a.sin() * t.cos(), -a.cos(), a.sin() * t.sin()).mul(r)
                    })
                    .collect()
            })
            .collect();
        self.skin(&rows, &|_, _| 0.0);
    }

    /// A tapering limb through (centre, radius) points, `n`-sided.
    pub fn limb(&mut self, pts: &[(V, f32)], n: usize) {
        let n = if self.lod { n.min(4) } else { n };
        let k = pts.len();
        let mut x = V::default();
        let rows: Vec<Vec<V>> = (0..k)
            .map(|i| {
                let t = (pts[(i + 1).min(k - 1)].0 - pts[i.saturating_sub(1)].0).unit();
                if i == 0 {
                    let h = if t.1.abs() > 0.9 { v(1.0, 0.0, 0.0) } else { Y };
                    x = h.cross(t).unit();
                } else {
                    x = (x - t * x.dot(t)).unit();
                }
                let y = t.cross(x);
                (0..n)
                    .map(|j| {
                        let (s, c) = (TAU * j as f32 / n as f32).sin_cos();
                        pts[i].0 + (x * c + y * s) * pts[i].1
                    })
                    .collect()
            })
            .collect();
        self.skin(&rows, &|_, _| 0.0);
    }

    /// A pyramid or frustum with `n` flat sides: base radius `r0` at `c`, top radius `r1` at height `h`.
    pub fn spire(&mut self, c: V, r0: f32, r1: f32, h: f32, n: usize) {
        let p = Prof::poly(&[(0.0, 0.0), (r0, 0.0), (r1.max(0.004), h), (0.0, h)]);
        self.lathe(c, &p, n, true);
    }
}

/// Keep the ends, breaks and whatever strays more than `tol` from straight.
fn thin_path(path: &[Pt], tol: f32) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::new();
    let mut start = 0;
    for i in 0..path.len() {
        if path[i].brk || i + 1 == path.len() {
            let run = &path[start..=i];
            let mut keep = vec![false; run.len()];
            keep[0] = true;
            keep[run.len() - 1] = true;
            let mut stack = vec![(0, run.len() - 1)];
            while let Some((a, b)) = stack.pop() {
                let (p, q) = (run[a], run[b]);
                let mut best = (0.0, a);
                for (k, r) in run.iter().enumerate().take(b).skip(a + 1) {
                    // A vein or a turn of the frame counts too.
                    let d = (q.p - p.p).unit();
                    let w = r.p - p.p;
                    let e = (w - d * w.dot(d)).len() + (1.0 - r.nside.dot(p.nside)).max(0.0) * 0.04;
                    if e > best.0 {
                        best = (e, k);
                    }
                }
                if best.0 > tol {
                    keep[best.1] = true;
                    stack.push((a, best.1));
                    stack.push((best.1, b));
                }
            }
            out.extend(run.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| *p));
            start = i + 1;
        }
    }
    out
}

/// Fewer steps of a moulding, within `tol`.
fn thin_rows(r: &[(f32, f32)], tol: f32) -> Vec<(f32, f32)> {
    let mut out = vec![r[0]];
    let mut a = 0;
    while a + 1 < r.len() {
        let mut b = r.len() - 1;
        while b > a + 1 {
            let t = |k: usize| (r[k].1 - r[a].1) / (r[b].1 - r[a].1).max(1e-6);
            if (a + 1..b).all(|k| (r[a].0 + (r[b].0 - r[a].0) * t(k) - r[k].0).abs() < tol) {
                break;
            }
            b -= 1;
        }
        out.push(r[b]);
        a = b;
    }
    out
}

/// Grid lines a flat enough surface doesn't need.
fn thin_lines(l: &[f32], at: &dyn Fn(f32, f32) -> V) -> Vec<f32> {
    let mut out = vec![l[0]];
    let mut a = 0;
    while a + 1 < l.len() {
        let mut b = l.len() - 1;
        while b > a + 1 {
            let ok = (a + 1..b).all(|k| {
                let t = (l[k] - l[a]) / (l[b] - l[a]);
                [0.0, 0.5, 1.0]
                    .iter()
                    .all(|&w| (at(l[k], w) - at(l[a], w).lerp(at(l[b], w), t)).len() < 0.035)
            });
            if ok {
                break;
            }
            b -= 1;
        }
        out.push(l[b]);
        a = b;
    }
    out
}

/// Triangulate a simple polygon by clipping ears.
pub fn ears(p: &[(f32, f32)]) -> Vec<[usize; 3]> {
    let n = p.len();
    let area: f32 = (0..n)
        .map(|i| p[i].0 * p[(i + 1) % n].1 - p[(i + 1) % n].0 * p[i].1)
        .sum();
    let mut left: Vec<usize> = (0..n).collect();
    if area < 0.0 {
        left.reverse();
    }
    let turn = |a: usize, b: usize, c: usize| {
        (p[b].0 - p[a].0) * (p[c].1 - p[a].1) - (p[b].1 - p[a].1) * (p[c].0 - p[a].0)
    };
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    let mut misses = 0;
    while left.len() > 3 {
        let m = left.len();
        let (a, b, c) = (left[(i + m - 1) % m], left[i % m], left[(i + 1) % m]);
        let ear = turn(a, b, c) > 1e-12
            && left.iter().all(|&k| {
                k == a
                    || k == b
                    || k == c
                    || !(turn(a, b, k) >= 0.0 && turn(b, c, k) >= 0.0 && turn(c, a, k) >= 0.0)
            });
        if ear || misses > m {
            if turn(a, b, c).abs() > 1e-12 {
                out.push([a, b, c]);
            }
            left.remove(i % m);
            misses = 0;
            i = (i + 1) % left.len();
        } else {
            misses += 1;
            i = (i + 1) % m;
        }
    }
    out.push([left[0], left[1], left[2]]);
    out
}
