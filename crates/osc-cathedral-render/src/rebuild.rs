//! A plain temporal [`Upscaler`] of our own: the lab and the tests use it to check what DLSS is given.

use crate::frame::HDR;
use crate::post::{attach, target};
use crate::upscale::{Frame, Upscaler};
use bytemuck::{Pod, Zeroable};

/// Mirrors `struct Rebuild`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    render: [f32; 4],
    size: [f32; 4],
    jitter: [f32; 4],
}

struct Built {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    last: [wgpu::TextureView; 2],
    size: [u32; 2],
}

/// See the module.
#[derive(Default)]
pub struct Rebuild {
    built: Option<Built>,
    turn: usize,
    fresh: bool,
}

impl Upscaler for Rebuild {
    fn name(&self) -> &'static str {
        "TAA"
    }

    fn another(&self) -> Box<dyn Upscaler> {
        Box::new(Rebuild::default())
    }

    fn ready(
        &mut self,
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        size: [u32; 2],
    ) -> Result<([u32; 2], [u32; 2]), String> {
        if self.built.as_ref().is_none_or(|b| b.size != size) {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("rebuild"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/rebuild.wgsl").into()),
            });
            let to = || Some(wgpu::ColorTargetState::from(HDR));
            self.built = Some(Built {
                pipeline: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("rebuild"),
                    layout: None,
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
                        entry_point: Some("fs_rebuild"),
                        compilation_options: Default::default(),
                        targets: &[to(), to()],
                    }),
                    multiview_mask: None,
                    cache: None,
                }),
                uniform: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("rebuild"),
                    size: size_of::<Uniform>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                }),
                last: [0, 1].map(|_| target(device, "rebuilt before", size, HDR, 1)),
                size,
            });
            self.fresh = true;
        }
        Ok((size.map(|v| v.div_ceil(3)), size))
    }

    fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        f: &Frame<'_>,
    ) -> Result<(), String> {
        let b = self.built.as_ref().ok_or("not ready")?;
        let whole = |s: [u32; 2]| {
            let [w, h] = s.map(|v| v as f32);
            [w, h, 1.0 / w, 1.0 / h]
        };
        let reset = f.reset || std::mem::take(&mut self.fresh);
        let u = Uniform {
            render: whole(f.render),
            size: whole(f.size),
            jitter: [f.jitter[0], f.jitter[1], 0.0, f32::from(u8::from(reset))],
        };
        queue.write_buffer(&b.uniform, 0, bytemuck::bytes_of(&u));
        let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let view = |binding, v| bind(binding, wgpu::BindingResource::TextureView(v));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rebuild"),
            layout: &b.pipeline.get_bind_group_layout(0),
            entries: &[
                bind(0, b.uniform.as_entire_binding()),
                view(1, f.color),
                view(2, f.depth),
                view(3, f.motion),
                view(4, &b.last[self.turn]),
                bind(5, wgpu::BindingResource::Sampler(&b.sampler)),
            ],
        });
        self.turn = 1 - self.turn;
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rebuild"),
            color_attachments: &[attach(f.output, clear), attach(&b.last[self.turn], clear)],
            ..Default::default()
        });
        pass.set_pipeline(&b.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}
