//! Phase 16: draws a [`CathedralState`] with wgpu.
//!
//! - [`frame`]: the uniform every shader shares.
//! - [`flight`]: where every stone is while the building breaks up (pure).
//! - [`scene`]: the church's buffers, culling and draw lists.
//! - [`world`]: what lies outside the church.
//! - [`post`]: bloom, tone mapping and the photosensitivity guard.
//! - [`quality`]: tiers and dynamic resolution.
//! - [`offscreen`]: headless frames for the lab and tests.
//!
//! A frame: shadow maps (only when something moved) → the floor's mirror image → the scene (depth prepass,
//! stone, world, glass, neon lines) → haze → bloom → tone mapping → guard → output.
//!
//! There are two looks (`cathedral.look`). The classic one is release 0.5.0's, unchanged. The new one ([`look`])
//! adds bounced light (after the shadow maps), contact shadows (between prepass and stone) and a pass that
//! joins and steadies the samples (after the scene), and swaps the `look_*` functions of the shaders.
//!
//! With an upscaler ([`upscale`], DLSS) the main view is smaller, has one sample and a moving jitter; after the
//! haze come the motion vectors and the upscaler, and bloom and all that follows work at the full size.

mod bounce;
mod debris;
pub mod flight;
pub mod frame;
mod look;
mod motion;
mod noise;
pub mod offscreen;
mod pipes;
mod post;
pub mod quality;
pub mod rebuild;
pub mod scene;
mod settle;
mod skins;
pub mod stereo;
pub mod text;
mod timer;
pub mod upscale;
pub mod voxel;
pub mod world;

use debris::Debris;
use frame::{DEPTH, FrameBind, FrameLayout, FrameUniform, HDR, View};
use look::{Look, LookPipes, LookTargets};
use motion::{MOTION, Motion};
use osc_cathedral::Model;
use osc_core::VoiceFrame;
use osc_core::cathedral::{CathedralState, KeyLight, NUM_KEYS};
use osc_core::config::{CathedralLook, ShowQuality, StereoMode};
use pipes::{Builder, FLOOR_SAMPLES, OverPipes, PassPipes, SharedPipes};
use post::{Post, attach, make_target, target};
use quality::{Governor, Tier};
use scene::{Pick, Scene};
use settle::{Settle, SettleTargets};
use stereo::{Place, Stereo};
use timer::Timer;
use upscale::Upscaler;
use world::World;

/// What the last frame drew.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stats {
    /// Draw calls of the church.
    pub draws: u32,
    /// Its triangles, every pass together.
    pub triangles: u64,
    /// The same by pass: scene (drawn twice: depth, then shading), shadow maps, mirror, ghost.
    pub passes: [u64; 4],
    /// Stones in the main view.
    pub stones: u32,
    /// Shadow maps redrawn.
    pub shadows: u32,
    /// Internal resolution.
    pub size: [u32; 2],
}

/// Everything a shadow map depends on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ShadowKey {
    light: KeyLight,
    broken: Option<(osc_core::cathedral::Break, [f32; 3])>,
    dissolve: f32,
}

/// What depends on the tier.
struct Tiered {
    tier: Tier,
    pipes: PassPipes,
    haze: wgpu::RenderPipeline,
    haze_layout: wgpu::BindGroupLayout,
    look: Option<LookPipes>,
    /// New look: chunks in the scene, dust in the haze.
    bits: Option<(wgpu::RenderPipeline, wgpu::RenderPipeline, Debris)>,
    shadow_array: wgpu::TextureView,
    shadow_maps: [wgpu::TextureView; NUM_KEYS],
    /// Material group without the mirror image (for drawing it).
    bare: wgpu::BindGroup,
    drawn: [Option<ShadowKey>; NUM_KEYS],
}

/// Everything compiled for one look. The other one's is kept, so switching back is instant.
struct Kit {
    new_look: bool,
    builder: Builder,
    shared: SharedPipes,
    tiered: Option<Tiered>,
}

impl Kit {
    fn new(
        device: &wgpu::Device,
        frame: &FrameLayout,
        scene: &Scene,
        look: Option<&wgpu::BindGroupLayout>,
    ) -> Kit {
        let builder = Builder::new(device, &frame.layout, scene, look);
        Kit {
            new_look: look.is_some(),
            shared: builder.shared(device),
            builder,
            tiered: None,
        }
    }
}

/// What depends on the internal size.
struct Targets {
    /// See [`CathedralRenderer::built`].
    built: u32,
    size: [u32; 2],
    /// Multisampled colour, if any.
    msaa: Option<wgpu::TextureView>,
    hdr: wgpu::TextureView,
    depth: wgpu::TextureView,
    mirror: wgpu::TextureView,
    mirror_depth: wgpu::TextureView,
    mirror_size: [u32; 2],
    haze: wgpu::TextureView,
    /// Classic look only (the new one has its own).
    haze_group: Option<wgpu::BindGroup>,
    material: wgpu::BindGroup,
    look: Option<LookTargets>,
    small: Option<Small>,
}

/// What only a picture that will be upscaled needs.
struct Small {
    /// The scene with its haze, the upscaler's input.
    joined: wgpu::TextureView,
    join: wgpu::BindGroup,
    motion: wgpu::TextureView,
    depth: wgpu::BindGroup,
    /// Group 3 of what is drawn over it.
    over: wgpu::BindGroup,
    /// The floor at the full size: depth and reflections.
    floor_depth: wgpu::TextureView,
    floor: SettleTargets,
    /// The upscaler's output.
    full: wgpu::TextureView,
    size: [u32; 2],
}

/// Compiled when the first upscaler arrives.
struct Moving {
    motion: Motion,
    /// Stones, chunks.
    pipes: [wgpu::RenderPipeline; 2],
    /// Drawn after the upscaler with the full size's view.
    over: OverPipes,
    view: FrameBind,
    sampler: wgpu::Sampler,
    settle: Settle,
}

/// What the second eye of a 3D picture has for itself: everything that depends on the view or remembers the
/// last picture. It changes places with the renderer's own while that eye is drawn.
struct Eye {
    main: FrameBind,
    mirror: FrameBind,
    post: Post,
    settle: Settle,
    targets: Option<Targets>,
    upscaler: Option<Box<dyn Upscaler>>,
    moving: Option<Moving>,
}

/// Which picture is being drawn, and where to.
struct Shot {
    second: bool,
    /// How far the eye is to the right of the head, m.
    half: f32,
    aspect: f32,
    place: Place,
}

/// The renderer: owns the church's GPU buffers and every pass.
pub struct CathedralRenderer {
    frame: FrameLayout,
    main: FrameBind,
    mirror: FrameBind,
    keys: [FrameBind; NUM_KEYS],
    scene: Scene,
    world: World,
    /// Built when the new look is first drawn.
    look: Option<Look>,
    voxels: voxel::Voxels,
    shape: debris::Shape,
    kit: Kit,
    spare: Option<Kit>,
    post: Post,
    compare: wgpu::Sampler,
    clamp: wgpu::Sampler,
    adapter: wgpu::AdapterInfo,
    quality: ShowQuality,
    choice: CathedralLook,
    want: Tier,
    targets: Option<Targets>,
    /// Counts what makes targets obsolete besides their size.
    built: u32,
    window: [u32; 2],
    /// One picture's size: the window, or an eye's part of it.
    output: [u32; 2],
    stereo: Stereo,
    other: Option<Box<Eye>>,
    format: wgpu::TextureFormat,
    /// The generation of light probes to draw with.
    probes: usize,
    governor: Governor,
    timer: Option<Timer>,
    stats: Stats,
    upscaler: Option<Box<dyn Upscaler>>,
    upscale_error: Option<String>,
    /// Smallest and largest input the upscaler takes.
    range: ([u32; 2], [u32; 2]),
    /// The internal resolution follows the frame rate.
    adaptive: bool,
    moving: Option<Moving>,
    count: u32,
    share: f32,
}

/// Share of the output's edge drawn for an upscaler when no frame rate is asked for.
const UPSCALED: f32 = 2.0 / 3.0;

const SKELETON_ONLY: f32 = 0.999;

impl CathedralRenderer {
    /// Upload the church and build the pipelines. `format` is the output's (sRGB formats get linear
    /// values, others get encoded ones). `ShowQuality::Auto` picks a tier from the adapter.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        model: &Model,
        quality: ShowQuality,
        adapter: &wgpu::AdapterInfo,
    ) -> Result<CathedralRenderer, String> {
        model.check()?;
        let frame = FrameLayout::new(device);
        let scene = Scene::new(device, queue, model);
        let kit = Kit::new(device, &frame, &scene, None);
        let sampler = |compare| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("clamp"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                compare,
                ..Default::default()
            })
        };
        Ok(CathedralRenderer {
            main: frame.bind(device),
            mirror: frame.bind(device),
            keys: std::array::from_fn(|_| frame.bind(device)),
            world: World::new(device, queue, &frame, &[1, 4]),
            look: None,
            voxels: voxel::Voxels::new(model),
            shape: debris::Shape::new(model),
            spare: None,
            post: Post::new(device, &frame.layout, format),
            compare: sampler(Some(wgpu::CompareFunction::GreaterEqual)),
            clamp: sampler(None),
            adapter: adapter.clone(),
            quality,
            choice: CathedralLook::Classic,
            want: Tier::pick(quality, adapter),
            targets: None,
            built: 0,
            window: [0, 0],
            output: [0, 0],
            stereo: Stereo::default(),
            other: None,
            format,
            probes: 0,
            governor: Governor::default(),
            timer: Timer::new(device),
            stats: Stats::default(),
            upscaler: None,
            upscale_error: None,
            range: ([1; 2], [u32::MAX; 2]),
            adaptive: false,
            moving: None,
            count: 0,
            share: UPSCALED,
            frame,
            scene,
            kit,
        })
    }

    /// Change the tier (rebuilds targets on the next frame).
    pub fn set_quality(&mut self, quality: ShowQuality) {
        self.quality = quality;
        self.want = Tier::pick(quality, &self.adapter).with_look(self.choice);
        if self.upscaler.is_some() {
            // It joins the samples of many frames instead.
            self.want.samples = 1;
        }
    }

    /// Change the look (the new one's first frame takes a moment to build).
    pub fn set_look(&mut self, look: CathedralLook) {
        self.choice = look;
        self.set_quality(self.quality);
    }

    /// The look in use.
    pub fn look(&self) -> CathedralLook {
        self.choice
    }

    /// Rebuild the full size from smaller frames with this (`None` = draw every pixel, as without it).
    pub fn set_upscaler(&mut self, upscaler: Option<Box<dyn Upscaler>>) {
        if let Some(o) = &mut self.other {
            o.upscaler = upscaler.as_ref().map(|u| u.another());
        }
        self.upscaler = upscaler;
        self.upscale_error = None;
        self.built += 1;
        self.governor = Governor::default();
        self.forget();
        self.set_quality(self.quality);
    }

    /// The next pictures have nothing to do with the last ones.
    fn forget(&mut self) {
        let other = self.other.as_mut().and_then(|o| o.moving.as_mut());
        for m in self.moving.as_mut().into_iter().chain(other) {
            m.motion.forget();
            m.settle.forget();
        }
    }

    /// Draw a picture for each eye, or just one.
    pub fn set_stereo(&mut self, stereo: Stereo) {
        if stereo.mode != self.stereo.mode {
            self.forget();
            self.governor = Governor::default();
        }
        self.stereo = stereo;
        if stereo.mode == StereoMode::Off {
            self.other = None;
        }
        self.fit();
    }

    /// What was asked for with [`CathedralRenderer::set_stereo`].
    pub fn stereo(&self) -> Stereo {
        self.stereo
    }

    /// Size of one picture: the output's, or an eye's part of it.
    pub fn picture(&self) -> [u32; 2] {
        self.output
    }

    /// Where the pictures are in the window.
    pub fn places(&self) -> Vec<Place> {
        stereo::places(self.stereo.mode, self.window)
    }

    fn fit(&mut self) {
        let [_, _, w, h] = stereo::places(self.stereo.mode, self.window)[0];
        self.output = [w, h];
    }

    /// How much of each edge an upscaler gets while the resolution isn't adaptive (2/3 unless told).
    pub fn set_upscaled_share(&mut self, share: f32) {
        self.share = share.clamp(0.33, 1.0);
    }

    /// The upscaler at work.
    pub fn upscaling(&self) -> Option<&'static str> {
        self.upscaler.as_ref().map(|u| u.name())
    }

    /// Why the upscaler was switched off by itself, once.
    pub fn take_upscale_error(&mut self) -> Option<String> {
        self.upscale_error.take()
    }

    /// The tier in use.
    pub fn tier(&self) -> Tier {
        self.want
    }

    /// Output size in pixels.
    pub fn resize(&mut self, _device: &wgpu::Device, width: u32, height: u32) {
        self.window = [width, height];
        self.fit();
    }

    /// Tell the renderer how long the last frame took, so it can change its internal resolution to hold
    /// `target_fps` (0 = never). Returns a line for the log when it changes.
    pub fn report_frame_time(&mut self, seconds: f32, target_fps: f32) -> Option<String> {
        self.adaptive = target_fps > 0.0;
        let scale = self.governor.report(seconds, target_fps)?;
        let [w, h] = self.internal();
        Some(format!(
            "cathedral: rendering at {:.0} % ({w}x{h}) to hold {target_fps:.0} fps",
            scale * 100.0
        ))
    }

    /// What the last frame drew.
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// GPU time of each pass of the last submitted frame (ms). Waits; empty without timestamp queries.
    pub fn timings(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<(&'static str, f32)> {
        self.timer
            .as_ref()
            .map_or_else(Vec::new, |t| t.read(device, queue))
    }

    /// Size of the picture before it is scaled to the output.
    pub fn internal(&self) -> [u32; 2] {
        let k = if self.upscaler.is_some() && !self.adaptive {
            self.share
        } else {
            self.governor.scale()
        };
        let size = self
            .output
            .map(|v| ((v as f32 * k).round() as u32).clamp(1, v.max(1)));
        if self.upscaler.is_none() {
            return size;
        }
        let (lo, hi) = self.range;
        std::array::from_fn(|i| size[i].clamp(lo[i].min(hi[i]), hi[i]))
    }

    fn material(
        &self,
        device: &wgpu::Device,
        shadow: &wgpu::TextureView,
        mirror: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("material"),
            layout: &self.kit.builder.material,
            entries: &[
                bind(0, wgpu::BindingResource::TextureView(shadow)),
                bind(1, wgpu::BindingResource::Sampler(&self.compare)),
                bind(2, wgpu::BindingResource::TextureView(mirror)),
                bind(3, wgpu::BindingResource::Sampler(&self.clamp)),
            ],
        })
    }

    /// Give up on the upscaler.
    fn drop_upscaler(&mut self, why: String) {
        self.set_upscaler(None);
        self.upscale_error = Some(why);
    }

    /// Build whatever the tier or the size made obsolete.
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if let Some(u) = &mut self.upscaler {
            match u.ready(device, queue, self.output) {
                Ok(range) => self.range = range,
                Err(e) => self.drop_upscaler(e),
            }
        }
        if self.upscaler.is_some() && self.moving.is_none() {
            let frame = &self.frame.layout;
            let motion = Motion::new(device, frame, self.scene.last_poses());
            self.world.build_motion(device, frame, &motion.layout);
            let pipes = Builder::motion(device, frame, &self.scene.layout, &motion.layout);
            let over = self.kit.builder.over(device);
            self.moving = Some(Moving {
                motion,
                pipes,
                over,
                view: self.frame.bind(device),
                settle: Settle::new(device),
                sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("haze"),
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                }),
            });
        }
        if self.want.new_look && self.look.is_none() {
            let frame = &self.frame.layout;
            match Look::new(device, queue, frame, &self.scene, &self.voxels) {
                Ok(l) => self.look = Some(l),
                Err(e) => {
                    eprintln!("cathedral: the new look can't start ({e}); using the classic one");
                    self.set_look(CathedralLook::Classic);
                }
            }
        }
        if self.kit.new_look != self.want.new_look {
            let layout = self.look.as_ref().filter(|_| self.want.new_look);
            let next = self.spare.take().unwrap_or_else(|| {
                Kit::new(device, &self.frame, &self.scene, layout.map(|l| &l.layout))
            });
            self.spare = Some(std::mem::replace(&mut self.kit, next));
            if let Some(t) = &mut self.kit.tiered {
                t.drawn = [None; NUM_KEYS];
            }
            self.built += 1;
        }
        if self.kit.tiered.as_ref().is_none_or(|t| t.tier != self.want) {
            let tier = self.want;
            let shadow = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow maps"),
                size: wgpu::Extent3d {
                    width: tier.shadow,
                    height: tier.shadow,
                    depth_or_array_layers: NUM_KEYS as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let shadow_array = shadow.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
            let haze = self.kit.builder.haze(device, tier.samples, tier.haze_steps);
            let black = target(device, "no mirror", [1, 1], HDR, 1);
            let look = self.look.as_mut().filter(|_| tier.new_look).map(|l| {
                l.bounce.rebind(device, &shadow_array, &self.compare);
                l.pipes(device, &self.frame.layout, tier.samples)
            });
            self.kit.tiered = Some(Tiered {
                tier,
                look,
                pipes: self.kit.builder.pass(device, tier.samples),
                bits: haze.dust.map(|dust| {
                    let debris = Debris::new(device, self.shape.clone(), tier.bits);
                    (self.kit.builder.chunks(device, tier.samples), dust, debris)
                }),
                haze: haze.haze,
                haze_layout: haze.layout,
                shadow_maps: std::array::from_fn(|i| {
                    shadow.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2),
                        base_array_layer: i as u32,
                        array_layer_count: Some(1),
                        ..Default::default()
                    })
                }),
                bare: self.material(device, &shadow_array, &black),
                shadow_array,
                drawn: [None; NUM_KEYS],
            });
            self.built += 1;
        }
        let size = self.internal();
        let fits = |t: &Targets| {
            let full = t.small.as_ref().is_none_or(|s| s.size == self.output);
            t.size == size && full && t.built == self.built
        };
        if self.targets.as_ref().is_some_and(fits) {
            return;
        }
        let Some(t) = &self.kit.tiered else { return };
        let samples = t.tier.samples;
        let mirror_size = if t.tier.mirror {
            // Of the finished picture: an upscaler has little to rebuild a reflection from.
            self.upscaler
                .as_ref()
                .map_or(size, |_| self.output)
                .map(|v| (v / 2).max(1))
        } else {
            [1, 1]
        };
        let half = size.map(|v| v.div_ceil(2));
        let hdr = target(device, "scene", size, HDR, 1);
        let depth = target(device, "scene depth", size, DEPTH, samples);
        let mirror = target(device, "mirror", mirror_size, HDR, 1);
        let haze = target(device, "haze", half, HDR, 1);
        // The upscaler's own output may be written by things wgpu doesn't see: storage usage, and cleared once.
        let full = self.upscaler.as_ref().map(|_| {
            let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING;
            let full = make_target(device, "upscaled", self.output, HDR, 1, usage);
            let mut encoder = device.create_command_encoder(&Default::default());
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[attach(&full, wgpu::LoadOp::Clear(wgpu::Color::BLACK))],
                ..Default::default()
            }));
            queue.submit([encoder.finish()]);
            full
        });
        match &full {
            Some(full) => self.post.resize(device, self.output, full, None),
            None => self.post.resize(device, size, &hdr, Some(&haze)),
        }
        let look = match (&mut self.look, &t.look) {
            (Some(l), Some(p)) => Some(l.targets(device, p, &t.haze_layout, size, samples, &depth)),
            _ => None,
        };
        let classic = look.is_none();
        let small = full.zip(self.moving.as_mut()).map(|(full, m)| {
            let joined = target(device, "scene and haze", size, HDR, 1);
            let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            // Without a mirror nothing is drawn there.
            let at = if t.tier.mirror { self.output } else { [1, 1] };
            let floor_depth = target(device, "floor depth", at, DEPTH, FLOOR_SAMPLES);
            let floor = m.settle.targets(
                device,
                &m.over.settle,
                at,
                FLOOR_SAMPLES,
                &floor_depth,
                &m.sampler,
            );
            Small {
                over: device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("over"),
                    layout: &m.over.layout,
                    entries: &[
                        bind(0, m.motion.uniform.as_entire_binding()),
                        bind(1, wgpu::BindingResource::TextureView(&depth)),
                        bind(2, wgpu::BindingResource::TextureView(&haze)),
                        bind(3, wgpu::BindingResource::Sampler(&m.sampler)),
                    ],
                }),
                join: self.post.join_group(
                    device,
                    look.as_ref()
                        .map_or(&hdr, |l: &LookTargets| &l.settle.color),
                    &haze,
                ),
                motion: target(device, "motion", size, MOTION, 1),
                depth: m.motion.depth_group(device, &depth),
                floor_depth,
                floor,
                joined,
                full,
                size: self.output,
            }
        });
        self.targets = Some(Targets {
            built: self.built,
            size,
            msaa: (samples > 1 && classic)
                .then(|| target(device, "scene msaa", size, HDR, samples)),
            haze_group: classic.then(|| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("scene depth"),
                    layout: &t.haze_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&depth),
                    }],
                })
            }),
            look,
            small,
            material: self.material(device, &t.shadow_array, &mirror),
            mirror_depth: target(device, "mirror depth", mirror_size, DEPTH, 1),
            mirror_size,
            hdr,
            depth,
            mirror,
            haze,
        });
    }

    /// Draw one frame into `view`.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        state: &CathedralState,
        voices: &VoiceFrame,
    ) {
        if self.window[0] == 0 || self.window[1] == 0 {
            return;
        }
        if let Some(t) = &mut self.timer {
            t.begin();
        }
        let head = View::camera(state, 1.0);
        for (i, place) in stereo::places(self.stereo.mode, self.window)
            .into_iter()
            .enumerate()
        {
            let aspect = self.stereo.aspect(self.window, place);
            let shot = Shot {
                second: i > 0,
                half: self.stereo.eye(i, head.tan[1] * aspect),
                aspect,
                place,
            };
            if shot.second {
                if self.other.is_none() {
                    let mut eye = self.eye(device);
                    eye.post.follow(encoder, &self.post);
                    self.other = Some(Box::new(eye));
                }
                // The same buffers get the second picture's numbers: the first must be on its way.
                let fresh = device.create_command_encoder(&Default::default());
                queue.submit([std::mem::replace(encoder, fresh).finish()]);
                self.swap();
            }
            self.shoot(device, queue, encoder, view, state, voices, &shot);
            if shot.second {
                self.swap();
            }
        }
        if let Some(t) = &self.timer {
            t.end(encoder);
        }
    }

    /// Everything a second eye needs of its own.
    fn eye(&self, device: &wgpu::Device) -> Eye {
        Eye {
            main: self.frame.bind(device),
            mirror: self.frame.bind(device),
            post: Post::new(device, &self.frame.layout, self.format),
            settle: Settle::new(device),
            targets: None,
            upscaler: self.upscaler.as_ref().map(|u| u.another()),
            moving: None,
        }
    }

    /// The eyes change places.
    fn swap(&mut self) {
        use std::mem::swap;
        let Some(o) = &mut self.other else { return };
        swap(&mut self.main, &mut o.main);
        swap(&mut self.mirror, &mut o.mirror);
        swap(&mut self.post, &mut o.post);
        swap(&mut self.targets, &mut o.targets);
        swap(&mut self.upscaler, &mut o.upscaler);
        swap(&mut self.moving, &mut o.moving);
        if let Some(l) = &mut self.look {
            swap(&mut l.settle, &mut o.settle);
        }
    }

    /// Draw one picture.
    #[allow(clippy::too_many_arguments)]
    fn shoot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        state: &CathedralState,
        voices: &VoiceFrame,
        shot: &Shot,
    ) {
        self.prepare(device, queue);
        let (Some(tiered), Some(targets)) = (&mut self.kit.tiered, &self.targets) else {
            return;
        };
        let tier = tiered.tier;
        let scene = &mut self.scene;
        let s = state;
        let mut camera = View::camera(s, shot.aspect);
        if self.stereo.mode != StereoMode::Off {
            camera = camera.for_eye(shot.half, self.stereo.screen.clamp(1.0, 30.0));
        }
        let size = targets.size;
        // The same for both eyes.
        if !shot.second {
            self.count = self.count.wrapping_add(1);
        }
        let jitter = upscale::jitter(self.count.wrapping_sub(1), size, self.output);
        if targets.small.is_some() {
            // Clip space points up.
            let step = |i: usize| 2.0 * jitter[i] / size[i] as f32;
            camera.jitter = [step(0), -step(1)];
            if !shot.second {
                scene.remember(queue);
            }
        }
        let mirrored = camera.mirrored();
        let stone = s.skeleton < SKELETON_ONLY;
        // Something has holes: by the neon dissolve, or crumbling.
        let dissolving = stone && (s.skeleton > 0.0 || flight::broken(&s.broken));
        let lines = s.lines > 0.003 || s.skeleton > 0.0 || s.floor.neon > 0.003;
        // From below the floor there is nothing to mirror.
        let reflect = tier.mirror && s.camera.pos[1] > 0.05;

        // ---- this frame's data
        if !shot.second {
            scene.update(queue, s, tier.detail, reflect);
            if let Some((_, _, d)) = &mut tiered.bits {
                d.update(queue, s, &scene.poses);
            }
        }
        scene.begin_lists();
        let main_pick = if stone { Pick::All } else { Pick::Floor };
        let main_list = scene.collect(&camera, main_pick, tier.lod_dist);
        let line_list = (lines && !stone).then(|| scene.collect(&camera, Pick::All, 1e9));
        let ghost_list = (s.skeleton > 0.9).then(|| scene.collect(&camera, Pick::AboveFloor, -1e9));
        let moving_list = targets
            .small
            .is_some()
            .then(|| scene.collect(&camera, Pick::Moving, tier.lod_dist));
        let floor_list = (reflect && targets.small.is_some())
            .then(|| scene.collect(&camera, Pick::Floor, tier.lod_dist));
        let mirror_list =
            reflect.then(|| scene.collect(&mirrored, Pick::AboveFloor, tier.lod_dist * 0.4));
        let breaking = flight::broken(&s.broken).then_some((s.broken, s.camera.pos));
        let mut shadow_lists = [None, None];
        for (i, k) in s.keys.iter().enumerate() {
            let key = ShadowKey {
                light: KeyLight {
                    color: [0.0; 3],
                    ..*k
                },
                broken: breaking,
                dissolve: s.skeleton,
            };
            let on = k.color.iter().any(|&c| c > 1e-4);
            if on && tiered.drawn[i] != Some(key) {
                tiered.drawn[i] = Some(key);
                let v = View::key(k);
                self.keys[i].write(
                    queue,
                    &FrameUniform::pack(s, voices, &v, [tier.shadow, tier.shadow]),
                );
                shadow_lists[i] = Some(if stone {
                    scene.collect(&v, Pick::Casters, 0.0)
                } else {
                    Default::default()
                });
            }
        }
        scene.end_lists(queue);
        self.frame.write_waves(queue, voices);
        let mut now = FrameUniform::pack(s, voices, &camera, targets.size);
        let mut reset = false;
        if let Some(m) = self.moving.as_mut().filter(|_| targets.small.is_some()) {
            if lines || reflect {
                let mut camera = camera;
                camera.jitter = [0.0; 2];
                let full = FrameUniform::pack(s, voices, &camera, self.output);
                m.view.write(queue, &full);
            }
            now.sharpen(size[1] as f32 / self.output[1] as f32);
            reset = m.motion.write(queue, &now, &camera, s.time, size);
        }
        self.main.write(queue, &now);
        if reflect {
            self.mirror.write(
                queue,
                &FrameUniform::pack(s, voices, &mirrored, targets.mirror_size),
            );
        }
        self.post.write(queue, s, shot.place);

        self.stats = Stats {
            size: targets.size,
            stones: scene.count(&main_list).2,
            ..Stats::default()
        };
        let mut tally = |pass: usize, list, times: u32| {
            let (d, t, _) = scene.count(list);
            self.stats.draws += d * times;
            self.stats.triangles += t * u64::from(times);
            self.stats.passes[pass] += t;
        };
        tally(0, &main_list, 2);
        for l in shadow_lists.iter().flatten() {
            tally(1, l, 1);
        }
        for l in mirror_list.iter().filter(|_| stone) {
            tally(2, l, 1);
        }
        if let Some(l) = &ghost_list {
            tally(3, l, 1);
        }
        self.stats.shadows = shadow_lists.iter().flatten().count() as u32;

        self.world.prepare(
            device,
            encoder,
            &self.main,
            targets.size,
            tier.detail,
            self.timer.as_mut(),
        );

        // ---- shadow maps
        let depth_ops = |view, store| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0.0),
                store,
            }),
            stencil_ops: None,
        };
        let scene = &self.scene;
        for (i, list) in shadow_lists.iter().enumerate() {
            let Some(list) = list else { continue };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(depth_ops(
                    &tiered.shadow_maps[i],
                    wgpu::StoreOp::Store,
                )),
                timestamp_writes: self.timer.as_mut().and_then(|t| t.render("shadow")),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.keys[i].group, &[]);
            pass.set_bind_group(1, &scene.group, &[]);
            scene.bind_meshes(&mut pass);
            let p = &self.kit.shared;
            // The neon dissolve can open any stone, crumbling only some.
            let whole = if s.skeleton > 0.0 {
                &p.shadow_dissolve
            } else {
                &p.shadow
            };
            scene.draw_depth(&mut pass, list, whole, &p.shadow_dissolve);
        }

        // ---- bounced light
        if let (Some(l), Some(_), false) = (&mut self.look, &targets.look, shot.second) {
            self.probes = l.bounce.encode(
                queue,
                encoder,
                &self.main,
                &scene.group,
                s.time,
                tier.rays,
                &mut self.timer,
            );
        }

        let probes = self.probes;

        // ---- the floor's mirror image
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        if let Some(list) = &mirror_list {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mirror"),
                color_attachments: &[attach(&targets.mirror, clear)],
                depth_stencil_attachment: Some(depth_ops(
                    &targets.mirror_depth,
                    wgpu::StoreOp::Discard,
                )),
                timestamp_writes: self.timer.as_mut().and_then(|t| t.render("mirror")),
                ..Default::default()
            });
            let church = |pass: &mut wgpu::RenderPass<'_>| {
                pass.set_bind_group(0, &self.mirror.group, &[]);
                pass.set_bind_group(1, &scene.group, &[]);
                pass.set_bind_group(2, &tiered.bare, &[]);
                if let Some(l) = &targets.look {
                    pass.set_bind_group(3, &l.stone[probes], &[]);
                }
                scene.bind_meshes(pass);
            };
            if stone {
                church(&mut pass);
                pass.set_pipeline(&self.kit.shared.mirror_stone);
                scene.draw(&mut pass, list, false);
            }
            self.world.draw(&mut pass, &self.mirror, 1);
            church(&mut pass);
            if stone {
                pass.set_pipeline(&self.kit.shared.mirror_glass);
                scene.draw(&mut pass, list, true);
            }
            if lines {
                pass.set_pipeline(&self.kit.shared.mirror_lines);
                scene.draw_lines(&mut pass, list);
            }
        }

        let whole = match (dissolving, s.skeleton > 0.0) {
            (false, _) => &tiered.pipes.pre,
            (true, false) => &tiered.pipes.pre_open,
            (true, true) => &tiered.pipes.pre_dissolve,
        };
        // ---- the new look needs the depth first, for its contact shadows
        if let (Some(l), Some(t), Some(p)) = (&self.look, &targets.look, &tiered.look) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(depth_ops(&targets.depth, wgpu::StoreOp::Store)),
                timestamp_writes: self.timer.as_mut().and_then(|t| t.render("depth")),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.main.group, &[]);
            pass.set_bind_group(1, &scene.group, &[]);
            scene.bind_meshes(&mut pass);
            scene.draw_depth(&mut pass, &main_list, whole, &tiered.pipes.pre_dissolve);
            drop(pass);
            l.contact(encoder, p, t, &self.main, &mut self.timer);
        }

        // ---- the scene
        {
            let color = match (&targets.look, &targets.msaa) {
                (Some(l), _) => wgpu::RenderPassColorAttachment {
                    view: &l.settle.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: clear,
                        store: wgpu::StoreOp::Store,
                    },
                },
                (_, Some(ms)) => wgpu::RenderPassColorAttachment {
                    view: ms,
                    depth_slice: None,
                    resolve_target: Some(&targets.hdr),
                    ops: wgpu::Operations {
                        load: clear,
                        store: wgpu::StoreOp::Discard,
                    },
                },
                (_, None) => wgpu::RenderPassColorAttachment {
                    view: &targets.hdr,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: clear,
                        store: wgpu::StoreOp::Store,
                    },
                },
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(color)],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: if targets.look.is_some() {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(0.0)
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.timer.as_mut().and_then(|t| t.render("scene")),
                ..Default::default()
            });
            let p = &tiered.pipes;
            let church = |pass: &mut wgpu::RenderPass<'_>| {
                pass.set_bind_group(0, &self.main.group, &[]);
                pass.set_bind_group(1, &scene.group, &[]);
                pass.set_bind_group(2, &targets.material, &[]);
                if let Some(l) = &targets.look {
                    pass.set_bind_group(3, &l.stone[probes], &[]);
                }
                scene.bind_meshes(pass);
            };
            church(&mut pass);
            if targets.look.is_none() {
                scene.draw_depth(&mut pass, &main_list, whole, &p.pre_dissolve);
            }
            pass.set_pipeline(if dissolving { &p.stone_open } else { &p.stone });
            scene.draw(&mut pass, &main_list, false);
            if let Some((chunks, _, d)) = tiered.bits.as_ref().filter(|b| b.2.live[0]) {
                pass.set_pipeline(chunks);
                d.draw(&mut pass, 0);
            }
            self.world.draw(&mut pass, &self.main, tier.samples);
            church(&mut pass);
            pass.set_pipeline(&p.glass);
            scene.draw(&mut pass, &main_list, true);
            if let Some(l) = &ghost_list {
                pass.set_pipeline(&p.ghost);
                scene.draw(&mut pass, l, false);
            }
            if lines && targets.small.is_none() {
                pass.set_pipeline(&p.lines);
                scene.draw_lines(&mut pass, line_list.as_ref().unwrap_or(&main_list));
            }
        }

        if let (None, Some(l), Some(t), Some(p)) =
            (&targets.small, &mut self.look, &targets.look, &tiered.look)
        {
            l.settle.encode(
                queue,
                encoder,
                &p.settle,
                &t.settle,
                (&targets.hdr, clear),
                &self.main,
                (&camera, s.time, Some(s.exposure)),
                &mut self.timer,
            );
        }

        // ---- haze
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("haze"),
                color_attachments: &[attach(&targets.haze, clear)],
                timestamp_writes: self.timer.as_mut().and_then(|t| t.render("haze")),
                ..Default::default()
            });
            pass.set_pipeline(&tiered.haze);
            pass.set_bind_group(0, &self.main.group, &[]);
            pass.set_bind_group(1, &scene.group, &[]);
            pass.set_bind_group(2, &tiered.bare, &[]);
            let own = match &targets.look {
                Some(l) => Some(&l.haze[probes]),
                None => targets.haze_group.as_ref(),
            };
            pass.set_bind_group(3, own, &[]);
            pass.draw(0..3, 0..1);
            if let Some((_, dust, d)) = tiered.bits.as_ref().filter(|b| b.2.live[1]) {
                pass.set_pipeline(dust);
                d.draw(&mut pass, 1);
            }
        }

        // ---- the full size from this frame and the ones before
        let mut failed = None;
        if let (Some(small), Some(m), Some(upscaler)) =
            (&targets.small, &mut self.moving, &mut self.upscaler)
        {
            self.post.join(
                encoder,
                &self.main,
                &small.join,
                &small.joined,
                &mut self.timer,
            );
            let writes = self.timer.as_mut().and_then(|t| t.render("motion"));
            m.motion
                .camera(encoder, &small.motion, &self.main, &small.depth, writes);
            {
                let writes = self.timer.as_mut().and_then(|t| t.render("motion"));
                let mut pass = m
                    .motion
                    .things(encoder, &small.motion, &targets.depth, writes);
                self.world
                    .draw_motion(&mut pass, &self.main, s.land.amount > 0.0);
                pass.set_bind_group(0, &self.main.group, &[]);
                pass.set_bind_group(1, &scene.group, &[]);
                let [stones, chunks] = &m.pipes;
                if let Some((_, _, d)) = tiered.bits.as_ref().filter(|b| b.2.live[0]) {
                    pass.set_pipeline(chunks);
                    d.draw(&mut pass, 0);
                }
                if let Some(list) = moving_list.as_ref().filter(|_| stone) {
                    scene.bind_meshes(&mut pass);
                    scene.draw_depth(&mut pass, list, stones, stones);
                }
            }
            let frame = upscale::Frame {
                color: &small.joined,
                depth: &targets.depth,
                motion: &small.motion,
                output: &small.full,
                render: size,
                size: self.output,
                jitter,
                reset,
            };
            failed = upscaler.encode(device, queue, encoder, &frame).err();
            // Not over a picture that has them already.
            if failed.is_none() {
                let over = |encoder: &mut wgpu::CommandEncoder,
                            timer: &mut Option<Timer>,
                            color,
                            depth| {
                    let writes = timer.as_mut().and_then(|t| t.render("over"));
                    let mut pass = encoder
                        .begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("over"),
                            color_attachments: &[color],
                            depth_stencil_attachment: depth,
                            timestamp_writes: writes,
                            ..Default::default()
                        })
                        .forget_lifetime();
                    pass.set_bind_group(0, &m.view.group, &[]);
                    pass.set_bind_group(1, &scene.group, &[]);
                    pass.set_bind_group(2, &targets.material, &[]);
                    pass.set_bind_group(3, &small.over, &[]);
                    pass
                };
                if let Some(list) = &floor_list {
                    {
                        let color = attach(&small.floor.color, clear);
                        let depth = depth_ops(&small.floor_depth, wgpu::StoreOp::Store);
                        let mut pass = over(encoder, &mut self.timer, color, Some(depth));
                        scene.bind_meshes(&mut pass);
                        for pipeline in [&m.over.floor_depth, &m.over.floor] {
                            pass.set_pipeline(pipeline);
                            scene.draw(&mut pass, list, false);
                        }
                    }
                    let mut camera = camera;
                    camera.jitter = [0.0; 2];
                    m.settle.encode(
                        queue,
                        encoder,
                        &m.over.settle,
                        &small.floor,
                        (&small.full, wgpu::LoadOp::Load),
                        &m.view,
                        (&camera, s.time, tier.new_look.then_some(s.exposure)),
                        &mut self.timer,
                    );
                } else {
                    m.settle.forget();
                }
                if lines {
                    let mut pass = over(
                        encoder,
                        &mut self.timer,
                        attach(&small.full, wgpu::LoadOp::Load),
                        None,
                    );
                    pass.set_pipeline(&m.over.lines);
                    scene.draw_lines(&mut pass, line_list.as_ref().unwrap_or(&main_list));
                }
            }
        }
        // The second picture goes beside the first.
        let load = if shot.second {
            wgpu::LoadOp::Load
        } else {
            clear
        };
        self.post.encode(
            encoder,
            &self.main,
            (view, load, shot.place),
            tier.new_look,
            &mut self.timer,
        );
        if let Some(why) = failed {
            // This frame shows the last picture; the next one is drawn without it.
            self.drop_upscaler(why);
        }
    }
}
