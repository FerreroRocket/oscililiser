//! The worlds outside: sky, orbs, koi, city, ships. Drawn into the scene pass behind the church.
//!
//! Everything is a closed-form function of the frame uniform. A small compute pass turns `F.world` into
//! indirect draw counts, so a world that isn't showing costs nothing. The soft part of each sky is drawn in
//! [`World::prepare`] at reduced size, once for the screen and once as a small all-round map (for the floor's
//! mirrored view and for reflections); stars, objects and lines go on top at full size in [`World::draw`].

mod koi_mesh;
mod ship_mesh;

use crate::frame::{DEPTH, FrameBind, FrameLayout, HDR, shader};
use crate::motion;
use crate::timer::Timer;
use bytemuck::{Pod, Zeroable};

/// One vertex of a world's mesh. What `d` means is up to the shader that draws it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct Vertex {
    /// Position; w = part.
    p: [f32; 4],
    /// Normal; w free.
    n: [f32; 4],
    /// Surface coordinates and the like.
    d: [f32; 4],
}

/// Triangles.
#[derive(Default)]
struct Mesh {
    verts: Vec<Vertex>,
    index: Vec<u32>,
}

/// WGSL files: (label, source).
const COMMON: &str = include_str!("../shaders/world_common.wgsl");
/// Reactive environments: shapes, shocks and colours every land shares.
const REACT: &str = include_str!("../shaders/world_react.wgsl");
const NOISE: &str = include_str!("../shaders/world_noise.wgsl");
const ARGS: &str = include_str!("../shaders/world_args.wgsl");
const SOURCES: [(&str, &str); 9] = [
    ("world night", include_str!("../shaders/world_night.wgsl")),
    ("world nebula", include_str!("../shaders/world_nebula.wgsl")),
    ("world koi", include_str!("../shaders/world_koi.wgsl")),
    ("world aurora", include_str!("../shaders/world_aurora.wgsl")),
    (
        "world undercity",
        include_str!("../shaders/world_city.wgsl"),
    ),
    ("world armada", include_str!("../shaders/world_armada.wgsl")),
    ("world sky", include_str!("../shaders/world_sky.wgsl")),
    ("world land", include_str!("../shaders/world_land.wgsl")),
    ("world air", include_str!("../shaders/world_air.wgsl")),
];

const NIGHT: u32 = 1;
const NEBULA: u32 = 2;
const KOI: u32 = 4;
const AURORA: u32 = 8;
const CITY: u32 = 16;
const ARMADA: u32 = 32;
/// The worlds that share the reactive land (they have no ground of their own).
const LAND: u32 = NIGHT | NEBULA | KOI | ARMADA;
/// Cells of one wedge of the land: across, outwards (`SPOKES` and `RINGS` in world_land.wgsl).
const WEDGE: [u32; 2] = [12, 240];

#[derive(Clone, Copy, PartialEq)]
enum Blend {
    /// Opaque, writes depth.
    Solid,
    /// The sky itself: replaces what is behind, only where nothing was drawn.
    Sky,
    /// Premultiplied: alpha 0 adds light, alpha 1 covers. Tests depth, doesn't write it.
    Glow,
}

/// Which index range a draw uses.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// No buffers: the shader makes `n` vertices.
    Free(u32),
    /// A wedge of the land: only indices, so that neighbours share vertices.
    Wedge,
    Koi,
    KoiFar,
    KoiFins,
    KoiFarFins,
    Ship,
}

impl Shape {
    fn buffers(self) -> &'static [Option<wgpu::VertexBufferLayout<'static>>] {
        const MESH: [Option<wgpu::VertexBufferLayout<'static>>; 1] = [Some(
            wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
            },
        )];
        if matches!(self, Shape::Free(_) | Shape::Wedge) {
            &[]
        } else {
            &MESH
        }
    }
}

/// One draw of the scene pass.
struct Item {
    /// Index into [`SOURCES`]; the entry points are `vs_<name>` and `fs_<name>`.
    source: usize,
    name: &'static str,
    shape: Shape,
    /// Instances at low, medium and high detail.
    count: [u32; 3],
    /// Bits of the worlds that show it.
    worlds: u32,
    /// Only once the walls open.
    reveal: bool,
    /// Only with reactive environments on (`LandShow::amount`).
    reactive: bool,
    blend: Blend,
}

/// The same item, only for reactive environments.
const fn reactive(it: Item) -> Item {
    Item {
        reactive: true,
        ..it
    }
}

const fn item(
    source: usize,
    name: &'static str,
    shape: Shape,
    count: [u32; 3],
    worlds: u32,
    reveal: bool,
    blend: Blend,
) -> Item {
    Item {
        source,
        name,
        shape,
        count,
        worlds,
        reveal,
        reactive: false,
        blend,
    }
}

/// In drawing order.
const ITEMS: &[Item] = &{
    use Blend::*;
    use Shape::*;
    [
        item(2, "koi", Koi, [1; 3], KOI, true, Solid),
        item(2, "koi_far", KoiFar, [2, 4, 6], KOI, true, Solid),
        item(
            3,
            "grass",
            Free(60),
            [110 * 110, 140 * 140, 170 * 170],
            AURORA,
            true,
            Solid,
        ),
        item(
            3,
            "tufts",
            Free(30),
            [110 * 110, 140 * 140, 170 * 170],
            AURORA,
            true,
            Solid,
        ),
        // Three fine blades a cell, only near the eye.
        item(
            3,
            "lawn",
            Free(63),
            [76 * 76, 100 * 100, 128 * 128],
            AURORA,
            true,
            Solid,
        ),
        item(3, "land", Free(72 * 144 * 6), [1; 3], AURORA, true, Solid),
        // The same in finer wedges, while the land moves.
        reactive(item(
            3,
            "land_live",
            Wedge,
            [20, 26, 32],
            AURORA,
            true,
            Solid,
        )),
        // 13 struts, 13 floating rocks and 8 ribs round the church: 30 rings of 14 sides.
        item(4, "bones", Free(30 * 14 * 6), [34; 3], CITY, true, Solid),
        // 170 pieces of the portal, then towns of 96 boxes (82, 117 or 162 of them: the shader knows too).
        item(
            4,
            "city",
            Free(36),
            [170 + 96 * 82, 170 + 96 * 117, 170 + 96 * 162],
            CITY,
            true,
            Solid,
        ),
        // 3 carriers, then wings of 7.
        item(
            5,
            "ships",
            Ship,
            [3 + 49, 3 + 70, 3 + 91],
            ARMADA,
            true,
            Solid,
        ),
        // Wedges of the land round the church.
        reactive(item(7, "ground", Wedge, [20, 28, 36], LAND, true, Solid)),
        // Crystals in clusters of 7.
        reactive(item(
            7,
            "shards",
            Free(54),
            [210, 350, 490],
            NIGHT | NEBULA,
            true,
            Solid,
        )),
        // Rocks that hang in the clouds: cubes of 9 x 9 cells a face, blown up.
        reactive(item(
            8,
            "islets",
            Free(6 * 81 * 6),
            [30, 50, 70],
            NIGHT | NEBULA | KOI | AURORA | ARMADA,
            true,
            Solid,
        )),
        item(6, "backdrop", Free(3), [1; 3], 63, false, Sky),
        item(6, "moon", Free(6), [1; 3], NIGHT | KOI, false, Glow),
        item(
            6,
            "stars",
            Free(6),
            [12_000, 24_000, 36_000],
            NIGHT | NEBULA | KOI | AURORA | ARMADA,
            false,
            Glow,
        ),
        item(1, "orb_glow", Free(6), [90, 150, 220], NEBULA, true, Glow),
        item(1, "orbs", Free(560 * 6), [90, 150, 220], NEBULA, true, Glow),
        item(1, "links", Free(96 * 6), [5, 8, 12], NEBULA, true, Glow),
        item(2, "koi_far_fins", KoiFarFins, [2, 4, 6], KOI, true, Glow),
        item(2, "koi_fins", KoiFins, [1; 3], KOI, true, Glow),
        item(2, "ribbons", Free(170 * 6), [18; 3], KOI, true, Glow),
        item(2, "bolts", Free(72 * 6), [10, 10, 15], KOI, true, Glow),
        item(2, "petals", Free(6), [400, 800, 1200], KOI, true, Glow),
        item(3, "fireflies", Free(6), [250, 450, 700], AURORA, true, Glow),
        item(4, "portal", Free(6), [1; 3], CITY, true, Glow),
        item(4, "cables", Free(12 * 6), [110, 180, 260], CITY, true, Glow),
        // One glow per town, then puffs of smoke.
        item(
            4,
            "smoke",
            Free(6),
            [82 + 63, 117 + 108, 162 + 171],
            CITY,
            true,
            Glow,
        ),
        // 2400 stars outside, then lamps.
        item(
            4,
            "lamps",
            Free(6),
            [9_000, 16_000, 26_000],
            CITY,
            true,
            Glow,
        ),
        item(4, "rays", Free(6), [20, 30, 40], CITY, true, Glow),
        item(4, "traffic", Free(6), [300, 500, 700], CITY, true, Glow),
        item(
            5,
            "trails",
            Free(14 * 6),
            [2 * 52, 2 * 73, 2 * 94],
            ARMADA,
            true,
            Glow,
        ),
        item(5, "lances", Free(10 * 6), [4, 5, 6], ARMADA, true, Glow),
        item(5, "bursts", Free(6), [3; 3], ARMADA, true, Glow),
        reactive(item(7, "columns", Free(6), [12, 18, 24], LAND, true, Glow)),
        reactive(item(
            7,
            "sparks",
            Free(6),
            [2000, 3600, 5400],
            LAND,
            true,
            Glow,
        )),
    ]
};

/// What moves by itself enough to matter to an upscaler.
const MOVING: [&str; 9] = [
    "koi",
    "koi_far",
    "land_live",
    "bones",
    "city",
    "ships",
    "ground",
    "shards",
    "islets",
];
/// Only while the land under them heaves: their own sway is within a pixel or two, and they have many blades.
const RIDING: [&str; 3] = ["grass", "tufts", "lawn"];

/// Size of the all-round map.
const ENV: [u32; 2] = [512, 256];
/// Edge of the noise volume.
const NOISE_N: u32 = 128;

struct Targets {
    size: [u32; 2],
    sky: wgpu::TextureView,
    group: wgpu::BindGroup,
    /// The clouds of the reactive environments (light, and how much shows through).
    air: wgpu::TextureView,
    air_group: wgpu::BindGroup,
}

/// Pipelines of the clouds in front of the skies.
struct Air {
    /// March them into their own texture.
    march: wgpu::RenderPipeline,
    /// Lay that over the sky.
    over: wgpu::RenderPipeline,
    /// Both at once, for the all-round map.
    around: wgpu::RenderPipeline,
}

/// Rows of the draw table before the items: six skies, then the clouds.
const SKY_ROWS: usize = 7;

/// Pipelines and buffers of every world.
pub struct World {
    skies: Vec<wgpu::RenderPipeline>,
    air: Air,
    /// Per sample count: (samples, one pipeline per item).
    scene: Vec<(u32, Vec<wgpu::RenderPipeline>)>,
    args_pipeline: wgpu::ComputePipeline,
    args_group: wgpu::BindGroup,
    args: wgpu::Buffer,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// By detail, then the all-round map's.
    params: [wgpu::BindGroup; 4],
    env: wgpu::TextureView,
    tex_layout: wgpu::BindGroupLayout,
    clamp: wgpu::Sampler,
    param_layout: wgpu::BindGroupLayout,
    /// Pipelines of the motion pass, by item.
    motion: Vec<(usize, wgpu::RenderPipeline)>,
    targets: Option<Targets>,
    detail: usize,
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    data: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    let b = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (data.len() as u64).next_multiple_of(4).max(16),
        usage,
        mapped_at_creation: true,
    });
    if let Ok(mut m) = b.slice(..data.len() as u64).get_mapped_range_mut() {
        m.copy_from_slice(data);
    }
    b.unmap();
    b
}

fn texture_entry(binding: u32, dim: wgpu::TextureViewDimension) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: dim,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn buffer_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BufferBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn sky_texture(device: &wgpu::Device, label: &str, size: [u32; 2]) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// A tileable volume of cloud noise, made on the GPU once.
fn noise_volume(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: NOISE_N,
        height: NOISE_N,
        depth_or_array_layers: NOISE_N,
    };
    let view = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("world noise"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: HDR,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default());
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("world noise"),
        source: wgpu::ShaderSource::Wgsl(NOISE.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("world noise"),
        layout: None,
        module: &module,
        entry_point: Some("cs_noise"),
        compilation_options: Default::default(),
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("world noise"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(NOISE_N / 4, NOISE_N / 4, NOISE_N / 4);
    }
    queue.submit([encoder.finish()]);
    view
}

struct SceneLook<'a> {
    layout: &'a wgpu::PipelineLayout,
    modules: &'a [wgpu::ShaderModule],
}

fn scene_pipeline(
    device: &wgpu::Device,
    look: &SceneLook<'_>,
    it: &Item,
    samples: u32,
) -> wgpu::RenderPipeline {
    let premultiplied = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    let module = &look.modules[it.source];
    let constants = [("MSAA", f64::from(u8::from(samples > 1)))];
    let options = wgpu::PipelineCompilationOptions {
        constants: &constants,
        ..Default::default()
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(it.name),
        layout: Some(look.layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(&format!("vs_{}", it.name)),
            compilation_options: options.clone(),
            buffers: it.shape.buffers(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(it.blend == Blend::Solid),
            depth_compare: Some(if it.blend == Blend::Solid {
                wgpu::CompareFunction::Greater
            } else {
                wgpu::CompareFunction::GreaterEqual
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            // Big objects come and go sample by sample.
            alpha_to_coverage_enabled: samples > 1 && it.blend == Blend::Solid,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(&format!("fs_{}", it.name)),
            compilation_options: options.clone(),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR,
                blend: (it.blend == Blend::Glow).then_some(wgpu::BlendState {
                    color: premultiplied,
                    alpha: premultiplied,
                }),
                write_mask: wgpu::ColorWrites::COLOR,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl World {
    /// Build pipelines for scene passes with each of `samples` samples per pixel (targets: `frame::HDR`
    /// colour, `frame::DEPTH` depth).
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &FrameLayout,
        samples: &[u32],
    ) -> World {
        let noise = noise_volume(device, queue);
        let sampler = |label, u, v| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: u,
                address_mode_v: v,
                address_mode_w: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        let (wrap, edge) = (wgpu::AddressMode::Repeat, wgpu::AddressMode::ClampToEdge);
        let repeat = sampler("world repeat", wrap, wrap);
        let clamp = sampler("world around", wrap, edge);
        let param_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world params"),
            entries: &[
                texture_entry(0, wgpu::TextureViewDimension::D3),
                sampler_entry(1),
                buffer_entry(
                    2,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::BufferBindingType::Uniform,
                ),
            ],
        });
        let param = |detail: u32, env: u32| {
            let b = buffer(
                device,
                "world params",
                bytemuck::bytes_of(&[detail, env, 0, 0]),
                wgpu::BufferUsages::UNIFORM,
            );
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("world params"),
                layout: &param_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&noise),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&repeat),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: b.as_entire_binding(),
                    },
                ],
            })
        };
        let params = [param(0, 0), param(1, 0), param(2, 0), param(0, 1)];
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world skies"),
            entries: &[
                texture_entry(0, wgpu::TextureViewDimension::D2),
                texture_entry(1, wgpu::TextureViewDimension::D2),
                sampler_entry(2),
            ],
        });

        let modules: Vec<_> = SOURCES
            .iter()
            .map(|(label, src)| {
                #[cfg(test)]
                let src = &tests::variant(src);
                shader(device, label, &[COMMON, REACT, src])
            })
            .collect();
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world sky"),
            bind_group_layouts: &[Some(&frame.layout), Some(&param_layout)],
            immediate_size: 0,
        });
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let skies = modules[..6]
            .iter()
            .map(|module| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("world sky"),
                    layout: Some(&sky_layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs_sky"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some("fs_sky"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: HDR,
                            blend: Some(wgpu::BlendState {
                                color: add,
                                alpha: add,
                            }),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            })
            .collect();
        let air = {
            let over = Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::SrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::SrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
            });
            let over_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("world air over"),
                bind_group_layouts: &[Some(&frame.layout), Some(&param_layout), Some(&tex_layout)],
                immediate_size: 0,
            });
            let pipeline = |layout, entry, blend| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("world air"),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module: &modules[8],
                        entry_point: Some("vs_sky"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &modules[8],
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: HDR,
                            blend,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            };
            Air {
                march: pipeline(&sky_layout, "fs_air", None),
                over: pipeline(&over_layout, "fs_over", over),
                around: pipeline(&sky_layout, "fs_air", over),
            }
        };
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world scene"),
            bind_group_layouts: &[Some(&frame.layout), Some(&param_layout), Some(&tex_layout)],
            immediate_size: 0,
        });
        let look = SceneLook {
            layout: &scene_layout,
            modules: &modules,
        };
        let scene = samples
            .iter()
            .map(|&n| {
                let all = ITEMS
                    .iter()
                    .map(|it| scene_pipeline(device, &look, it, n))
                    .collect();
                (n, all)
            })
            .collect();

        // Meshes share one vertex and one index buffer.
        let mut mesh = Mesh::default();
        let mut ranges = Vec::new();
        for (shape, m) in koi_mesh::build()
            .into_iter()
            .chain([(Shape::Ship, ship_mesh::build())])
        {
            let (base, first) = (mesh.verts.len() as u32, mesh.index.len() as u32);
            mesh.verts.extend(m.verts);
            mesh.index.extend(m.index.iter().map(|i| i + base));
            ranges.push((shape, first, m.index.len() as u32));
        }
        let first = mesh.index.len() as u32;
        let across = WEDGE[0] + 1;
        for ring in 0..WEDGE[1] {
            for k in 0..WEDGE[0] {
                let a = ring * across + k;
                let b = a + across;
                mesh.index.extend([a, a + 1, b, b, a + 1, b + 1]);
            }
        }
        ranges.push((Shape::Wedge, first, mesh.index.len() as u32 - first));
        let vertices = buffer(
            device,
            "world vertices",
            bytemuck::cast_slice(&mesh.verts),
            wgpu::BufferUsages::VERTEX,
        );
        let indices = buffer(
            device,
            "world indices",
            bytemuck::cast_slice(&mesh.index),
            wgpu::BufferUsages::INDEX,
        );

        // What to draw, for the compute pass: the skies first, then the items.
        let mut table: Vec<[u32; 8]> = (0..6).map(|k| [3, 0, 1 << k, 0, 1, 1, 1, 0]).collect();
        table.push([3, 0, 63, 2, 1, 1, 1, 0]);
        debug_assert_eq!(table.len(), SKY_ROWS);
        for it in ITEMS {
            let (n, first) = match it.shape {
                Shape::Free(n) => (n, 0),
                s => ranges
                    .iter()
                    .find(|r| r.0 == s)
                    .map_or((0, 0), |r| (r.2, r.1)),
            };
            let [a, b, c] = it.count;
            table.push([
                n,
                first,
                it.worlds,
                u32::from(it.reveal) + u32::from(it.reactive),
                a,
                b,
                c,
                0,
            ]);
        }
        let table_buffer = buffer(
            device,
            "world table",
            bytemuck::cast_slice(&table),
            wgpu::BufferUsages::STORAGE,
        );
        let args = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("world draws"),
            size: (table.len() * 20) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        let compute = wgpu::ShaderStages::COMPUTE;
        let args_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world draws"),
            entries: &[
                buffer_entry(
                    0,
                    compute,
                    wgpu::BufferBindingType::Storage { read_only: true },
                ),
                buffer_entry(
                    1,
                    compute,
                    wgpu::BufferBindingType::Storage { read_only: false },
                ),
            ],
        });
        let module = shader(device, "world draws", &[ARGS]);
        let args_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("world draws"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("world draws"),
                    bind_group_layouts: &[Some(&frame.layout), Some(&args_layout)],
                    immediate_size: 0,
                }),
            ),
            module: &module,
            entry_point: Some("cs_args"),
            compilation_options: Default::default(),
            cache: None,
        });
        let args_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world draws"),
            layout: &args_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: table_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: args.as_entire_binding(),
                },
            ],
        });
        World {
            skies,
            air,
            scene,
            args_pipeline,
            args_group,
            args,
            vertices,
            indices,
            params,
            env: sky_texture(device, "world around", ENV),
            tex_layout,
            clamp,
            param_layout,
            motion: Vec::new(),
            targets: None,
            detail: 2,
        }
    }

    /// Compile what [`World::draw_motion`] needs. `last` = layout of group 3.
    pub fn build_motion(
        &mut self,
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        last: &wgpu::BindGroupLayout,
    ) {
        if !self.motion.is_empty() {
            return;
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world motion"),
            bind_group_layouts: &[
                Some(frame),
                Some(&self.param_layout),
                Some(&self.tex_layout),
                Some(last),
            ],
            immediate_size: 0,
        });
        for (k, (label, src)) in SOURCES.iter().enumerate() {
            let names: Vec<_> = ITEMS
                .iter()
                .filter(|it| it.source == k)
                .filter(|it| MOVING.contains(&it.name) || RIDING.contains(&it.name))
                .map(|it| it.name)
                .collect();
            if names.is_empty() {
                continue;
            }
            let module = motion::module(device, label, &[COMMON, REACT, src], &names);
            for (i, it) in ITEMS.iter().enumerate() {
                if it.source == k && names.contains(&it.name) {
                    let pipe = motion::Pipe {
                        name: it.name,
                        module: &module,
                        layout: &layout,
                        buffers: it.shape.buffers(),
                        cull: false,
                        exact: false,
                    };
                    self.motion.push((i, motion::pipeline(device, &pipe)));
                }
            }
        }
    }

    /// Draw what moves by itself into the motion pass. `heaving` = the land does.
    pub fn draw_motion(&self, pass: &mut wgpu::RenderPass<'_>, frame: &FrameBind, heaving: bool) {
        let Some(targets) = &self.targets else { return };
        pass.set_bind_group(0, &frame.group, &[]);
        pass.set_bind_group(1, &self.params[self.detail], &[]);
        pass.set_bind_group(2, &targets.group, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for (i, pipeline) in &self.motion {
            if !heaving && RIDING.contains(&ITEMS[*i].name) {
                continue;
            }
            pass.set_pipeline(pipeline);
            self.draw_item(pass, *i);
        }
    }

    fn draw_item(&self, pass: &mut wgpu::RenderPass<'_>, i: usize) {
        let at = (i + SKY_ROWS) as u64 * 20;
        if matches!(ITEMS[i].shape, Shape::Free(_)) {
            pass.draw_indirect(&self.args, at);
        } else {
            pass.draw_indexed_indirect(&self.args, at);
        }
    }

    /// Work before the scene passes (offscreen textures), once per frame.
    /// `size` = pixels of the main view; `detail` = 0 low, 1 medium, 2 high quality.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: &FrameBind,
        size: [u32; 2],
        detail: u32,
        mut timer: Option<&mut Timer>,
    ) {
        self.detail = detail.min(2) as usize;
        // Skies are soft: 1/2 of the size, 1/3 at low.
        let part = if self.detail == 0 { 3 } else { 2 };
        let size = size.map(|v| v.div_ceil(part).max(1));
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            let sky = sky_texture(device, "world sky", size);
            let air = sky_texture(device, "world air", size);
            let group = |view| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("world skies"),
                    layout: &self.tex_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&self.env),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.clamp),
                        },
                    ],
                })
            };
            let (group, air_group) = (group(&sky), group(&air));
            self.targets = Some(Targets {
                size,
                sky,
                group,
                air,
                air_group,
            });
        }
        let Some(targets) = &self.targets else {
            return;
        };
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("world draws"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.args_pipeline);
            pass.set_bind_group(0, &frame.group, &[]);
            pass.set_bind_group(1, &self.args_group, &[]);
            pass.dispatch_workgroups(1, self.detail as u32 + 1, 1);
        }
        let air_at = self.skies.len() as u64 * 20;
        let mut begin = |encoder: &mut wgpu::CommandEncoder, label, view: &_, clear| {
            encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(clear),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    timestamp_writes: timer.as_mut().and_then(|t| t.render(label)),
                    ..Default::default()
                })
                .forget_lifetime()
        };
        {
            // Alpha 1: nothing in the way.
            let mut pass = begin(encoder, "air", &targets.air, wgpu::Color::BLACK);
            pass.set_pipeline(&self.air.march);
            pass.set_bind_group(0, &frame.group, &[]);
            pass.set_bind_group(1, &self.params[self.detail], &[]);
            pass.draw_indirect(&self.args, air_at);
        }
        for (view, params, screen) in [
            (&targets.sky, &self.params[self.detail], true),
            (&self.env, &self.params[3], false),
        ] {
            let mut pass = begin(encoder, "sky", view, wgpu::Color::TRANSPARENT);
            pass.set_bind_group(0, &frame.group, &[]);
            pass.set_bind_group(1, params, &[]);
            for (i, p) in self.skies.iter().enumerate() {
                pass.set_pipeline(p);
                pass.draw_indirect(&self.args, i as u64 * 20);
            }
            if screen {
                pass.set_pipeline(&self.air.over);
                pass.set_bind_group(2, &targets.air_group, &[]);
            } else {
                pass.set_pipeline(&self.air.around);
            }
            pass.draw_indirect(&self.args, air_at);
        }
    }

    /// Draw into a scene pass after the opaque stone: objects first (depth-tested), then the sky behind
    /// everything (at the far plane, depth 0, compare `GreaterEqual`), then glowing additive parts.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, frame: &FrameBind, samples: u32) {
        let (Some(targets), Some((_, pipelines))) = (
            &self.targets,
            self.scene.iter().find(|(n, _)| *n == samples),
        ) else {
            return;
        };
        pass.set_bind_group(0, &frame.group, &[]);
        pass.set_bind_group(1, &self.params[self.detail], &[]);
        pass.set_bind_group(2, &targets.group, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for (i, p) in pipelines.iter().enumerate() {
            #[cfg(test)]
            if !tests::ONLY.with(|o| o.get().is_none_or(|k| k == i)) {
                continue;
            }
            pass.set_pipeline(p);
            self.draw_item(pass, i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{FrameUniform, View};
    use osc_core::VoiceFrame;
    use osc_core::cathedral::{CathedralState, World as Kind};

    const SIZE: [u32; 2] = [64, 40];
    thread_local! {
        /// Diagnosis: draw only this item.
        pub static ONLY: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    }

    /// Draw one frame and give back every colour channel.
    fn draw(gpu: &(wgpu::Device, wgpu::Queue), world: &mut World, s: &CathedralState) -> Vec<f32> {
        let (device, queue) = gpu;
        let layout = FrameLayout::new(device);
        let bind = layout.bind(device);
        let view = View::camera(s, 1.6);
        bind.write(
            queue,
            &FrameUniform::pack(s, &VoiceFrame::default(), &view, SIZE),
        );
        let texture = |format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: SIZE[0],
                    height: SIZE[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let (color, depth) = (texture(HDR), texture(DEPTH));
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(SIZE[1]) * 512,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        world.prepare(device, &mut encoder, &bind, SIZE, 0, None);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.create_view(&Default::default()),
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            world.draw(&mut pass, &bind, 1);
        }
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(512),
                    rows_per_image: None,
                },
            },
            color.size(),
        );
        queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range().expect("mapped");
        data.chunks(8)
            .flat_map(|c| [0, 2, 4].map(|k| u16::from_le_bytes([c[k], c[k + 1]])))
            .map(|b| {
                let (e, m) = (i32::from((b >> 10) & 31), f32::from(b & 1023) / 1024.0);
                match e {
                    0 => 0.0,
                    31 => f32::NAN,
                    _ => (1.0 + m) * 2f32.powi(e - 15),
                }
            })
            .collect()
    }

    #[test]
    fn every_world_draws_light_and_no_nan() {
        // Without a GPU there is nothing to check.
        let Ok((device, queue, _)) = crate::offscreen::open() else {
            return;
        };
        let layout = FrameLayout::new(&device);
        let mut world = World::new(&device, &queue, &layout, &[1, 4]);
        let gpu = (device, queue);
        for kind in Kind::ALL {
            let mut s = CathedralState::default();
            let w = &mut s.world;
            (w.kind, w.next, w.level, w.reveal) = (kind, kind, 1.0, 1.0);
            (w.phase, w.kick, w.snare, w.bass) = (31.0, 0.7, 0.7, 0.5);
            let px = draw(&gpu, &mut world, &s);
            assert!(px.iter().all(|v| v.is_finite()), "{kind:?}");
            let mean = px.iter().sum::<f32>() / px.len() as f32;
            assert!((0.005..0.6).contains(&mean), "{kind:?}: mean {mean}");
            s.world.level = 0.0;
            let px = draw(&gpu, &mut world, &s);
            assert!(px.iter().all(|&v| v == 0.0), "{kind:?} at level 0");
        }
    }

    /// Diagnosis: the city's shader with the parts named in `VARIANT` taken out.
    pub fn variant(src: &str) -> String {
        let mut out = src.to_owned();
        let names = std::env::var("VARIANT").unwrap_or_default();
        if !src.contains("fn vs_city(") {
            return out;
        }
        let react = "if react() > 0.0 {";
        for name in names.split('+') {
            // (after this, the first of this, becomes this)
            let (after, from, to) = match name {
                "fs" => (
                    "fn fs_city(",
                    "    let cover",
                    "    return vec4<f32>(v.n, 1.0);\n    let cover",
                ),
                "tune" => ("fn vs_city(", "let t = tune(b);", "var t: Tune;"),
                "plot1" => ("fn plot(", react, "if react() > 9.0 {"),
                "plot2" => ("o.rest = o.front;", react, "if react() > 9.0 {"),
                "hang" => ("fn hang_radius(", react, "if react() > 9.0 {"),
                "stack" => ("fn stack_of(", react, "if react() > 9.0 {"),
                "rock" => ("fn rock_at(", react, "if react() > 9.0 {"),
                "rib" => ("fn rib(", react, "if react() > 9.0 {"),
                "relief" => ("fn relief(", react, "if react() > 9.0 {"),
                "playing" => (
                    "fn fs_city(",
                    "let on = playing(",
                    "let on = 0.0 * playing(",
                ),
                "windows" => (
                    "fn fs_city(",
                    "if react() <= 0.0 ||",
                    "if react() <= 9.0 ||",
                ),
                "ring_only" => (
                    "fn vs_city(",
                    "let b = city_box(i);",
                    "let b = city_box(i % 170u);",
                ),
                "street_only" => (
                    "fn vs_city(",
                    "let b = city_box(i);",
                    "let b = city_box(170u + i % 2304u);",
                ),
                "hang_only" => (
                    "fn vs_city(",
                    "let b = city_box(i);",
                    "let b = city_box(2474u + i % 768u);",
                ),
                "far_only" => (
                    "fn vs_city(",
                    "let b = city_box(i);",
                    "let b = city_box(3242u + i % 4800u);",
                ),
                _ => continue,
            };
            let at = out.find(after).expect(after);
            let k = at + out[at..].find(from).expect(from);
            out.replace_range(k..k + from.len(), to);
        }
        out
    }

    /// Temporary: what of the Undercity's buildings hangs on Windows' software renderer.
    #[test]
    #[ignore = "diagnosis, run by diagnose.yml"]
    fn diagnose_undercity() {
        let Ok((device, queue, _)) = crate::offscreen::open() else {
            eprintln!("no adapter");
            return;
        };
        let layout = FrameLayout::new(&device);
        let mut world = World::new(&device, &queue, &layout, &[1]);
        let gpu = (device, queue);
        let mut s = CathedralState::default();
        let w = &mut s.world;
        (w.kind, w.next, w.level, w.reveal) = (Kind::Undercity, Kind::Undercity, 1.0, 1.0);
        let l = &mut s.land;
        (l.travel, l.hue, l.bands, l.glow) = (37.0, 0.4, [1.0; 8], 1.0);
        let amount = std::env::var("AMOUNT").map_or(1.0, |v| v.parse().unwrap());
        (l.amount, l.height) = (amount, 1.5);
        ONLY.with(|o| o.set(ITEMS.iter().position(|it| it.name == "city")));
        for _ in 0..2 {
            let t = std::time::Instant::now();
            let px = draw(&gpu, &mut world, &s);
            let nan = px.iter().filter(|v| !v.is_finite()).count();
            let mean = px.iter().sum::<f32>() / px.len() as f32;
            eprintln!(
                "  drawn in {:?}, mean {mean}, not finite {nan}",
                t.elapsed()
            );
        }
        eprintln!("  DONE");
    }

    #[test]
    fn the_reactive_land_shows_and_stays_finite() {
        use osc_core::cathedral::{LandShape, LandShock};
        let Ok((device, queue, _)) = crate::offscreen::open() else {
            return;
        };
        let layout = FrameLayout::new(&device);
        let mut world = World::new(&device, &queue, &layout, &[1]);
        let gpu = (device, queue);
        for kind in Kind::ALL {
            let mut s = CathedralState::default();
            let w = &mut s.world;
            (w.kind, w.next, w.level, w.reveal) = (kind, kind, 1.0, 1.0);
            let bare = draw(&gpu, &mut world, &s);
            let l = &mut s.land;
            (l.travel, l.hue, l.bands, l.glow) = (37.0, 0.4, [1.0; 8], 1.0);
            // Everything set, but the toggle off: nothing changes.
            assert!(draw(&gpu, &mut world, &s) == bare, "{kind:?} off");
            (s.land.amount, s.land.height) = (1.0, 1.5);
            for shape in [
                LandShape::Calm,
                LandShape::Swell,
                LandShape::Peaks,
                LandShape::Canyon,
                LandShape::Rings,
                LandShape::Vortex,
            ] {
                (s.land.a, s.land.b) = (shape, shape);
                s.land.shocks[0] = LandShock {
                    radius: 90.0,
                    level: 1.0,
                    width: 15.0,
                    hue: 0.2,
                };
                let px = draw(&gpu, &mut world, &s);
                assert!(px.iter().all(|v| v.is_finite()), "{kind:?} {shape:?}");
                let mean = px.iter().sum::<f32>() / px.len() as f32;
                assert!((0.005..0.9).contains(&mean), "{kind:?} {shape:?}: {mean}");
                assert!(px != bare, "{kind:?} {shape:?} shows nothing");
            }
            s.world.level = 0.0;
            let px = draw(&gpu, &mut world, &s);
            assert!(px.iter().all(|&v| v == 0.0), "{kind:?} at level 0");
        }
    }
}
