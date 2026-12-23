//! What only the new look needs: bounced light, contact shadows, scanned materials, steadying over time.

use crate::bounce::{Bounce, volume_entry};
use crate::frame::{FrameBind, shader};
use crate::post::{attach, fullscreen_pipeline, target};
use crate::scene::Scene;
use crate::settle::{Settle, SettlePipe, SettleTargets};
use crate::skins;
use crate::timer::Timer;
use crate::voxel::Voxels;

const CONTACT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// Kept as long as the renderer.
pub struct Look {
    /// The bounced light.
    pub bounce: Bounce,
    skins: [wgpu::TextureView; 2],
    skin_sampler: wgpu::Sampler,
    /// Group 3 of the stone.
    pub layout: wgpu::BindGroupLayout,
    pub settle: Settle,
}

/// Depends on the number of samples.
pub struct LookPipes {
    contact: wgpu::RenderPipeline,
    smooth: wgpu::RenderPipeline,
    pub settle: SettlePipe,
    contact_layout: wgpu::BindGroupLayout,
    smooth_layout: wgpu::BindGroupLayout,
}

/// Depends on the size.
pub struct LookTargets {
    pub settle: SettleTargets,
    raw: wgpu::TextureView,
    contact: wgpu::TextureView,
    contact_group: wgpu::BindGroup,
    smooth_group: wgpu::BindGroup,
    /// Group 3 of the stone, by generation of probes.
    pub stone: [wgpu::BindGroup; 2],
    /// Group 3 of the haze, by generation of probes.
    pub haze: [wgpu::BindGroup; 2],
}

pub fn texture_entry(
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
pub const EXACT: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: false };
pub const SMOOTH: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: true };

pub fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

pub fn view(binding: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(v),
    }
}
pub fn sampler(binding: u32, s: &wgpu::Sampler) -> wgpu::BindGroupEntry<'_> {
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
            settle: Settle::new(device),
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
        let depth = if ms {
            "texture_depth_multisampled_2d"
        } else {
            "texture_depth_2d"
        };
        let contact = shader(
            device,
            "contact",
            &[&include_str!("../shaders/contact.wgsl").replace("DEPTH_TEXTURE", depth)],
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
        LookPipes {
            contact: full(&contact, &contact_layout, "fs_contact"),
            smooth: full(&contact, &smooth_layout, "fs_smooth"),
            settle: SettlePipe::new(device, frame, samples, None),
            contact_layout,
            smooth_layout,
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
        let half = size.map(|v| v.div_ceil(2));
        let raw = target(device, "contact raw", half, CONTACT, 1);
        let contact = target(device, "contact", half, CONTACT, 1);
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
            settle: self
                .settle
                .targets(device, &pipes.settle, size, samples, depth, b.sampler()),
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
            raw,
            contact,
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
}
