//! Phase 14 contract: the light rig. A persistent set of stage fixtures in 3D, in front of the screen.
//!
//! The desk (`osc-show`) updates a [`RigState`] every frame, and the renderer draws it. In Stage and Hybrid
//! styles it is drawn as light through haze; in Scope style as phosphor vectors.
//!
//! Fixtures are **always present**. Music moves them; hits push them rather than spawning them.
//!
//! **World space** (metres, right-handed, y up):
//! - The scope screen is a backdrop at **z = 0**, centred on the origin. It is [`SCREEN_HEIGHT`] tall and
//!   `SCREEN_HEIGHT × aspect` wide.
//! - The viewer looks along **+z** from the default camera at `(0, 0, -4.5)`.
//! - The stage volume (haze and fixtures) lies between the screen and the viewer: z ∈ [-3, 0.5].
//! - A typical truss is at y ≈ +1.4 and z ≈ -0.5, with floor fixtures at y ≈ -1.3.
//!
//! Strobes are not fixtures. Full-screen flashes stay on `SceneParams::strobe`, written only by the
//! FlashLimiter (CLAUDE.md rule 6).

use crate::scene::Rgb;
use serde::{Deserialize, Serialize};

/// Height of the scope screen in world metres (its width is this × the output aspect ratio).
pub const SCREEN_HEIGHT: f32 = 2.4;
/// The recommended most fixtures in a rig (the performance target). Only advice: the panel shows it and
/// warns above it, and nothing is refused.
pub const RECOMMENDED_FIXTURES: usize = 24;
/// Hard capacity (the renderer's storage buffers are this big): every kind at
/// [`crate::config::RigPlacement::MAX_PER_KIND`] in every position, side towers counted twice. A valid
/// `[show.rig]` can't exceed it.
pub const MAX_FIXTURES: usize = 4 * 5 * crate::config::RigPlacement::MAX_PER_KIND as usize;
// `RigState::count` and `Fixture::id` are u8.
const _: () = assert!(MAX_FIXTURES <= u8::MAX as usize);
/// The most rays one laser projector emits per frame (see [`laser_rays`]).
pub const MAX_LASER_RAYS: usize = 48;
/// The most individually aimed beams in a [`LaserShape::Beams`] laser (and bits in `LaserPattern::mask`).
pub const MAX_BEAMS: usize = 32;
/// Samples in a laser's custom `wave` shape (e.g. the live sub waveform).
pub const LASER_WAVE_LEN: usize = 32;

/// A 3D vector or point in world metres.
pub type Vec3 = [f32; 3];

/// How the light show is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowStyle {
    /// Real lights through fog in front of the screen (the default).
    #[default]
    Stage,
    /// Stage haze and light spill, with the lasers drawn as phosphor vectors.
    Hybrid,
    /// Everything drawn as phosphor vectors on the scope (no haze).
    Scope,
    /// The pre-Phase-14 spawned effects (no rig).
    Classic,
    /// Phase 15: Oscilliscape, a landscape of XY-scope orbs, one per part of the music (no rig, no scope
    /// trace). See [`crate::scape`].
    Oscilliscape,
}

/// What kind of stage fixture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureKind {
    /// An unused slot.
    #[default]
    Off,
    /// A laser projector: thin, hard, saturated beams in a scanned pattern.
    Laser,
    /// A moving-head spot or beam light: a cone that pans and tilts, with a sharp-edged beam and hot lens.
    MovingHead,
    /// A wash / par light: a wide, soft cone.
    Wash,
    /// Phase 14G: a blinder / flash lamp facing the viewer (the old twinkly straight-on spotlight, now in
    /// the 3D rig): a hot lens with a starburst glint and a short cone of light through the haze towards
    /// the camera. `direction` points roughly at the camera; `intensity` is its flash level, which the
    /// Director gates through the FlashLimiter's rules (rule 6).
    Blinder,
}

/// The pattern a laser projector scans. Its rays come from [`laser_rays`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaserShape {
    /// Beams spread in a flat fan (a "sheet" when `count` is high).
    #[default]
    Fan,
    /// Beams on a circle around the aim: a cone, or a tunnel in haze.
    Tunnel,
    /// A dense, slowly rippling flat sheet ("liquid sky"); `amplitude` is the ripple.
    Sheet,
    /// The fan's beams displaced by the `wave` samples (e.g. the sub waveform), a waveform drawn in light.
    Wave,
    /// A single beam (its spread is ignored).
    Single,
    /// Individually aimed beams: `beams[..count]` are each beam's own direction (unit vectors, world
    /// space). The desk moves every beam independently, so beams can converge on a point, separate, cross
    /// and chase. `direction`, `spread`, `rotation`, `phase` and `amplitude` are ignored.
    Beams,
}

/// The parameters of a laser projector's pattern. All angles are radians, relative to the aim.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LaserPattern {
    /// The scanned shape.
    pub shape: LaserShape,
    /// Number of beams (1..=[`MAX_LASER_RAYS`]).
    pub count: u8,
    /// Full spread of the fan, or the cone's full apex angle for a tunnel. 0..=π.
    pub spread: f32,
    /// Roll of the pattern around the aim axis.
    pub rotation: f32,
    /// Animation phase, in cycles (wraps at 1): ripple for a sheet, scroll for a wave.
    pub phase: f32,
    /// Shape amplitude (sheet ripple, wave displacement), as an angle. 0..=0.5.
    pub amplitude: f32,
    /// Custom displacement samples for `Wave`, -1..1.
    pub wave: [f32; LASER_WAVE_LEN],
    /// `Beams` only: each beam's direction (unit, world space). Only the first `count` are used.
    pub beams: [Vec3; MAX_BEAMS],
    /// Which beams are lit: bit `i` is beam `i` (for any shape). Beams from index 32 up are always lit.
    /// Use it for beam chases and blinks. `u32::MAX` = all lit.
    pub mask: u32,
}

impl Default for LaserPattern {
    fn default() -> Self {
        LaserPattern {
            shape: LaserShape::Fan,
            count: 1,
            spread: 0.0,
            rotation: 0.0,
            phase: 0.0,
            amplitude: 0.0,
            wave: [0.0; LASER_WAVE_LEN],
            beams: [[0.0, 0.0, 1.0]; MAX_BEAMS],
            mask: u32::MAX,
        }
    }
}

/// One stage fixture's state this frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    /// What it is (`Off` = unused slot).
    pub kind: FixtureKind,
    /// Stable id within the rig (for the renderer's per-fixture noise and history, and for tests).
    pub id: u8,
    /// Lens position, world metres.
    pub position: Vec3,
    /// Aim direction (unit vector). For a laser it is the pattern's centre axis.
    pub direction: Vec3,
    /// Colour, linear RGB (already resolved from the colour preset).
    pub color: Rgb,
    /// Dimmer, 0..1. The renderer maps it to emission; 0 means dark.
    pub intensity: f32,
    /// Full cone angle in radians for heads and washes (≈ 0.05 tight beam .. 0.9 wide wash). Ignored for lasers.
    pub beam_angle: f32,
    /// Edge softness 0..1 (0 = hard-edged beam, 1 = fully soft wash).
    pub softness: f32,
    /// Laser pattern (`Laser` only).
    pub laser: LaserPattern,
}

impl Default for Fixture {
    fn default() -> Self {
        Fixture {
            kind: FixtureKind::Off,
            id: 0,
            position: [0.0; 3],
            direction: [0.0, 0.0, 1.0],
            color: [1.0; 3],
            intensity: 0.0,
            beam_angle: 0.2,
            softness: 0.3,
            laser: LaserPattern::default(),
        }
    }
}

/// The haze the beams are seen through.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Haze {
    /// Base density, 0..1 (0 = clear air: beams are visible only where they hit something).
    pub density: f32,
    /// Drift velocity of the noise field, m/s.
    pub drift: Vec3,
    /// A fog burst (e.g. on a drop), 0..1. It adds density and turbulence, then decays.
    pub puff: f32,
    /// Seed for the noise field (stable for a session).
    pub seed: u32,
}

impl Default for Haze {
    fn default() -> Self {
        Haze {
            density: 0.35,
            drift: [0.05, 0.02, 0.0],
            puff: 0.0,
            seed: 1,
        }
    }
}

/// The viewer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    /// Eye position, world metres.
    pub position: Vec3,
    /// The point looked at.
    pub look_at: Vec3,
    /// Vertical field of view in degrees. The default frames the screen exactly.
    pub fov_deg: f32,
}

impl Default for Camera {
    fn default() -> Self {
        // Frames the SCREEN_HEIGHT-tall screen at z = 0 from z = -4.5: fov = 2·atan(1.2 / 4.5) ≈ 29.86°.
        Camera {
            position: [0.0, 0.0, -4.5],
            look_at: [0.0, 0.0, 0.0],
            fov_deg: 2.0 * (SCREEN_HEIGHT * 0.5 / 4.5f32).atan().to_degrees(),
        }
    }
}

/// Everything the renderer needs to draw the light show this frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigState {
    /// How to draw it.
    pub style: ShowStyle,
    /// Fixtures (at least `count`, at most [`MAX_FIXTURES`]). Only the first `count` are valid; any of
    /// those may be `Off`.
    pub fixtures: Vec<Fixture>,
    /// Number of valid fixtures.
    pub count: u8,
    /// Haze.
    pub haze: Haze,
    /// Camera.
    pub camera: Camera,
    /// Overall light-show level 0..1 (edge mode scales it down; `show.edge_intensity`).
    pub master: f32,
}

impl Default for RigState {
    fn default() -> Self {
        RigState {
            style: ShowStyle::Stage,
            fixtures: vec![Fixture::default(); RECOMMENDED_FIXTURES],
            count: 0,
            haze: Haze::default(),
            camera: Camera::default(),
            master: 1.0,
        }
    }
}

impl RigState {
    /// The valid, lit fixtures.
    pub fn active(&self) -> impl Iterator<Item = &Fixture> {
        self.fixtures[..self.count as usize]
            .iter()
            .filter(|f| f.kind != FixtureKind::Off && f.intensity > 0.0)
    }
}

fn normalize(v: Vec3) -> Vec3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-9 {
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

/// An orthonormal basis `(right, up)` perpendicular to `axis`. It is stable: "up" leans towards world +y.
pub fn basis(axis: Vec3) -> (Vec3, Vec3) {
    let a = normalize(axis);
    let helper = if a[1].abs() > 0.95 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let right = normalize(cross(helper, a));
    let up = cross(a, right);
    (right, up)
}

/// Expand a laser fixture's pattern into unit ray directions (world space), writing up to
/// [`MAX_LASER_RAYS`] into `out`. Returns how many were written.
///
/// This is shared by every renderer so they all draw the same beams. It is pure and deterministic, and the
/// same inputs always give the same rays.
pub fn laser_rays(f: &Fixture, out: &mut [Vec3; MAX_LASER_RAYS]) -> usize {
    let p = &f.laser;
    let n = (p.count as usize).clamp(1, MAX_LASER_RAYS);
    let (r0, u0) = basis(f.direction);
    // Roll the basis by `rotation`.
    let (sr, cr) = p.rotation.sin_cos();
    let right = [
        r0[0] * cr + u0[0] * sr,
        r0[1] * cr + u0[1] * sr,
        r0[2] * cr + u0[2] * sr,
    ];
    let up = [
        u0[0] * cr - r0[0] * sr,
        u0[1] * cr - r0[1] * sr,
        u0[2] * cr - r0[2] * sr,
    ];
    let axis = normalize(f.direction);
    let tau = std::f32::consts::TAU;
    let dir = |ax: f32, ay: f32| -> Vec3 {
        // Angles (radians) off the axis along right (ax) and up (ay).
        let (tx, ty) = (ax.tan(), ay.tan());
        normalize([
            axis[0] + right[0] * tx + up[0] * ty,
            axis[1] + right[1] * tx + up[1] * ty,
            axis[2] + right[2] * tx + up[2] * ty,
        ])
    };
    let spread = p.spread.clamp(0.0, std::f32::consts::PI * 0.95);
    let amp = p.amplitude.clamp(0.0, 0.5);
    let count = match p.shape {
        LaserShape::Single => 1,
        LaserShape::Beams => n.min(MAX_BEAMS),
        _ => n,
    };
    let mut written = 0;
    for i in 0..count {
        if i < 32 && p.mask & (1 << i) == 0 {
            continue;
        }
        let o = &mut out[written];
        written += 1;
        // Position across the pattern, -0.5..0.5 (fan) or 0..1 (tunnel).
        let s = if count > 1 {
            i as f32 / (count - 1) as f32 - 0.5
        } else {
            0.0
        };
        *o = match p.shape {
            LaserShape::Single => axis,
            LaserShape::Beams => normalize(p.beams[i]),
            LaserShape::Fan => dir(s * spread, 0.0),
            LaserShape::Sheet => dir(s * spread, amp * (tau * (s * 1.5 + p.phase)).sin()),
            LaserShape::Wave => {
                let k = ((s + 0.5) * (LASER_WAVE_LEN - 1) as f32 + p.phase * LASER_WAVE_LEN as f32)
                    .rem_euclid(LASER_WAVE_LEN as f32);
                let (k0, fr) = (k.floor() as usize % LASER_WAVE_LEN, k.fract());
                let w = p.wave[k0] * (1.0 - fr) + p.wave[(k0 + 1) % LASER_WAVE_LEN] * fr;
                dir(s * spread, amp * w.clamp(-1.0, 1.0))
            }
            LaserShape::Tunnel => {
                let a = tau * i as f32 / count as f32;
                let half = spread * 0.5;
                dir(half * a.cos(), half * a.sin())
            }
        };
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laser(shape: LaserShape, count: u8, spread: f32) -> Fixture {
        Fixture {
            kind: FixtureKind::Laser,
            direction: [0.0, -0.3, 1.0],
            intensity: 1.0,
            laser: LaserPattern {
                shape,
                count,
                spread,
                amplitude: 0.2,
                ..LaserPattern::default()
            },
            ..Fixture::default()
        }
    }

    #[test]
    fn rays_are_unit_and_deterministic() {
        for shape in [
            LaserShape::Fan,
            LaserShape::Tunnel,
            LaserShape::Sheet,
            LaserShape::Wave,
            LaserShape::Single,
        ] {
            let f = laser(shape, 12, 0.8);
            let mut a = [[0.0; 3]; MAX_LASER_RAYS];
            let mut b = [[0.0; 3]; MAX_LASER_RAYS];
            let n = laser_rays(&f, &mut a);
            assert_eq!(n, laser_rays(&f, &mut b));
            assert_eq!(a, b);
            for r in &a[..n] {
                let l = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
                assert!((l - 1.0).abs() < 1e-4, "{shape:?} {r:?}");
            }
        }
    }

    #[test]
    fn fan_spans_its_spread() {
        let f = laser(LaserShape::Fan, 9, 1.0);
        let mut r = [[0.0; 3]; MAX_LASER_RAYS];
        let n = laser_rays(&f, &mut r);
        let ax = normalize(f.direction);
        let ang = |v: Vec3| {
            (v[0] * ax[0] + v[1] * ax[1] + v[2] * ax[2])
                .clamp(-1.0, 1.0)
                .acos()
        };
        assert!((ang(r[0]) - 0.5).abs() < 1e-3);
        assert!((ang(r[n - 1]) - 0.5).abs() < 1e-3);
        assert!(ang(r[n / 2]) < 1e-3);
    }

    #[test]
    fn beams_and_mask() {
        let mut f = laser(LaserShape::Beams, 3, 0.0);
        f.laser.beams[0] = [1.0, 0.0, 1.0];
        f.laser.beams[1] = [0.0, 1.0, 1.0];
        f.laser.beams[2] = [-1.0, 0.0, 1.0];
        f.laser.mask = 0b101;
        let mut r = [[0.0; 3]; MAX_LASER_RAYS];
        let n = laser_rays(&f, &mut r);
        assert_eq!(n, 2);
        assert!((r[0][0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
        assert!((r[1][0] + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    }

    #[test]
    fn default_camera_frames_the_screen() {
        let c = Camera::default();
        let half = (c.fov_deg.to_radians() * 0.5).tan() * -c.position[2];
        assert!((half - SCREEN_HEIGHT * 0.5).abs() < 1e-4);
    }
}
