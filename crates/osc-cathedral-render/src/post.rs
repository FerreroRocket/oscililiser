//! After the scene: bloom, tone mapping, the photosensitivity guard, output.

use crate::frame::{FrameBind, HDR, shader};
use crate::stereo::Place;
use crate::timer::Timer;
use bytemuck::{Pod, Zeroable};
use osc_core::cathedral::CathedralState;

const POST: &str = include_str!("../shaders/post.wgsl");
const GUARD: &str = include_str!("../shaders/guard.wgsl");
/// The tone-mapped frame, stored as square roots.
const TONE: wgpu::TextureFormat = wgpu::TextureFormat::Rgb10a2Unorm;
const BLOOM_MIPS: usize = 6;
const BLOOM: f32 = 0.055;

/// Mirrors `struct Post`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PostUniform {
    strobe: [f32; 4],
    guard: [f32; 4],
    out: [f32; 4],
    place: [f32; 4],
}

/// A pipeline that fills the screen.
pub fn fullscreen_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    (vs, fs): (&str, &str),
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
    constants: &[(&str, f64)],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fs),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants,
                ..Default::default()
            },
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// A colour attachment.
pub fn attach(
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load,
            store: wgpu::StoreOp::Store,
        },
    })
}

/// Create a 2-D texture view to render into and sample.
pub fn target(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
) -> wgpu::TextureView {
    let sampled = if samples > 1 && !format.has_depth_aspect() {
        wgpu::TextureUsages::empty()
    } else {
        wgpu::TextureUsages::TEXTURE_BINDING
    };
    make_target(device, label, size, format, samples, sampled)
}

/// The same, readable by shaders however many samples it has.
pub fn sampled_target(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
) -> wgpu::TextureView {
    let sampled = wgpu::TextureUsages::TEXTURE_BINDING;
    make_target(device, label, size, format, samples, sampled)
}

/// The same with `sampled` for more usages.
pub fn make_target(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
    sampled: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size[0].max(1),
                height: size[1].max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | sampled,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// Textures and groups that depend on the internal size.
struct Sized {
    bloom: Vec<wgpu::TextureView>,
    tone: wgpu::TextureView,
    /// Source groups for going down (`down[i]` writes `bloom[i]`) and up (`up[i]` reads `bloom[i + 1]`).
    down: Vec<wgpu::BindGroup>,
    up: Vec<wgpu::BindGroup>,
    compose: wgpu::BindGroup,
    out: wgpu::BindGroup,
    guard: wgpu::BindGroup,
    internal: [u32; 2],
    joined: bool,
}

/// The post chain.
pub struct Post {
    layout: wgpu::BindGroupLayout,
    guard_layout: wgpu::BindGroupLayout,
    first: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    /// By look (classic, new), then the same for a scene that has its haze.
    tone: [wgpu::RenderPipeline; 4],
    join: wgpu::RenderPipeline,
    out: wgpu::RenderPipeline,
    measure: wgpu::ComputePipeline,
    decide: wgpu::ComputePipeline,
    uniform: wgpu::Buffer,
    sums: wgpu::Buffer,
    /// What the guard showed last; lives as long as the renderer, whatever is resized.
    shown_group: wgpu::BindGroup,
    shown: wgpu::Buffer,
    sampler: wgpu::Sampler,
    black: wgpu::TextureView,
    encode: bool,
    sized: Option<Sized>,
    last_time: Option<f32>,
    frame: u32,
}

impl Post {
    /// `format` is the output's.
    pub fn new(
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> Post {
        let texture = |multisampled| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let uniform = || buffer(wgpu::BufferBindingType::Uniform);
        let storage = |read_only| buffer(wgpu::BufferBindingType::Storage { read_only });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let (fs, cs) = (wgpu::ShaderStages::FRAGMENT, wgpu::ShaderStages::COMPUTE);
        let group = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let layout = group(
            "post",
            &[
                entry(0, fs, uniform()),
                entry(
                    1,
                    fs,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(2, fs, texture(false)),
                entry(3, fs, texture(false)),
                entry(4, fs, texture(false)),
            ],
        );
        let shown_layout = group("guard state", &[entry(0, fs, storage(true))]);
        let guard_layout = group(
            "guard",
            &[
                entry(0, cs, uniform()),
                entry(1, cs, texture(false)),
                entry(2, cs, storage(false)),
                entry(3, cs, storage(false)),
            ],
        );
        let pipe_layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let plain = pipe_layout("post", &[Some(frame), Some(&layout)]);
        let final_ = pipe_layout("output", &[Some(frame), Some(&layout), Some(&shown_layout)]);
        let guard_pipe = pipe_layout("guard", &[Some(&guard_layout)]);
        let module = shader(device, "post", &[POST]);
        let guard_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("guard"),
            source: wgpu::ShaderSource::Wgsl(GUARD.into()),
        });
        let pipe = |l, fs, format, blend| {
            fullscreen_pipeline(device, l, &module, ("vs_uv", fs), format, blend, &[])
        };
        let compute = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&guard_pipe),
                module: &guard_module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let add = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        };
        let buf = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let shown = buf(
            "guard state",
            80,
            wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
        );
        Post {
            first: pipe(&plain, "fs_first", HDR, None),
            down: pipe(&plain, "fs_down", HDR, None),
            up: pipe(&plain, "fs_up", HDR, Some(add)),
            tone: [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(film, joined)| {
                fullscreen_pipeline(
                    device,
                    &plain,
                    &module,
                    ("vs_uv", "fs_tone"),
                    TONE,
                    None,
                    &[("FILM", film), ("JOINED", joined)],
                )
            }),
            join: pipe(&plain, "fs_join", HDR, None),
            out: pipe(&final_, "fs_out", format, None),
            measure: compute("measure"),
            decide: compute("decide"),
            uniform: buf(
                "post uniform",
                size_of::<PostUniform>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            ),
            sums: buf("guard sums", 128, wgpu::BufferUsages::STORAGE),
            shown_group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("guard state"),
                layout: &shown_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: shown.as_entire_binding(),
                }],
            }),
            shown,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("post"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            black: target(device, "black", [1, 1], HDR, 1),
            layout,
            guard_layout,
            encode: !format.is_srgb(),
            sized: None,
            last_time: None,
            frame: 0,
        }
    }

    fn group(&self, device: &wgpu::Device, [a, b, c]: [&wgpu::TextureView; 3]) -> wgpu::BindGroup {
        let view = |binding, v| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(v),
        };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                view(2, a),
                view(3, b),
                view(4, c),
            ],
        })
    }

    /// What [`Post::join`] reads.
    pub fn join_group(
        &self,
        device: &wgpu::Device,
        scene: &wgpu::TextureView,
        haze: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.group(device, [scene, haze, &self.black])
    }

    /// Put the haze over the scene, into `to` (for an upscaler).
    pub fn join(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &FrameBind,
        group: &wgpu::BindGroup,
        to: &wgpu::TextureView,
        timer: &mut Option<Timer>,
    ) {
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("join"),
            color_attachments: &[attach(to, wgpu::LoadOp::Clear(wgpu::Color::BLACK))],
            timestamp_writes: timer.as_mut().and_then(|t| t.render("join")),
            ..Default::default()
        });
        p.set_pipeline(&self.join);
        p.set_bind_group(0, &frame.group, &[]);
        p.set_bind_group(1, group, &[]);
        p.draw(0..3, 0..1);
    }

    /// Rebuild for a scene of `size` pixels in `hdr` with its `haze` (`None` = it is in there already).
    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
        hdr: &wgpu::TextureView,
        haze: Option<&wgpu::TextureView>,
    ) {
        let mut s = size;
        let mut bloom = Vec::new();
        for _ in 0..BLOOM_MIPS {
            s = [(s[0] / 2).max(1), (s[1] / 2).max(1)];
            bloom.push(target(device, "bloom", s, HDR, 1));
        }
        let tone = target(device, "tone", size, TONE, 1);
        let group = |a, b, c| self.group(device, [a, b, c]);
        let k = &self.black;
        let down = (0..BLOOM_MIPS)
            .map(|i| group(if i == 0 { hdr } else { &bloom[i - 1] }, k, k))
            .collect();
        let up = (1..BLOOM_MIPS).map(|i| group(&bloom[i], k, k)).collect();
        self.sized = Some(Sized {
            down,
            up,
            compose: group(hdr, haze.unwrap_or(k), &bloom[0]),
            joined: haze.is_none(),
            out: group(&tone, k, k),
            guard: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("guard"),
                layout: &self.guard_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&tone),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.sums.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.shown.as_entire_binding(),
                    },
                ],
            }),
            bloom,
            tone,
            internal: size,
        });
    }

    /// Go on from what `other`'s guard showed last: a second picture must not start without a past.
    pub fn follow(&mut self, encoder: &mut wgpu::CommandEncoder, other: &Post) {
        encoder.copy_buffer_to_buffer(&other.shown, 0, &self.shown, 0, 80);
        self.last_time = other.last_time;
        // Its own count is one on already.
        self.frame = other.frame.wrapping_sub(1);
    }

    /// Upload this frame's numbers. `place` = where the picture goes in the window.
    pub fn write(&mut self, queue: &wgpu::Queue, s: &CathedralState, place: Place) {
        let output = [place[2], place[3]];
        // Time that jumps back (or stands still) allows no rise; a long gap counts as a tenth of a second.
        let dt = self.last_time.map_or(0.0, |t| (s.time - t).clamp(0.0, 0.1));
        self.last_time = Some(s.time);
        self.frame = self.frame.wrapping_add(1);
        let same = self.sized.as_ref().is_some_and(|z| z.internal == output);
        let c = s.strobe_color;
        // NaN must fail safe: no strobe, the default limit.
        let rise = if s.max_rise.is_nan() {
            0.3
        } else {
            s.max_rise.max(0.0)
        };
        let u = PostUniform {
            strobe: [c[0], c[1], c[2], s.strobe.clamp(0.0, 1.0)],
            guard: [rise, dt, f32::from(u8::from(rise >= 100.0)), 0.0],
            out: [
                f32::from(u8::from(self.encode)),
                BLOOM,
                if same { 1.0 } else { 0.5 },
                (self.frame % 4096) as f32,
            ],
            place: [place[0] as f32, place[1] as f32, 0.0, 0.0],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
    }

    /// Encode everything after the haze. `load`: what happens to the window outside `place`.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &FrameBind,
        (output, load, place): (&wgpu::TextureView, wgpu::LoadOp<wgpu::Color>, Place),
        film: bool,
        timer: &mut Option<Timer>,
    ) {
        let Some(z) = &self.sized else { return };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let mut pass = |name: &'static str,
                        view: &wgpu::TextureView,
                        load,
                        pipeline: &wgpu::RenderPipeline,
                        group: &wgpu::BindGroup| {
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(name),
                color_attachments: &[attach(view, load)],
                timestamp_writes: timer.as_mut().and_then(|t| t.render(name)),
                ..Default::default()
            });
            p.set_pipeline(pipeline);
            p.set_bind_group(0, &frame.group, &[]);
            p.set_bind_group(1, group, &[]);
            p.draw(0..3, 0..1);
        };
        for i in 0..BLOOM_MIPS {
            let pipeline = if i == 0 { &self.first } else { &self.down };
            pass("bloom", &z.bloom[i], clear, pipeline, &z.down[i]);
        }
        for i in (0..BLOOM_MIPS - 1).rev() {
            pass("bloom", &z.bloom[i], wgpu::LoadOp::Load, &self.up, &z.up[i]);
        }
        let kind = usize::from(film) + 2 * usize::from(z.joined);
        pass("tone", &z.tone, clear, &self.tone[kind], &z.compose);
        {
            let mut p = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("guard"),
                timestamp_writes: None,
            });
            p.set_bind_group(0, &z.guard, &[]);
            p.set_pipeline(&self.measure);
            p.dispatch_workgroups(z.internal[0].div_ceil(32), z.internal[1].div_ceil(32), 1);
            p.set_pipeline(&self.decide);
            p.dispatch_workgroups(1, 1, 1);
        }
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("output"),
            color_attachments: &[attach(output, load)],
            timestamp_writes: timer.as_mut().and_then(|t| t.render("output")),
            ..Default::default()
        });
        let [x, y, w, h] = place.map(|v| v as f32);
        p.set_viewport(x, y, w, h, 0.0, 1.0);
        p.set_pipeline(&self.out);
        p.set_bind_group(0, &frame.group, &[]);
        p.set_bind_group(1, &z.out, &[]);
        p.set_bind_group(2, &self.shown_group, &[]);
        p.draw(0..3, 0..1);
    }
}
