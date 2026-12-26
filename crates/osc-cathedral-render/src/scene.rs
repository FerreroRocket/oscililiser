//! The church on the GPU: meshes, stones, and which of them each view draws.

use crate::flight::{self, Pose};
use crate::frame::View;
use bytemuck::{Pod, Zeroable};
use osc_cathedral::Model;
use osc_cathedral::crumble::Role;
use osc_cathedral::model::{NO_LAMP, Piece, Vertex, material};
use osc_cathedral::plan;
use osc_core::cathedral::{CathedralState, NUM_ALCOVES, World, Zone};
use std::ops::Range;
use wgpu::util::DeviceExt;

/// Which stones a view wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// Everything.
    All,
    /// Everything but the floor.
    AboveFloor,
    /// Only the floor (the rest has turned into its skeleton).
    Floor,
    /// Shadow casters, simplified.
    Casters,
    /// Only what moved since the last frame (see [`Scene::remember`]).
    Moving,
}

/// One instanced draw.
#[derive(Debug, Clone)]
struct Draw {
    module: usize,
    lod: bool,
    instances: Range<u32>,
}

/// One view's draws.
#[derive(Debug, Clone, Default)]
pub struct DrawList {
    draws: Vec<Draw>,
    /// The same stones for depth alone: whole ones, and crumbled ones, which need the test for holes.
    depth: [Vec<Draw>; 2],
}

/// Index ranges: opaque first, then glass.
#[derive(Debug, Clone, Default)]
struct Mesh {
    solid: Range<u32>,
    glass: Range<u32>,
}

struct Part {
    full: Mesh,
    lod: Mesh,
    segs: Range<u32>,
    pieces: Range<u32>,
    casts: bool,
}

/// Mirrors `struct Scene` in geometry.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default)]
struct SceneUniform {
    /// Walker's eye; w = the mirror texture is live.
    eye: [f32; 4],
    /// rgb = light of the open world on the stone, w = how open the building is.
    world_light: [f32; 4],
    /// x = pulses in use, y = quality detail, z = 1: stone breaks along its joints, w unused.
    counts: [u32; 4],
    /// Indices of the pulses in use.
    pulses: [[u32; 4]; 6],
    /// By alcove: 1 = its walls still stand (its glow hangs in the air), 0 = open space.
    niche: [[f32; 4]; NUM_ALCOVES / 4],
}

/// Buffers, poses and draw lists.
pub struct Scene {
    parts: Vec<Part>,
    pieces: Vec<Piece>,
    radius: Vec<f32>,
    role: Vec<Role>,
    /// Where every stone is now.
    pub poses: Vec<Pose>,
    moved: bool,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    instances: wgpu::Buffer,
    pose_buf: wgpu::Buffer,
    last_buf: wgpu::Buffer,
    last: Option<Vec<Pose>>,
    uniform: wgpu::Buffer,
    /// Set as group 1.
    pub group: wgpu::BindGroup,
    /// Its layout.
    pub layout: wgpu::BindGroupLayout,
    list: Vec<u32>,
}

/// Move the triangles of glass to the end of `range`; returns the split mesh.
fn split(indices: &[u32], vertices: &[Vertex], out: &mut Vec<u32>) -> Mesh {
    let start = out.len() as u32;
    let glass = |t: &&[u32]| vertices[t[0] as usize].material == material::GLASS;
    for t in indices.chunks_exact(3).filter(|t| !glass(t)) {
        out.extend(t);
    }
    let mid = out.len() as u32;
    for t in indices.chunks_exact(3).filter(glass) {
        out.extend(t);
    }
    Mesh {
        solid: start..mid,
        glass: mid..out.len() as u32,
    }
}

/// A lamp's light ends this far off its axis: metres, and metres per metre ahead (`lamp_light` in stone.wgsl).
const LAMP_CONE: (f32, f32) = (5.5, 0.8);

/// Add the lamps whose light falls out of their alcove's mouth onto this stone, so that no stone in the
/// beam stays dark. Nearest first.
fn spill(p: &mut Piece, radius: f32, alcoves: &[plan::Alcove]) {
    let mut near: Vec<(f32, u8)> = Vec::new();
    for a in alcoves {
        let v: [f32; 3] = std::array::from_fn(|k| p.pos[k] - a.lamp[k]);
        let d = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        let ahead: f32 = (0..3).map(|k| v[k] * a.facing[k]).sum();
        let aside = (d * d - ahead * ahead).max(0.0).sqrt();
        let lit = ahead + radius > 1.1
            && d - radius < a.radius
            && aside < LAMP_CONE.0 + ahead.max(0.0) * LAMP_CONE.1 + radius;
        if p.lamps.contains(&(a.index as u8)) || lit {
            near.push((d, a.index as u8));
        }
    }
    near.sort_by(|x, y| x.0.total_cmp(&y.0));
    p.lamps = std::array::from_fn(|i| near.get(i).map_or(NO_LAMP, |n| n.1));
}

/// Average light a world throws into the opened church.
fn world_light(w: World) -> [f32; 3] {
    match w {
        World::Night => [0.05, 0.08, 0.16],
        World::Nebula => [0.26, 0.14, 0.50],
        World::Koi => [0.42, 0.09, 0.16],
        World::Aurora => [0.40, 0.34, 0.26],
        World::Undercity => [0.10, 0.28, 0.38],
        World::Armada => [0.34, 0.26, 0.36],
    }
}

impl Scene {
    /// Upload the church.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, model: &Model) -> Scene {
        let mut indices = Vec::with_capacity(model.indices.len() * 2);
        let mut parts = Vec::new();
        let mut radius = vec![0.0f32; model.pieces.len()];
        let mut role = vec![Role::Loose; model.pieces.len()];
        for m in &model.modules {
            let cut = |first: u32, n: u32| &model.indices[first as usize..(first + n) as usize];
            let full = split(
                cut(m.first_index, m.index_count),
                &model.vertices,
                &mut indices,
            );
            let lod = if m.lod_first_index == m.first_index && m.lod_index_count == m.index_count {
                full.clone()
            } else {
                split(
                    cut(m.lod_first_index, m.lod_index_count),
                    &model.vertices,
                    &mut indices,
                )
            };
            let pieces = m.first_piece..m.first_piece + m.piece_count;
            for i in pieces.clone() {
                let s = model.pieces[i as usize].scale;
                role[i as usize] = m.role;
                radius[i as usize] = m.radius * s[0].max(s[1]).max(s[2]);
            }
            parts.push(Part {
                full,
                lod,
                segs: m.first_seg..m.first_seg + m.seg_count,
                pieces,
                casts: m.casts_shadow,
            });
        }
        let alcoves = plan::alcoves();
        let mut pieces = model.pieces.clone();
        for (p, r) in pieces.iter_mut().zip(&radius) {
            spill(p, *r, &alcoves);
        }
        let poses: Vec<Pose> = model.pieces.iter().map(Pose::home).collect();
        let init = |label, bytes: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: if bytes.is_empty() { &[0u8; 64] } else { bytes },
                usage: usage | wgpu::BufferUsages::COPY_DST,
            })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        let vertices = init(
            "church vertices",
            bytemuck::cast_slice(&model.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let index_buf = init(
            "church indices",
            bytemuck::cast_slice(&indices),
            wgpu::BufferUsages::INDEX,
        );
        let piece_buf = init("stones", bytemuck::cast_slice(&pieces), storage);
        let pose_buf = init("poses", bytemuck::cast_slice(&poses), storage);
        let last_buf = init("last poses", bytemuck::cast_slice(&poses), storage);
        let seg_buf = init("neon segments", bytemuck::cast_slice(&model.segs), storage);
        let uniform = init(
            "scene uniform",
            bytemuck::bytes_of(&SceneUniform::default()),
            wgpu::BufferUsages::UNIFORM,
        );
        // Main, lines, ghost, mirror, what moves and two shadow views, each perhaps with a copy sorted for depth.
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("visible stones"),
            size: (model.pieces.len().max(1) * 4 * 14) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (grain, cells) = crate::noise::textures(device, queue);
        let repeat = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let read = || buffer(wgpu::BufferBindingType::Storage { read_only: true });
        let volume = || wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("church"),
            entries: &[
                entry(0, both, read()),
                entry(1, both, read()),
                entry(2, both, read()),
                entry(3, both, buffer(wgpu::BufferBindingType::Uniform)),
                entry(4, both, volume()),
                entry(5, both, volume()),
                entry(
                    6,
                    both,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("church"),
            layout: &layout,
            entries: &[
                bind(0, piece_buf.as_entire_binding()),
                bind(1, pose_buf.as_entire_binding()),
                bind(2, seg_buf.as_entire_binding()),
                bind(3, uniform.as_entire_binding()),
                bind(4, wgpu::BindingResource::TextureView(&grain)),
                bind(5, wgpu::BindingResource::TextureView(&cells)),
                bind(6, wgpu::BindingResource::Sampler(&repeat)),
            ],
        });
        Scene {
            parts,
            pieces,
            radius,
            role,
            poses,
            moved: false,
            vertices,
            indices: index_buf,
            instances,
            pose_buf,
            last_buf,
            last: None,
            uniform,
            group,
            layout,
            list: Vec::new(),
        }
    }

    /// The poses of the last frame, for its motion.
    pub fn last_poses(&self) -> &wgpu::Buffer {
        &self.last_buf
    }

    /// Before [`Scene::update`], when the motion matters: keep the poses.
    pub fn remember(&mut self, queue: &wgpu::Queue) {
        let old = self.last.replace(self.poses.clone());
        if old.as_ref() != self.last.as_ref() {
            queue.write_buffer(&self.last_buf, 0, bytemuck::cast_slice(&self.poses));
        }
    }

    /// Move every stone to where the state puts it, and upload the per-frame scene data.
    pub fn update(&mut self, queue: &wgpu::Queue, s: &CathedralState, detail: u32, mirror: bool) {
        let broken = flight::broken(&s.broken) || s.floor.dance > 0.0;
        if broken || self.moved {
            for (i, (pose, p)) in self.poses.iter_mut().zip(&self.pieces).enumerate() {
                *pose = if broken {
                    {
                        let at = i;
                        flight::pose(
                            p,
                            i as u32,
                            self.radius[at],
                            self.role[at],
                            &s.broken,
                            &s.floor,
                            s.camera.pos,
                        )
                    }
                } else {
                    Pose::home(p)
                };
            }
            queue.write_buffer(&self.pose_buf, 0, bytemuck::cast_slice(&self.poses));
        }
        self.moved = broken;

        let w = &s.world;
        let (a, b) = (world_light(w.kind), world_light(w.next));
        let open = w.reveal.clamp(0.0, 1.0);
        let k = w.level * (0.12 + 0.88 * open);
        let mut u = SceneUniform {
            eye: [
                s.camera.pos[0],
                s.camera.pos[1],
                s.camera.pos[2],
                f32::from(u8::from(mirror)),
            ],
            world_light: std::array::from_fn(|i| {
                if i < 3 {
                    (a[i] + (b[i] - a[i]) * w.mix) * k
                } else {
                    open
                }
            }),
            counts: [0, detail, u32::from(s.broken.heavy), 0],
            ..Default::default()
        };
        for (i, a) in plan::alcoves().iter().enumerate() {
            let z = &s.broken.zones[a.zone as usize];
            let gone = (z.out * 2.5)
                .max(z.fall * 2.0)
                .max(z.gather)
                .max(s.skeleton * 0.7);
            u.niche[i / 4][i % 4] = 1.0 - gone.clamp(0.0, 0.94);
        }
        for (i, p) in s.pulses.iter().enumerate() {
            if p.level > 0.002 && p.head > -30.0 && p.head < 140.0 {
                let n = u.counts[0] as usize;
                u.pulses[n / 4][n % 4] = i as u32;
                u.counts[0] += 1;
            }
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
    }

    /// Start this frame's draw lists.
    pub fn begin_lists(&mut self) {
        self.list.clear();
    }

    /// The stones `view` sees. Farther than `lod_dist` metres they are simplified.
    pub fn collect(&mut self, view: &View, pick: Pick, lod_dist: f32) -> DrawList {
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let slope = [view.tan[0] * (1.0 + view.shift.abs()), view.tan[1]];
        let slope = slope.map(|t| (1.0 + t * t).sqrt());
        let tiny = match pick {
            Pick::Casters => 0.012,
            Pick::AboveFloor => 0.016,
            Pick::All | Pick::Floor | Pick::Moving => 0.0,
        };
        let mut out = DrawList::default();
        let mut far = Vec::new();
        for (module, part) in self.parts.iter().enumerate() {
            if pick == Pick::Casters && !part.casts {
                continue;
            }
            far.clear();
            let first = self.list.len() as u32;
            for i in part.pieces.clone() {
                let at = i as usize;
                let floor = self.pieces[at].zone == Zone::Floor as u32;
                let wanted = match pick {
                    Pick::All | Pick::Casters => true,
                    Pick::AboveFloor => !floor,
                    Pick::Floor => floor,
                    Pick::Moving => {
                        let last = self.last.as_ref();
                        last.is_some_and(|l| l[at] != self.poses[at])
                    }
                };
                let pose = &self.poses[at];
                if !wanted || pose.shrink < 1e-3 {
                    continue;
                }
                let r = self.radius[at] * pose.shrink;
                let v: [f32; 3] = std::array::from_fn(|k| pose.pos[k] - view.eye[k]);
                let ahead = dot(v, view.fwd);
                if ahead < -r
                    || (dot(v, view.right) + ahead * view.shift * view.tan[0]).abs()
                        > ahead * view.tan[0] + r * slope[0]
                    || dot(v, view.up).abs() > ahead * view.tan[1] + r * slope[1]
                {
                    continue;
                }
                let from_head: [f32; 3] = std::array::from_fn(|k| pose.pos[k] - view.head[k]);
                let far_off = dot(from_head, from_head).sqrt();
                // Specks far away cost a draw and show nothing in a reflection or a shadow.
                if tiny > 0.0 && !floor && far_off * tiny > r {
                    continue;
                }
                if pick == Pick::Casters || far_off - r > lod_dist * (r * 0.5).clamp(0.35, 1.0) {
                    far.push(i);
                } else {
                    self.list.push(i);
                }
            }
            let mid = self.list.len() as u32;
            self.list.append(&mut far);
            let end = self.list.len() as u32;
            for (lod, instances) in [(false, first..mid), (true, mid..end)] {
                if instances.is_empty() {
                    continue;
                }
                let draw = |instances| Draw {
                    module,
                    lod,
                    instances,
                };
                // Where stones touch, the last one drawn shows: the picture keeps their order, so the
                // sorted ones are a copy.
                let stones = instances.start as usize..instances.end as usize;
                let worn = |i: &u32| self.poses[*i as usize].worn > 0.0;
                let holes = self.list[stones.clone()].iter().filter(|i| worn(i)).count();
                if holes == 0 {
                    out.depth[0].push(draw(instances.clone()));
                } else if holes == stones.len() {
                    out.depth[1].push(draw(instances.clone()));
                } else {
                    let start = self.list.len();
                    self.list.extend_from_within(stones);
                    self.list[start..].sort_by_key(worn);
                    let end = self.list.len();
                    let split = (end - holes) as u32;
                    out.depth[0].push(draw(start as u32..split));
                    out.depth[1].push(draw(split..end as u32));
                }
                out.draws.push(draw(instances));
            }
        }
        out
    }

    /// Upload the lists.
    pub fn end_lists(&self, queue: &wgpu::Queue) {
        if !self.list.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.list));
        }
    }

    /// Bind the meshes (slots 0 and 1).
    pub fn bind_meshes(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
    }

    /// Draw a list's stone, or its glass.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, list: &DrawList, glass: bool) {
        self.draw_all(pass, &list.draws, glass);
    }

    /// Draw a list's depth: whole stones with the `whole` pipeline, crumbled ones with `holes`.
    pub fn draw_depth(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        list: &DrawList,
        whole: &wgpu::RenderPipeline,
        holes: &wgpu::RenderPipeline,
    ) {
        for (pipeline, draws) in [whole, holes].into_iter().zip(&list.depth) {
            pass.set_pipeline(pipeline);
            self.draw_all(pass, draws, false);
        }
    }

    fn draw_all(&self, pass: &mut wgpu::RenderPass<'_>, draws: &[Draw], glass: bool) {
        for d in draws {
            let part = &self.parts[d.module];
            let mesh = if d.lod { &part.lod } else { &part.full };
            let range = if glass { &mesh.glass } else { &mesh.solid };
            if !range.is_empty() {
                pass.draw_indexed(range.clone(), 0, d.instances.clone());
            }
        }
    }

    /// Draw a list's neon lines (slot 0 = the visible stones).
    pub fn draw_lines(&self, pass: &mut wgpu::RenderPass<'_>, list: &DrawList) {
        pass.set_vertex_buffer(0, self.instances.slice(..));
        for d in &list.draws {
            let s = &self.parts[d.module].segs;
            if !s.is_empty() {
                pass.draw(s.start * 6..s.end * 6, d.instances.clone());
            }
        }
    }

    /// (draw calls, triangles, stones) of a list.
    pub fn count(&self, list: &DrawList) -> (u32, u64, u32) {
        list.draws.iter().fold((0, 0, 0), |(n, t, s), d| {
            let part = &self.parts[d.module];
            let m = if d.lod { &part.lod } else { &part.full };
            let tris = u64::from((m.glass.end - m.solid.start) / 3);
            let k = d.instances.len() as u32;
            (n + 1, t + tris * u64::from(k), s + k)
        })
    }

    /// Vertex buffer layouts of [`Scene::bind_meshes`].
    pub const BUFFERS: [Option<wgpu::VertexBufferLayout<'static>>; 2] = [
        Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3, 1 => Snorm8x4, 2 => Float32, 3 => Unorm8x4, 4 => Uint32],
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: 4,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![5 => Uint32],
        }),
    ];
    /// Vertex buffer layout of [`Scene::draw_lines`].
    pub const LINE_BUFFERS: [Option<wgpu::VertexBufferLayout<'static>>; 1] =
        [Some(wgpu::VertexBufferLayout {
            array_stride: 4,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![5 => Uint32],
        })];
}
