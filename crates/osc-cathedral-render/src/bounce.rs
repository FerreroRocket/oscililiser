//! Bounced light of the new look: voxels lit on the GPU, seen by a grid of probes (gi.wgsl).

use crate::frame::{FrameBind, HDR, shader};
use crate::scene::Scene;
use crate::timer::Timer;
use crate::voxel::{DIM, PROBES, Voxels};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

/// How fast the probes forget. Seconds.
const MEMORY: f32 = 0.22;

/// Mirrors `struct Gi`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    counts: [u32; 4],
    tune: [f32; 4],
}

/// Buffers, textures and pipelines.
pub struct Bounce {
    uniform: wgpu::Buffer,
    surfels: wgpu::Buffer,
    count: u32,
    lit: wgpu::TextureView,
    /// Two generations of probes: r, g, b.
    sh: [[wgpu::TextureView; 3]; 2],
    sampler: wgpu::Sampler,
    light_layout: wgpu::BindGroupLayout,
    light: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
    gather_groups: [wgpu::BindGroup; 2],
    /// By generation read; rebuilt with the shadow maps.
    light_groups: Option<[wgpu::BindGroup; 2]>,
    frame: u32,
    last: Option<f32>,
}

fn volume(device: &wgpu::Device, label: &str, size: [u32; 3]) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: size[2],
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: HDR,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// A sampled volume in a layout.
pub fn volume_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        },
        count: None,
    }
}

impl Bounce {
    /// Upload the voxels and compile.
    pub fn new(
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        scene: &Scene,
        voxels: &Voxels,
    ) -> Bounce {
        let init = |label, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: if contents.is_empty() {
                    &[0; 128]
                } else {
                    contents
                },
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let surfels = init("surfels", bytemuck::cast_slice(&voxels.surfels));
        let probes = init("probes", bytemuck::cast_slice(&voxels.probes));
        let filled = init("filled voxels", bytemuck::cast_slice(&voxels.filled()));
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bounce"),
            size: size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lit = volume(device, "lit voxels", DIM);
        let sh: [[_; 3]; 2] =
            std::array::from_fn(|_| std::array::from_fn(|_| volume(device, "probes", PROBES)));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("probes"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let cs = wgpu::ShaderStages::COMPUTE;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: cs,
            ty,
            count: None,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let uni = || buffer(wgpu::BufferBindingType::Uniform);
        let read = || buffer(wgpu::BufferBindingType::Storage { read_only: true });
        let write = || wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: HDR,
            view_dimension: wgpu::TextureViewDimension::D3,
        };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let light_layout = layout(
            "light voxels",
            &[
                entry(0, uni()),
                entry(1, read()),
                entry(
                    3,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                ),
                entry(
                    4,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                ),
                entry(5, write()),
                volume_entry(6, cs),
                volume_entry(7, cs),
                volume_entry(8, cs),
                entry(
                    9,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        );
        let gather_layout = layout(
            "gather",
            &[
                entry(0, uni()),
                entry(2, read()),
                volume_entry(6, cs),
                volume_entry(7, cs),
                volume_entry(8, cs),
                volume_entry(10, cs),
                entry(14, read()),
                entry(11, write()),
                entry(12, write()),
                entry(13, write()),
            ],
        );
        let module = shader(
            device,
            "bounced light",
            &[
                include_str!("../shaders/geometry.wgsl"),
                include_str!("../shaders/gi_common.wgsl"),
                include_str!("../shaders/gi.wgsl"),
            ],
        );
        let pipe = |entry, own: &wgpu::BindGroupLayout| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(entry),
                bind_group_layouts: &[Some(frame), Some(&scene.layout), Some(own)],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let view = |binding, v| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(v),
        };
        let gather_groups = std::array::from_fn(|i| {
            let (old, new) = (&sh[i], &sh[1 - i]);
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("gather"),
                layout: &gather_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: probes.as_entire_binding(),
                    },
                    view(6, &old[0]),
                    view(7, &old[1]),
                    view(8, &old[2]),
                    view(10, &lit),
                    wgpu::BindGroupEntry {
                        binding: 14,
                        resource: filled.as_entire_binding(),
                    },
                    view(11, &new[0]),
                    view(12, &new[1]),
                    view(13, &new[2]),
                ],
            })
        });
        Bounce {
            light: pipe("light", &light_layout),
            gather: pipe("gather", &gather_layout),
            count: voxels.surfels.len() as u32,
            uniform,
            surfels,
            lit,
            sh,
            sampler,
            light_layout,
            gather_groups,
            light_groups: None,
            frame: 0,
            last: None,
        }
    }

    /// The shadow maps are new.
    pub fn rebind(
        &mut self,
        device: &wgpu::Device,
        shadow: &wgpu::TextureView,
        compare: &wgpu::Sampler,
    ) {
        let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        self.light_groups = Some(std::array::from_fn(|i| {
            let old = &self.sh[i];
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("light voxels"),
                layout: &self.light_layout,
                entries: &[
                    bind(0, self.uniform.as_entire_binding()),
                    bind(1, self.surfels.as_entire_binding()),
                    bind(3, wgpu::BindingResource::TextureView(shadow)),
                    bind(4, wgpu::BindingResource::Sampler(compare)),
                    bind(5, wgpu::BindingResource::TextureView(&self.lit)),
                    bind(6, wgpu::BindingResource::TextureView(&old[0])),
                    bind(7, wgpu::BindingResource::TextureView(&old[1])),
                    bind(8, wgpu::BindingResource::TextureView(&old[2])),
                    bind(9, wgpu::BindingResource::Sampler(&self.sampler)),
                ],
            })
        }));
    }

    /// The probes a frame draws with, by [`Bounce::encode`]'s result: r, g, b.
    pub fn probes(&self, generation: usize) -> &[wgpu::TextureView; 3] {
        &self.sh[generation]
    }

    /// Interpolates between probes.
    pub fn sampler(&self) -> &wgpu::Sampler {
        &self.sampler
    }

    #[allow(clippy::too_many_arguments)]
    /// One more look around. Returns the generation of probes to draw with.
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &FrameBind,
        scene: &wgpu::BindGroup,
        time: f32,
        rays: u32,
        timer: &mut Option<Timer>,
    ) -> usize {
        let old = (self.frame % 2) as usize;
        let Some(groups) = &self.light_groups else {
            return old;
        };
        let dt = self.last.map_or(0.0, |t| (time - t).clamp(0.0, 0.1));
        self.last = Some(time);
        // From the dark it learns fast: a plain average of the first frames.
        let k = (1.0 - (-dt / MEMORY).exp()).max(1.0 / (self.frame as f32 + 1.0));
        let u = Uniform {
            counts: [self.count, rays, self.frame, 0],
            tune: [k, 0.0, 0.0, 0.0],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bounce"),
            timestamp_writes: timer.as_mut().and_then(|t| t.compute("bounce")),
        });
        pass.set_bind_group(0, &frame.group, &[]);
        pass.set_bind_group(1, scene, &[]);
        pass.set_bind_group(2, &groups[old], &[]);
        pass.set_pipeline(&self.light);
        pass.dispatch_workgroups(64, self.count.div_ceil(64 * 64), 1);
        pass.set_bind_group(2, &self.gather_groups[old], &[]);
        pass.set_pipeline(&self.gather);
        let g = PROBES.map(|n| n.div_ceil(4));
        pass.dispatch_workgroups(g[0], g[1], g[2]);
        self.frame = self.frame.wrapping_add(1).max(2);
        1 - old
    }
}
