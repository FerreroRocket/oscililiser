//! The contract between [`crate::build`] and the renderer.
//!
//! The church is a few dozen **modules** (meshes in local space, origin at the centre of mass) placed as
//! thousands of rigid **stones** ([`Piece`]). When the building breaks, each stone flies as one body.

use crate::crumble::Role;
use bytemuck::{Pod, Zeroable};
use osc_core::cathedral::{NUM_ALCOVES, Zone};

/// No lamp in a [`Piece::lamps`] slot.
pub const NO_LAMP: u8 = 255;

/// Surface kinds ([`Vertex::material`]).
pub mod material {
    /// Pale carved limestone.
    pub const STONE: u8 = 0;
    /// Polished dark marble (the floor).
    pub const MARBLE: u8 = 1;
    /// Gilding: capitals, bosses, canopy crockets.
    pub const GOLD: u8 = 2;
    /// Stained glass. Lit from outside by `CathedralState::windows` and the world.
    pub const GLASS: u8 = 3;
    /// Dark carved wood.
    pub const WOOD: u8 = 4;
    /// Candle flames and lamps: emissive.
    pub const FLAME: u8 = 5;
}

/// One mesh vertex, 28 bytes. Triangles are counter-clockwise seen from outside.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    /// Module space. Metres.
    pub pos: [f32; 3],
    /// Unit normal, snorm8; w unused.
    pub normal: [i8; 4],
    /// Metres of flow above the module's flow start: see [`Piece::flow_base`].
    pub flow: f32,
    /// How much this point is a light vein: 1 on shaft fillets, rib spines, tracery bars and carved
    /// outlines, 0 on plain wall. unorm8.
    pub vein: u8,
    /// Baked ambient occlusion: 255 = open. unorm8.
    pub ao: u8,
    /// 255 on a sharp feature edge fading to 0 within ~4 cm (edge glints, gold skin). unorm8.
    pub edge: u8,
    /// See [`material`].
    pub material: u8,
    /// Pane id for GLASS (its colour cell), else a carving id. Free to use as a random seed. For the floor's
    /// brass: how the strip lies (build/floor.rs).
    pub cell: u32,
}

/// One segment of a module's neon skeleton, 32 bytes (also a storage-buffer element: two vec4s).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Seg {
    /// Start, module space.
    pub a: [f32; 3],
    /// Flow at `a`, like [`Vertex::flow`].
    pub flow_a: f32,
    /// End.
    pub b: [f32; 3],
    /// Flow at `b`.
    pub flow_b: f32,
}

/// One rigid stone, 64 bytes (also a storage-buffer element).
///
/// World position of a vertex: `pos + rotate(quat, scale * vertex.pos)`. Scales are positive (no mirroring).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Piece {
    /// Where its origin rests.
    pub pos: [f32; 3],
    /// Random 0..1, its own way of flying.
    pub seed: f32,
    /// Rotation x, y, z, w (unit).
    pub quat: [f32; 4],
    /// Scale.
    pub scale: [f32; 3],
    /// World flow of a vertex = `flow_base + flow_scale × vertex.flow`. Flow runs from 0 at the floor up
    /// the piers and along the ribs to about `plan::FLOW_CROWN` at the high keystones, and is continuous
    /// from stone to stone; floors use the distance from the altar instead, walls their height.
    pub flow_base: f32,
    /// See `flow_base`. May be negative (a rib drawn from its keystone down).
    pub flow_scale: f32,
    /// `osc_core::cathedral::Zone` as an index.
    pub zone: u32,
    /// The up to 8 alcove lamps that reach this stone, nearest first; [`NO_LAMP`] = empty slot.
    pub lamps: [u8; 8],
}

/// One mesh, placed by the pieces `first_piece..first_piece + piece_count`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Module {
    /// For debugging.
    pub name: &'static str,
    /// Full mesh: range in [`Model::indices`].
    pub first_index: u32,
    /// See `first_index`.
    pub index_count: u32,
    /// Simplified mesh for distance and shadows (may equal the full one).
    pub lod_first_index: u32,
    /// See `lod_first_index`.
    pub lod_index_count: u32,
    /// Neon skeleton: range in [`Model::segs`].
    pub first_seg: u32,
    /// See `first_seg`.
    pub seg_count: u32,
    /// Its stones: range in [`Model::pieces`].
    pub first_piece: u32,
    /// See `first_piece`.
    pub piece_count: u32,
    /// Bounding radius about the origin, before scaling.
    pub radius: f32,
    /// Draw into the shadow maps.
    pub casts_shadow: bool,
    /// What it does when the church breaks up.
    pub role: Role,
}

/// Something you can't walk through, as long as it stands (seen from above).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Collider {
    /// Its outline.
    pub shape: Shape,
    /// It goes when this part of the church goes ...
    pub zone: Zone,
    /// ... in this way.
    pub role: Role,
}

/// An outline on the floor plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// A pier or statue.
    Circle {
        /// Centre x, z.
        at: [f32; 2],
        /// Radius.
        r: f32,
    },
    /// An axis-aligned wall.
    Box {
        /// Lowest x, z.
        min: [f32; 2],
        /// Highest x, z.
        max: [f32; 2],
    },
}

/// The whole church.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Model {
    /// All meshes. Indices are absolute (no base vertex).
    pub vertices: Vec<Vertex>,
    /// Triangles.
    pub indices: Vec<u32>,
    /// Meshes.
    pub modules: Vec<Module>,
    /// Stones, grouped by module.
    pub pieces: Vec<Piece>,
    /// Neon segments, grouped by module.
    pub segs: Vec<Seg>,
    /// Walls and piers.
    pub colliders: Vec<Collider>,
}

impl Model {
    /// Triangles drawn with everything visible: (full, simplified).
    pub fn triangles(&self) -> (u64, u64) {
        self.modules.iter().fold((0, 0), |(f, l), m| {
            let n = u64::from(m.piece_count);
            (
                f + n * u64::from(m.index_count / 3),
                l + n * u64::from(m.lod_index_count / 3),
            )
        })
    }

    /// Check every invariant the renderer relies on.
    pub fn check(&self) -> Result<(), String> {
        let nv = self.vertices.len() as u32;
        if self.indices.iter().any(|&i| i >= nv) {
            return Err("an index is out of range".into());
        }
        if self
            .vertices
            .iter()
            .any(|v| !v.pos.iter().all(|x| x.is_finite()) || !v.flow.is_finite())
        {
            return Err("a vertex isn't finite".into());
        }
        let mut next_piece = 0;
        for m in &self.modules {
            let fits =
                |first: u32, n: u32, len: usize| u64::from(first) + u64::from(n) <= len as u64;
            if !fits(m.first_index, m.index_count, self.indices.len())
                || !fits(m.lod_first_index, m.lod_index_count, self.indices.len())
                || !fits(m.first_seg, m.seg_count, self.segs.len())
                || m.index_count % 3 != 0
                || m.lod_index_count % 3 != 0
            {
                return Err(format!("module {}: bad range", m.name));
            }
            if m.first_piece != next_piece {
                return Err(format!("module {}: stones aren't grouped", m.name));
            }
            next_piece += m.piece_count;
            let tris = &self.indices[m.first_index as usize..][..m.index_count as usize];
            if tris.iter().any(|&i| {
                let p = self.vertices[i as usize].pos;
                p.iter().map(|x| x * x).sum::<f32>().sqrt() > m.radius * 1.001 + 1e-3
            }) {
                return Err(format!("module {}: radius too small", m.name));
            }
        }
        if next_piece as usize != self.pieces.len() {
            return Err("stones without a module".into());
        }
        for (i, p) in self.pieces.iter().enumerate() {
            let q: f32 = p.quat.iter().map(|x| x * x).sum();
            if (q - 1.0).abs() > 1e-3
                || p.scale.iter().any(|&s| !(s > 0.0 && s.is_finite()))
                || !p.pos.iter().all(|x| x.is_finite())
                || p.zone as usize >= osc_core::cathedral::NUM_ZONES
                || p.lamps
                    .iter()
                    .any(|&l| l != NO_LAMP && usize::from(l) >= NUM_ALCOVES)
            {
                return Err(format!("stone {i} is malformed"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_shaders() {
        assert_eq!(size_of::<Vertex>(), 28);
        assert_eq!(size_of::<Seg>(), 32);
        assert_eq!(size_of::<Piece>(), 64);
    }
}
