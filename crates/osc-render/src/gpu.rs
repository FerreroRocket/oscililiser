//! The wgpu renderer: two-component HDR phosphor accumulation, beam pass, mip-chain bloom,
//! CRT post and tonemap.
//!
//! Per frame:
//! 1. **accumulate** (both Rgba16Float phosphor targets via MRT): decay by `exp(−dt/τ)`, then add the beam segments.
//! 2. **bloom**: downsample (fast + slow) through `bloom_levels` half-size levels, then tent-upsample back up, additively.
//! 3. **crt**: curvature, chromatic aberration, bloom/halation/haze, scanlines, mask, vignette, grain, strobe, tonemap.

use crate::depth::{Eye, Layer, Layers};
use crate::elements::Elements;
use crate::shaders::ShaderSource;
use crate::stage::{self, StageLuminance, StagePack, StageQuality, StageTier};
use crate::trace::{self, Segment, View};
use crate::vector::{self, VectorRig, VectorStats};
use bytemuck::{Pod, Zeroable};
use osc_core::config::{RenderConfig, ShowQuality, StageRenderConfig, StereoMode};
use osc_core::stereo::{self, Place, Stereo};
use osc_core::{ElementSlot, SceneParams, Waveform};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Room for this many beam segments at first.
const SEGMENTS: usize = 8192;
/// `SCANLINE_COUNT` in crt.wgsl.
const SCANLINES: f32 = 300.0;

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
    stage_bloom: f32,
    origin: [f32; 2],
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
        stage_bloom: f32,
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
            // Edge overlay: no stage glow (it would tint the band evenly); beams only.
            stage_bloom: if edge_overlay {
                0.0
            } else if stage_bloom.is_finite() {
                stage_bloom.clamp(0.0, 2.0)
            } else {
                0.5
            },
            origin: [0.0; 2],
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
    /// The stage-light target and the groups that read it, for the current tier (created on first use).
    stage: Option<StageTarget>,
}

/// The reduced-resolution stage-light target and the bind groups that composite it.
struct StageTarget {
    tier: StageTier,
    size: [u32; 2],
    view: wgpu::TextureView,
    /// Bloom's first downsample, reading (fast, slow, stage).
    down_first: wgpu::BindGroup,
    /// CRT, reading the stage light too.
    crt: wgpu::BindGroup,
    /// The luminance reduction, reading the stage target.
    lum: wgpu::BindGroup,
}

/// Luminance read-back slot states.
const SLOT_FREE: u8 = 0;
const SLOT_COPIED: u8 = 1;
const SLOT_MAPPING: u8 = 2;
const SLOT_READY: u8 = 3;

struct LumSlot {
    /// Which eye's picture it measures.
    eye: usize,
    buf: wgpu::Buffer,
    state: Arc<AtomicU8>,
    frame: u64,
    master: f32,
}

/// GPU resources of the stage pass that don't depend on the output size.
struct StageGpu {
    bgl: wgpu::BindGroupLayout,
    lum_bgl: wgpu::BindGroupLayout,
    cones: wgpu::Buffer,
    rays: wgpu::Buffer,
    noise_sampler: wgpu::Sampler,
    lum_target: wgpu::Texture,
    lum_view: wgpu::TextureView,
    slots: Vec<LumSlot>,
    pack: StagePack,
    quality: StageQuality,
    look: StageRenderConfig,
    /// Stage passes rendered (diagnostics, tests).
    passes: u64,
    frame: u64,
    report: StageLuminance,
    report_frame: u64,
    noise: wgpu::Texture,
    noise_uploaded: bool,
}

/// Format of the luminance-report grid (32 texels × 8 bytes = one 256-byte copy row).
const LUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

struct Pipelines {
    decay: wgpu::RenderPipeline,
    beam: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    crt: wgpu::RenderPipeline,
    stage: wgpu::RenderPipeline,
    lum: wgpu::RenderPipeline,
}

/// Everything that is one eye's own: its phosphor above all, whose trails are where that eye saw the beam.
struct Picture {
    frame: wgpu::Buffer,
    frame_bg: wgpu::BindGroup,
    stage: wgpu::Buffer,
    stage_bg: wgpu::BindGroup,
    targets: Option<Targets>,
    segment_buf: wgpu::Buffer,
    segment_capacity: usize,
}

/// The renderer. Create once per device; call [`Renderer::resize`] before rendering.
pub struct Renderer {
    target_format: wgpu::TextureFormat,
    encode_srgb: bool,
    bloom_levels: u32,
    shaders: ShaderSource,
    frame_bgl: wgpu::BindGroupLayout,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    black: wgpu::TextureView,
    pipelines: Pipelines,
    /// The window's size, px.
    window: Option<[u32; 2]>,
    stereo: Stereo,
    /// One, or two in 3D.
    pictures: Vec<Picture>,
    /// The flat segments of this frame, the same for both eyes, and their depths.
    flat: Vec<Segment>,
    layers: Layers,
    segments: Vec<Segment>,
    elements: Elements,
    scope_points: Vec<[f32; 2]>,
    edge_overlay: bool,
    stage: StageGpu,
    vector_stats: VectorStats,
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
                tex_entry(5),
            ],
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
        let stage = StageGpu::new(device, config.stage.clone());
        let pipelines = build_pipelines(
            device,
            &shaders,
            &frame_bgl,
            &tex_bgl,
            &stage.bgl,
            &stage.lum_bgl,
            target_format,
        )?;
        let pictures = vec![Picture::new(device, &frame_bgl, &stage)];
        Ok(Renderer {
            target_format,
            encode_srgb: !target_format.is_srgb(),
            bloom_levels: config.bloom_levels.clamp(1, 8),
            shaders,
            frame_bgl,
            tex_bgl,
            sampler,
            black: hdr_texture(device, "black", 1, 1),
            pipelines,
            window: None,
            stereo: Stereo::default(),
            pictures,
            flat: Vec::with_capacity(SEGMENTS),
            layers: Layers::default(),
            segments: Vec::with_capacity(SEGMENTS),
            elements: Elements::default(),
            scope_points: Vec::new(),
            edge_overlay: false,
            stage,
            vector_stats: VectorStats::default(),
        })
    }

    /// Phase 14: the stage-light quality setting. `Auto` starts from the adapter (see
    /// [`StageTier::for_adapter`]) and then follows [`Renderer::report_frame_time`].
    pub fn set_stage_quality(&mut self, mode: ShowQuality, adapter: &wgpu::AdapterInfo) {
        let tier = StageTier::for_adapter(adapter.device_type, &adapter.name);
        self.stage.quality = StageQuality::new(mode, tier, self.stage.look.auto_target_fps);
    }

    /// Feed a measured frame time (seconds) to the `auto` quality controller. Returns the new tier when
    /// it changed (the stage target is recreated on the next frame).
    pub fn report_frame_time(&mut self, frame_s: f32) -> Option<StageTier> {
        self.stage.quality.report_frame_time(frame_s)
    }

    /// The stage-light tier in use.
    pub fn stage_tier(&self) -> StageTier {
        self.stage.quality.tier()
    }

    /// The stage look (`[render.stage]`), e.g. after a settings hot reload.
    pub fn set_stage_look(&mut self, look: &StageRenderConfig) {
        self.stage.look = look.clone();
    }

    /// The latest measured stage-light luminance (a few frames late; `age` says how many). Feed it to
    /// [`crate::stage::cap_master`] to keep the light show within the flash rules (docs/history/PHASE14A.md).
    pub fn stage_luminance(&self) -> StageLuminance {
        let mut r = self.stage.report;
        if r.age > 0 {
            r.age = (self.stage.frame - self.stage.report_frame).max(1) as u32;
        }
        r
    }

    /// Pick up finished luminance read-backs now (normally done at the start of each render). For
    /// offscreen use after a device poll.
    pub fn collect_stage_luminance(&mut self) {
        self.stage.collect_luminance();
    }

    /// What the last frame drew of the rig as phosphor vectors (Phase 14C).
    pub fn vector_stats(&self) -> VectorStats {
        self.vector_stats
    }

    /// Laser rays the last stage pass drew in the haze (0 in Hybrid style, where lasers are vectors).
    pub fn stage_rays(&self) -> usize {
        self.stage.pack.rays.len()
    }

    /// How many stage passes have been rendered (0 while there is no rig).
    pub fn stage_passes(&self) -> u64 {
        self.stage.passes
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
                &self.stage.bgl,
                &self.stage.lum_bgl,
                self.target_format,
            )
            .map(|p| self.pipelines = p),
        )
    }

    /// Edge mode on a transparent overlay window: only a frame band around the screen is drawn, with
    /// premultiplied alpha (configure the surface with `CompositeAlphaMode::PreMultiplied`); no curvature
    /// or vignette. Pair with `Controls::edge_mode` in the Director.
    pub fn set_edge_overlay(&mut self, on: bool) {
        self.edge_overlay = on;
    }

    /// Clear the phosphor (e.g. after a seek).
    pub fn clear(&mut self) {
        for t in self.pictures.iter_mut().filter_map(|p| p.targets.as_mut()) {
            t.needs_clear = true;
        }
        self.elements.reset();
    }

    /// Stereoscopic 3D (`render.stereo…`; `screen` is `stereo_screen`). Edge mode has none. A new mode starts
    /// with dark phosphor, a new strength doesn't.
    pub fn set_stereo(&mut self, stereo: Stereo) {
        self.stereo = stereo;
    }

    /// What was asked for with [`Renderer::set_stereo`].
    pub fn stereo(&self) -> Stereo {
        self.stereo
    }

    fn mode(&self) -> StereoMode {
        if self.edge_overlay {
            StereoMode::Off
        } else {
            self.stereo.mode
        }
    }

    /// (Re)create the accumulators and bloom chain for a target of `width` × `height`.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        self.window = Some([width.max(1), height.max(1)]);
        self.fit(device);
    }

    /// Make the pictures match the window and the 3D. A squeezed picture is drawn in full and squeezed last.
    fn fit(&mut self, device: &wgpu::Device) {
        let window = self.window.expect("call resize() before render()");
        let mode = self.mode();
        let count = if mode == StereoMode::Off { 1 } else { 2 };
        if self.pictures.len() != count {
            self.pictures.truncate(count);
            while self.pictures.len() < count {
                self.pictures
                    .push(Picture::new(device, &self.frame_bgl, &self.stage));
            }
            // Both start from the same dark.
            for p in &mut self.pictures {
                p.targets = None;
            }
        }
        let size = match mode {
            StereoMode::CrossEye | StereoMode::Parallel => {
                let [_, _, w, h] = stereo::places(mode, window)[0];
                [w, h]
            }
            _ => window,
        };
        for i in 0..count {
            if self.pictures[i].targets.as_ref().map(|t| t.size) != Some(size) {
                self.pictures[i].targets = Some(self.new_targets(device, size));
            }
        }
    }

    fn new_targets(&self, device: &wgpu::Device, size: [u32; 2]) -> Targets {
        let fast = hdr_texture(device, "phosphor fast", size[0], size[1]);
        let slow = hdr_texture(device, "phosphor slow", size[0], size[1]);
        // Stop before levels get smaller than a few pixels.
        let max_levels = (size[0].min(size[1]) as f32).log2().floor() as u32 - 2;
        let levels = self.bloom_levels.min(max_levels.max(1));
        let bloom: Vec<wgpu::TextureView> = (1..=levels)
            .map(|i| hdr_texture(device, "bloom", size[0] >> i, size[1] >> i))
            .collect();
        let group = |views: [&wgpu::TextureView; 5]| {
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
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(views[4]),
                    },
                ],
            })
        };
        let black = &self.black;
        let down_first = group([&fast, &slow, black, black, black]);
        let down = (0..bloom.len() - 1)
            .map(|i| group([&bloom[i], black, black, black, black]))
            .collect();
        let up = (0..bloom.len() - 1)
            .map(|i| group([&bloom[i + 1], black, black, black, black]))
            .collect();
        // Halation/haze read a deep level (≈1/16 size): very wide, soft.
        let halo = &bloom[(bloom.len() - 1).min(3)];
        let crt = group([&fast, &slow, &bloom[0], halo, black]);
        Targets {
            size,
            fast,
            slow,
            bloom,
            down_first,
            down,
            up,
            crt,
            needs_clear: true,
            stage: None,
        }
    }

    /// Create (or re-create, after a tier change) the stage target and its bind groups.
    fn ensure_stage_target(&mut self, device: &wgpu::Device, picture: usize) {
        let tier = self.stage.quality.tier();
        let Some(t) = self.pictures[picture].targets.as_mut() else {
            return;
        };
        if t.stage.as_ref().is_some_and(|s| s.tier == tier) {
            return;
        }
        let div = tier.divisor();
        let size = [
            t.size[0].div_ceil(div).max(1),
            t.size[1].div_ceil(div).max(1),
        ];
        let view = hdr_texture(device, "stage light", size[0], size[1]);
        let group = |views: [&wgpu::TextureView; 5]| {
            let mut entries: Vec<wgpu::BindGroupEntry> = views
                .iter()
                .enumerate()
                .map(|(i, v)| wgpu::BindGroupEntry {
                    binding: if i < 4 { i as u32 } else { 5 },
                    resource: wgpu::BindingResource::TextureView(v),
                })
                .collect();
            entries.push(wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("textures + stage"),
                layout: &self.tex_bgl,
                entries: &entries,
            })
        };
        let black = &self.black;
        let halo = &t.bloom[(t.bloom.len() - 1).min(3)];
        let down_first = group([&t.fast, &t.slow, black, black, &view]);
        let crt = group([&t.fast, &t.slow, &t.bloom[0], halo, &view]);
        let lum = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stage luminance"),
            layout: &self.stage.lum_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        t.stage = Some(StageTarget {
            tier,
            size,
            view,
            down_first,
            crt,
            lum,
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
        self.stage.frame += 1;
        self.stage.collect_luminance();
        if !self.stage.noise_uploaded {
            self.stage.upload_noise(queue);
        }
        self.fit(device);
        let stage_on = stage::stage_wanted(&scene.rig);
        let window = self.window.unwrap_or([1, 1]);
        let mode = self.mode();
        let places = stereo::places(mode, window);
        if stage_on {
            for i in 0..places.len() {
                self.ensure_stage_target(device, i);
            }
        }
        let Some([w, h]) = self.pictures[0].targets.as_ref().map(|t| t.size) else {
            return;
        };
        let view = View {
            width: w as f32,
            height: h as f32,
        };
        trace::build_with_scope(scene, wave, view, &mut self.flat, &mut self.scope_points);
        self.elements.update(scene, &self.scope_points);
        self.layers.reset(Layer::Relief(1.0));
        self.elements.build_layered(
            scene,
            &self.scope_points,
            view.width,
            view.height,
            &mut self.flat,
            &mut self.layers,
        );
        for (i, &place) in places.iter().enumerate() {
            let eye = match mode {
                StereoMode::Off => Eye::default(),
                _ => Eye {
                    far: self.stereo.far(i),
                    screen: self.stereo.screen.clamp(0.3, 1.5),
                },
            };
            self.picture(device, queue, encoder, target, scene, (i, place, eye));
        }
        let stage_free = |s: &LumSlot| s.state.load(Ordering::Acquire) == SLOT_FREE;
        if !stage_on && self.stage.slots.iter().all(stage_free) {
            // No stage light: it adds nothing.
            self.stage.report = StageLuminance {
                age: 1,
                ..StageLuminance::default()
            };
            self.stage.report_frame = self.stage.frame;
        }
    }

    /// Draw one eye's picture into its place.
    fn picture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene: &SceneParams,
        (index, place, eye): (usize, Place, Eye),
    ) {
        let squeezed_lines = self.mode() == StereoMode::TopBottom;
        let own = &mut self.pictures[index];
        let Some(t) = own.targets.as_mut() else {
            return;
        };
        let stage_on = stage::stage_wanted(&scene.rig);
        let mut uniform = FrameUniform::new(
            scene,
            t.size,
            self.encode_srgb,
            self.edge_overlay,
            self.stage.look.bloom,
        );
        uniform.origin = [place[0] as f32, place[1] as f32];
        if squeezed_lines {
            // Scanlines need rows of pixels to be drawn with; too few would make bands instead.
            uniform.scanlines *= ((place[3] as f32 / SCANLINES - 1.5) / 1.5).clamp(0.0, 1.0);
        }
        queue.write_buffer(&own.frame, 0, bytemuck::bytes_of(&uniform));
        let size = [t.size[0] as f32, t.size[1] as f32];
        self.segments.clear();
        self.layers.seen(&self.flat, eye, size, &mut self.segments);
        // Phase 14C: the rig as phosphor vectors (Scope: everything; Hybrid: the lasers).
        self.vector_stats = VectorRig::build_for(
            &scene.rig,
            vector::vector_parts(&scene.rig),
            scene.beam.k,
            size,
            eye,
            &mut self.segments,
        );
        // Phase 15: the Oscilliscape.
        if scene.scape.active {
            crate::scape::build_for(&scene.scape, &scene.beam, size, eye, &mut self.segments);
        }
        if self.segments.len() > own.segment_capacity {
            own.segment_capacity = self.segments.len().next_power_of_two();
            own.segment_buf = segment_buffer(device, own.segment_capacity);
        }
        if !self.segments.is_empty() {
            queue.write_buffer(&own.segment_buf, 0, bytemuck::cast_slice(&self.segments));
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
            pass.set_bind_group(0, &own.frame_bg, &[]);
            pass.set_pipeline(&p.decay);
            pass.draw(0..3, 0..1);
            if !self.segments.is_empty() {
                pass.set_pipeline(&p.beam);
                pass.set_vertex_buffer(0, own.segment_buf.slice(..));
                pass.draw(0..6, 0..self.segments.len() as u32);
            }
        }

        // 1b. stage light: the rig through haze, at the tier's resolution.
        let stage_target = if stage_on { t.stage.as_ref() } else { None };
        if let Some(st) = stage_target {
            let sg = &mut self.stage;
            sg.pack.build(
                &scene.rig,
                &sg.look,
                st.tier,
                t.size[0] as f32 / t.size[1] as f32,
                scene.time,
                (sg.frame % 1024) as u32,
                st.size[1],
                self.edge_overlay,
                stage::stage_draws_lasers(&scene.rig),
            );
            let seen = if eye == Eye::default() {
                sg.pack.uniform
            } else {
                sg.pack
                    .uniform
                    .for_eye(eye, vector::glass(&scene.rig.camera))
            };
            queue.write_buffer(&own.stage, 0, bytemuck::bytes_of(&seen));
            if !sg.pack.cones.is_empty() {
                queue.write_buffer(&sg.cones, 0, bytemuck::cast_slice(&sg.pack.cones));
            }
            if !sg.pack.rays.is_empty() {
                queue.write_buffer(&sg.rays, 0, bytemuck::cast_slice(&sg.pack.rays));
            }
            sg.passes += u64::from(index == 0);
            let pass_to = |encoder: &mut wgpu::CommandEncoder,
                           label: &str,
                           view: &wgpu::TextureView,
                           pipeline: &wgpu::RenderPipeline,
                           group: &wgpu::BindGroup| {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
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
                pass.set_bind_group(0, &own.frame_bg, &[]);
                pass.set_bind_group(1, group, &[]);
                pass.set_pipeline(pipeline);
                pass.draw(0..3, 0..1);
            };
            pass_to(encoder, "stage light", &st.view, &p.stage, &own.stage_bg);
            // Luminance report: reduce to a small grid and copy it out (read back a few frames later).
            if let Some(slot) = sg
                .slots
                .iter_mut()
                .find(|s| s.eye == index && s.state.load(Ordering::Acquire) == SLOT_FREE)
            {
                pass_to(encoder, "stage luminance", &sg.lum_view, &p.lum, &st.lum);
                encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &sg.lum_target,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &slot.buf,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(stage::LUM_GRID[0] * 8),
                            rows_per_image: Some(stage::LUM_GRID[1]),
                        },
                    },
                    wgpu::Extent3d {
                        width: stage::LUM_GRID[0],
                        height: stage::LUM_GRID[1],
                        depth_or_array_layers: 1,
                    },
                );
                slot.frame = sg.frame;
                slot.master = scene.rig.master;
                slot.state.store(SLOT_COPIED, Ordering::Release);
            }
        }
        let (down_first, crt_group) = match stage_target {
            Some(st) => (&st.down_first, &st.crt),
            None => (&t.down_first, &t.crt),
        };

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
            pass.set_bind_group(0, &own.frame_bg, &[]);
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
            down_first,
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

        // 3. CRT post + tonemap into the target, squeezed into its place.
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("crt"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if index == 0 {
                        clear
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [x, y, w, h] = place.map(|v| v as f32);
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        pass.set_bind_group(0, &own.frame_bg, &[]);
        pass.set_bind_group(1, crt_group, &[]);
        pass.set_pipeline(&p.crt);
        pass.draw(0..3, 0..1);
    }
}

impl Picture {
    fn new(device: &wgpu::Device, frame_bgl: &wgpu::BindGroupLayout, stage: &StageGpu) -> Picture {
        let uniform = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let frame = uniform("frame uniform", std::mem::size_of::<FrameUniform>());
        let frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout: frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame.as_entire_binding(),
            }],
        });
        let own = uniform("stage uniform", std::mem::size_of::<stage::StageUniform>());
        Picture {
            frame,
            frame_bg,
            stage_bg: stage.bind(device, &own),
            stage: own,
            targets: None,
            segment_buf: segment_buffer(device, SEGMENTS),
            segment_capacity: SEGMENTS,
        }
    }
}

impl StageGpu {
    fn new(device: &wgpu::Device, look: StageRenderConfig) -> StageGpu {
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stage"),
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
                storage(1),
                storage(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let lum_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stage luminance"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let buffer = |label, size: usize, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let cones = buffer(
            "stage cones",
            osc_core::rig::MAX_FIXTURES * std::mem::size_of::<stage::ConeGpu>(),
            wgpu::BufferUsages::STORAGE,
        );
        let rays = buffer(
            "stage rays",
            stage::MAX_STAGE_RAYS * std::mem::size_of::<stage::RayGpu>(),
            wgpu::BufferUsages::STORAGE,
        );
        let n = stage::NOISE_SIZE;
        let noise = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("haze noise"),
            size: wgpu::Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: n,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let repeat = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("haze noise"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let lum_target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("stage luminance"),
            size: wgpu::Extent3d {
                width: stage::LUM_GRID[0],
                height: stage::LUM_GRID[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LUM_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let lum_view = lum_target.create_view(&Default::default());
        // Three for each eye.
        let slots = (0..6)
            .map(|i| LumSlot {
                eye: i % 2,
                buf: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("stage luminance readback"),
                    size: u64::from(stage::LUM_GRID[0] * 8 * stage::LUM_GRID[1]),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(SLOT_FREE)),
                frame: 0,
                master: 0.0,
            })
            .collect();
        StageGpu {
            bgl,
            lum_bgl,
            cones,
            rays,
            noise_sampler: repeat,
            lum_target,
            lum_view,
            slots,
            pack: StagePack::default(),
            quality: StageQuality::new(
                ShowQuality::Medium,
                StageTier::Medium,
                look.auto_target_fps,
            ),
            look,
            passes: 0,
            frame: 0,
            report: StageLuminance::default(),
            report_frame: 0,
            noise,
            noise_uploaded: false,
        }
    }

    /// The stage as seen by whoever `uniform` belongs to.
    fn bind(&self, device: &wgpu::Device, uniform: &wgpu::Buffer) -> wgpu::BindGroup {
        let noise_view = self.noise.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stage"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.cones.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.rays.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&noise_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.noise_sampler),
                },
            ],
        })
    }

    fn upload_noise(&mut self, queue: &wgpu::Queue) {
        let n = stage::NOISE_SIZE;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.noise,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &stage::noise_volume(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(n * 4),
                rows_per_image: Some(n),
            },
            wgpu::Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: n,
            },
        );
        self.noise_uploaded = true;
    }

    /// Never blocks: reads slots whose mapping finished, and asks to map the ones copied last frame
    /// (their command buffer has been submitted since). The app's regular device polling completes maps.
    fn collect_luminance(&mut self) {
        let mut newest: Option<(u64, StageLuminance)> = None;
        for slot in &mut self.slots {
            match slot.state.load(Ordering::Acquire) {
                SLOT_READY => {
                    let report = {
                        let data = slot
                            .buf
                            .slice(..)
                            .get_mapped_range()
                            .expect("mapped luminance");
                        let texels: Vec<[f32; 4]> = data
                            .chunks_exact(8)
                            .map(|t| {
                                let h = |i: usize| f16_to_f32(u16::from_le_bytes([t[i], t[i + 1]]));
                                [h(0), h(2), h(4), h(6)]
                            })
                            .collect();
                        StageLuminance::from_grid(&texels, slot.master)
                    };
                    slot.buf.unmap();
                    slot.state.store(SLOT_FREE, Ordering::Release);
                    newest = match newest {
                        // The other eye's picture of the same frame.
                        Some((f, r)) if f == slot.frame => Some((f, r.brighter(report))),
                        Some((f, r)) if f > slot.frame => Some((f, r)),
                        _ => Some((slot.frame, report)),
                    };
                }
                SLOT_COPIED => {
                    slot.state.store(SLOT_MAPPING, Ordering::Release);
                    let state = slot.state.clone();
                    slot.buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                        state.store(
                            if r.is_ok() { SLOT_READY } else { SLOT_FREE },
                            Ordering::Release,
                        );
                    });
                }
                _ => {}
            }
        }
        if let Some((f, r)) = newest
            && f >= self.report_frame
        {
            let other_eye = f == self.report_frame && self.report.age > 0;
            self.report = if other_eye {
                r.brighter(self.report)
            } else {
                r
            };
            self.report_frame = f;
        }
    }
}

/// IEEE half → f32 (the luminance grid is Rgba16Float).
fn f16_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = (h >> 10) & 0x1f;
    let man = f32::from(h & 0x3ff);
    sign * match exp {
        0 => man * 2f32.powi(-24),
        31 => {
            if man == 0.0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        e => (1.0 + man / 1024.0) * 2f32.powi(i32::from(e) - 15),
    }
}

fn build_pipelines(
    device: &wgpu::Device,
    shaders: &ShaderSource,
    frame_bgl: &wgpu::BindGroupLayout,
    tex_bgl: &wgpu::BindGroupLayout,
    stage_bgl: &wgpu::BindGroupLayout,
    lum_bgl: &wgpu::BindGroupLayout,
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
    let stage_m = module("stage.wgsl");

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
    let layout_stage = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("frame + stage"),
        bind_group_layouts: &[Some(frame_bgl), Some(stage_bgl)],
        immediate_size: 0,
    });
    let layout_lum = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("frame + stage luminance"),
        bind_group_layouts: &[Some(frame_bgl), Some(lum_bgl)],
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
        stage: pipeline(
            "stage light",
            &layout_stage,
            &stage_m,
            "vs_full",
            "fs_stage",
            &[],
            &[hdr_target(None)],
        ),
        lum: pipeline(
            "stage luminance",
            &layout_lum,
            &stage_m,
            "vs_full",
            "fs_lum",
            &[],
            &[Some(wgpu::ColorTargetState {
                format: LUM_FORMAT,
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
    fn half_floats_decode() {
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0x3800), 0.5);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert_eq!(f16_to_f32(0), 0.0);
    }

    #[test]
    fn uniform_matches_wgsl_layout() {
        // 4 vec4 + 2 vec2 + 21 f32 + 3 pad = 176 bytes, a multiple of 16.
        assert_eq!(std::mem::size_of::<FrameUniform>(), 176);
    }
}
