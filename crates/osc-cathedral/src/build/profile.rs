//! 2D shapes: moulding profiles and arches.

use std::f32::consts::{FRAC_PI_2, PI};

type P2 = (f32, f32);

/// How far an `edge` glint reaches from its crease.
const EDGE: f32 = 0.04;

/// A profile vertex; creases have two at one place.
#[derive(Debug, Clone, Copy)]
pub struct ProfPt {
    pub p: P2,
    pub n: P2,
    pub vein: f32,
    pub edge: f32,
    pub ao: f32,
    /// No surface between this vertex and the next one.
    pub brk: bool,
}

/// A closed moulding profile with outward normals, ready to sweep, and a simplified copy.
#[derive(Debug, Clone)]
pub struct Prof {
    pub full: Vec<ProfPt>,
    pub lod: Vec<ProfPt>,
    /// Outline without doubled points, for end caps.
    pub cap: Vec<P2>,
    pub cap_lod: Vec<P2>,
}

/// Draws a profile. Segments drawn while `vein` is on become light veins.
#[derive(Debug, Clone, Default)]
pub struct Pen {
    pub pts: Vec<P2>,
    veins: Vec<bool>,
    on: bool,
}

impl Pen {
    pub fn new(a: f32, b: f32) -> Pen {
        Pen {
            pts: vec![(a, b)],
            veins: vec![],
            on: false,
        }
    }
    pub fn to(mut self, a: f32, b: f32) -> Pen {
        self.go((a, b));
        self
    }
    pub fn go(&mut self, p: P2) {
        if let Some(&l) = self.pts.last()
            && (l.0 - p.0).hypot(l.1 - p.1) < 1e-4
        {
            return;
        }
        self.veins.push(self.on);
        self.pts.push(p);
    }
    pub fn vein(mut self, on: bool) -> Pen {
        self.on = on;
        self
    }
    /// Arc about `c` from angle `a0` to `a1` (degrees, 0 = +a, 90 = +b).
    pub fn arc(mut self, c: P2, r: f32, a0: f32, a1: f32, n: usize) -> Pen {
        for i in 0..=n {
            let t = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            self.go((c.0 + r * t.cos(), c.1 + r * t.sin()));
        }
        self
    }
    /// A raised light fillet on a roll about `c`, centred on angle `mid`; the pen goes on from the roll.
    pub fn fillet(self, c: P2, r: f32, mid: f32, half: f32, high: f32, dir: f32) -> Pen {
        let at = |a: f32, r: f32| {
            let t = a.to_radians();
            (c.0 + r * t.cos(), c.1 + r * t.sin())
        };
        let (a0, a1) = (mid - half * dir, mid + half * dir);
        let (p, q, s) = (at(a0, r + high), at(a1, r + high), at(a1, r));
        self.vein(true)
            .to(p.0, p.1)
            .to(q.0, q.1)
            .to(s.0, s.1)
            .vein(false)
    }
    /// Close it by its mirror image in a = 0 (drawn from the axis outwards).
    pub fn mirrored(mut self) -> Prof {
        let n = self.pts.len();
        let pts: Vec<P2> = self.pts.clone();
        let veins = self.veins.clone();
        for i in (0..n).rev() {
            let p = (-pts[i].0, pts[i].1);
            let l = self.pts[self.pts.len() - 1];
            if (l.0 - p.0).hypot(l.1 - p.1) < 1e-4 {
                continue;
            }
            self.veins.push(i + 1 < n && veins[i]);
            self.pts.push(p);
        }
        self.close()
    }
    /// Close it with a straight line back to the start.
    pub fn close(mut self) -> Prof {
        let (a, b) = (self.pts[0], self.pts[self.pts.len() - 1]);
        if (a.0 - b.0).hypot(a.1 - b.1) < 1e-4 {
            self.pts.pop();
        } else {
            self.veins.push(false);
        }
        Prof::closed(&self.pts, &self.veins)
    }
}

fn area(p: &[P2]) -> f32 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f32>()
        / 2.0
}

impl Prof {
    pub fn closed(pts: &[P2], veins: &[bool]) -> Prof {
        Prof::creased(pts, veins, 0.8)
    }
    /// Turns with a cosine below `crease` are sharp.
    fn creased(pts: &[P2], veins: &[bool], crease: f32) -> Prof {
        let mut pts = pts.to_vec();
        let mut veins = veins.to_vec();
        if area(&pts) < 0.0 {
            // Always anticlockwise: outward is to the right of travel.
            pts.reverse();
            let n = veins.len();
            veins = (0..n).map(|i| veins[(2 * n - 2 - i) % n]).collect();
        }
        // Points on a straight run add nothing.
        let mut i = 0;
        while pts.len() > 3 && i < pts.len() {
            let n = pts.len();
            let (h, j) = ((i + n - 1) % n, (i + 1) % n);
            let (a, b) = (
                (pts[i].0 - pts[h].0, pts[i].1 - pts[h].1),
                (pts[j].0 - pts[i].0, pts[j].1 - pts[i].1),
            );
            let l = a.0.hypot(a.1) * b.0.hypot(b.1);
            if veins[h] == veins[i]
                && (a.0 * b.1 - a.1 * b.0).abs() < 1e-3 * l
                && a.0 * b.0 + a.1 * b.1 > 0.0
            {
                pts.remove(i);
                veins.remove(i);
            } else {
                i += 1;
            }
        }
        let (lp, lv) = simplify(&pts, &veins, 0.03);
        Prof {
            full: finish(&pts, &veins, true, crease),
            lod: finish(&lp, &lv, false, crease),
            cap: simplify(&pts, &veins, 0.012).0,
            cap_lod: lp,
        }
    }
    /// Leave out what faces backwards (inside the wall it lies on).
    fn open_back(mut self) -> Prof {
        for l in [&mut self.full, &mut self.lod] {
            let n = l.len();
            for i in 0..n {
                if l[i].p.1 < 0.0 && l[(i + 1) % n].p.1 < 0.0 {
                    l[i].brk = true;
                }
            }
        }
        self
    }
    /// A plain polygon.
    pub fn poly(pts: &[P2]) -> Prof {
        Prof::closed(pts, &vec![false; pts.len()])
    }
}

/// Drop points while staying within `tol` of the outline.
fn simplify(pts: &[P2], veins: &[bool], tol: f32) -> (Vec<P2>, Vec<bool>) {
    let n = pts.len();
    let far = (0..n)
        .max_by(|&i, &j| {
            let d = |k: usize| (pts[k].0 - pts[0].0).hypot(pts[k].1 - pts[0].1);
            d(i).total_cmp(&d(j))
        })
        .unwrap_or(0);
    let mut keep = vec![false; n + 1];
    keep[0] = true;
    keep[far] = true;
    keep[n] = true;
    let mut stack = vec![(0, far), (far, n)];
    while let Some((i, j)) = stack.pop() {
        if j <= i + 1 {
            continue;
        }
        let (a, b) = (pts[i], pts[j % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = dx.hypot(dy).max(1e-6);
        let (mut best, mut at) = (0.0, i);
        for (k, p) in pts.iter().enumerate().take(j).skip(i + 1) {
            let d = ((p.0 - a.0) * dy - (p.1 - a.1) * dx).abs() / l;
            if d > best {
                (best, at) = (d, k);
            }
        }
        if best > tol {
            keep[at] = true;
            stack.push((i, at));
            stack.push((at, j));
        }
    }
    let idx: Vec<usize> = (0..n).filter(|&i| keep[i]).collect();
    if idx.len() < 3 {
        return (pts.to_vec(), veins.to_vec());
    }
    let m = idx.len();
    let vs = (0..m)
        .map(|k| {
            let (a, b) = (idx[k], if k + 1 < m { idx[k + 1] } else { n });
            (a..b).any(|i| veins[i])
        })
        .collect();
    (idx.iter().map(|&i| pts[i]).collect(), vs)
}

/// Normals with creases split, edge glints and hollows darkened.
fn finish(pts: &[P2], veins: &[bool], glints: bool, sharp: f32) -> Vec<ProfPt> {
    let n = pts.len();
    let seg = |i: usize| {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = dx.hypot(dy).max(1e-9);
        ((dy / l, -dx / l), l)
    };
    let crease = |i: usize| {
        let (a, b) = (seg((i + n - 1) % n).0, seg(i).0);
        a.0 * b.0 + a.1 * b.1 < sharp
    };
    let convex = |i: usize| {
        let (a, b) = (seg((i + n - 1) % n).0, seg(i).0);
        a.0 * b.1 - a.1 * b.0 > 0.0
    };
    let smooth = |i: usize| {
        let ((a, la), (b, lb)) = (seg((i + n - 1) % n), seg(i));
        let (x, y) = (a.0 / la + b.0 / lb, a.1 / la + b.1 / lb);
        let l = x.hypot(y).max(1e-9);
        (x / l, y / l)
    };
    let mut out: Vec<ProfPt> = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        let (sn, l) = seg(i);
        let vein = f32::from(u8::from(veins[i]));
        let (ca, cb) = (crease(i), crease(j));
        let glint = |c: bool, k: usize| f32::from(u8::from(c && convex(k)));
        let (ea, eb) = (glint(ca, i), glint(cb, j));
        let mut put = |t: f32, n: P2, edge: f32, brk: bool| {
            let p = (
                pts[i].0 + (pts[j].0 - pts[i].0) * t,
                pts[i].1 + (pts[j].1 - pts[i].1) * t,
            );
            out.push(ProfPt {
                p,
                n,
                vein,
                edge,
                ao: 1.0,
                brk,
            });
        };
        put(0.0, if ca { sn } else { smooth(i) }, ea, false);
        if glints && l > 3.0 * EDGE {
            if ea > 0.0 {
                put(EDGE / l, sn, 0.0, false);
            }
            if eb > 0.0 {
                put(1.0 - EDGE / l, sn, 0.0, false);
            }
        }
        let same = !cb && veins[j] == veins[i];
        if !same {
            put(1.0, if cb { sn } else { smooth(j) }, eb, true);
        }
    }
    // Hollows: 2D rays against the outline.
    let shade: Vec<f32> = out
        .iter()
        .map(|q| {
            let o = (q.p.0 + q.n.0 * 0.004, q.p.1 + q.n.1 * 0.004);
            let base = q.n.1.atan2(q.n.0);
            let (mut sum, mut all) = (0.0, 0.0);
            for k in 0..11 {
                let a = (k as f32 - 5.0) / 11.0 * PI;
                let (ds, dc) = (base + a).sin_cos();
                let mut near = 0.3f32;
                for i in 0..n {
                    let (a, b) = (pts[i], pts[(i + 1) % n]);
                    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                    let det = dc * ey - ds * ex;
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let (rx, ry) = (a.0 - o.0, a.1 - o.1);
                    let t = (rx * ey - ry * ex) / det;
                    let u = (rx * ds - ry * dc) / det;
                    if t > 0.0 && (0.0..=1.0).contains(&u) {
                        near = near.min(t);
                    }
                }
                sum += a.cos() * (near / 0.3).sqrt();
                all += a.cos();
            }
            sum / all
        })
        .collect();
    for (q, s) in out.iter_mut().zip(shade) {
        q.ao = s;
    }
    out
}

/// A vault rib: b grows down from the web, the nose is a light fillet.
pub fn rib(half: f32, deep: f32) -> Prof {
    let r = half * 0.56;
    let c = (0.0, deep - r - 0.012);
    Pen::new(0.0, deep + 0.006)
        .vein(true)
        .to(half * 0.2, deep + 0.006)
        .to(half * 0.2, deep - 0.02)
        .vein(false)
        .arc(c, r, 68.0, -38.0, 4)
        .to(half * 0.52, c.1 - r * 0.9)
        .to(half * 0.86, c.1 - r * 1.62)
        .to(half, c.1 - r * 1.66)
        .to(half, -0.10)
        .mirrored()
}

/// One roll-and-fillet corner of a stepped order at (`a`, `b`): comes along +b, leaves along −a.
fn order_corner(p: Pen, a: f32, b: f32, r: f32) -> Pen {
    let c = (a - r, b - r);
    if r < 0.035 {
        return p
            .to(a, b - 2.7 * r)
            .to(a - 0.6 * r, b - 2.1 * r)
            .arc(c, r, -25.0, 32.0, 1)
            .fillet(c, r, 45.0, 13.0, r * 0.22, 1.0)
            .arc(c, r, 115.0, 115.0, 1)
            .to(a - 2.1 * r, b - 0.6 * r)
            .to(a - 2.7 * r, b);
    }
    p.to(a, b - 3.2 * r)
        .to(a - 0.6 * r, b - 2.4 * r)
        .arc(c, r, -32.0, 34.0, 2)
        .fillet(c, r, 45.0, 11.0, r * 0.22, 1.0)
        .arc(c, r, 56.0, 122.0, 2)
        .to(a - 2.4 * r, b - 0.6 * r)
        .to(a - 3.2 * r, b)
}

/// An arch in stepped orders, the same on both faces. `steps`: corners (half width, depth) from the
/// outermost to the innermost; b = 0 is the extrados, growing into the opening.
pub fn orders(steps: &[(f32, f32)], r: f32) -> Prof {
    let mut half = Pen::new(steps[0].0, -0.06);
    for &(a, b) in steps {
        half = order_corner(half, a, b, r);
    }
    let (w, d) = steps[steps.len() - 1];
    // A last thin roll under the soffit.
    let c = (0.0, d);
    let rr = (w - 3.4 * r).clamp(0.02, 0.09);
    half = half
        .to(rr, d)
        .arc(c, rr, 0.0, 66.0, 3)
        .fillet(c, rr, 90.0, 24.0, 0.014, 1.0);
    // The fillet runs over the axis: keep the half up to it.
    let mut pts: Vec<P2> = half.pts.iter().copied().filter(|p| p.0 > 1e-4).collect();
    let mut veins: Vec<bool> = half.veins[..pts.len() - 1].to_vec();
    let top = pts[pts.len() - 1].1;
    pts.push((0.0, top));
    veins.push(true);
    pts.reverse();
    veins.reverse();
    Pen {
        pts,
        veins,
        on: false,
    }
    .mirrored()
}

/// One side only: a window or niche surround. a: 0 at the wall face, falling into the wall.
pub fn reveal(steps: &[(f32, f32)], r: f32, back: f32) -> Prof {
    let mut p = Pen::new(steps[0].0, -0.06);
    for &(a, b) in steps {
        p = order_corner(p, a, b, r);
    }
    let (_, d) = steps[steps.len() - 1];
    p.to(back, d).to(back, -0.06).close()
}

/// A tracery bar: a = across, b = through (±`d`), a light ridge on both faces.
pub fn bar(w: f32, d: f32) -> Prof {
    let e = w * 0.26;
    Pen::new(0.0, d)
        .vein(true)
        .to(e, d)
        .vein(false)
        .to(e, d * 0.8)
        .to(w, d * 0.36)
        .to(w, -d * 0.36)
        .to(e, -d * 0.8)
        .vein(true)
        .to(e, -d)
        .to(0.0, -d)
        .mirrored()
}

/// The front of a bar that lies on a wall.
pub fn half_bar(w: f32, d: f32) -> Prof {
    let e = w * 0.26;
    Pen::new(0.0, d)
        .vein(true)
        .to(e, d)
        .vein(false)
        .to(e, d * 0.8)
        .to(w, d * 0.36)
        .to(w, -0.01)
        .mirrored()
        .open_back()
}

/// A thin cusp: a light ridge with two chamfers on each face (or only the front).
pub fn blade(w: f32, d: f32, half: bool) -> Prof {
    let e = w * 0.35;
    let p = Pen::new(0.0, d).vein(true).to(e, d).vein(false).to(w, 0.0);
    if half {
        p.to(w, -0.01).mirrored().open_back()
    } else {
        p.to(e, -d).vein(true).to(0.0, -d).mirrored()
    }
}

/// A string course: a = out of the wall, b = up, `h` high and `d` deep.
pub fn string(h: f32, d: f32) -> Prof {
    let r = h * 0.17;
    Pen::new(-0.12, 0.0)
        .to(0.0, 0.0)
        .to(d * 0.16, h * 0.05)
        .to(d * 0.2, h * 0.2)
        .to(d * 0.42, h * 0.28)
        .to(d * 0.62, h * 0.40)
        .to(d * 0.72, h * 0.52)
        .to(d - r, h * 0.55)
        .arc((d - r, h * 0.55 + r), r, -90.0, -16.0, 3)
        .fillet((d - r, h * 0.55 + r), r, 0.0, 14.0, 0.012, 1.0)
        .arc((d - r, h * 0.55 + r), r, 16.0, 90.0, 3)
        .to(d * 0.6, h * 0.92)
        .to(0.0, h)
        .to(-0.12, h)
        .close()
}

/// Half of a pointed arch (an ellipse when lower than half its span): half width `w`, rise `h`.
#[derive(Debug, Clone, Copy)]
pub struct Arch {
    pub w: f32,
    pub h: f32,
}

impl Arch {
    fn circle(self) -> (f32, f32) {
        let r = (self.w * self.w + self.h * self.h) / (2.0 * self.w);
        (r, (self.h / r).clamp(-1.0, 1.0).asin())
    }
    /// Point at `s`: 0 = right springing (w, 0), 1 = apex (0, h).
    pub fn at(self, s: f32) -> P2 {
        if self.h < self.w {
            let a = s * FRAC_PI_2;
            return (self.w * a.cos(), self.h * a.sin());
        }
        let (r, top) = self.circle();
        let a = s * top;
        (r * a.cos() - (r - self.w), r * a.sin())
    }
    /// Outward normal at `s`.
    pub fn normal(self, s: f32) -> P2 {
        let e = 1e-3;
        let (a, b) = (self.at(s - e), self.at(s + e));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = dx.hypot(dy);
        (dy / l, -dx / l)
    }
    /// Arc length of the half.
    pub fn len(self) -> f32 {
        (0..32)
            .map(|i| {
                let (a, b) = (self.at(i as f32 / 32.0), self.at((i + 1) as f32 / 32.0));
                (a.0 - b.0).hypot(a.1 - b.1)
            })
            .sum()
    }
    /// Half width at height `y` above the springing (`w` below it, 0 above the apex).
    pub fn width(self, y: f32) -> f32 {
        if y <= 0.0 {
            return self.w;
        }
        if y >= self.h {
            return 0.0;
        }
        if self.h < self.w {
            return self.w * (1.0 - (y / self.h).powi(2)).sqrt();
        }
        let (r, _) = self.circle();
        ((r * r - y * y).max(0.0).sqrt() - (r - self.w)).max(0.0)
    }
    /// Height at half width `x` (0 at the springing).
    pub fn height(self, x: f32) -> f32 {
        let x = x.abs();
        if x >= self.w {
            return 0.0;
        }
        if self.h < self.w {
            return self.h * (1.0 - (x / self.w).powi(2)).sqrt();
        }
        let (r, _) = self.circle();
        let c = r - self.w;
        (r * r - (x + c) * (x + c)).max(0.0).sqrt()
    }
    /// A parallel arch, `d` further out.
    pub fn offset(self, d: f32) -> Arch {
        if self.h < self.w {
            return Arch {
                w: self.w + d,
                h: self.h + d,
            };
        }
        let (r, _) = self.circle();
        let c = r - self.w;
        let q = r + d;
        Arch {
            w: self.w + d,
            h: (q * q - c * c).max(0.0).sqrt(),
        }
    }
}

/// The plan of a clustered pier: a core with shafts on it. Star-shaped about the origin.
#[derive(Debug, Clone, Copy)]
pub struct Shaft {
    /// Direction, degrees (0 = +x, 90 = +z).
    pub at: f32,
    /// Centre distance.
    pub d: f32,
    /// Radius.
    pub r: f32,
    /// Has a light fillet.
    pub lit: bool,
}

/// Outline of a pier plan, anticlockwise.
pub fn cluster(core: f32, shafts: &[Shaft], lod: bool) -> (Vec<ProfPt>, Vec<P2>) {
    let per = if lod { 75.0 } else { 33.0 };
    let mut p = cluster_with(core, shafts, per, lod);
    if lod {
        // No fillets: the whole front of a lit shaft glows a little instead.
        for q in &mut p.0 {
            q.vein = 0.3;
        }
    }
    p
}

/// The same with arcs in steps of `per` degrees; `plain` leaves the fillets out.
pub fn cluster_with(core: f32, shafts: &[Shaft], per: f32, plain: bool) -> (Vec<ProfPt>, Vec<P2>) {
    let lod = plain;
    let mut pen = Pen::default();
    let mut sh = shafts.to_vec();
    sh.sort_by(|a, b| a.at.total_cmp(&b.at));
    let ctr = |s: &Shaft| {
        let (y, x) = s.at.to_radians().sin_cos();
        (x * s.d, y * s.d)
    };
    let hidden = |i: usize, p: P2| {
        p.0.hypot(p.1) < core
            || sh.iter().enumerate().any(|(j, s)| {
                let c = ctr(s);
                j != i && (p.0 - c.0).hypot(p.1 - c.1) < s.r - 1e-5
            })
    };
    let n = sh.len();
    for i in 0..n {
        let (s, c) = (sh[i], ctr(&sh[i]));
        let at = |a: f32| {
            let t = (s.at + a).to_radians();
            (c.0 + s.r * t.cos(), c.1 + s.r * t.sin())
        };
        let limit = |dir: f32| {
            let mut a = 0.0;
            while a < 150.0 && !hidden(i, at((a + 5.0) * dir)) {
                a += 5.0;
            }
            let (mut lo, mut hi) = (a, a + 5.0);
            for _ in 0..8 {
                let m = (lo + hi) / 2.0;
                if hidden(i, at(m * dir)) {
                    hi = m
                } else {
                    lo = m
                }
            }
            lo
        };
        let (a0, a1) = (limit(-1.0), limit(1.0));
        let start = at(-a0);
        if let Some(&l) = pen.pts.last() {
            // Core visible between two shafts.
            if (l.0 - start.0).hypot(l.1 - start.1) > 0.02 {
                let (b0, mut b1) = (l.1.atan2(l.0), start.1.atan2(start.0));
                if b1 < b0 {
                    b1 += 2.0 * PI;
                }
                let k = ((b1 - b0) / 0.2).ceil() as usize;
                for j in 1..k {
                    let t = b0 + (b1 - b0) * j as f32 / k as f32;
                    pen.go((core * t.cos(), core * t.sin()));
                }
            }
        }

        // Slim shafts need fewer sides.
        let per = if s.r < 0.11 && !lod { per * 1.4 } else { per };
        let half = if s.lit { 9.0 } else { 0.0 };
        let run = |pen: &mut Pen, from: f32, to: f32| {
            let k = (((to - from) / per).ceil() as usize).max(1);
            for j in 0..=k {
                pen.go(at(from + (to - from) * j as f32 / k as f32));
            }
        };
        if s.lit && !lod {
            run(&mut pen, -a0, -half);
            let t = |a: f32| (s.at + a).to_radians();
            let h = s.r + (s.r * 0.16).min(0.02);
            pen.on = true;
            pen.go((c.0 + h * t(-half).cos(), c.1 + h * t(-half).sin()));
            pen.go((c.0 + h * t(half).cos(), c.1 + h * t(half).sin()));
            pen.go(at(half));
            pen.on = false;
            run(&mut pen, half, a1);
        } else {
            run(&mut pen, -a0, a1);
        }
    }
    // Coarse shafts still read as round.
    let mut veins = pen.veins;
    veins.push(false);
    let p = Prof::creased(&pen.pts, &veins, 0.3);
    (p.full, p.cap)
}
