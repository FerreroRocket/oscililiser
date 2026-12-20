//! The wgpu renderer: two-component HDR phosphor accumulation, beam pass, mip-chain bloom,
//! CRT post and tonemap.
//!
//! Per frame:
//! 1. **accumulate** (both Rgba16Float phosphor targets via MRT): decay by `exp(−dt/τ)`, then add the beam segments.
//! 2. **bloom**: downsample (fast + slow) through `bloom_levels` half-size levels, then tent-upsample back up, additively.
//! 3. **crt**: curvature, chromatic aberration, bloom/halation/haze, scanlines, mask, vignette, grain, strobe, tonemap.

use crate::elements::Elements;
use crate::shaders::ShaderSource;
use crate::trace::{self, Segment, View};
use bytemuck::{Pod, Zeroable};
use osc_core::config::RenderConfig;
use osc_core::{ElementSlot, SceneParams, Waveform};

/// Format of the phosphor accumulators and bloom chain.
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Mirror of `Frame` in common.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FrameUniform {
    beam_color: [f32; 4],
    flash_tint: [f32; 4],
    background: [f32; 4],
    strobe: [f32; 4],
    size: [f32; 2],
    inv_size: [f32; 2],
    time: f32,
    dt: f32,
    decay_fast: f32,
    decay_slow: f32,
    slow_mix: f32,
    beam_sigma: f32,
    min_seg: f32,
    exposure: f32,
    bloom: f32,
    bloom_radius: f32,
    curvature: f32,
    scanlines: f32,
    mask: f32,
    halation: f32,
    vignette: f32,
    grain: f32,
    chroma: f32,
    haze: f32,
    encode_srgb: f32,
    strobe_level: f32,
    edge_overlay: f32,
    _pad: [f32; 3],
}

/// Exponential decay factor for one frame. τ ≤ 0 means "no persistence".
pub fn decay_factor(dt: f32, tau: f32) -> f32 {
    if tau <= 0.0 {
        0.0
    } else {
        (-dt.max(0.0) / tau).exp()
    }
}

fn rgb4(c: [f32; 3], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

impl FrameUniform {
    fn new(
        scene: &SceneParams,
        size: [u32; 2],
        encode_srgb: bool,
        edge_overlay: bool,
    ) -> FrameUniform {
        let (w, h) = (size[0] as f32, size[1] as f32);
        let res = h / 1080.0;
        let p = &scene.post;
        let bb = &scene.bass_body;
        let sc = &scene.scene_colors;
        FrameUniform {
            beam_color: rgb4(sc.get(ElementSlot::Scope), 1.0),
            flash_tint: rgb4(sc.get(ElementSlot::FlashTint), 1.0),
            background: rgb4(sc.get(ElementSlot::Background), 1.0),
            // Colour from the Strobe slot; the level comes only from the FlashLimiter (strobe.level).
            strobe: rgb4(
                sc.get(ElementSlot::Strobe),
                if scene.strobe.edge_only { 1.0 } else { 0.0 },
            ),
            size: [w, h],
            inv_size: [1.0 / w, 1.0 / h],
            time: scene.time as f32,
            dt: scene.dt,
            decay_fast: decay_factor(scene.dt, scene.phosphor.tau_fast),
            decay_slow: decay_factor(scene.dt, scene.phosphor.tau_slow),
            slow_mix: scene.phosphor.slow_mix.clamp(0.0, 1.0),
            beam_sigma: (scene.beam.width_px * res).max(0.3),
            min_seg: (scene.beam.min_seg_len * h).max(0.05),
            exposure: p.exposure * scene.master.max(0.0),
            bloom: p.bloom,
            bloom_radius: p.bloom_radius,
            // A flat overlay on the desktop: no glass curvature.
            curvature: if edge_overlay {
                0.0
            } else {
                p.curvature + bb.bulge
            },
            scanlines: p.scanlines.clamp(0.0, 1.0),
            mask: p.mask.clamp(0.0, 1.0),
            halation: p.halation,
            vignette: if edge_overlay { 0.0 } else { p.vignette },
            grain: p.grain,
            chroma: (p.chroma_aberration + bb.chroma_kick) * res,
            haze: p.haze,
            encode_srgb: if encode_srgb { 1.0 } else { 0.0 },
            strobe_level: scene.strobe.level.clamp(0.0, 1.0),
            edge_overlay: if edge_overlay { 1.0 } else { 0.0 },
            _pad: [0.0; 3],
        }
    }
}

/// Size-dependent GPU resources.
struct Targets {
    size: [u32; 2],
    fast: wgpu::TextureView,
    slow: wgpu::TextureView,
    /// Bloom levels 1..=n: level i is 1/2^i of the target size.
    bloom: Vec<wgpu::TextureView>,
    /// Bind group for the first downsample: (fast, slow).
    down_first: wgpu::BindGroup,
    /// `down[i]` reads bloom level i (0-based) to write level i+1.
    down: Vec<wgpu::BindGroup>,
    /// `up[i]` reads bloom level i+1 to add into level i.
    up: Vec<wgpu::BindGroup>,
    crt: wgpu::BindGroup,
    needs_clear: bool,
}

struct Pipelines {
    decay: wgpu::RenderPipeline,
    beam: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    crt: wgpu::RenderPipeline,
}

/// The renderer. Create once per device; call [`Renderer::resize`] before rendering.
pub struct Renderer {
    target_format: wgpu::TextureFormat,
    encode_srgb: bool,
    bloom_levels: u32,
    shaders: ShaderSource,
    frame: wgpu::Buffer,
    frame_bg: wgpu::BindGroup,
    frame_bgl: wgpu::BindGroupLayout,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    black: wgpu::TextureView,
    pipelines: Pipelines,
    targets: Option<Targets>,
    segments: Vec<Segment>,
    segment_buf: wgpu::Buffer,
    segment_capacity: usize,
    elements: Elements,
    scope_points: Vec<[f32; 2]>,
    edge_overlay: bool,
}

const ADDITIVE: wgpu::BlendState = wgpu::BlendState {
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

const FADE: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
};

fn hdr_texture(device: &wgpu::Device, label: &str, w: u32, h: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w.max(1),
                height: h.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn segment_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("beam segments"),
        size: (capacity * std::mem::size_of::<Segment>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Renderer {
    /// `target_format` is the format of the views passed to [`Renderer::render`]. Non-sRGB formats get
    /// sRGB encoding in the shader. Fails only if the shaders don't compile.
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        config: &RenderConfig,
    ) -> Result<Renderer, String> {
        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame"),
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
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("textures"),
            entries: &[
                tex_entry(0),
                tex_entry(1),
                tex_entry(2),
                tex_entry(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame uniform"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout: &frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame.as_entire_binding(),
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shaders = ShaderSource::new(config.hot_reload_shaders);
        let pipelines = build_pipelines(device, &shaders, &frame_bgl, &tex_bgl, target_format)?;
        let segment_capacity = 8192;
        Ok(Renderer {
            target_format,
            encode_srgb: !target_format.is_srgb(),
            bloom_levels: config.bloom_levels.clamp(1, 8),
            shaders,
            frame,
            frame_bg,
            frame_bgl,
            tex_bgl,
            sampler,
            black: hdr_texture(device, "black", 1, 1),
            pipelines,
            targets: None,
            segments: Vec::with_capacity(segment_capacity),
            segment_buf: segment_buffer(device, segment_capacity),
            segment_capacity,
            elements: Elements::default(),
            scope_points: Vec::new(),
            edge_overlay: false,
        })
    }

    /// True if shaders are being read from disk and hot-reloaded.
    pub fn hot_reload(&self) -> bool {
        self.shaders.is_hot()
    }

    /// Recompile the shaders if their files changed. Returns `None` if nothing changed,
    /// `Some(Err)` with the compiler message if the new code is broken (the old pipelines stay).
    pub fn reload_shaders_if_changed(
        &mut self,
        device: &wgpu::Device,
    ) -> Option<Result<(), String>> {
        if !self.shaders.changed() {
            return None;
        }
        Some(
            build_pipelines(
                device,
                &self.shaders,
                &self.frame_bgl,
                &self.tex_bgl,
                self.target_format,
            )
            .map(|p| self.pipelines = p),
        )
    }

    /// Clear the phosphor (e.g. after a seek).
    /// Edge mode on a transparent overlay window: only a frame band around the screen is drawn, with
    /// premultiplied alpha (configure the surface with `CompositeAlphaMode::PreMultiplied`); no curvature
    /// or vignette. Pair with `Controls::edge_mode` in the Director.
    pub fn set_edge_overlay(&mut self, on: bool) {
        self.edge_overlay = on;
    }

    pub fn clear(&mut self) {
        if let Some(t) = &mut self.targets {
            t.needs_clear = true;
        }
        self.elements.reset();
    }

    /// (Re)create the accumulators and bloom chain for a target of `width` × `height`.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let size = [width.max(1), height.max(1)];
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let fast = hdr_texture(device, "phosphor fast", size[0], size[1]);
        let slow = hdr_texture(device, "phosphor slow", size[0], size[1]);
        // Stop before levels get smaller than a few pixels.
        let max_levels = (size[0].min(size[1]) as f32).log2().floor() as u32 - 2;
        let levels = self.bloom_levels.min(max_levels.max(1));
        let bloom: Vec<wgpu::TextureView> = (1..=levels)
            .map(|i| hdr_texture(device, "bloom", size[0] >> i, size[1] >> i))
            .collect();
        let group = |views: [&wgpu::TextureView; 4]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("textures"),
                layout: &self.tex_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(views[0]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(views[1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(views[2]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(views[3]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };
        let black = &self.black;
        let down_first = group([&fast, &slow, black, black]);
        let down = (0..bloom.len() - 1)
            .map(|i| group([&bloom[i], black, black, black]))
            .collect();
        let up = (0..bloom.len() - 1)
            .map(|i| group([&bloom[i + 1], black, black, black]))
            .collect();
        // Halation/haze read a deep level (≈1/16 size): very wide, soft.
        let halo = &bloom[(bloom.len() - 1).min(3)];
        let crt = group([&fast, &slow, &bloom[0], halo]);
        self.targets = Some(Targets {
            size,
            fast,
            slow,
            bloom,
            down_first,
            down,
            up,
            crt,
            needs_clear: true,
        });
    }

    /// Render one frame of `scene` into `target` (same size as the last `resize`).
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene: &SceneParams,
        wave: &Waveform,
    ) {
        let t = self
            .targets
            .as_mut()
            .expect("call resize() before render()");
        let uniform = FrameUniform::new(scene, t.size, self.encode_srgb, self.edge_overlay);
        queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&uniform));

        let view = View {
            width: t.size[0] as f32,
            height: t.size[1] as f32,
        };
        trace::build_with_scope(
            scene,
            wave,
            view,
            &mut self.segments,
            &mut self.scope_points,
        );
        self.elements.update(scene, &self.scope_points);
        self.elements.build(
            scene,
            &self.scope_points,
            view.width,
            view.height,
            &mut self.segments,
        );
        if self.segments.len() > self.segment_capacity {
            self.segment_capacity = self.segments.len().next_power_of_two();
            self.segment_buf = segment_buffer(device, self.segment_capacity);
        }
        if !self.segments.is_empty() {
            queue.write_buffer(&self.segment_buf, 0, bytemuck::cast_slice(&self.segments));
        }

        let p = &self.pipelines;
        // 1. accumulate: decay, then add the beam.
        {
            let load = if std::mem::take(&mut t.needs_clear) {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            } else {
                wgpu::LoadOp::Load
            };
            let attach = |v| {
                Some(wgpu::RenderPassColorAttachment {
                    view: v,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("accumulate"),
                color_attachments: &[attach(&t.fast), attach(&t.slow)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.frame_bg, &[]);
            pass.set_pipeline(&p.decay);
            pass.draw(0..3, 0..1);
            if !self.segments.is_empty() {
                pass.set_pipeline(&p.beam);
                pass.set_vertex_buffer(0, self.segment_buf.slice(..));
                pass.draw(0..6, 0..self.segments.len() as u32);
            }
        }

        // 2. bloom: down the chain, then back up additively.
        let fullscreen = |encoder: &mut wgpu::CommandEncoder,
                          label: &str,
                          pipeline: &wgpu::RenderPipeline,
                          dst: &wgpu::TextureView,
                          src: &wgpu::BindGroup,
                          load: wgpu::LoadOp<wgpu::Color>| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst,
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
            pass.set_bind_group(0, &self.frame_bg, &[]);
            pass.set_bind_group(1, src, &[]);
            pass.set_pipeline(pipeline);
            pass.draw(0..3, 0..1);
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        fullscreen(
            encoder,
            "bloom down",
            &p.down,
            &t.bloom[0],
            &t.down_first,
            clear,
        );
        for i in 0..t.down.len() {
            fullscreen(
                encoder,
                "bloom down",
                &p.down,
                &t.bloom[i + 1],
                &t.down[i],
                clear,
            );
        }
        for i in (0..t.up.len()).rev() {
            fullscreen(
                encoder,
                "bloom up",
                &p.up,
                &t.bloom[i],
                &t.up[i],
                wgpu::LoadOp::Load,
            );
        }

        // 3. CRT post + tonemap into the target.
        fullscreen(encoder, "crt", &p.crt, target, &t.crt, clear);
    }
}

fn build_pipelines(
    device: &wgpu::Device,
    shaders: &ShaderSource,
    frame_bgl: &wgpu::BindGroupLayout,
    tex_bgl: &wgpu::BindGroupLayout,
    target_format: wgpu::TextureFormat,
) -> Result<Pipelines, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = |name: &str| {
        device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(name),
            source: wgpu::ShaderSource::Wgsl(shaders.load(name).into()),
        })
    };
    let beam_m = module("beam.wgsl");
    let phosphor_m = module("phosphor.wgsl");
    let bloom_m = module("bloom.wgsl");
    let crt_m = module("crt.wgsl");

    let layout_frame = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("frame"),
        bind_group_layouts: &[Some(frame_bgl)],
        immediate_size: 0,
    });
    let layout_tex = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("frame + textures"),
        bind_group_layouts: &[Some(frame_bgl), Some(tex_bgl)],
        immediate_size: 0,
    });
    let hdr_target = |blend| {
        Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        })
    };
    let pipeline = |label: &str,
                    layout: &wgpu::PipelineLayout,
                    module: &wgpu::ShaderModule,
                    vs: &str,
                    fs: &str,
                    buffers: &[Option<wgpu::VertexBufferLayout>],
                    targets: &[Option<wgpu::ColorTargetState>]| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers,
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let seg_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Segment>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
    };
    let pipelines = Pipelines {
        decay: pipeline(
            "phosphor decay",
            &layout_frame,
            &phosphor_m,
            "vs_full",
            "fs_decay",
            &[],
            &[hdr_target(Some(FADE)), hdr_target(Some(FADE))],
        ),
        beam: pipeline(
            "beam",
            &layout_frame,
            &beam_m,
            "vs_beam",
            "fs_beam",
            &[Some(seg_layout)],
            &[hdr_target(Some(ADDITIVE)), hdr_target(Some(ADDITIVE))],
        ),
        down: pipeline(
            "bloom down",
            &layout_tex,
            &bloom_m,
            "vs_full",
            "fs_down",
            &[],
            &[hdr_target(None)],
        ),
        up: pipeline(
            "bloom up",
            &layout_tex,
            &bloom_m,
            "vs_full",
            "fs_up",
            &[],
            &[hdr_target(Some(ADDITIVE))],
        ),
        crt: pipeline(
            "crt",
            &layout_tex,
            &crt_m,
            "vs_full",
            "fs_crt",
            &[],
            &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        ),
    };
    match pollster::block_on(scope.pop()) {
        Some(err) => Err(err.to_string()),
        None => Ok(pipelines),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decay_matches_time_constant() {
        let d = decay_factor(1.0 / 60.0, 0.5);
        assert!((d - (-1.0f32 / 30.0).exp()).abs() < 1e-6);
        // After τ seconds of frames, light is down to 1/e.
        let n = 30;
        assert!((d.powi(n) - (-1.0f32).exp()).abs() < 1e-5);
        assert_eq!(decay_factor(0.016, 0.0), 0.0);
    }

    #[test]
    fn uniform_matches_wgsl_layout() {
        // 4 vec4 + 2 vec2 + 21 f32 + 3 pad = 176 bytes, a multiple of 16.
        assert_eq!(std::mem::size_of::<FrameUniform>(), 176);
    }
}
