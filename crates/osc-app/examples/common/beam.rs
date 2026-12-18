//! Minimal beam renderer for the spikes: segments -> HDR (Rgba16Float, additive) with phosphor
//! decay -> tonemap into whatever target the caller gives (opaque or premultiplied alpha).

use bytemuck::{Pod, Zeroable};

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// One beam segment in "segment space" (px). Every segment should represent the same slice of
/// time; the shader then makes brightness proportional to 1/speed like a real scope beam.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Segment {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub energy: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Globals {
    viewport: [f32; 2],
    origin: [f32; 2],
    color: [f32; 4],
    core_sigma: f32,
    halo_sigma: f32,
    halo_gain: f32,
    decay: f32,
    premul: f32,
    encode_srgb: f32,
    exposure: f32,
    _pad: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct BeamParams {
    /// Linear RGB.
    pub color: [f32; 3],
    pub core_sigma: f32,
    pub halo_sigma: f32,
    pub halo_gain: f32,
    /// Fraction of last frame's light kept each frame (0 = no persistence).
    pub decay: f32,
    pub exposure: f32,
}

impl Default for BeamParams {
    fn default() -> Self {
        Self {
            // P31-ish phosphor green.
            color: [0.25, 1.0, 0.35],
            core_sigma: 1.1,
            halo_sigma: 9.0,
            halo_gain: 0.35,
            decay: 0.82,
            exposure: 1.0,
        }
    }
}

pub struct BeamRenderer {
    globals: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    hdr_bgl: wgpu::BindGroupLayout,
    hdr: Option<(wgpu::TextureView, wgpu::BindGroup, [u32; 2])>,
    needs_clear: bool,
    segments: wgpu::Buffer,
    segment_capacity: usize,
    beam: wgpu::RenderPipeline,
    decay: wgpu::RenderPipeline,
    tonemap: wgpu::RenderPipeline,
    premultiplied: bool,
    encode_srgb: bool,
    pub params: BeamParams,
}

impl BeamRenderer {
    /// `premultiplied`: write premultiplied alpha (for a transparent composition swapchain)
    /// instead of opaque black.
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        premultiplied: bool,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("beam.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("beam.wgsl").into()),
        });

        let globals_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let hdr_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hdr"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });

        let layout_g = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("globals only"),
            bind_group_layouts: &[Some(&globals_bgl)],
            immediate_size: 0,
        });
        let layout_gh = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("globals + hdr"),
            bind_group_layouts: &[Some(&globals_bgl), Some(&hdr_bgl)],
            immediate_size: 0,
        });

        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let fade = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };

        let pipeline = |label: &str,
                        layout: &wgpu::PipelineLayout,
                        vs: &str,
                        fs: &str,
                        buffers: &[Option<wgpu::VertexBufferLayout>],
                        format: wgpu::TextureFormat,
                        blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };

        let seg_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Segment>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32],
        };
        let beam = pipeline(
            "beam",
            &layout_g,
            "vs_beam",
            "fs_beam",
            &[Some(seg_layout)],
            HDR_FORMAT,
            Some(additive),
        );
        let decay = pipeline(
            "decay",
            &layout_g,
            "vs_full",
            "fs_decay",
            &[],
            HDR_FORMAT,
            Some(wgpu::BlendState {
                color: fade,
                alpha: fade,
            }),
        );
        let tonemap = pipeline(
            "tonemap",
            &layout_gh,
            "vs_full",
            "fs_tonemap",
            &[],
            target_format,
            None,
        );

        let segment_capacity = 4096;
        let segments = Self::segment_buffer(device, segment_capacity);
        Self {
            globals,
            globals_bg,
            hdr_bgl,
            hdr: None,
            needs_clear: true,
            segments,
            segment_capacity,
            beam,
            decay,
            tonemap,
            premultiplied,
            encode_srgb: !target_format.is_srgb(),
            params: BeamParams::default(),
        }
    }

    fn segment_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("segments"),
            size: (capacity * std::mem::size_of::<Segment>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Size the HDR accumulation buffer to the output target.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let size = [width.max(1), height.max(1)];
        if self.hdr.as_ref().is_some_and(|(_, _, s)| *s == size) {
            return;
        }
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hdr accumulation"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hdr"),
            layout: &self.hdr_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        self.hdr = Some((view, bg, size));
        self.needs_clear = true;
    }

    /// Decay last frame's light, add `segments`, tonemap into `target`.
    /// `origin` is where the target's top-left pixel sits in segment space.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        origin: [f32; 2],
        segments: &[Segment],
    ) {
        let (hdr_view, hdr_bg, size) = self.hdr.as_ref().expect("call resize() first");
        let p = self.params;
        let globals = Globals {
            viewport: [size[0] as f32, size[1] as f32],
            origin,
            color: [p.color[0], p.color[1], p.color[2], 1.0],
            core_sigma: p.core_sigma,
            halo_sigma: p.halo_sigma,
            halo_gain: p.halo_gain,
            decay: p.decay,
            premul: if self.premultiplied { 1.0 } else { 0.0 },
            encode_srgb: if self.encode_srgb { 1.0 } else { 0.0 },
            exposure: p.exposure,
            _pad: 0.0,
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        if segments.len() > self.segment_capacity {
            self.segment_capacity = segments.len().next_power_of_two();
            self.segments = Self::segment_buffer(device, self.segment_capacity);
        }
        queue.write_buffer(&self.segments, 0, bytemuck::cast_slice(segments));

        {
            let load = if std::mem::take(&mut self.needs_clear) {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            } else {
                wgpu::LoadOp::Load
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("accumulate"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.set_pipeline(&self.decay);
            pass.draw(0..3, 0..1);
            if !segments.is_empty() {
                pass.set_pipeline(&self.beam);
                pass.set_vertex_buffer(0, self.segments.slice(..));
                pass.draw(0..6, 0..segments.len() as u32);
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("tonemap"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.set_bind_group(1, hdr_bg, &[]);
            pass.set_pipeline(&self.tonemap);
            pass.draw(0..3, 0..1);
        }
    }
}

/// Turns a polyline sampled at equal time steps into segments carrying equal energy.
pub fn polyline(points: &[[f32; 2]], energy: f32, out: &mut Vec<Segment>) {
    out.extend(points.windows(2).map(|w| Segment {
        a: w[0],
        b: w[1],
        energy,
    }));
}
