//! Phase 14A: the stage light. The rig's fixtures shine through animated haze in front of the scope.
//!
//! This module is the CPU side, all pure and unit-tested:
//! - [`StageTier`] / [`StageQuality`]: the quality tiers and the `auto` controller (adapter pick, then
//!   frame-time adjustment through [`StageQuality::report_frame_time`]).
//! - [`StagePack`]: the rig packed for the GPU: camera basis, haze offsets, cone fixtures, and the lasers
//!   expanded into rays by [`osc_core::rig::laser_rays`] (clipped to the haze volume, thinned to the
//!   tier's ray budget).
//! - [`noise_volume`]: the tiling 3D noise texture the haze is made of (generated once).
//! - [`StageLuminance`] and [`cap_master`]: the photosensitivity report (see docs/history/PHASE14A.md).
//!
//! The GPU side (the scattering pass, composition, luminance read-back) is in `gpu.rs` and
//! `shaders/stage.wgsl`.

use crate::depth::Eye;
use bytemuck::{Pod, Zeroable};
use osc_core::config::{FlashConfig, ShowQuality, StageRenderConfig};
use osc_core::rig::{
    self, FixtureKind, MAX_FIXTURES, MAX_LASER_RAYS, RigState, ShowStyle, Vec3, laser_rays,
};

/// The most laser rays the GPU buffer holds (every laser at its maximum count).
pub const MAX_STAGE_RAYS: usize = MAX_FIXTURES * MAX_LASER_RAYS;
/// Side of the cubic noise texture, texels.
pub const NOISE_SIZE: u32 = 64;
/// World size of one noise tile, metres (the texture repeats).
pub const NOISE_TILE_M: f32 = 6.0;
/// Haze volume: z from here (towards the viewer) ...
pub const HAZE_NEAR_Z: f32 = -3.0;
/// ... to the screen plane.
pub const HAZE_FAR_Z: f32 = 0.0;
/// Size of the luminance-report grid (each cell is the mean over a block of the stage target).
pub const LUM_GRID: [u32; 2] = [32, 18];
/// A stage-light pixel whose tone-mapped luminance is above this counts as "bright" in the report.
pub const BRIGHT_LUMA: f32 = 0.5;

/// True if the stage pass draws this rig: Stage or Hybrid style with at least one fixture slot.
pub fn stage_wanted(rig: &RigState) -> bool {
    matches!(rig.style, ShowStyle::Stage | ShowStyle::Hybrid) && rig.count > 0 && rig.master > 0.0
}

/// True if the stage pass draws the rig's lasers itself: Stage style only. In Hybrid the lasers are
/// phosphor vectors instead (see [`crate::vector`]).
pub fn stage_draws_lasers(rig: &RigState) -> bool {
    rig.style == ShowStyle::Stage
}

// ------------------------------------------------------------------------------------- quality

/// A concrete quality tier of the scattering pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StageTier {
    /// Quarter resolution, 4 steps per cone, 128 laser rays.
    Low,
    /// Half resolution, 6 steps per cone, 384 laser rays (the MX450 1080p60 target).
    Medium,
    /// Full resolution, 10 steps per cone, every laser ray.
    High,
}

impl StageTier {
    /// The scattering target is the output size divided by this.
    pub fn divisor(self) -> u32 {
        match self {
            StageTier::Low => 4,
            StageTier::Medium => 2,
            StageTier::High => 1,
        }
    }

    /// Haze samples per cone crossing.
    pub fn steps(self) -> u32 {
        match self {
            StageTier::Low => 4,
            StageTier::Medium => 6,
            StageTier::High => 10,
        }
    }

    /// The most laser rays drawn (more are thinned evenly per laser).
    pub fn ray_budget(self) -> usize {
        match self {
            StageTier::Low => 128,
            StageTier::Medium => 384,
            StageTier::High => MAX_STAGE_RAYS,
        }
    }

    fn down(self) -> StageTier {
        match self {
            StageTier::High => StageTier::Medium,
            _ => StageTier::Low,
        }
    }

    fn up(self) -> StageTier {
        match self {
            StageTier::Low => StageTier::Medium,
            _ => StageTier::High,
        }
    }

    /// The tier `auto` starts at for an adapter: software and integrated GPUs get Low, entry-level
    /// discrete laptop GPUs (GeForce MX, GT, Radeon "M"/Vega mobile) Medium, other discrete GPUs High.
    pub fn for_adapter(device_type: wgpu::DeviceType, name: &str) -> StageTier {
        let n = name.to_ascii_lowercase();
        match device_type {
            wgpu::DeviceType::DiscreteGpu => {
                let entry = [
                    " mx",
                    "geforce mx",
                    " gt ",
                    "gt 1030",
                    "quadro p",
                    "quadro t",
                    "rx 5",
                    "rx 6400",
                ]
                .iter()
                .any(|k| n.contains(k))
                    || n.contains("mx4")
                    || n.contains("mx3")
                    || n.contains("mx5");
                if entry {
                    StageTier::Medium
                } else {
                    StageTier::High
                }
            }
            _ => StageTier::Low,
        }
    }
}

/// The quality setting and, for `auto`, the frame-time controller.
///
/// `auto` starts at [`StageTier::for_adapter`] and never goes above it. Call
/// [`StageQuality::report_frame_time`] with every measured frame time: when the smoothed frame time stays
/// over the budget (`1 / auto_target_fps`, +15 %) for 1 s it steps down one tier; when it stays under 70 %
/// of the budget for 5 s it steps back up. After a change it waits 3 s before judging again.
#[derive(Debug, Clone)]
pub struct StageQuality {
    mode: ShowQuality,
    tier: StageTier,
    ceiling: StageTier,
    budget_s: f32,
    avg_s: f32,
    over_s: f32,
    under_s: f32,
    hold_s: f32,
}

impl StageQuality {
    /// A fixed tier, or (`Auto`) the adapter's tier. `target_fps` is the `auto` frame-rate target.
    pub fn new(mode: ShowQuality, adapter_tier: StageTier, target_fps: f32) -> StageQuality {
        let tier = match mode {
            ShowQuality::Auto => adapter_tier,
            ShowQuality::Low => StageTier::Low,
            ShowQuality::Medium => StageTier::Medium,
            ShowQuality::High => StageTier::High,
        };
        let fps = if target_fps.is_finite() {
            target_fps.clamp(10.0, 500.0)
        } else {
            60.0
        };
        StageQuality {
            mode,
            tier,
            ceiling: adapter_tier.max(tier),
            budget_s: 1.0 / fps,
            avg_s: 1.0 / fps,
            over_s: 0.0,
            under_s: 0.0,
            hold_s: 1.0,
        }
    }

    /// The tier to render with now.
    pub fn tier(&self) -> StageTier {
        self.tier
    }

    /// The setting.
    pub fn mode(&self) -> ShowQuality {
        self.mode
    }

    /// Feed one measured frame time (seconds, wall clock from present to present). Only `auto` reacts.
    /// Returns the new tier when it changed.
    pub fn report_frame_time(&mut self, frame_s: f32) -> Option<StageTier> {
        if self.mode != ShowQuality::Auto || !frame_s.is_finite() || frame_s <= 0.0 {
            return None;
        }
        // Ignore hitches (window drags, a debugger): they say nothing about the GPU load.
        let dt = frame_s.min(0.25);
        self.avg_s += (dt - self.avg_s) * 0.1;
        if self.hold_s > 0.0 {
            self.hold_s -= dt;
            return None;
        }
        if self.avg_s > self.budget_s * 1.15 {
            self.over_s += dt;
        } else {
            self.over_s = 0.0;
        }
        if self.avg_s < self.budget_s * 0.7 {
            self.under_s += dt;
        } else {
            self.under_s = 0.0;
        }
        let next = if self.over_s > 1.0 && self.tier > StageTier::Low {
            Some(self.tier.down())
        } else if self.under_s > 5.0 && self.tier < self.ceiling {
            Some(self.tier.up())
        } else {
            None
        };
        if let Some(t) = next {
            self.tier = t;
            self.over_s = 0.0;
            self.under_s = 0.0;
            self.hold_s = 3.0;
            self.avg_s = self.budget_s;
        }
        next
    }
}

// ------------------------------------------------------------------------------------- packing

/// Mirror of `Stage` in stage.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
pub struct StageUniform {
    /// xyz eye, w tan(fov/2).
    pub cam_pos: [f32; 4],
    /// xyz right, w aspect.
    pub cam_right: [f32; 4],
    /// xyz up, w time (s, wrapped to 1000).
    pub cam_up: [f32; 4],
    /// xyz forward, w master.
    pub cam_fwd: [f32; 4],
    /// density, puff, steps per cone, frame counter (for jitter).
    pub haze: [f32; 4],
    /// Large-scale noise offset (metres, wrapped to the tile), w fixture count.
    pub off1: [f32; 4],
    /// Detail noise offset, w ray count.
    pub off2: [f32; 4],
    /// beam, laser, lens, spill gains.
    pub gains: [f32; 4],
    /// glare, sparkle, HG g, laser core radius (m).
    pub look: [f32; 4],
    /// haze contrast, edge (1/0), stage target height px, unused.
    pub misc: [f32; 4],
    /// Fine-wisp noise offset (fastest drift), w unused.
    pub off3: [f32; 4],
}

/// Blinder cone: full brightness within this half-angle of the aim (radians).
pub const BLINDER_INNER: f32 = 0.22;
/// Blinder cone: dark beyond this half-angle (radians).
pub const BLINDER_OUTER: f32 = 0.55;
/// Blinder lens (lamp face) radius, metres.
pub const BLINDER_LENS_M: f32 = 0.065;

/// Mirror of `Cone` in stage.wgsl: a moving head, wash or (Phase 14G) blinder.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
pub struct ConeGpu {
    /// xyz lens position, w kind (1 head, 2 wash, 3 blinder).
    pub pos: [f32; 4],
    /// xyz aim (unit), w cos of the outer (soft-edge) half-angle.
    pub dir: [f32; 4],
    /// rgb colour × intensity, w cos of the inner (full-brightness) half-angle.
    pub color: [f32; 4],
    /// x beam normalisation (narrow beams are brighter; a blinder: its flash level), y softness, z per-fixture
    /// hash 0..1, w lens radius (m).
    pub extra: [f32; 4],
}

/// Mirror of `Ray` in stage.wgsl: one laser beam, clipped to the haze volume.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
pub struct RayGpu {
    /// xyz aperture, w length (m).
    pub origin: [f32; 4],
    /// xyz direction (unit), w per-fixture hash 0..1.
    pub dir: [f32; 4],
    /// rgb colour × intensity (× thinning compensation), w 1 if the beam ends on the screen.
    pub color: [f32; 4],
}

/// The rig packed for the GPU. Reused every frame (no allocation after the first).
#[derive(Debug, Clone)]
pub struct StagePack {
    /// The uniform.
    pub uniform: StageUniform,
    /// Cones (moving heads and washes).
    pub cones: Vec<ConeGpu>,
    /// Laser rays.
    pub rays: Vec<RayGpu>,
    scratch: Vec<(usize, usize)>,
}

impl Default for StagePack {
    fn default() -> Self {
        StagePack {
            uniform: StageUniform::default(),
            cones: Vec::with_capacity(MAX_FIXTURES),
            rays: Vec::with_capacity(MAX_STAGE_RAYS),
            scratch: Vec::with_capacity(MAX_FIXTURES),
        }
    }
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(v: Vec3) -> Vec3 {
    let l = dot(v, v).sqrt();
    if l > 1e-9 && l.is_finite() {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn hash01(x: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

fn wrap3(v: [f64; 3], m: f64) -> [f32; 4] {
    [
        v[0].rem_euclid(m) as f32,
        v[1].rem_euclid(m) as f32,
        v[2].rem_euclid(m) as f32,
        0.0,
    ]
}

fn finite3(v: Vec3) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// Length of the ray `o + s·d` inside the haze volume (z from [`HAZE_NEAR_Z`] to the screen), and whether
/// it ends on the screen. `None` if the aperture is behind the screen or outside the volume going away.
fn clip_ray(o: Vec3, d: Vec3) -> Option<(f32, bool)> {
    const MAX_LEN: f32 = 14.0;
    if o[2] > HAZE_FAR_Z + 1e-3 {
        return None;
    }
    if d[2] > 1e-4 {
        Some((((HAZE_FAR_Z - o[2]) / d[2]).min(MAX_LEN), true))
    } else if d[2] < -1e-4 {
        let l = (HAZE_NEAR_Z - o[2]) / d[2];
        (l > 0.0).then_some((l.min(MAX_LEN), false))
    } else {
        Some((MAX_LEN, false))
    }
}

impl StageUniform {
    /// The same stage from one eye beside the camera; see [`crate::vector::Projector::for_eye`].
    pub fn for_eye(mut self, eye: Eye, glass: f32) -> StageUniform {
        let tan = self.cam_pos[3] * self.cam_right[3];
        let (aside, shear) = crate::vector::aside(eye, glass, tan);
        for i in 0..3 {
            self.cam_pos[i] += self.cam_right[i] * aside;
            self.cam_fwd[i] -= self.cam_right[i] * shear;
        }
        self
    }
}

impl StagePack {
    /// Pack `rig` for the GPU. `aspect` = output width / height, `time` the stream time, `frame` a frame
    /// counter (noise jitter), `edge` the edge overlay. `lasers` false skips the lasers (Hybrid style: they
    /// are drawn as phosphor vectors). Pure and deterministic.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        rig: &RigState,
        look: &StageRenderConfig,
        tier: StageTier,
        aspect: f32,
        time: f64,
        frame: u32,
        target_height: u32,
        edge: bool,
        lasers: bool,
    ) {
        self.cones.clear();
        self.rays.clear();
        self.scratch.clear();
        let fixtures = &rig.fixtures[..(rig.count as usize)
            .min(rig.fixtures.len())
            .min(MAX_FIXTURES)];

        for f in fixtures {
            if f.intensity <= 0.0 || !finite3(f.position) || !finite3(f.direction) {
                continue;
            }
            let col = [
                f.color[0].max(0.0) * f.intensity.min(4.0),
                f.color[1].max(0.0) * f.intensity.min(4.0),
                f.color[2].max(0.0) * f.intensity.min(4.0),
            ];
            let h = hash01(u32::from(f.id) * 7919 + 17);
            match f.kind {
                FixtureKind::Blinder => {
                    // Phase 14G: a flash lamp facing the viewer. Its own short, wide cone (the desk's
                    // beam_angle is ignored): full brightness within BLINDER_INNER of the aim, fading out
                    // to BLINDER_OUTER. `extra.x` carries the raw flash level for the glint length.
                    let d = norm(f.direction);
                    self.cones.push(ConeGpu {
                        pos: [f.position[0], f.position[1], f.position[2], 3.0],
                        dir: [d[0], d[1], d[2], BLINDER_OUTER.cos()],
                        color: [col[0], col[1], col[2], BLINDER_INNER.cos()],
                        extra: [f.intensity.min(1.5), 0.0, h, BLINDER_LENS_M],
                    });
                }
                FixtureKind::MovingHead | FixtureKind::Wash => {
                    let wash = f.kind == FixtureKind::Wash;
                    let half = (f.beam_angle * 0.5).clamp(0.004, 1.3);
                    let soft = f.softness.clamp(0.0, 1.0);
                    let inner = half * (1.0 - 0.75 * soft);
                    let outer = (half * (1.0 + 0.6 * soft)).min(1.45);
                    // Irradiance ~ power / solid angle, softened so a wash still reads (a pure 1/Ω would make
                    // a tight beam 150× brighter than a wash; this gives ~40×).
                    let omega = std::f32::consts::PI * half * half;
                    let norm_k = 0.03 / (0.01 + omega);
                    self.cones.push(ConeGpu {
                        pos: [
                            f.position[0],
                            f.position[1],
                            f.position[2],
                            if wash { 2.0 } else { 1.0 },
                        ],
                        dir: {
                            let d = norm(f.direction);
                            [d[0], d[1], d[2], outer.cos()]
                        },
                        color: [col[0], col[1], col[2], inner.cos()],
                        extra: [norm_k, soft, h, if wash { 0.09 } else { 0.055 }],
                    });
                }
                FixtureKind::Laser if lasers => {
                    let n = match f.laser.shape {
                        rig::LaserShape::Single => 1,
                        _ => (f.laser.count as usize).clamp(1, MAX_LASER_RAYS),
                    };
                    self.scratch.push((n, f.id as usize));
                }
                FixtureKind::Laser | FixtureKind::Off => {}
            }
        }

        // Lasers: thin evenly to the tier's budget, deterministically.
        let total: usize = self.scratch.iter().map(|s| s.0).sum();
        let budget = tier.ray_budget();
        let mut dirs = [[0.0f32; 3]; MAX_LASER_RAYS];
        for f in fixtures {
            if !lasers
                || f.kind != FixtureKind::Laser
                || f.intensity <= 0.0
                || !finite3(f.position)
                || !finite3(f.direction)
            {
                continue;
            }
            let n = laser_rays(f, &mut dirs);
            let keep = if total > budget {
                (n * budget / total).clamp(1, n)
            } else {
                n
            };
            // Thinned beams get brighter so the pattern keeps its weight.
            let boost = (n as f32 / keep as f32).sqrt();
            let k = f.intensity.min(4.0) * boost;
            let h = hash01(u32::from(f.id) * 7919 + 17);
            for j in 0..keep {
                let i = if keep == n {
                    j
                } else {
                    (j * (n - 1)) / (keep - 1).max(1)
                };
                let d = dirs[i];
                let Some((len, on_screen)) = clip_ray(f.position, d) else {
                    continue;
                };
                self.rays.push(RayGpu {
                    origin: [f.position[0], f.position[1], f.position[2], len],
                    dir: [d[0], d[1], d[2], h],
                    color: [
                        f.color[0].max(0.0) * k,
                        f.color[1].max(0.0) * k,
                        f.color[2].max(0.0) * k,
                        if on_screen { 1.0 } else { 0.0 },
                    ],
                });
            }
        }

        // Camera basis.
        let c = &rig.camera;
        let eye = if finite3(c.position) {
            c.position
        } else {
            [0.0, 0.0, -4.5]
        };
        let fwd = norm(sub(c.look_at, eye));
        let right = {
            let r = cross([0.0, 1.0, 0.0], fwd);
            if dot(r, r) < 1e-6 {
                [1.0, 0.0, 0.0]
            } else {
                norm(r)
            }
        };
        let up = cross(fwd, right);
        let fov = if c.fov_deg.is_finite() {
            c.fov_deg.clamp(5.0, 150.0)
        } else {
            30.0
        };
        let tan_half = (fov.to_radians() * 0.5).tan();

        let hz = &rig.haze;
        let seed = f64::from(hz.seed % 1000) * 1.618;
        let drift = [
            f64::from(hz.drift[0]),
            f64::from(hz.drift[1]),
            f64::from(hz.drift[2]),
        ];
        let tile = f64::from(NOISE_TILE_M);
        // Three octaves drifting at different speeds and slightly different headings: the large patches
        // ride the air, the billows roll faster, the wisps faster still, so fog visibly rolls through a beam
        // instead of sliding past as one rigid texture. Offsets are in noise-lookup space (the shader scales
        // world positions by each octave's frequency), so `speed` is in multiples of the drift.
        let layer = |speed: f64, freq: f64, swirl: [f64; 3], s: f64| {
            wrap3(
                [
                    (-drift[0] * speed + swirl[0]) * time * freq + seed * s,
                    (-drift[1] * speed + swirl[1]) * time * freq + seed * s * 0.7,
                    (-drift[2] * speed + swirl[2]) * time * freq + seed * s * 1.3,
                ],
                tile,
            )
        };
        let off1 = layer(1.0, 1.0, [0.0, 0.0, 0.02], 1.0);
        let off2 = layer(1.8, 3.0, [0.03, 0.05, -0.04], 1.7);
        let off3 = layer(3.0, 7.0, [-0.06, 0.08, 0.05], 2.3);

        let g = |x: f32| if x.is_finite() { x.max(0.0) } else { 0.0 };
        let mut u = StageUniform {
            cam_pos: [eye[0], eye[1], eye[2], tan_half],
            cam_right: [
                right[0],
                right[1],
                right[2],
                if aspect.is_finite() {
                    aspect.max(0.1)
                } else {
                    1.0
                },
            ],
            cam_up: [up[0], up[1], up[2], time.rem_euclid(1000.0) as f32],
            cam_fwd: [fwd[0], fwd[1], fwd[2], g(rig.master).min(1.5)],
            haze: [
                g(hz.density).min(1.0),
                g(hz.puff).min(1.0),
                tier.steps() as f32,
                (frame % 1024) as f32,
            ],
            off1,
            off2,
            gains: [
                g(look.beam_gain),
                g(look.laser_gain),
                g(look.lens_gain),
                g(look.spill),
            ],
            look: [
                g(look.glare),
                g(look.sparkle),
                if look.forward_scatter.is_finite() {
                    look.forward_scatter.clamp(0.0, 0.9)
                } else {
                    0.55
                },
                g(look.laser_width_mm).clamp(0.2, 50.0) * 0.0005,
            ],
            misc: [
                if look.haze_contrast.is_finite() {
                    look.haze_contrast.clamp(0.0, 1.0)
                } else {
                    0.8
                },
                if edge { 1.0 } else { 0.0 },
                target_height.max(1) as f32,
                0.0,
            ],
            off3,
        };
        u.off1[3] = self.cones.len() as f32;
        u.off2[3] = self.rays.len() as f32;
        self.uniform = u;
    }
}

// ------------------------------------------------------------------------------------- noise

fn lattice(x: i32, y: i32, z: i32, period: i32, seed: u32) -> f32 {
    let (x, y, z) = (
        x.rem_euclid(period),
        y.rem_euclid(period),
        z.rem_euclid(period),
    );
    let h = (x as u32).wrapping_mul(73_856_093)
        ^ (y as u32).wrapping_mul(19_349_663)
        ^ (z as u32).wrapping_mul(83_492_791)
        ^ seed.wrapping_mul(2_654_435_761);
    hash01(h)
}

fn value_noise(p: [f32; 3], period: i32, seed: u32) -> f32 {
    let i = [
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    ];
    let f = [
        p[0] - p[0].floor(),
        p[1] - p[1].floor(),
        p[2] - p[2].floor(),
    ];
    let s = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v, w) = (s(f[0]), s(f[1]), s(f[2]));
    let l = |dx, dy, dz| lattice(i[0] + dx, i[1] + dy, i[2] + dz, period, seed);
    let x00 = l(0, 0, 0) + (l(1, 0, 0) - l(0, 0, 0)) * u;
    let x10 = l(0, 1, 0) + (l(1, 1, 0) - l(0, 1, 0)) * u;
    let x01 = l(0, 0, 1) + (l(1, 0, 1) - l(0, 0, 1)) * u;
    let x11 = l(0, 1, 1) + (l(1, 1, 1) - l(0, 1, 1)) * u;
    let y0 = x00 + (x10 - x00) * v;
    let y1 = x01 + (x11 - x01) * v;
    y0 + (y1 - y0) * w
}

fn fbm(p: [f32; 3], base_period: i32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut norm_sum, mut period) = (0.0, 1.0, 0.0, base_period);
    for o in 0..octaves {
        let k = period as f32 / NOISE_SIZE as f32;
        sum += amp * value_noise([p[0] * k, p[1] * k, p[2] * k], period, seed + o * 101);
        norm_sum += amp;
        amp *= 0.5;
        period *= 2;
    }
    sum / norm_sum
}

/// The haze noise volume: [`NOISE_SIZE`]³ RGBA8 texels, tiling in every axis.
/// r = billows (3-octave fBm, 4-cell base), g/b = a second and third field (domain warp, puff),
/// a = fine detail (2 octaves, 16-cell base) for laser sparkle.
pub fn noise_volume() -> Vec<u8> {
    let n = NOISE_SIZE as usize;
    let mut out = vec![0u8; n * n * n * 4];
    // Stretch the fBm's narrow distribution to use the full byte range.
    let q =
        |x: f32, lo: f32, hi: f32| (((x - lo) / (hi - lo)).clamp(0.0, 1.0) * 255.0).round() as u8;
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let p = [x as f32, y as f32, z as f32];
                let i = ((z * n + y) * n + x) * 4;
                out[i] = q(fbm(p, 4, 3, 1), 0.2, 0.8);
                out[i + 1] = q(fbm(p, 4, 2, 7), 0.2, 0.8);
                out[i + 2] = q(fbm(p, 8, 2, 13), 0.2, 0.8);
                out[i + 3] = q(fbm(p, 16, 2, 29), 0.15, 0.85);
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------------- luminance

/// What the stage light added to the picture, as measured on the GPU (a frame or few late).
///
/// Units match the FlashLimiter's luminance contribution: tone-mapped relative luminance, 0..1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StageLuminance {
    /// Mean over the screen of the stage light's tone-mapped luminance (before `scene.master`'s
    /// exposure scaling is undone: it is what reaches the display). 0..1.
    pub mean: f32,
    /// Share of the screen where the stage light alone is brighter than [`BRIGHT_LUMA`]. 0..1.
    pub bright_area: f32,
    /// `rig.master` of the measured frame (so a cap can scale from it).
    pub master: f32,
    /// Frames rendered since the measured one (0 = not measured yet).
    pub age: u32,
}

impl StageLuminance {
    /// The brighter of two, in each respect: the pictures of both eyes.
    pub fn brighter(self, other: StageLuminance) -> StageLuminance {
        StageLuminance {
            mean: self.mean.max(other.mean),
            bright_area: self.bright_area.max(other.bright_area),
            ..self
        }
    }

    /// Reduce the GPU grid (rgba32f texels: r = mean luma, g = bright share per cell).
    pub fn from_grid(texels: &[[f32; 4]], master: f32) -> StageLuminance {
        if texels.is_empty() {
            return StageLuminance::default();
        }
        let n = texels.len() as f32;
        let (m, b) = texels.iter().fold((0.0, 0.0), |(m, b), t| {
            (m + t[0].max(0.0), b + t[1].max(0.0))
        });
        StageLuminance {
            mean: (m / n).clamp(0.0, 1.0),
            bright_area: (b / n).clamp(0.0, 1.0),
            master,
            age: 1,
        }
    }
}

/// The largest `rig.master` the Director should allow next frame so the stage light obeys the same
/// luminance rules as a flash (CLAUDE.md rule 6): its mean contribution may change by at most
/// `max_luminance_change` per frame, and when it covers more than `large_area_fraction` of the screen
/// its mean may not exceed `max_luminance_change`. `requested` is the master the desk asks for.
///
/// It assumes the contribution scales at most linearly with master (true: the tone map is concave), so
/// the cap is conservative. With `limit_brightness = false` (the user's confirmed opt-out) there is no cap.
pub fn cap_master(report: &StageLuminance, requested: f32, cfg: &FlashConfig) -> f32 {
    let requested = if requested.is_finite() {
        requested.max(0.0)
    } else {
        0.0
    };
    if !cfg.limit_brightness || report.age == 0 || report.master <= 1e-4 || report.mean <= 1e-4 {
        return requested;
    }
    let per_master = report.mean / report.master;
    let step = if cfg.max_luminance_change.is_finite() {
        cfg.max_luminance_change.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut lim = (report.mean + step) / per_master;
    if report.bright_area > cfg.large_area_fraction {
        lim = lim.min(step / per_master);
    }
    requested.min(lim)
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::rig::{Fixture, LaserPattern, LaserShape};

    fn test_rig() -> RigState {
        let mut rig = RigState::default();
        rig.fixtures[0] = Fixture {
            kind: FixtureKind::MovingHead,
            id: 0,
            position: [-1.0, 1.4, -0.5],
            direction: [0.3, -1.0, -0.4],
            color: [0.2, 0.5, 1.0],
            intensity: 1.0,
            beam_angle: 0.08,
            softness: 0.2,
            ..Fixture::default()
        };
        for (i, slot) in rig.fixtures.iter_mut().enumerate().take(4).skip(1) {
            *slot = Fixture {
                kind: FixtureKind::Laser,
                id: i as u8,
                position: [0.0, -1.3, -0.4],
                direction: [0.0, 0.3, -1.0],
                color: [0.0, 1.0, 0.1],
                intensity: 1.0,
                laser: LaserPattern {
                    shape: LaserShape::Fan,
                    count: 48,
                    spread: 1.2,
                    ..LaserPattern::default()
                },
                ..Fixture::default()
            };
        }
        rig.count = 4;
        rig
    }

    #[test]
    fn tiers_from_settings_and_adapters() {
        use wgpu::DeviceType as D;
        assert_eq!(
            StageTier::for_adapter(D::DiscreteGpu, "NVIDIA GeForce MX450"),
            StageTier::Medium
        );
        assert_eq!(
            StageTier::for_adapter(D::DiscreteGpu, "NVIDIA GeForce RTX 3070"),
            StageTier::High
        );
        assert_eq!(
            StageTier::for_adapter(D::IntegratedGpu, "Intel(R) Iris(R) Xe"),
            StageTier::Low
        );
        assert_eq!(StageTier::for_adapter(D::Cpu, "llvmpipe"), StageTier::Low);
        for (q, t) in [
            (ShowQuality::Low, StageTier::Low),
            (ShowQuality::Medium, StageTier::Medium),
            (ShowQuality::High, StageTier::High),
            (ShowQuality::Auto, StageTier::Medium),
        ] {
            assert_eq!(StageQuality::new(q, StageTier::Medium, 60.0).tier(), t);
        }
        assert_eq!(StageTier::Medium.divisor(), 2);
        assert!(StageTier::Low.steps() < StageTier::High.steps());
    }

    #[test]
    fn auto_steps_down_when_slow_and_back_up_to_the_ceiling() {
        let mut q = StageQuality::new(ShowQuality::Auto, StageTier::High, 60.0);
        let mut changes = vec![];
        for _ in 0..600 {
            if let Some(t) = q.report_frame_time(1.0 / 30.0) {
                changes.push(t);
            }
        }
        assert_eq!(changes, vec![StageTier::Medium, StageTier::Low]);
        // Fast frames: back up, but never above the adapter's tier.
        for _ in 0..6000 {
            q.report_frame_time(1.0 / 200.0);
        }
        assert_eq!(q.tier(), StageTier::High);
        // A fixed tier ignores frame times.
        let mut f = StageQuality::new(ShowQuality::Medium, StageTier::High, 60.0);
        for _ in 0..600 {
            assert_eq!(f.report_frame_time(0.1), None);
        }
        assert_eq!(f.tier(), StageTier::Medium);
        // Frames at the target don't move it.
        let mut s = StageQuality::new(ShowQuality::Auto, StageTier::Medium, 60.0);
        for _ in 0..3000 {
            assert_eq!(s.report_frame_time(1.0 / 60.0), None);
        }
    }

    #[test]
    fn packing_is_deterministic_and_clipped() {
        let rig = test_rig();
        let look = StageRenderConfig::default();
        let mut a = StagePack::default();
        let mut b = StagePack::default();
        for tier in [StageTier::Low, StageTier::Medium, StageTier::High] {
            a.build(&rig, &look, tier, 16.0 / 9.0, 12.5, 3, 540, false, true);
            b.build(&rig, &look, tier, 16.0 / 9.0, 12.5, 3, 540, false, true);
            assert_eq!(a.uniform, b.uniform);
            assert_eq!(a.cones, b.cones);
            assert_eq!(a.rays, b.rays);
            assert_eq!(a.cones.len(), 1);
            assert!(
                a.rays.len() <= tier.ray_budget(),
                "{tier:?} {}",
                a.rays.len()
            );
            assert!(!a.rays.is_empty());
            for r in &a.rays {
                // Every ray stays inside the haze volume.
                let end = r.origin[2] + r.dir[2] * r.origin[3];
                assert!(
                    (HAZE_NEAR_Z - 1e-3..=HAZE_FAR_Z + 1e-3).contains(&end),
                    "{r:?}"
                );
            }
        }
        // High keeps every ray: 3 fans of 48, all aimed towards the viewer and clipped at the near plane.
        a.build(
            &rig,
            &look,
            StageTier::High,
            16.0 / 9.0,
            0.0,
            0,
            1080,
            false,
            true,
        );
        assert_eq!(a.rays.len(), 144);
        assert!(a.rays.iter().all(|r| r.color[3] == 0.0));
        // Same rays as the shared laser_rays expansion.
        let mut dirs = [[0.0; 3]; MAX_LASER_RAYS];
        laser_rays(&rig.fixtures[1], &mut dirs);
        assert_eq!(&a.rays[0].dir[..3], &dirs[0]);
        // Hybrid: the lasers are vectors, so the stage pass keeps the heads and drops the rays.
        let mut hybrid = rig.clone();
        hybrid.style = ShowStyle::Hybrid;
        assert!(stage_wanted(&hybrid) && !stage_draws_lasers(&hybrid) && stage_draws_lasers(&rig));
        a.build(
            &hybrid,
            &look,
            StageTier::High,
            16.0 / 9.0,
            0.0,
            0,
            1080,
            false,
            stage_draws_lasers(&hybrid),
        );
        assert_eq!((a.cones.len(), a.rays.len()), (1, 0));
        assert_eq!(a.uniform.off2[3], 0.0);
    }

    #[test]
    fn blinders_pack_as_lamps_and_dark_ones_are_skipped() {
        let mut rig = RigState::default();
        for i in 0..3u8 {
            rig.fixtures[i as usize] = Fixture {
                kind: FixtureKind::Blinder,
                id: i,
                position: [-1.0 + f32::from(i), 0.8, -1.3],
                direction: [0.0, -0.2, -1.0],
                color: [1.0, 0.8, 0.55],
                intensity: [0.0, 0.7, 3.0][i as usize],
                ..Fixture::default()
            };
        }
        rig.count = 3;
        let mut p = StagePack::default();
        let look = StageRenderConfig::default();
        p.build(
            &rig,
            &look,
            StageTier::Medium,
            1.6,
            0.0,
            0,
            540,
            false,
            true,
        );
        // Level 0 draws nothing: it isn't packed at all.
        assert_eq!(p.cones.len(), 2);
        assert_eq!(p.uniform.off1[3], 2.0);
        for c in &p.cones {
            assert_eq!(c.pos[3], 3.0, "blinder kind");
            assert!(c.dir[3] < c.color[3], "outer cone wider than inner");
            assert!((c.extra[3] - BLINDER_LENS_M).abs() < 1e-6);
        }
        // The glint's level is the flash level (bounded), the colour carries the dimmer.
        assert!((p.cones[0].extra[0] - 0.7).abs() < 1e-6);
        assert_eq!(p.cones[1].extra[0], 1.5);
        assert!((p.cones[0].color[0] - 0.7).abs() < 1e-6);
        // Different lamps get different glint rotations.
        assert_ne!(p.cones[0].extra[2], p.cones[1].extra[2]);
    }

    #[test]
    fn no_rig_no_pass() {
        let mut rig = RigState::default();
        assert!(!stage_wanted(&rig), "count 0");
        rig = test_rig();
        assert!(stage_wanted(&rig));
        for style in [ShowStyle::Scope, ShowStyle::Classic] {
            rig.style = style;
            assert!(!stage_wanted(&rig), "{style:?}");
        }
        rig.style = ShowStyle::Hybrid;
        assert!(stage_wanted(&rig));
        rig.master = 0.0;
        assert!(!stage_wanted(&rig));
    }

    #[test]
    fn noise_tiles_and_spans_the_range() {
        let v = noise_volume();
        let n = NOISE_SIZE as usize;
        assert_eq!(v.len(), n * n * n * 4);
        let r: Vec<u8> = v.chunks(4).map(|t| t[0]).collect();
        let (lo, hi) = (r.iter().min().unwrap(), r.iter().max().unwrap());
        assert!(*lo < 40 && *hi > 215, "{lo}..{hi}");
        // Continuous across the wrap: neighbours across x = 63 → 0 differ like any neighbours.
        let at = |x: usize, y: usize, z: usize| i32::from(r[(z * n + y) * n + x]);
        let seam: i32 = (0..n).map(|y| (at(n - 1, y, 5) - at(0, y, 5)).abs()).sum();
        let inner: i32 = (0..n).map(|y| (at(30, y, 5) - at(31, y, 5)).abs()).sum();
        assert!(seam < inner * 3 + n as i32 * 4, "seam {seam} inner {inner}");
    }

    #[test]
    fn luminance_report_and_master_cap() {
        let grid = vec![[0.2, 0.5, 0.0, 0.0]; 4];
        let r = StageLuminance::from_grid(&grid, 1.0);
        assert!((r.mean - 0.2).abs() < 1e-6 && (r.bright_area - 0.5).abs() < 1e-6);
        let cfg = FlashConfig {
            strobe_enabled: true,
            max_per_second: 3.0,
            max_luminance_change: 0.1,
            large_area_fraction: 0.25,
            max_level: 0.85,
            limit_brightness: true,
            limit_rate: true,
        };
        // Large area: mean capped at max_luminance_change → master 0.5.
        assert!((cap_master(&r, 1.0, &cfg) - 0.5).abs() < 1e-5);
        // Small area: may rise by at most max_luminance_change per frame.
        let small = StageLuminance {
            bright_area: 0.05,
            ..r
        };
        assert!((cap_master(&small, 4.0, &cfg) - 1.5).abs() < 1e-5);
        assert_eq!(cap_master(&small, 1.2, &cfg), 1.2);
        // Nothing measured yet: no cap.
        assert_eq!(cap_master(&StageLuminance::default(), 0.8, &cfg), 0.8);
    }
}
