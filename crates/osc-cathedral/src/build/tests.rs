//! The church as a whole: budgets, closedness, flow, and the way through it.

use super::build;
use super::math::V;
use crate::model::{Collider, Model, NO_LAMP, Piece};
use crate::plan;
use osc_core::cathedral::NUM_ZONES;
use std::sync::OnceLock;

fn model() -> &'static Model {
    static M: OnceLock<Model> = OnceLock::new();
    M.get_or_init(build)
}

fn place(p: &Piece, x: [f32; 3]) -> V {
    let f = super::math::Frame {
        q: p.quat,
        o: p.pos.into(),
    };
    f.pt(V::from(x).mul(p.scale.into()))
}

#[test]
fn valid_and_within_budget() {
    let m = model();
    m.check().expect("valid model");
    let (full, lod) = m.triangles();
    assert!(full <= 2_500_000, "{full} triangles");
    assert!(lod <= 700_000, "{lod} simplified");
    assert!(m.pieces.len() <= 6000, "{} stones", m.pieces.len());
    let segs: u64 = m
        .modules
        .iter()
        .map(|x| u64::from(x.seg_count) * u64::from(x.piece_count))
        .sum();
    assert!(segs <= 400_000, "{segs} segments");
    let mut zones = [0; NUM_ZONES];
    for p in &m.pieces {
        zones[p.zone as usize] += 1;
    }
    assert!(zones.iter().all(|&n| n > 0), "{zones:?}");
}

#[test]
fn same_every_time() {
    assert!(*model() == build());
}

#[test]
fn stones_face_outwards_and_turn_about_their_middle() {
    let m = model();
    for x in &m.modules {
        let tris = &m.indices[x.first_index as usize..][..x.index_count as usize];
        let (mut volume, mut sum, mut all) = (0.0, V::default(), 0.0);
        for t in tris.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| V::from(m.vertices[i as usize].pos));
            volume += a.dot(b.cross(c)) / 6.0;
            let w = (b - a).cross(c - a).len();
            sum = sum + (a + b + c) * (w / 3.0);
            all += w;
        }
        assert!((sum * (1.0 / all)).len() < 0.02, "{} off centre", x.name);
        assert!(
            volume > 0.0 || x.name.contains("glass"),
            "{}: volume {volume}",
            x.name
        );
    }
}

/// Triangles in a coarse grid, for rays.
struct Rays {
    tris: Vec<[V; 3]>,
    /// Which stone each belongs to.
    owner: Vec<(&'static str, u32)>,
    cells: std::collections::HashMap<[i32; 3], Vec<u32>>,
}

const CELL: f32 = 1.0;

impl Rays {
    fn new(m: &Model) -> Rays {
        let mut r = Rays {
            tris: vec![],
            owner: vec![],
            cells: Default::default(),
        };
        for x in &m.modules {
            for (i, p) in m.pieces[x.first_piece as usize..][..x.piece_count as usize]
                .iter()
                .enumerate()
            {
                for t in
                    m.indices[x.first_index as usize..][..x.index_count as usize].chunks_exact(3)
                {
                    let q = [t[0], t[1], t[2]].map(|i| place(p, m.vertices[i as usize].pos));
                    // A little wider: the rays move in steps.
                    let at = |f: fn(f32, f32) -> f32, pad: f32| {
                        [0, 1, 2].map(|k| {
                            let c = q.map(|v| v.arr()[k]);
                            ((f(f(c[0], c[1]), c[2]) + pad) / CELL).floor() as i32
                        })
                    };
                    let (lo, hi) = (at(f32::min, -0.016), at(f32::max, 0.016));
                    let id = r.tris.len() as u32;
                    for i in lo[0]..=hi[0] {
                        for j in lo[1]..=hi[1] {
                            for k in lo[2]..=hi[2] {
                                r.cells.entry([i, j, k]).or_default().push(id);
                            }
                        }
                    }
                    r.tris.push(q);
                    r.owner.push((x.name, i as u32));
                }
            }
        }
        r
    }
    /// The hits up to about a metre behind the nearest one: distance, front or back, triangle.
    fn all_hits(&self, o: V, d: V) -> Vec<(f32, bool, u32)> {
        let mut last = [i32::MAX; 3];
        let mut best: Vec<(f32, bool, u32)> = vec![];
        let mut s = 0.0;
        while s < 90.0 {
            let c = (o + d * s).arr().map(|x| (x / CELL).floor() as i32);
            if c != last {
                last = c;
                for &i in self.cells.get(&c).map_or(&[][..], |v| v) {
                    let [a, b, c] = self.tris[i as usize];
                    let (e, f) = (b - a, c - a);
                    let n = e.cross(f);
                    let det = -d.dot(n);
                    if det.abs() < 1e-12 {
                        continue;
                    }
                    let ao = o - a;
                    let t = ao.dot(n) / det;
                    let dao = ao.cross(d);
                    let (u, w) = (f.dot(dao) / det, -e.dot(dao) / det);
                    if t > 1e-3 && u >= 0.0 && w >= 0.0 && u + w <= 1.0 {
                        best.push((t, det > 0.0, i));
                    }
                }
                if best.iter().any(|b| b.0 < s) {
                    break;
                }
            }
            s += 0.015;
        }
        best.sort_by(|a, b| a.0.total_cmp(&b.0));
        best.dedup_by_key(|h| h.2);
        best
    }
}

#[test]
fn closed_from_inside() {
    let rays = Rays::new(model());
    let eyes = [
        V(0.0, 1.7, -4.0),
        V(0.3, 9.0, -24.6),
        V(0.2, 22.0, -31.0),
        V(9.9, 1.7, -17.2),
        V(-9.9, 3.0, -38.0),
        V(-14.6, 2.0, -10.4),
        V(0.4, 3.0, -48.3),
        V(15.5, 6.0, -48.0),
        V(-15.0, 18.0, -49.0),
        V(9.0, 2.0, -58.6),
        V(0.5, 14.0, -62.0),
        V(1.0, 1.7, -71.5),
    ];
    let (mut open, mut inside_out) = (vec![], vec![]);
    let mut fights = std::collections::BTreeMap::new();
    let n = 2500;
    for e in eyes {
        for i in 0..n {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
            let r = (1.0 - y * y).sqrt();
            let (s, c) = (i as f32 * 2.399_963).sin_cos();
            let d = V(r * c, y, r * s);
            let hits = rays.all_hits(e, d);
            if let Some(a) = hits.first() {
                for b in &hits[1..] {
                    let own = |h: &(f32, bool, u32)| rays.owner[h.2 as usize];
                    if b.0 - a.0 < 1e-3 && b.1 && a.1 && own(a) != own(b) {
                        *fights.entry((own(a).0, own(b).0)).or_insert(0) += 1;
                        break;
                    }
                }
            }
            match hits.first().map(|h| (h.0, h.1)) {
                None => open.push((e, d)),
                Some((t, false)) => inside_out.push((e + d * t, t)),
                _ => {}
            }
        }
    }
    assert!(
        open.is_empty(),
        "{} rays escape: {:?}",
        open.len(),
        &open[..open.len().min(12)]
    );
    // Where forms cross, two fronts are close for a hair's breadth; over an area they would flicker.
    let total: i32 = fights.values().sum();
    assert!(total < 75, "stones share a surface: {total} {fights:?}");
    assert!(
        inside_out.len() < eyes.len() * n / 1000,
        "{} rays meet a back: {:?}",
        inside_out.len(),
        &inside_out[..inside_out.len().min(20)]
    );
}

#[test]
fn flow_runs_from_the_floor_to_the_keystone() {
    // Along a nave pier, its shaft, and both kinds of rib: every neon end meets a start of equal flow.
    let m = model();
    let mut ends: Vec<(V, f32)> = vec![];
    let names = [
        "pier foot",
        "pier drum",
        "pier ring",
        "pier capital",
        "wall shaft",
        "wall shaft ring",
        "diagonal rib",
        "transverse rib",
    ];
    let mut top = 0.0f32;
    for x in m.modules.iter().filter(|x| names.contains(&x.name)) {
        for p in &m.pieces[x.first_piece as usize..][..x.piece_count as usize] {
            // One bay of the nave.
            if !(-22.0..-13.0).contains(&p.pos[2])
                || p.pos[0] < 0.0 && !x.name.contains("rib")
                || p.pos[0].abs() > 6.6 && x.name.contains("rib")
            {
                continue;
            }
            let verts = &m.indices[x.first_index as usize..][..x.index_count as usize];
            for &i in verts {
                let a = &m.vertices[i as usize];
                let f = p.flow_base + p.flow_scale * a.flow;
                let w = place(p, a.pos);
                if a.vein == 255 && w.0 < 6.4 {
                    ends.push((w, f));
                    top = top.max(f);
                }
            }
        }
    }
    assert!((top - plan::FLOW_CROWN).abs() < 0.5, "{top}");
    // Level by level there is light, and it never jumps.
    ends.sort_by(|a, b| a.1.total_cmp(&b.1));
    for w in ends.windows(2) {
        assert!(
            w[1].1 - w[0].1 < 2.6,
            "gap in the flow from {} to {}",
            w[0].1,
            w[1].1
        );
    }
    for (p, f) in &ends {
        if p.1 < 18.0 {
            assert!((p.1 - f).abs() < 0.05, "{p:?} has flow {f}");
        }
    }
}

#[test]
fn every_lamp_lights_something() {
    let m = model();
    let mut n = [0; 36];
    for p in &m.pieces {
        for &l in p.lamps.iter().filter(|&&l| l != NO_LAMP) {
            n[l as usize] += 1;
        }
    }
    assert!(n.iter().all(|&n| n > 8), "{n:?}");
}

#[test]
fn a_visitor_can_reach_everything() {
    let m = model();
    const S: f32 = 0.2;
    let r = 0.35;
    let free = |x: f32, z: f32| {
        m.colliders.iter().all(|c| match *c {
            Collider::Circle { at, r: q } => (x - at[0]).hypot(z - at[1]) > q + r,
            Collider::Box { min, max } => {
                let dx = (min[0] - x).max(x - max[0]).max(0.0);
                let dz = (min[1] - z).max(z - max[1]).max(0.0);
                dx.hypot(dz) > r
            }
        })
    };
    let key = |x: f32, z: f32| ((x / S).round() as i32, (z / S).round() as i32);
    let start = key(0.0, -4.0);
    let mut seen = std::collections::HashSet::from([start]);
    let mut todo = vec![start];
    while let Some((i, j)) = todo.pop() {
        for (a, b) in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
            let (x, z) = (a as f32 * S, b as f32 * S);
            assert!(
                x.abs() < 21.0 && (-78.0..2.0).contains(&z),
                "a way out at {x}, {z}"
            );
            if free(x, z) && seen.insert((a, b)) {
                todo.push((a, b));
            }
        }
    }
    let mut want = vec![
        (0.0, -40.0),
        (0.0, -60.0),
        (0.0, -72.0),
        (4.4, -66.0),
        (-4.4, -66.0),
        (16.5, -48.5),
        (-16.5, -48.5),
    ];
    for a in plan::alcoves() {
        let s = f32::from(a.side);
        match a.kind {
            plan::AlcoveKind::Chapel => {
                want.push((s * 14.4, a.lamp[2]));
                want.push((s * 10.0, a.lamp[2]));
            }
            plan::AlcoveKind::Choir => want.push((s * 9.6, a.lamp[2])),
            _ => {}
        }
    }
    for (x, z) in want {
        assert!(seen.contains(&key(x, z)), "can't reach {x}, {z}");
    }
}
