//! The church as half-metre voxels, for the bounced light of the new look (pure, built once).
//!
//! Every voxel that stone runs through becomes a [`Surfel`]: a spot with an average position, normal and
//! colour. Each frame the GPU lights the surfels (`light` in gi.wgsl) and the probes between them look at
//! them (`gather`).

use bytemuck::{Pod, Zeroable};
use osc_cathedral::Model;
use osc_cathedral::model::{Piece, Vertex, material};

/// Edge of a voxel. Metres. The numbers here repeat in gi_common.wgsl.
pub const VOXEL: f32 = 0.5;
/// Lowest corner of the grid. The floor (y = 0) runs through the middle of a voxel.
pub const MIN: [f32; 3] = [-21.5, -1.25, -78.5];
/// Voxels along x, y, z.
pub const DIM: [u32; 3] = [86, 68, 162];
/// Light probes: one per 2 × 2 × 2 voxels.
pub const PROBES: [u32; 3] = [43, 34, 81];

/// Mirrors `struct Surfel` in gi.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable, Default)]
pub struct Surfel {
    /// Average place at rest; w = how much of the voxel's cross-section is filled, 0..1.
    pub pos: [f32; 4],
    /// Average normal (shorter than 1 where faces look different ways); w = flow.
    pub normal: [f32; 4],
    /// Average colour; w = average vein.
    pub albedo: [f32; 4],
    /// Shares of glass and flame, pane id, 0.
    pub glow: [f32; 4],
    /// Voxel (10 bits each), biggest stone in it, that stone's lamps.
    pub ids: [u32; 4],
}

/// What the GPU needs.
pub struct Voxels {
    /// The stone.
    pub surfels: Vec<Surfel>,
    /// Where each probe looks from (moved out of the stone); w = 0: it is walled in.
    pub probes: Vec<[f32; 4]>,
}

type V3 = [f32; 3];

fn rotate(q: [f32; 4], v: V3) -> V3 {
    let c = |a: V3, b: V3| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let u = [q[0], q[1], q[2]];
    let t = c(u, v).map(|x| 2.0 * x);
    let w = c(u, t);
    std::array::from_fn(|k| v[k] + q[3] * t[k] + w[k])
}

/// The colours the stone shader starts from.
fn albedo(m: u8) -> V3 {
    match m {
        material::MARBLE => [0.09, 0.088, 0.09],
        material::GOLD => [0.75, 0.48, 0.16],
        material::WOOD => [0.17, 0.082, 0.036],
        material::GLASS => [0.05; 3],
        material::FLAME => [0.0; 3],
        _ => [0.60, 0.53, 0.43],
    }
}

fn index(at: [u32; 3]) -> usize {
    (at[0] + DIM[0] * (at[1] + DIM[1] * at[2])) as usize
}

fn voxel(p: V3) -> Option<[u32; 3]> {
    let mut o = [0; 3];
    for k in 0..3 {
        let v = ((p[k] - MIN[k]) / VOXEL).floor();
        if v < 0.0 || v >= DIM[k] as f32 {
            return None;
        }
        o[k] = v as u32;
    }
    Some(o)
}

#[derive(Clone, Copy, Default)]
struct Sum {
    area: f32,
    pos: V3,
    normal: V3,
    albedo: V3,
    flow: f32,
    vein: f32,
    glass: f32,
    flame: f32,
    cell: u32,
    piece: u32,
    biggest: f32,
}

/// Less stone than this in a voxel (share of its cross-section) doesn't stop light.
const SOLID: f32 = 0.12;

impl Voxels {
    /// Cut the model up.
    pub fn new(model: &Model) -> Voxels {
        let count = (DIM[0] * DIM[1] * DIM[2]) as usize;
        let mut slot = vec![u32::MAX; count];
        let mut sums: Vec<(u32, Sum)> = Vec::new();
        for m in &model.modules {
            let first = m.lod_first_index as usize;
            let tris = &model.indices[first..first + m.lod_index_count as usize];
            for i in m.first_piece..m.first_piece + m.piece_count {
                let piece = &model.pieces[i as usize];
                for t in tris.chunks_exact(3) {
                    let v = [t[0], t[1], t[2]].map(|k| &model.vertices[k as usize]);
                    triangle(piece, i, v, &mut slot, &mut sums);
                }
            }
        }
        let face = VOXEL * VOXEL;
        let mut solid = vec![false; count];
        let mut surfels = Vec::with_capacity(sums.len());
        for (at, s) in &sums {
            if s.area < SOLID * face {
                continue;
            }
            solid[*at as usize] = true;
            let k = 1.0 / s.area;
            let w = [at % DIM[0], at / DIM[0] % DIM[1], at / (DIM[0] * DIM[1])];
            let p = &model.pieces[s.piece as usize];
            let l = p.lamps;
            let four = |v: V3, w: f32| [v[0] * k, v[1] * k, v[2] * k, w];
            surfels.push(Surfel {
                pos: four(s.pos, (s.area / face).min(1.0)),
                normal: four(s.normal, s.flow * k),
                albedo: four(s.albedo, s.vein * k),
                glow: [s.glass * k, s.flame * k, (s.cell % 4096) as f32, 0.0],
                ids: [
                    w[0] | w[1] << 10 | w[2] << 20,
                    s.piece,
                    u32::from_le_bytes([l[0], l[1], l[2], l[3]]),
                    u32::from_le_bytes([l[4], l[5], l[6], l[7]]),
                ],
            });
        }
        Voxels {
            surfels,
            probes: probes(&solid),
        }
    }
}

fn triangle(piece: &Piece, id: u32, v: [&Vertex; 3], slot: &mut [u32], sums: &mut Vec<(u32, Sum)>) {
    let place = |v: &Vertex| -> V3 {
        let r = rotate(
            piece.quat,
            std::array::from_fn(|k| v.pos[k] * piece.scale[k]),
        );
        std::array::from_fn(|k| piece.pos[k] + r[k])
    };
    let p = v.map(place);
    let e: V3 = std::array::from_fn(|k| p[1][k] - p[0][k]);
    let f: V3 = std::array::from_fn(|k| p[2][k] - p[0][k]);
    let n = [
        e[1] * f[2] - e[2] * f[1],
        e[2] * f[0] - e[0] * f[2],
        e[0] * f[1] - e[1] * f[0],
    ];
    let len = |a: V3| (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    let twice = len(n);
    if twice < 1e-9 {
        return;
    }
    let g: V3 = std::array::from_fn(|k| f[k] - e[k]);
    let longest = len(e).max(len(f)).max(len(g));
    let steps = (longest / (VOXEL * 0.45)).ceil().clamp(1.0, 200.0) as u32;
    let area = 0.5 * twice / (steps * steps) as f32;
    let unit = n.map(|x| x / twice);
    let base = albedo(v[0].material);
    let flow = piece.flow_base + piece.flow_scale * (v[0].flow + v[1].flow + v[2].flow) / 3.0;
    let vein = v.iter().map(|v| f32::from(v.vein)).sum::<f32>() / 765.0;
    // The centres of steps² equal little triangles.
    for a in 0..steps {
        for b in 0..steps - a {
            for up in 0..2 {
                if up == 1 && a + b + 2 > steps {
                    continue;
                }
                let o = if up == 0 { 1.0 / 3.0 } else { 2.0 / 3.0 };
                let (x, y) = ((a as f32 + o) / steps as f32, (b as f32 + o) / steps as f32);
                let at: V3 = std::array::from_fn(|k| p[0][k] + e[k] * x + f[k] * y);
                let Some(w) = voxel(at) else { continue };
                let w = index(w);
                if slot[w] == u32::MAX {
                    slot[w] = sums.len() as u32;
                    sums.push((w as u32, Sum::default()));
                }
                let s = &mut sums[slot[w] as usize].1;
                s.area += area;
                for k in 0..3 {
                    s.pos[k] += at[k] * area;
                    s.normal[k] += unit[k] * area;
                    s.albedo[k] += base[k] * area;
                }
                s.flow += flow * area;
                s.vein += vein * area;
                match v[0].material {
                    material::GLASS => {
                        s.glass += area;
                        s.cell = v[0].cell;
                    }
                    material::FLAME => s.flame += area,
                    _ => {}
                }
                if area > s.biggest {
                    s.biggest = area;
                    s.piece = id;
                }
            }
        }
    }
}

/// Put every probe in the most open spot near its place.
fn probes(solid: &[bool]) -> Vec<[f32; 4]> {
    let free = |v: [i32; 3]| {
        let inside = (0..3).all(|k| v[k] >= 0 && v[k] < DIM[k] as i32);
        !inside || !solid[index(v.map(|x| x as u32))]
    };
    let mut out = Vec::with_capacity((PROBES[0] * PROBES[1] * PROBES[2]) as usize);
    for z in 0..PROBES[2] as i32 {
        for y in 0..PROBES[1] as i32 {
            for x in 0..PROBES[0] as i32 {
                let first = [x * 2 - 1, y * 2 - 1, z * 2 - 1];
                let mut best = (f32::MAX, [0.0; 4]);
                for i in 0..64 {
                    let o = [i % 4, i / 4 % 4, i / 16];
                    let v: [i32; 3] = std::array::from_fn(|k| first[k] + o[k]);
                    if !free(v) {
                        continue;
                    }
                    let near = o.iter().map(|&k| (k as f32 - 1.5).powi(2)).sum::<f32>();
                    let walls = (0..6)
                        .filter(|&d| {
                            let mut w = v;
                            w[d / 2] += if d % 2 == 0 { 1 } else { -1 };
                            !free(w)
                        })
                        .count();
                    let cost = near + walls as f32 * 0.8;
                    if cost < best.0 {
                        let p: V3 = std::array::from_fn(|k| MIN[k] + (v[k] as f32 + 0.5) * VOXEL);
                        best = (cost, [p[0], p[1], p[2], 1.0]);
                    }
                }
                out.push(best.1);
            }
        }
    }
    out
}

impl Voxels {
    /// A bit for every voxel that has stone at rest, 4 × 4 × 2 of them to a word (`filled` in gi.wgsl).
    pub fn filled(&self) -> Vec<u32> {
        let [w, h, d] = [DIM[0].div_ceil(4), DIM[1].div_ceil(4), DIM[2].div_ceil(2)];
        let mut words = vec![0; (w * h * d) as usize];
        for s in &self.surfels {
            let [x, y, z] = [s.ids[0] & 1023, (s.ids[0] >> 10) & 1023, s.ids[0] >> 20];
            let word = (x >> 2) + w * ((y >> 2) + h * (z >> 1));
            words[word as usize] |= 1 << ((x & 3) + 4 * (y & 3) + 16 * (z & 1));
        }
        words
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_church_is_closed_and_its_probes_are_in_the_open() {
        let v = Voxels::new(&osc_cathedral::build());
        assert!(
            (50_000..400_000).contains(&v.surfels.len()),
            "{}",
            v.surfels.len()
        );
        let mut solid = vec![false; (DIM[0] * DIM[1] * DIM[2]) as usize];
        for s in &v.surfels {
            let i = s.ids[0];
            solid[index([i & 1023, i >> 10 & 1023, i >> 20])] = true;
            assert!(s.pos.iter().chain(&s.normal).all(|x| x.is_finite()));
        }
        // The bits say the same, looked up as in gi.wgsl.
        let bits = v.filled();
        for z in 0..DIM[2] {
            for y in 0..DIM[1] {
                for x in 0..DIM[0] {
                    let word = bits[((x >> 2) + 22 * ((y >> 2) + 17 * (z >> 1))) as usize];
                    let bit = word >> ((x & 3) + 4 * (y & 3) + 16 * (z & 1)) & 1;
                    assert_eq!(bit == 1, solid[index([x, y, z])]);
                }
            }
        }
        // From the middle of the nave, straight up and down, there is stone.
        for up in [1.0, -1.0] {
            let hit = (0..80).any(|i| {
                voxel([0.3, 1.7 + up * i as f32 * 0.4, -17.3]).is_some_and(|w| solid[index(w)])
            });
            assert!(hit, "{up}");
        }
        assert_eq!(v.probes.len(), (PROBES[0] * PROBES[1] * PROBES[2]) as usize);
        for p in v.probes.iter().filter(|p| p[3] > 0.0) {
            if let Some(w) = voxel([p[0], p[1], p[2]]) {
                assert!(!solid[index(w)]);
            }
        }
    }
}
