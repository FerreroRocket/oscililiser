//! Collects parts and their stones, then bakes occlusion and lamps into a [`Model`].

use super::math::{Frame, V, hash, v};
use super::mesh::{Mesh, Vert};
use crate::model::{Collider, Model, Module, NO_LAMP, Piece, Vertex, material};
use crate::plan;
use osc_core::cathedral::Zone;

/// A mesh and where it stands.
struct Part {
    name: &'static str,
    full: Mesh,
    lod: Mesh,
    /// Centre of mass in the space it was drawn in.
    centre: V,
    radius: f32,
    shadow: bool,
    stones: Vec<Stone>,
}

/// One placed stone.
#[derive(Clone, Copy)]
struct Stone {
    at: Frame,
    scale: V,
    flow: (f32, f32),
    zone: Zone,
}

/// Handle of a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Id(usize);

/// The church under construction.
#[derive(Default)]
pub struct Church {
    parts: Vec<Part>,
    pub colliders: Vec<Collider>,
}

const ONE: V = V(1.0, 1.0, 1.0);

impl Church {
    /// Draw a part (twice: full and simplified). Its own space can be anything convenient.
    pub fn part(&mut self, name: &'static str, f: impl Fn(&mut Mesh)) -> Id {
        let make = |lod| {
            let mut m = Mesh {
                lod,
                cell: self.parts.len() as u32 * 1000,
                ..Mesh::default()
            };
            f(&mut m);
            m
        };
        let (full, lod) = (make(false), make(true));
        let (mut sum, mut all) = (V::default(), 0.0);
        for t in full.idx.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| full.verts[i as usize].p);
            let w = (b - a).cross(c - a).len();
            sum = sum + (a + b + c) * (w / 3.0);
            all += w;
        }
        let centre = sum * (1.0 / all.max(1e-6));
        let radius = full
            .verts
            .iter()
            .chain(&lod.verts)
            .map(|x| (x.p - centre).len())
            .fold(0.0, f32::max);
        self.parts.push(Part {
            name,
            full,
            lod,
            centre,
            radius,
            shadow: true,
            stones: vec![],
        });
        Id(self.parts.len() - 1)
    }
    /// It casts no shadow (glass, small things).
    pub fn no_shadow(&mut self, id: Id) -> Id {
        self.parts[id.0].shadow = false;
        id
    }
    /// Place a stone: `at` maps the space it was drawn in to the world.
    pub fn put(&mut self, id: Id, at: Frame, zone: Zone) {
        self.put_scaled(id, at, ONE, (0.0, 1.0), zone);
    }
    /// Place a stone with a flow offset and factor.
    pub fn put_flow(&mut self, id: Id, at: Frame, flow: (f32, f32), zone: Zone) {
        self.put_scaled(id, at, ONE, flow, zone);
    }
    pub fn put_scaled(&mut self, id: Id, at: Frame, scale: V, flow: (f32, f32), zone: Zone) {
        self.parts[id.0].stones.push(Stone {
            at,
            scale,
            flow,
            zone,
        });
    }
    /// A round obstacle.
    pub fn round(&mut self, at: V, r: f32) {
        self.colliders.push(Collider::Circle {
            at: [at.0, at.2],
            r,
        });
    }
    /// A wall between two corners (x, z).
    pub fn wall(&mut self, a: V, b: V) {
        self.colliders.push(Collider::Box {
            min: [a.0.min(b.0), a.2.min(b.2)],
            max: [a.0.max(b.0), a.2.max(b.2)],
        });
    }

    /// Bake and pack.
    pub fn finish(mut self) -> Model {
        self.parts.retain(|p| !p.stones.is_empty());
        let solid = self.voxels();
        // Occlusion, in parallel (each part on its own, so the result doesn't depend on the split).
        let solid = &solid;
        let n = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let mut jobs: Vec<Vec<&mut Part>> = (0..n).map(|_| Vec::new()).collect();
        for (i, p) in self.parts.iter_mut().enumerate() {
            jobs[i % n].push(p);
        }
        std::thread::scope(|s| {
            for job in jobs {
                s.spawn(move || {
                    for p in job {
                        shade(p, solid);
                    }
                });
            }
        });
        let mut m = Model {
            colliders: std::mem::take(&mut self.colliders),
            ..Model::default()
        };
        let alcoves = plan::alcoves();
        for (k, p) in self.parts.iter().enumerate() {
            let mut add = |mesh: &Mesh| {
                let base = m.vertices.len() as u32;
                let first = m.indices.len() as u32;
                m.vertices
                    .extend(mesh.verts.iter().map(|x| pack(x, p.centre)));
                m.indices.extend(mesh.idx.iter().map(|i| i + base));
                (first, mesh.idx.len() as u32)
            };
            let (first_index, index_count) = add(&p.full);
            let (lod_first_index, lod_index_count) = add(&p.lod);
            let first_seg = m.segs.len() as u32;
            m.segs.extend(p.full.segs.iter().map(|s| {
                let mut s = *s;
                s.a = (V::from(s.a) - p.centre).arr();
                s.b = (V::from(s.b) - p.centre).arr();
                s
            }));
            let first_piece = m.pieces.len() as u32;
            for (i, s) in p.stones.iter().enumerate() {
                let pos = s.at.pt(p.centre.mul(s.scale));
                m.pieces.push(Piece {
                    pos: pos.arr(),
                    seed: hash(k as u32 * 7919 + i as u32),
                    quat: s.at.q,
                    scale: s.scale.arr(),
                    flow_base: s.flow.0,
                    flow_scale: s.flow.1,
                    zone: s.zone as u32,
                    lamps: lamps(p, s, solid, &alcoves),
                });
            }
            m.modules.push(Module {
                name: p.name,
                first_index,
                index_count,
                lod_first_index,
                lod_index_count,
                first_seg,
                seg_count: p.full.segs.len() as u32,
                first_piece,
                piece_count: p.stones.len() as u32,
                radius: p.radius * 1.0005 + 1e-3,
                casts_shadow: p.shadow,
            });
        }
        m
    }

    /// The whole church in 25 cm cells.
    fn voxels(&self) -> Voxels {
        let mut g = Voxels::new(v(-23.0, -1.5, -80.0), v(23.0, 34.0, 4.0), 0.25);
        for p in &self.parts {
            for s in &p.stones {
                let w: Vec<V> = p
                    .lod
                    .verts
                    .iter()
                    .map(|x| s.at.pt(x.p.mul(s.scale)))
                    .collect();
                for t in p.lod.idx.chunks_exact(3) {
                    g.fill([t[0], t[1], t[2]].map(|i| w[i as usize]));
                }
            }
        }
        g
    }
}

fn pack(x: &Vert, c: V) -> Vertex {
    let b = |f: f32| (f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let n = x.n.arr().map(|f| (f * 127.0).round() as i8);
    Vertex {
        pos: (x.p - c).arr(),
        normal: [n[0], n[1], n[2], 0],
        flow: x.flow,
        vein: b(x.vein),
        ao: b(x.ao),
        edge: b(x.edge),
        material: x.mat,
        cell: x.cell,
    }
}

/// Occupied cells.
struct Voxels {
    lo: V,
    size: f32,
    n: [usize; 3],
    bits: Vec<u64>,
}

impl Voxels {
    fn new(lo: V, hi: V, size: f32) -> Voxels {
        let d = (hi - lo).arr().map(|x| (x / size).ceil() as usize + 1);
        Voxels {
            lo,
            size,
            n: d,
            bits: vec![0; d[0] * d[1] * d[2] / 64 + 1],
        }
    }
    fn index(&self, p: V) -> Option<usize> {
        let q = (p - self.lo) * (1.0 / self.size);
        if q.0 < 0.0 || q.1 < 0.0 || q.2 < 0.0 {
            return None;
        }
        let (x, y, z) = (q.0 as usize, q.1 as usize, q.2 as usize);
        (x < self.n[0] && y < self.n[1] && z < self.n[2])
            .then(|| (z * self.n[1] + y) * self.n[0] + x)
    }
    fn get(&self, p: V) -> bool {
        self.index(p)
            .is_some_and(|i| self.bits[i / 64] >> (i % 64) & 1 == 1)
    }
    fn fill(&mut self, [a, b, c]: [V; 3]) {
        let step = self.size * 0.7;
        let (u, w) = (b - a, c - a);
        let nu = (u.len().max((c - b).len()) / step).ceil().max(1.0) as usize;
        let nw = (w.len().max((c - b).len()) / step).ceil().max(1.0) as usize;
        for i in 0..=nu {
            let s = i as f32 / nu as f32;
            for j in 0..=nw {
                let t = j as f32 / nw as f32;
                // Fold the square onto the triangle.
                let (s, t) = if s + t > 1.0 {
                    (1.0 - s, 1.0 - t)
                } else {
                    (s, t)
                };
                if let Some(k) = self.index(a + u * s + w * t) {
                    self.bits[k / 64] |= 1 << (k % 64);
                }
            }
        }
    }
    /// How open the half space over `p` is within `reach` cells (0..1).
    fn open(&self, p: V, n: V, reach: usize) -> f32 {
        let x = n
            .cross(if n.1.abs() > 0.9 {
                v(1.0, 0.0, 0.0)
            } else {
                v(0.0, 1.0, 0.0)
            })
            .unit();
        let y = n.cross(x);
        let (mut sum, mut all) = (0.0, 0.0);
        for (i, w) in [1.0, 0.8, 0.8, 0.8, 0.8, 0.8, 0.8].into_iter().enumerate() {
            let d = if i == 0 {
                n
            } else {
                let (s, c) = (i as f32 * std::f32::consts::TAU / 6.0 + 0.4).sin_cos();
                (n * 0.62 + (x * c + y * s) * 0.78).unit()
            };
            let mut o = 1.0;
            let from = p + n * (self.size * 1.3);
            for k in 1..=reach {
                if self.get(from + d * (self.size * k as f32)) {
                    o = k as f32 / (reach + 1) as f32;
                    break;
                }
            }
            sum += o * w;
            all += w;
        }
        sum / all
    }
    /// Can light get from `a` to `b` (both a little off the surface)?
    fn clear(&self, a: V, b: V) -> bool {
        let d = b - a;
        let l = d.len();
        let n = (l / (self.size * 0.6)) as usize;
        (1..n).all(|i| {
            let t = i as f32 / n as f32;
            t * l < 0.45 || (1.0 - t) * l < 0.55 || !self.get(a + d * t)
        })
    }
}

/// Bake the occlusion of a part: its own forms in fine cells, its surroundings in coarse ones.
fn shade(p: &mut Part, solid: &Voxels) {
    let ctx: Vec<Stone> = {
        let n = p.stones.len();
        let mut c = vec![p.stones[0]];
        if n > 2 {
            c.push(p.stones[n / 2]);
        }
        c
    };
    for mesh in [&mut p.full, &mut p.lod] {
        let (mut lo, mut hi) = (V(1e9, 1e9, 1e9), V(-1e9, -1e9, -1e9));
        for x in &mesh.verts {
            lo = v(lo.0.min(x.p.0), lo.1.min(x.p.1), lo.2.min(x.p.2));
            hi = v(hi.0.max(x.p.0), hi.1.max(x.p.1), hi.2.max(x.p.2));
        }
        let d = hi - lo;
        let size = (d.0.max(d.1).max(d.2) / 44.0).clamp(0.018, 0.12);
        let mut own = Voxels::new(lo, hi, size);
        for t in mesh.idx.chunks_exact(3) {
            own.fill([t[0], t[1], t[2]].map(|i| mesh.verts[i as usize].p));
        }
        for x in &mut mesh.verts {
            let near = own.open(x.p, x.n, 9);
            let far: f32 = ctx
                .iter()
                .map(|s| {
                    let inv = v(1.0 / s.scale.0, 1.0 / s.scale.1, 1.0 / s.scale.2);
                    solid.open(s.at.pt(x.p.mul(s.scale)), s.at.rot(x.n.mul(inv)).unit(), 14)
                })
                .sum::<f32>()
                / ctx.len() as f32;
            // Dark, never black.
            x.ao = 0.04 + 0.96 * x.ao * near.powf(1.2) * (0.25 + 0.75 * far);
            if x.mat == material::FLAME || x.mat == material::GLASS {
                x.ao = 1.0;
            }
        }
    }
}

/// The lamps that reach a stone and can see it.
fn lamps(p: &Part, s: &Stone, solid: &Voxels, alcoves: &[plan::Alcove]) -> [u8; 8] {
    let centre = s.at.pt(p.centre.mul(s.scale));
    let r = p.radius * s.scale.0.max(s.scale.1).max(s.scale.2);
    let step = (p.lod.verts.len() / 12).max(1);
    let probes: Vec<(V, V)> = p
        .lod
        .verts
        .iter()
        .step_by(step)
        .map(|x| (s.at.pt(x.p.mul(s.scale)), s.at.rot(x.n)))
        .collect();
    let mut found: Vec<(f32, u8)> = alcoves
        .iter()
        .filter_map(|a| {
            let l = V::from(a.lamp);
            if (centre - l).len() - r > a.radius {
                return None;
            }
            let mut near = f32::MAX;
            let mut seen = false;
            for (q, n) in &probes {
                let d = (*q - l).len();
                near = near.min(d);
                if d < a.radius && !seen {
                    seen = d < 0.6 || (n.dot(l - *q) > -0.2 * d && solid.clear(l, *q + *n * 0.2));
                }
            }
            seen.then_some((near / a.radius, a.index as u8))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut out = [NO_LAMP; 8];
    for (o, f) in out.iter_mut().zip(&found) {
        *o = f.1;
    }
    out
}
