//! Joins the samples of each pixel and steadies standing stone with the last picture (settle.wgsl): the new
//! look's scene, and the floor's reflections over an upscaled picture.

use crate::frame::{FrameBind, HDR, View, shader};
use crate::look::{EXACT, SMOOTH, sampler, sampler_entry, texture_entry, view};
use crate::post::{attach, sampled_target, target};
use crate::timer::Timer;
use bytemuck::{Pod, Zeroable};

/// How long the picture of standing stone lingers. Seconds.
const LINGER: f32 = 0.05;

/// Mirrors `struct Settle`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SettleUniform {
    prev: [[f32; 4]; 4],
    tune: [f32; 4],
}

/// Kept as long as the renderer.
pub struct Settle {
    uniform: wgpu::Buffer,
    prev: Option<([[f32; 4]; 4], f32)>,
    turn: usize,
}

/// Depends on the number of samples.
pub struct SettlePipe {
    pipe: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

/// Depends on the size.
pub struct SettleTargets {
    /// Every sample of the picture.
    pub color: wgpu::TextureView,
    history: [wgpu::TextureView; 2],
    /// By the history read.
    groups: [wgpu::BindGroup; 2],
}

impl SettlePipe {
    /// `blend`: how the result goes onto its target.
    pub fn new(
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        samples: u32,
        blend: Option<wgpu::BlendState>,
    ) -> Self {
        let ms = samples > 1;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("settle"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1, EXACT, ms),
                texture_entry(2, wgpu::TextureSampleType::Depth, ms),
                texture_entry(3, SMOOTH, false),
                sampler_entry(4),
            ],
        });
        let (depth, color) = if ms {
            (
                "texture_depth_multisampled_2d",
                "texture_multisampled_2d<f32>",
            )
        } else {
            ("texture_depth_2d", "texture_2d<f32>")
        };
        let module = shader(
            device,
            "settle",
            &[&include_str!("../shaders/settle.wgsl")
                .replace("DEPTH_TEXTURE", depth)
                .replace("COLOR_TEXTURE", color)
                .replace("SAMPLES", &samples.to_string())],
        );
        let target = |blend| {
            Some(wgpu::ColorTargetState {
                format: HDR,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("settle"),
            bind_group_layouts: &[Some(frame), Some(&layout)],
            immediate_size: 0,
        });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("settle"),
            layout: Some(&pipe_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_settle"),
                compilation_options: Default::default(),
                targets: &[target(blend), target(None)],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipe, layout }
    }
}

impl Settle {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("settle"),
                size: size_of::<SettleUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            prev: None,
            turn: 0,
        }
    }

    /// The next picture starts afresh.
    pub fn forget(&mut self) {
        self.prev = None;
    }

    /// Textures for a picture of `size` pixels.
    pub fn targets(
        &mut self,
        device: &wgpu::Device,
        pipe: &SettlePipe,
        size: [u32; 2],
        samples: u32,
        depth: &wgpu::TextureView,
        smooth: &wgpu::Sampler,
    ) -> SettleTargets {
        self.forget();
        let color = sampled_target(device, "scene samples", size, HDR, samples);
        let history = [0, 1].map(|_| target(device, "history", size, HDR, 1));
        SettleTargets {
            groups: [0, 1].map(|i: usize| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("settle"),
                    layout: &pipe.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.uniform.as_entire_binding(),
                        },
                        view(1, &color),
                        view(2, depth),
                        view(3, &history[i]),
                        sampler(4, smooth),
                    ],
                })
            }),
            color,
            history,
        }
    }

    /// Join the samples into `out`, steadied by the last picture. Without an `exposure` only the plain mean of
    /// the samples, as in the classic look.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        pipe: &SettlePipe,
        t: &SettleTargets,
        (out, load): (&wgpu::TextureView, wgpu::LoadOp<wgpu::Color>),
        frame: &FrameBind,
        (camera, time, exposure): (&View, f32, Option<f32>),
        timer: &mut Option<Timer>,
    ) {
        let now = camera.view_proj();
        // Time that stands still or jumps (a cut in the lab, a stall) starts afresh.
        let (prev, share) = match self.prev {
            Some((m, at)) if time > at && time - at < 0.25 => (m, (-(time - at) / LINGER).exp()),
            _ => (now, 0.0),
        };
        self.prev = Some((now, time));
        let (share, exposure) = match exposure {
            Some(e) if e.is_finite() => (share, e.clamp(0.05, 20.0)),
            Some(_) => (share, 1.0),
            // So dark that the shader's compression does nothing.
            None => (0.0, 1e-4),
        };
        let u = SettleUniform {
            prev,
            tune: [share.min(0.92), exposure, 0.0, 0.0],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("settle"),
            color_attachments: &[attach(out, load), attach(&t.history[1 - self.turn], clear)],
            timestamp_writes: timer.as_mut().and_then(|t| t.render("settle")),
            ..Default::default()
        });
        pass.set_pipeline(&pipe.pipe);
        pass.set_bind_group(0, &frame.group, &[]);
        pass.set_bind_group(1, &t.groups[self.turn], &[]);
        pass.draw(0..3, 0..1);
        self.turn = 1 - self.turn;
    }
}
