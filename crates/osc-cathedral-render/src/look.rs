//! What only the new look needs: bounced light, contact shadows, scanned materials, steadying over time.

use crate::bounce::{Bounce, volume_entry};
use crate::frame::{FrameBind, HDR, View, shader};
use crate::post::{attach, fullscreen_pipeline, sampled_target, target};
use crate::scene::Scene;
use crate::skins;
use crate::timer::Timer;
use crate::voxel::Voxels;
use bytemuck::{Pod, Zeroable};

const CONTACT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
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
pub struct Look {
    /// The bounced light.
    pub bounce: Bounce,
    skins: [wgpu::TextureView; 2],
    skin_sampler: wgpu::Sampler,
    /// Group 3 of the stone.
    pub layout: wgpu::BindGroupLayout,
    settle: wgpu::Buffer,
    prev: Option<([[f32; 4]; 4], f32)>,
    turn: usize,
}

/// Depends on the number of samples.
pub struct LookPipes {
    contact: wgpu::RenderPipeline,
    smooth: wgpu::RenderPipeline,
    settle: wgpu::RenderPipeline,
    contact_layout: wgpu::BindGroupLayout,
    smooth_layout: wgpu::BindGroupLayout,
    settle_layout: wgpu::BindGroupLayout,
}

/// Depends on the size.
pub struct LookTargets {
    /// Every sample of the scene.
    pub color: wgpu::TextureView,
    raw: wgpu::TextureView,
    contact: wgpu::TextureView,
    history: [wgpu::TextureView; 2],
    contact_group: wgpu::BindGroup,
    smooth_group: wgpu::BindGroup,
    /// By the history read.
    settle_groups: [wgpu::BindGroup; 2],
    /// Group 3 of the stone, by generation of probes.
    pub stone: [wgpu::BindGroup; 2],
    /// Group 3 of the haze, by generation of probes.
    pub haze: [wgpu::BindGroup; 2],
}

fn texture_entry(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
    multisampled: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled,
        },
        count: None,
    }
}
const EXACT: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: false };
const SMOOTH: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: true };

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

/// The probes and their sampler in the haze's group 3 (binding 0 is the depth).
pub fn haze_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
    let fs = wgpu::ShaderStages::FRAGMENT;
    [
        volume_entry(1, fs),
        volume_entry(2, fs),
        volume_entry(3, fs),
        sampler_entry(4),
    ]
}

fn view(binding: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(v),
    }
}
fn sampler(binding: u32, s: &wgpu::Sampler) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::Sampler(s),
    }
}

impl Look {
    /// Upload the voxels and materials.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &wgpu::BindGroupLayout,
        scene: &Scene,
        voxels: &Voxels,
    ) -> Result<Look, String> {
        let array = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: SMOOTH,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        let fs = wgpu::ShaderStages::FRAGMENT;
        Ok(Look {
            bounce: Bounce::new(device, frame, scene, voxels),
            skins: skins::textures(device, queue)?,
            skin_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("materials"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 8,
                ..Default::default()
            }),
            layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("new look"),
                entries: &[
                    texture_entry(0, EXACT, false),
                    volume_entry(1, fs),
                    volume_entry(2, fs),
                    volume_entry(3, fs),
                    sampler_entry(4),
                    array(5),
                    array(6),
                    sampler_entry(7),
                ],
            }),
            settle: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("settle"),
                size: size_of::<SettleUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            prev: None,
            turn: 0,
        })
    }

    /// Compile for a scene with `samples`.
    pub fn pipes(
        &self,
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        samples: u32,
    ) -> LookPipes {
        let ms = samples > 1;
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let contact_layout = layout(
            "contact",
            &[texture_entry(0, wgpu::TextureSampleType::Depth, ms)],
        );
        let smooth_layout = layout("contact smooth", &[texture_entry(1, EXACT, false)]);
        let settle_layout = layout(
            "settle",
            &[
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
        );
        let (depth, color) = if ms {
            (
                "texture_depth_multisampled_2d",
                "texture_multisampled_2d<f32>",
            )
        } else {
            ("texture_depth_2d", "texture_2d<f32>")
        };
        let contact = shader(
            device,
            "contact",
            &[&include_str!("../shaders/contact.wgsl").replace("DEPTH_TEXTURE", depth)],
        );
        let settle = shader(
            device,
            "settle",
            &[&include_str!("../shaders/settle.wgsl")
                .replace("DEPTH_TEXTURE", depth)
                .replace("COLOR_TEXTURE", color)
                .replace("SAMPLES", &samples.to_string())],
        );
        let pipe_layout = |own: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("new look"),
                bind_group_layouts: &[Some(frame), Some(own)],
                immediate_size: 0,
            })
        };
        let full = |module, own, fs| {
            fullscreen_pipeline(
                device,
                &pipe_layout(own),
                module,
                ("vs_full", fs),
                CONTACT,
                None,
                &[],
            )
        };
        let target = Some(wgpu::ColorTargetState {
            format: HDR,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        });
        LookPipes {
            contact: full(&contact, &contact_layout, "fs_contact"),
            smooth: full(&contact, &smooth_layout, "fs_smooth"),
            settle: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("settle"),
                layout: Some(&pipe_layout(&settle_layout)),
                vertex: wgpu::VertexState {
                    module: &settle,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &settle,
                    entry_point: Some("fs_settle"),
                    compilation_options: Default::default(),
                    targets: &[target.clone(), target],
                }),
                multiview_mask: None,
                cache: None,
            }),
            contact_layout,
            smooth_layout,
            settle_layout,
        }
    }

    /// Textures for a scene of `size` pixels.
    pub fn targets(
        &mut self,
        device: &wgpu::Device,
        pipes: &LookPipes,
        haze_layout: &wgpu::BindGroupLayout,
        size: [u32; 2],
        samples: u32,
        depth: &wgpu::TextureView,
    ) -> LookTargets {
        self.prev = None;
        let half = size.map(|v| v.div_ceil(2));
        let color = sampled_target(device, "scene samples", size, HDR, samples);
        let raw = target(device, "contact raw", half, CONTACT, 1);
        let contact = target(device, "contact", half, CONTACT, 1);
        let history = [0, 1].map(|_| target(device, "history", size, HDR, 1));
        let group = |label, layout, entries: &[wgpu::BindGroupEntry<'_>]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries,
            })
        };
        let b = &self.bounce;
        LookTargets {
            contact_group: group("contact", &pipes.contact_layout, &[view(0, depth)]),
            smooth_group: group("contact smooth", &pipes.smooth_layout, &[view(1, &raw)]),
            settle_groups: [0, 1].map(|i: usize| {
                group(
                    "settle",
                    &pipes.settle_layout,
                    &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.settle.as_entire_binding(),
                        },
                        view(1, &color),
                        view(2, depth),
                        view(3, &history[i]),
                        sampler(4, b.sampler()),
                    ],
                )
            }),
            stone: [0, 1].map(|i| {
                let p = b.probes(i);
                group(
                    "new look",
                    &self.layout,
                    &[
                        view(0, &contact),
                        view(1, &p[0]),
                        view(2, &p[1]),
                        view(3, &p[2]),
                        sampler(4, b.sampler()),
                        view(5, &self.skins[0]),
                        view(6, &self.skins[1]),
                        sampler(7, &self.skin_sampler),
                    ],
                )
            }),
            haze: [0, 1].map(|i| {
                let p = b.probes(i);
                group(
                    "haze",
                    haze_layout,
                    &[
                        view(0, depth),
                        view(1, &p[0]),
                        view(2, &p[1]),
                        view(3, &p[2]),
                        sampler(4, b.sampler()),
                    ],
                )
            }),
            color,
            raw,
            contact,
            history,
        }
    }

    /// Contact shadows, after the depth prepass.
    pub fn contact(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipes: &LookPipes,
        t: &LookTargets,
        frame: &FrameBind,
        timer: &mut Option<Timer>,
    ) {
        for (to, pipe, group) in [
            (&t.raw, &pipes.contact, &t.contact_group),
            (&t.contact, &pipes.smooth, &t.smooth_group),
        ] {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("contact"),
                color_attachments: &[attach(to, wgpu::LoadOp::Clear(wgpu::Color::WHITE))],
                timestamp_writes: timer.as_mut().and_then(|t| t.render("contact")),
                ..Default::default()
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &frame.group, &[]);
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Join the samples into `hdr`, steadied by the last picture.
    #[allow(clippy::too_many_arguments)]
    pub fn settle(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        pipes: &LookPipes,
        t: &LookTargets,
        hdr: &wgpu::TextureView,
        frame: &FrameBind,
        (camera, time, exposure): (&View, f32, f32),
        timer: &mut Option<Timer>,
    ) {
        let now = camera.view_proj();
        // Time that stands still or jumps (a cut in the lab, a stall) starts afresh.
        let (prev, share) = match self.prev {
            Some((m, at)) if time > at && time - at < 0.25 => (m, (-(time - at) / LINGER).exp()),
            _ => (now, 0.0),
        };
        self.prev = Some((now, time));
        let exposure = if exposure.is_finite() {
            exposure.clamp(0.05, 20.0)
        } else {
            1.0
        };
        let u = SettleUniform {
            prev,
            tune: [share.min(0.92), exposure, 0.0, 0.0],
        };
        queue.write_buffer(&self.settle, 0, bytemuck::bytes_of(&u));
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("settle"),
            color_attachments: &[attach(hdr, clear), attach(&t.history[1 - self.turn], clear)],
            timestamp_writes: timer.as_mut().and_then(|t| t.render("settle")),
            ..Default::default()
        });
        pass.set_pipeline(&pipes.settle);
        pass.set_bind_group(0, &frame.group, &[]);
        pass.set_bind_group(1, &t.settle_groups[self.turn], &[]);
        pass.draw(0..3, 0..1);
        self.turn = 1 - self.turn;
    }
}
