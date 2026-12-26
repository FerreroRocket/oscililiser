//! Pipelines of the church itself (stone, glass, lines, shadows, haze).

use crate::frame::{DEPTH, HDR, shader};
use crate::motion;
use crate::scene::Scene;
use crate::settle::SettlePipe;

const GEOMETRY: &str = include_str!("../shaders/geometry.wgsl");
const SKINS: &str = include_str!("../shaders/skins.wgsl");
const STONE: &str = include_str!("../shaders/stone.wgsl");
const LINES: &str = include_str!("../shaders/lines.wgsl");
const OVER: &str = include_str!("../shaders/over.wgsl");
const FLOOR_OVER: &str = include_str!("../shaders/floor_over.wgsl");
const LINES_OVER: &str = include_str!("../shaders/lines_over.wgsl");
const HAZE: &str = include_str!("../shaders/haze.wgsl");
const LOOK_CLASSIC: &str = include_str!("../shaders/look_classic.wgsl");
const LOOK_NEW: &str = include_str!("../shaders/look_new.wgsl");
const HAZE_CLASSIC: &str = include_str!("../shaders/haze_classic.wgsl");
const HAZE_NEW: &str = include_str!("../shaders/haze_new.wgsl");
const DEBRIS: &str = include_str!("../shaders/debris.wgsl");
const DUST: &str = include_str!("../shaders/dust.wgsl");
const GI_COMMON: &str = include_str!("../shaders/gi_common.wgsl");

/// Pipelines for passes with one sample count.
pub struct PassPipes {
    /// Depth only, whole stone.
    pub pre: wgpu::RenderPipeline,
    /// Depth only, dissolving stone.
    pub pre_dissolve: wgpu::RenderPipeline,
    /// Whole stones seen beside and through holes: no test, but both sides.
    pub pre_open: wgpu::RenderPipeline,
    /// Shading after a prepass (depth `Equal`).
    pub stone: wgpu::RenderPipeline,
    /// The same where there are holes: the broken inside shows.
    pub stone_open: wgpu::RenderPipeline,
    /// Translucent windows.
    pub glass: wgpu::RenderPipeline,
    /// The neon world's hint of glass.
    pub ghost: wgpu::RenderPipeline,
    /// Neon lines.
    pub lines: wgpu::RenderPipeline,
}

/// Everything that doesn't depend on the tier.
pub struct SharedPipes {
    /// Shadow maps, whole stone.
    pub shadow: wgpu::RenderPipeline,
    /// Shadow maps, dissolving stone.
    pub shadow_dissolve: wgpu::RenderPipeline,
    /// Mirrored view.
    pub mirror_stone: wgpu::RenderPipeline,
    /// Mirrored view.
    pub mirror_glass: wgpu::RenderPipeline,
    /// Mirrored view.
    pub mirror_lines: wgpu::RenderPipeline,
}

/// Samples of the floor drawn after an upscaler.
pub const FLOOR_SAMPLES: u32 = 4;

/// What is drawn after an upscaler, at the full size, and the layout of its group 3.
pub struct OverPipes {
    pub lines: wgpu::RenderPipeline,
    /// The brass lies 3 mm above the marble: the small picture's depth can't tell them apart.
    pub floor_depth: wgpu::RenderPipeline,
    pub floor: wgpu::RenderPipeline,
    /// Adds what these two drew.
    pub settle: SettlePipe,
    pub layout: wgpu::BindGroupLayout,
}

/// The haze, the dust in it (new look), and the layout of their group 3.
pub struct HazePipes {
    pub haze: wgpu::RenderPipeline,
    pub dust: Option<wgpu::RenderPipeline>,
    pub layout: wgpu::BindGroupLayout,
}

/// Shader modules and layouts to build pipelines from.
pub struct Builder {
    stone: wgpu::ShaderModule,
    lines: wgpu::ShaderModule,
    /// Group 2.
    pub material: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    layout_plain: wgpu::PipelineLayout,
    frame: wgpu::BindGroupLayout,
    scene: wgpu::BindGroupLayout,
    new_look: bool,
}

struct Spec<'a> {
    label: &'a str,
    module: &'a wgpu::ShaderModule,
    vs: &'a str,
    fs: Option<&'a str>,
    /// Colour target; `None` = depth only.
    target: Option<wgpu::ColorTargetState>,
    write_depth: bool,
    compare: wgpu::CompareFunction,
    samples: u32,
    mirror: bool,
    lines: bool,
    plain: bool,
    cull: bool,
}

const ADD: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent::REPLACE,
};
/// The brighter of the two: crossing and bunched lines don't pile up to white.
const MAX: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Max,
    },
    alpha: wgpu::BlendComponent::REPLACE,
};
/// colour + alpha × behind.
const THROUGH: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::SrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent::REPLACE,
};

fn hdr(
    blend: Option<wgpu::BlendState>,
    write_mask: wgpu::ColorWrites,
) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState {
        format: HDR,
        blend,
        write_mask,
    })
}

impl Builder {
    /// Compile the shaders. `look` is the new look's group 3; without it they are the classic ones.
    pub fn new(
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        scene: &Scene,
        look: Option<&wgpu::BindGroupLayout>,
    ) -> Builder {
        let fs = wgpu::ShaderStages::FRAGMENT;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: fs,
            ty,
            count: None,
        };
        let material = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                ),
                entry(
                    2,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let mut groups = vec![Some(frame), Some(&scene.layout), Some(&material)];
        groups.extend(look.map(Some));
        let stone: &[&str] = if look.is_some() {
            &[GEOMETRY, SKINS, STONE, GI_COMMON, LOOK_NEW, DEBRIS]
        } else {
            &[GEOMETRY, SKINS, STONE, LOOK_CLASSIC]
        };
        Builder {
            new_look: look.is_some(),
            stone: shader(device, "stone", stone),
            lines: shader(device, "lines", &[GEOMETRY, LINES]),
            layout: layout("stone", &groups),
            layout_plain: layout("church depth", &[Some(frame), Some(&scene.layout)]),
            material,
            frame: frame.clone(),
            scene: scene.layout.clone(),
        }
    }

    fn make(&self, device: &wgpu::Device, s: &Spec) -> wgpu::RenderPipeline {
        let constants: &[(&str, f64)] = if s.mirror && !s.lines {
            &[("MIRROR", 1.0)]
        } else {
            &[]
        };
        let options = || wgpu::PipelineCompilationOptions {
            constants,
            ..Default::default()
        };
        let targets = [s.target.clone()];
        let targets: &[_] = if s.target.is_some() { &targets } else { &[] };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(s.label),
            layout: Some(if s.plain {
                &self.layout_plain
            } else {
                &self.layout
            }),
            vertex: wgpu::VertexState {
                module: s.module,
                entry_point: Some(s.vs),
                compilation_options: options(),
                buffers: if s.lines {
                    &Scene::LINE_BUFFERS
                } else {
                    &Scene::BUFFERS
                },
            },
            primitive: wgpu::PrimitiveState {
                front_face: if s.mirror {
                    wgpu::FrontFace::Cw
                } else {
                    wgpu::FrontFace::Ccw
                },
                cull_mode: s.cull.then_some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(s.write_depth),
                depth_compare: Some(s.compare),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: s.samples,
                ..Default::default()
            },
            fragment: s.fs.map(|fs| wgpu::FragmentState {
                module: s.module,
                entry_point: Some(fs),
                compilation_options: options(),
                targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    fn stone_spec<'a>(&'a self, label: &'a str, fs: &'a str, samples: u32) -> Spec<'a> {
        Spec {
            label,
            module: &self.stone,
            vs: "vs_stone",
            fs: Some(fs),
            target: hdr(None, wgpu::ColorWrites::ALL),
            write_depth: false,
            compare: wgpu::CompareFunction::Equal,
            samples,
            mirror: false,
            lines: false,
            plain: false,
            cull: true,
        }
    }

    fn line_spec(&self, samples: u32, mirror: bool) -> Spec<'_> {
        Spec {
            label: "neon lines",
            module: &self.lines,
            vs: "vs_line",
            fs: Some("fs_line"),
            target: hdr(Some(MAX), wgpu::ColorWrites::ALL),
            write_depth: false,
            compare: wgpu::CompareFunction::GreaterEqual,
            samples,
            mirror,
            lines: true,
            plain: true,
            cull: false,
        }
    }

    /// Pipelines of the main view.
    pub fn pass(&self, device: &wgpu::Device, samples: u32) -> PassPipes {
        let pre = |label, fs| Spec {
            vs: "vs_depth",
            // The new look needs the depth before it shades: a pass of its own, without colour.
            target: hdr(None, wgpu::ColorWrites::empty()).filter(|_| !self.new_look),
            write_depth: true,
            compare: wgpu::CompareFunction::Greater,
            plain: true,
            ..self.stone_spec(label, fs, samples)
        };
        PassPipes {
            pre: self.make(device, &pre("prepass", "fs_none")),
            pre_open: self.make(
                device,
                &Spec {
                    cull: false,
                    ..pre("prepass open", "fs_none")
                },
            ),
            pre_dissolve: self.make(
                device,
                &Spec {
                    cull: false,
                    ..pre("prepass dissolve", "fs_dissolve")
                },
            ),
            stone: self.make(device, &self.stone_spec("stone", "fs_stone", samples)),
            stone_open: self.make(
                device,
                &Spec {
                    cull: false,
                    ..self.stone_spec("stone with holes", "fs_stone", samples)
                },
            ),
            glass: self.make(
                device,
                &Spec {
                    target: hdr(Some(THROUGH), wgpu::ColorWrites::ALL),
                    compare: wgpu::CompareFunction::GreaterEqual,
                    cull: false,
                    ..self.stone_spec("glass", "fs_glass", samples)
                },
            ),
            ghost: self.make(
                device,
                &Spec {
                    target: hdr(Some(ADD), wgpu::ColorWrites::ALL),
                    compare: wgpu::CompareFunction::GreaterEqual,
                    ..self.stone_spec("ghost", "fs_ghost", samples)
                },
            ),
            lines: self.make(device, &self.line_spec(samples, false)),
        }
    }

    /// Pipelines of the motion pass: stones, flying chunks. `last` = layout of its group 3.
    pub fn motion(
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        scene: &wgpu::BindGroupLayout,
        last: &wgpu::BindGroupLayout,
    ) -> [wgpu::RenderPipeline; 2] {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("church motion"),
            bind_group_layouts: &[Some(frame), Some(scene), None, Some(last)],
            immediate_size: 0,
        });
        let parts = [GEOMETRY, SKINS, STONE, LOOK_CLASSIC, DEBRIS];
        let stone = motion::module(device, "stone motion", &parts, &["depth", "chunk"]);
        [
            ("depth", &stone, &Scene::BUFFERS as &[_], true),
            ("chunk", &stone, &crate::debris::BUFFERS, false),
        ]
        .map(|(name, module, buffers, exact)| {
            motion::pipeline(
                device,
                &motion::Pipe {
                    name,
                    module,
                    layout: &layout,
                    buffers,
                    cull: false,
                    exact,
                },
            )
        })
    }

    /// The neon lines and the floor's reflections, drawn over an upscaled picture.
    pub fn over(&self, device: &wgpu::Device) -> OverPipes {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("over"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                motion::texture_entry(1, wgpu::TextureSampleType::Depth),
                motion::texture_entry(2, wgpu::TextureSampleType::Float { filterable: true }),
                entry(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let groups = [
            Some(&self.frame),
            Some(&self.scene),
            Some(&self.material),
            Some(&layout),
        ];
        let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("over"),
            bind_group_layouts: &groups,
            immediate_size: 0,
        });
        let make = |parts: &[&str],
                    vs,
                    fs,
                    buffers: &[_],
                    cull_mode,
                    blend,
                    depth: Option<(bool, wgpu::CompareFunction)>| {
            let mask = match depth {
                Some((true, _)) => wgpu::ColorWrites::empty(),
                _ => wgpu::ColorWrites::ALL,
            };
            let module = shader(device, "over", parts);
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("over"),
                layout: Some(&pipe_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: depth.map(|(write, compare)| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    // The floor is smoothed as the scene is without an upscaler.
                    count: if depth.is_some() { FLOOR_SAMPLES } else { 1 },
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[hdr(blend, mask)],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let lines = [GEOMETRY, LINES, OVER, LINES_OVER];
        let floor = [GEOMETRY, SKINS, STONE, LOOK_CLASSIC, OVER, FLOOR_OVER];
        OverPipes {
            settle: SettlePipe::new(device, &self.frame, FLOOR_SAMPLES, Some(ADD)),
            lines: make(
                &lines,
                "vs_line",
                "fs_line_over",
                &Scene::LINE_BUFFERS,
                None,
                Some(MAX),
                None,
            ),
            floor_depth: make(
                &floor,
                "vs_depth",
                "fs_none",
                &Scene::BUFFERS,
                Some(wgpu::Face::Back),
                None,
                Some((true, wgpu::CompareFunction::Greater)),
            ),
            floor: make(
                &floor,
                "vs_stone",
                "fs_floor_over",
                &Scene::BUFFERS,
                Some(wgpu::Face::Back),
                None,
                Some((false, wgpu::CompareFunction::Equal)),
            ),
            layout,
        }
    }

    /// Shadow maps and the mirrored view.
    pub fn shared(&self, device: &wgpu::Device) -> SharedPipes {
        let shadow = |label, fs| Spec {
            vs: "vs_depth",
            fs,
            target: None,
            write_depth: true,
            compare: wgpu::CompareFunction::Greater,
            plain: true,
            ..self.stone_spec(label, "", 1)
        };
        SharedPipes {
            shadow: self.make(device, &shadow("shadow", None)),
            shadow_dissolve: self.make(device, &shadow("shadow dissolve", Some("fs_dissolve"))),
            mirror_stone: self.make(
                device,
                &Spec {
                    write_depth: true,
                    compare: wgpu::CompareFunction::Greater,
                    mirror: true,
                    ..self.stone_spec("mirror stone", "fs_stone", 1)
                },
            ),
            mirror_glass: self.make(
                device,
                &Spec {
                    target: hdr(Some(THROUGH), wgpu::ColorWrites::ALL),
                    compare: wgpu::CompareFunction::GreaterEqual,
                    mirror: true,
                    cull: false,
                    ..self.stone_spec("mirror glass", "fs_glass", 1)
                },
            ),
            mirror_lines: self.make(device, &self.line_spec(1, true)),
        }
    }

    /// The haze for a depth buffer with `samples`, and the layout of its group 3.
    pub fn haze(&self, device: &wgpu::Device, samples: u32, steps: u32) -> HazePipes {
        let kind = if samples > 1 {
            "texture_depth_multisampled_2d"
        } else {
            "texture_depth_2d"
        };
        let source = HAZE.replace("DEPTH_TEXTURE", kind);
        let parts: &[&str] = if self.new_look {
            &[GEOMETRY, &source, GI_COMMON, HAZE_NEW, DUST]
        } else {
            &[GEOMETRY, &source, HAZE_CLASSIC]
        };
        let module = shader(device, "haze", parts);
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: samples > 1,
            },
            count: None,
        }];
        if self.new_look {
            entries.extend(crate::look::haze_entries());
        }
        let depth = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene depth"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("haze"),
            bind_group_layouts: &[
                Some(&self.frame),
                Some(&self.scene),
                Some(&self.material),
                Some(&depth),
            ],
            immediate_size: 0,
        });
        let pipeline = crate::post::fullscreen_pipeline(
            device,
            &layout,
            &module,
            ("vs_full", "fs_haze"),
            HDR,
            None,
            &[("STEPS", f64::from(steps))],
        );
        let dust = self.new_look.then(|| {
            let color = Some(wgpu::ColorTargetState {
                format: HDR,
                blend: Some(ADD),
                // The haze keeps its distances.
                write_mask: wgpu::ColorWrites::COLOR,
            });
            self.bits(
                device,
                &module,
                &layout,
                ["vs_puff", "fs_puff"],
                color,
                None,
            )
        });
        HazePipes {
            haze: pipeline,
            dust,
            layout: depth,
        }
    }

    /// Flying chunks of stone in the scene pass (new look only).
    pub fn chunks(&self, device: &wgpu::Device, samples: u32) -> wgpu::RenderPipeline {
        self.bits(
            device,
            &self.stone,
            &self.layout,
            ["vs_chunk", "fs_chunk"],
            hdr(None, wgpu::ColorWrites::ALL),
            Some(samples),
        )
    }

    /// A pipeline for the instances of debris.rs: in the scene if it has `samples`, else strips over the haze.
    fn bits(
        &self,
        device: &wgpu::Device,
        module: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        [vs, fs]: [&str; 2],
        color: Option<wgpu::ColorTargetState>,
        samples: Option<u32>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(vs),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: &crate::debris::BUFFERS,
            },
            primitive: wgpu::PrimitiveState {
                topology: if samples.is_some() {
                    wgpu::PrimitiveTopology::TriangleList
                } else {
                    wgpu::PrimitiveTopology::TriangleStrip
                },
                ..Default::default()
            },
            depth_stencil: samples.map(|_| wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: samples.unwrap_or(1),
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[color],
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}
