//! Phase 14C: the rig drawn as **phosphor vectors** (Scope style, and the lasers of Hybrid style).
//!
//! The same [`RigState`] the stage pass draws as light through haze is projected with `rig.camera` and
//! turned into beam [`Segment`]s, so it goes through the scope's own pipeline: phosphor persistence
//! (moving fixtures leave trails), bloom, halation and the CRT, as if the electron beam drew the light show.
//!
//! - **Lasers:** every ray from [`laser_rays`] is a line from the projected aperture to where it leaves the
//!   frame or reaches the screen plane (z = 0), where it burns a dot. Its brightness falls off along it
//!   (drawn as a few pieces). Fans and sheets become many thin lines; tunnels become cones of lines.
//! - **Moving heads and washes:** the cone's two silhouette edges (solved analytically for the eye), a few
//!   faint interior hatch lines (more for wider cones) and, where the cone reaches the screen, the scanned
//!   outline of its footprint ellipse. A viewer standing inside the beam sees a starburst instead.
//! - **Lenses:** a small circle with a hot dot, brighter when the fixture faces the viewer.
//!
//! The segment count is bounded by [`MAX_VECTOR_SEGMENTS`] (see [`VectorStats`] and docs/history/PHASE14C.md for
//! the budget): cones drop to a reduced detail level, then lasers use fewer falloff pieces, then rays are
//! thinned evenly per laser (kept beams brightened by √(n/kept), like the stage pass).
//!
//! Everything here is pure and deterministic, and it allocates nothing (it appends to the caller's buffer).

use crate::depth::Eye;
use crate::trace::Segment;
use osc_core::rig::{
    self, Camera, FixtureKind, MAX_FIXTURES, MAX_LASER_RAYS, RECOMMENDED_FIXTURES, RigState,
    ShowStyle, Vec3, laser_rays,
};

/// The most segments the rig adds to a frame (all fixtures together).
pub const MAX_VECTOR_SEGMENTS: usize = 2048;

/// The segment budget of a rig of `fixtures`: [`MAX_VECTOR_SEGMENTS`] up to the recommended size, then
/// growing in proportion, so no light of a bigger rig is dropped.
pub fn segment_budget(fixtures: usize) -> usize {
    MAX_VECTOR_SEGMENTS * fixtures.max(RECOMMENDED_FIXTURES) / RECOMMENDED_FIXTURES
}

/// Nearest view depth drawn, metres.
const NEAR: f32 = 0.05;
/// Lines are clipped a little outside the frame so their glow doesn't stop at the border.
const MARGIN: f32 = 1.03;
/// Laser rays that never reach the screen are drawn this far (metres) before the frame clips them.
const LASER_LEN: f32 = 14.0;
/// Head and wash cones end at the screen or after this many metres.
const CONE_LEN: f32 = 6.0;

/// Laser line brightness (× `beam.k`).
const LASER_GAIN: f32 = 0.3;
/// Laser line width (× the scope beam's).
const LASER_WIDTH: f32 = 0.7;
/// Laser brightness along the ray: TAIL + (1 − TAIL)·exp(−s / FALLOFF_M), s = metres from the aperture.
const LASER_FALLOFF_M: f32 = 2.2;
const LASER_TAIL: f32 = 0.12;
/// A pattern of n rays has each ray at (REF_RAYS / n)^DENSITY_POW of full brightness, so a 48-ray sheet
/// doesn't burn 48× hotter than a single beam (but still reads as denser).
const LASER_REF_RAYS: f32 = 6.0;
const LASER_DENSITY_POW: f32 = 0.8;
/// Energy of the dot a ray burns where it lands on the screen, and of a laser aperture (× `beam.k`).
const LASER_SCREEN_DOT: f32 = 0.9;
const LASER_APERTURE: f32 = 2.5;

/// Cone silhouette edge brightness and width (heads; washes use WASH_*).
const EDGE_GAIN: f32 = 0.3;
const EDGE_WIDTH: f32 = 0.8;
const WASH_GAIN: f32 = 0.2;
const WASH_WIDTH: f32 = 1.2;
/// Cone brightness along the edge: TAIL + (1 − TAIL)·exp(−s / FALLOFF_M).
const CONE_FALLOFF_M: f32 = 2.0;
const CONE_TAIL: f32 = 0.25;
/// Hatch lines inside a cone: one per HATCH_PER_RAD of full beam angle, up to MAX_HATCH, at HATCH_GAIN of
/// the edge brightness.
const HATCH_PER_RAD: f32 = 0.13;
const MAX_HATCH: usize = 6;
const HATCH_GAIN: f32 = 0.35;
/// The footprint outline where a cone meets the screen: points, and brightness relative to the edges.
const RING_POINTS: usize = 24;
const RING_GAIN: f32 = 0.75;
/// Lens: circle radius (metres, at least LENS_MIN_PX), circle brightness and hot-dot energy (× `beam.k`).
const LENS_RADIUS_M: f32 = 0.03;
const LENS_MIN_PX: f32 = 2.5;
const LENS_RING_POINTS: usize = 8;
const LENS_RING_GAIN: f32 = 0.6;
const LENS_DOT: f32 = 2.0;
/// Lens and dot brightness gain when the fixture aims straight at the viewer: 1 + FACING·facing².
const FACING: f32 = 3.0;

/// Segments one cone costs at most, at full and reduced detail.
const CONE_COST_FULL: usize = 2 * 4 + MAX_HATCH * 2 + RING_POINTS + LENS_RING_POINTS + 1;
const CONE_COST_REDUCED: usize = 2 * 2 + 3 + RING_POINTS / 2 + 1;

/// Which parts of the rig are drawn as vectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorParts {
    /// None (Stage and Classic styles, or nothing lit).
    None,
    /// Lasers only (Hybrid: the stage pass draws heads and washes).
    Lasers,
    /// Every fixture (Scope).
    All,
}

/// What the vector pass draws for this rig.
pub fn vector_parts(rig: &RigState) -> VectorParts {
    if rig.count == 0 || !above(rig.master, 0.0) {
        return VectorParts::None;
    }
    match rig.style {
        ShowStyle::Scope => VectorParts::All,
        ShowStyle::Hybrid => VectorParts::Lasers,
        ShowStyle::Stage | ShowStyle::Classic | ShowStyle::Oscilliscape => VectorParts::None,
    }
}

/// What one build drew (diagnostics, tests).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VectorStats {
    /// Segments appended.
    pub segments: usize,
    /// Laser rays the rig asked for.
    pub rays_wanted: usize,
    /// Laser rays drawn (after thinning to the budget; rays entirely outside the frame count as drawn).
    pub rays_kept: usize,
    /// Falloff pieces per laser ray (4 down to 1 as the budget tightens).
    pub laser_pieces: usize,
    /// Cones drawn at full detail (false: reduced).
    pub cones_full: bool,
}

/// `x > min`, false for NaN.
fn above(x: f32, min: f32) -> bool {
    x > min
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn mul(a: Vec3, k: f32) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(v: Vec3) -> Vec3 {
    let l = dot(v, v).sqrt();
    if l > 1e-9 && l.is_finite() {
        mul(v, 1.0 / l)
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn finite3(v: Vec3) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// The camera as a pinhole projection onto the output, matching the stage pass (stage.wgsl): screen right
/// is `cross(world up, forward)`, pixels have y down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projector {
    eye: Vec3,
    right: Vec3,
    up: Vec3,
    fwd: Vec3,
    tan_half: f32,
    aspect: f32,
    /// How far the picture is moved, per metre of depth (3D).
    shear: f32,
    width: f32,
    height: f32,
}

impl Projector {
    /// The projection of `camera` onto a `width × height` px output. Non-finite inputs fall back to the
    /// default camera's values (as the stage pass does).
    pub fn new(camera: &Camera, width: f32, height: f32) -> Projector {
        let eye = if finite3(camera.position) {
            camera.position
        } else {
            [0.0, 0.0, -4.5]
        };
        let look = if finite3(camera.look_at) {
            camera.look_at
        } else {
            [0.0; 3]
        };
        let fwd = norm(sub(look, eye));
        let right = {
            let r = cross([0.0, 1.0, 0.0], fwd);
            if dot(r, r) < 1e-6 {
                [1.0, 0.0, 0.0]
            } else {
                norm(r)
            }
        };
        let up = cross(fwd, right);
        let fov = if camera.fov_deg.is_finite() {
            camera.fov_deg.clamp(5.0, 150.0)
        } else {
            30.0
        };
        let (width, height) = (width.max(1.0), height.max(1.0));
        Projector {
            eye,
            right,
            up,
            fwd,
            tan_half: (fov.to_radians() * 0.5).tan(),
            aspect: width / height,
            shear: 0.0,
            width,
            height,
        }
    }

    /// The view of one eye beside the camera, in a picture `width` px wide. What is `eye.screen` of the way from
    /// the camera to `glass` m appears at the same place in both eyes' pictures.
    pub fn for_eye(mut self, eye: Eye, glass: f32) -> Projector {
        let (aside, shear) = aside(eye, glass, self.tan_half * self.aspect);
        self.eye = add(self.eye, mul(self.right, aside));
        self.shear = shear;
        self
    }

    /// The eye position.
    pub fn eye(&self) -> Vec3 {
        self.eye
    }

    /// View-space coordinates (right, up, depth) of a world point.
    pub fn view(&self, p: Vec3) -> Vec3 {
        let d = sub(p, self.eye);
        let z = dot(d, self.fwd);
        [dot(d, self.right) + self.shear * z, dot(d, self.up), z]
    }

    /// Normalised device coordinates (x right, y up, ±1 at the frame edges), or `None` behind the camera.
    pub fn ndc(&self, p: Vec3) -> Option<[f32; 2]> {
        let v = self.view(p);
        (v[2] >= NEAR).then(|| {
            [
                v[0] / (v[2] * self.tan_half * self.aspect),
                v[1] / (v[2] * self.tan_half),
            ]
        })
    }

    /// Output pixel coordinates (y down), or `None` behind the camera.
    pub fn px(&self, p: Vec3) -> Option<[f32; 2]> {
        self.ndc(p).map(|n| {
            [
                (n[0] + 1.0) * 0.5 * self.width,
                (1.0 - n[1]) * 0.5 * self.height,
            ]
        })
    }

    /// Pixels per metre (perpendicular to the view) at `p`'s depth.
    pub fn px_per_m(&self, p: Vec3) -> f32 {
        let z = self.view(p)[2].max(NEAR);
        self.height * 0.5 / (z * self.tan_half)
    }

    /// The part `[t0, t1]` of the world segment `a → b` (t = 0 at a, 1 at b) that is in front of the
    /// camera, inside the frame (with a small margin) and not behind the screen plane z = 0. The flag is
    /// true when the segment is cut short by the screen plane (it lands on the screen).
    pub fn clip(&self, a: Vec3, b: Vec3) -> Option<(f32, f32, bool)> {
        let (va, vb) = (self.view(a), self.view(b));
        let tx = self.tan_half * self.aspect * MARGIN;
        let ty = self.tan_half * MARGIN;
        // Each constraint is affine in t and must stay ≥ 0.
        let cons = |v: Vec3, w: Vec3| -> [f32; 6] {
            [
                v[2] - NEAR,
                tx * v[2] - v[0],
                tx * v[2] + v[0],
                ty * v[2] - v[1],
                ty * v[2] + v[1],
                1e-4 - w[2],
            ]
        };
        let (fa, fb) = (cons(va, a), cons(vb, b));
        let (mut t0, mut t1, mut screen) = (0.0f32, 1.0f32, false);
        for (i, (&ca, &cb)) in fa.iter().zip(fb.iter()).enumerate() {
            if !(ca.is_finite() && cb.is_finite()) || (ca < 0.0 && cb < 0.0) {
                return None;
            }
            if ca < 0.0 {
                t0 = t0.max(ca / (ca - cb));
            } else if cb < 0.0 {
                let t = ca / (ca - cb);
                if t < t1 {
                    t1 = t;
                    screen = i == 5;
                }
            }
        }
        (t1 - t0 > 1e-5).then_some((t0, t1, screen))
    }

    fn inside(&self, p: [f32; 2]) -> bool {
        (0.0..=self.width).contains(&p[0]) && (0.0..=self.height).contains(&p[1])
    }
}

/// Appends segments up to a hard cap.
struct Sink<'a> {
    out: &'a mut Vec<Segment>,
    end: usize,
}

impl Sink<'_> {
    fn full(&self) -> bool {
        self.out.len() >= self.end
    }

    /// A straight line of uniform peak brightness `bright` (the shader spreads energy over the length).
    fn line(&mut self, a: [f32; 2], b: [f32; 2], col: [f32; 3], bright: f32, width: f32) {
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        if self.full() || !above(bright, 0.0) || !above(len, 0.05) || !len.is_finite() {
            return;
        }
        let e = bright * len;
        self.out.push(Segment {
            a,
            b,
            color: [col[0] * e, col[1] * e, col[2] * e],
            width,
        });
    }

    /// A round dot carrying `energy` (a zero-length segment: peak = energy / ε).
    fn dot(&mut self, p: [f32; 2], col: [f32; 3], energy: f32, width: f32) {
        if self.full() || !above(energy, 0.0) || !p[0].is_finite() || !p[1].is_finite() {
            return;
        }
        self.out.push(Segment {
            a: p,
            b: p,
            color: [col[0] * energy, col[1] * energy, col[2] * energy],
            width,
        });
    }
}

/// Draw the world line `a → b`, clipped by `proj`, in `pieces` pieces whose brightness follows
/// `bright(s)` (s = metres from a). Returns the clipped end in px and whether it lands on the screen.
#[allow(clippy::too_many_arguments)]
fn line3(
    sink: &mut Sink,
    proj: &Projector,
    a: Vec3,
    b: Vec3,
    col: [f32; 3],
    bright: impl Fn(f32) -> f32,
    pieces: usize,
    width: f32,
) -> Option<([f32; 2], bool)> {
    let (t0, t1, screen) = proj.clip(a, b)?;
    let d = sub(b, a);
    let len = dot(d, d).sqrt();
    let at = |t: f32| add(a, mul(d, t));
    let n = pieces.max(1);
    let mut prev = proj.px(at(t0))?;
    for i in 0..n {
        let (ta, tb) = (
            t0 + (t1 - t0) * i as f32 / n as f32,
            t0 + (t1 - t0) * (i + 1) as f32 / n as f32,
        );
        let next = proj.px(at(tb))?;
        sink.line(prev, next, col, bright(len * 0.5 * (ta + tb)), width);
        prev = next;
    }
    Some((prev, screen))
}

fn falloff(s: f32, metres: f32, tail: f32) -> f32 {
    tail + (1.0 - tail) * (-s / metres).exp()
}

/// The vector rendering of a rig.
#[derive(Debug, Clone, Copy, Default)]
pub struct VectorRig;

/// How far to the right of the camera an eye is (m) and how far its picture moves back per metre of depth.
/// `tan` = half the picture's width at 1 m.
pub(crate) fn aside(eye: Eye, glass: f32, tan: f32) -> (f32, f32) {
    let glass = if glass.is_finite() { glass } else { 4.5 };
    let screen = (eye.screen * glass).max(0.5);
    let aside = eye.far * screen * tan;
    (aside, aside / screen)
}

/// Metres from the camera to what it looks at.
pub(crate) fn glass(camera: &Camera) -> f32 {
    let d = sub(camera.look_at, camera.position);
    dot(d, d).sqrt()
}

impl VectorRig {
    /// Append the rig's vector segments (in output px) to `out`, at most [`segment_budget`] of them.
    ///
    /// `k` is the scope's `beam.k`, so the rig's lines sit at the scope trace's brightness; colours are the
    /// fixtures' × intensity × `rig.master`. Pure and deterministic.
    pub fn build(
        rig: &RigState,
        parts: VectorParts,
        k: f32,
        width: f32,
        height: f32,
        out: &mut Vec<Segment>,
    ) -> VectorStats {
        VectorRig::build_for(rig, parts, k, [width, height], Eye::default(), out)
    }

    /// [`VectorRig::build`] as one eye sees it.
    pub fn build_for(
        rig: &RigState,
        parts: VectorParts,
        k: f32,
        [width, height]: [f32; 2],
        eye: Eye,
        out: &mut Vec<Segment>,
    ) -> VectorStats {
        let mut stats = VectorStats::default();
        if parts == VectorParts::None || !above(k, 0.0) || !above(rig.master, 0.0) {
            return stats;
        }
        let master = rig.master.min(1.5);
        let proj = Projector::new(&rig.camera, width, height).for_eye(eye, glass(&rig.camera));
        let start = out.len();
        let budget = segment_budget(rig.count as usize);
        let mut sink = Sink {
            out,
            end: start + budget,
        };
        let fixtures = &rig.fixtures[..(rig.count as usize)
            .min(rig.fixtures.len())
            .min(MAX_FIXTURES)];
        let usable = |f: &&rig::Fixture| {
            f.intensity > 0.0
                && f.intensity.is_finite()
                && finite3(f.position)
                && finite3(f.direction)
        };
        let colour = |f: &rig::Fixture| {
            let s = f.intensity.min(4.0) * master;
            [
                f.color[0].max(0.0) * s,
                f.color[1].max(0.0) * s,
                f.color[2].max(0.0) * s,
            ]
        };

        // ---- budget
        let cones = if parts == VectorParts::All {
            fixtures
                .iter()
                .filter(usable)
                .filter(|f| matches!(f.kind, FixtureKind::MovingHead | FixtureKind::Wash))
                .count()
        } else {
            0
        };
        let lasers = fixtures
            .iter()
            .filter(usable)
            .filter(|f| f.kind == FixtureKind::Laser);
        let n_lasers = lasers.clone().count();
        stats.rays_wanted = lasers
            .map(|f| match f.laser.shape {
                rig::LaserShape::Single => 1,
                _ => (f.laser.count as usize).clamp(1, MAX_LASER_RAYS),
            })
            .sum();
        stats.cones_full = cones * CONE_COST_FULL <= budget / 2;
        let cone_cost = cones
            * if stats.cones_full {
                CONE_COST_FULL
            } else {
                CONE_COST_REDUCED
            };
        let laser_room = budget.saturating_sub(cone_cost + n_lasers);
        // A ray costs its pieces plus a screen dot.
        let rays = stats.rays_wanted.max(1);
        stats.laser_pieces = (1..=4)
            .rev()
            .find(|p| rays * (p + 1) <= laser_room)
            .unwrap_or(1);
        let ray_budget = (laser_room / (stats.laser_pieces + 1)).min(stats.rays_wanted);

        // ---- heads and washes
        if parts == VectorParts::All {
            for f in fixtures.iter().filter(usable) {
                if matches!(f.kind, FixtureKind::MovingHead | FixtureKind::Wash) {
                    cone(&mut sink, &proj, f, colour(f), k, stats.cones_full);
                }
            }
        }

        // ---- lasers
        let mut dirs = [[0.0f32; 3]; MAX_LASER_RAYS];
        for f in fixtures.iter().filter(usable) {
            if f.kind != FixtureKind::Laser || f.position[2] > 1e-3 {
                continue;
            }
            let col = colour(f);
            let n = laser_rays(f, &mut dirs);
            let keep = if stats.rays_wanted > ray_budget {
                (n * ray_budget / stats.rays_wanted).clamp(1, n)
            } else {
                n
            };
            stats.rays_kept += keep;
            let boost = (n as f32 / keep as f32).sqrt();
            let density = (LASER_REF_RAYS / n as f32).powf(LASER_DENSITY_POW).min(1.0);
            let b = k * LASER_GAIN * boost * density;
            let o = f.position;
            for j in 0..keep {
                let i = if keep == n {
                    j
                } else {
                    (j * (n - 1)) / (keep - 1).max(1)
                };
                let end = add(o, mul(dirs[i], LASER_LEN));
                let hit = line3(
                    &mut sink,
                    &proj,
                    o,
                    end,
                    col,
                    |s| b * falloff(s, LASER_FALLOFF_M, LASER_TAIL),
                    stats.laser_pieces,
                    LASER_WIDTH,
                );
                if let Some((p, true)) = hit {
                    sink.dot(p, col, k * LASER_SCREEN_DOT * boost * density, 1.0);
                }
            }
            // The aperture: a hot point, flaring when the pattern points at the viewer.
            if let Some(p) = proj.px(o).filter(|p| proj.inside(*p)) {
                let v = norm(sub(proj.eye(), o));
                let facing = dot(norm(f.direction), v).max(0.0);
                sink.dot(
                    p,
                    col,
                    k * LASER_APERTURE * (1.0 + FACING * facing * facing),
                    1.2,
                );
            }
        }
        stats.segments = sink.out.len() - start;
        stats
    }
}

/// Where a cone generator from `p` along `g` ends: on the screen (z = 0) if it gets there within
/// CONE_LEN, else after CONE_LEN.
fn cone_end(p: Vec3, g: Vec3) -> (Vec3, bool) {
    if g[2] > 1e-4 {
        let t = -p[2] / g[2];
        if t <= CONE_LEN {
            return (add(p, mul(g, t.max(0.0))), true);
        }
    }
    (add(p, mul(g, CONE_LEN)), false)
}

/// A moving head or wash: silhouette edges, hatch, footprint outline, lens.
fn cone(sink: &mut Sink, proj: &Projector, f: &rig::Fixture, col: [f32; 3], k: f32, full: bool) {
    let wash = f.kind == FixtureKind::Wash;
    let p = f.position;
    if p[2] > 1e-3 {
        return; // behind the screen
    }
    let a = norm(f.direction);
    let half = (f.beam_angle * 0.5).clamp(0.004, 1.3);
    let soft = f.softness.clamp(0.0, 1.0);
    let (u, w) = rig::basis(a);
    let (sh, ch) = half.sin_cos();
    let generator = |phi: f32| {
        let (s, c) = phi.sin_cos();
        norm(add(mul(a, ch), mul(add(mul(u, c), mul(w, s)), sh)))
    };
    let (gain, width) = if wash {
        (WASH_GAIN, WASH_WIDTH)
    } else {
        (EDGE_GAIN, EDGE_WIDTH * (1.0 + 0.6 * soft))
    };
    let b = k * gain;
    let pieces = if full { 4 } else { 2 };
    let edge = |s: f32| b * falloff(s, CONE_FALLOFF_M, CONE_TAIL);

    // Silhouette: generators whose tangent plane contains the eye: cos(φ − ψ) = tan(half)·(a·v)/ρ.
    let v = norm(sub(p, proj.eye()));
    let (uv, wv) = (dot(u, v), dot(w, v));
    let rho = (uv * uv + wv * wv).sqrt();
    let c = if rho > 1e-5 {
        half.tan() * dot(a, v) / rho
    } else {
        f32::INFINITY
    };
    if c.abs() <= 1.0 {
        let psi = wv.atan2(uv);
        let delta = c.acos();
        let (p1, p2) = (psi + delta, psi - delta);
        for phi in [p1, p2] {
            let (e, _) = cone_end(p, generator(phi));
            line3(sink, proj, p, e, col, edge, pieces, width);
        }
        // Hatch: faint generators between the two edges, more for wider cones.
        let n = ((f.beam_angle / HATCH_PER_RAD).round() as usize).clamp(1, MAX_HATCH);
        let n = if full { n } else { n.min(3) };
        let hatch_pieces = if full { 2 } else { 1 };
        for i in 0..n {
            let phi = p2 + (p1 - p2) * (i + 1) as f32 / (n + 1) as f32;
            let (e, _) = cone_end(p, generator(phi));
            line3(
                sink,
                proj,
                p,
                e,
                col,
                |s| edge(s) * HATCH_GAIN,
                hatch_pieces,
                width * 0.8,
            );
        }
    } else {
        // The eye is inside the beam: it reads as a starburst of generators around the lens.
        let n = if full { 8 } else { 4 };
        for i in 0..n {
            let phi = std::f32::consts::TAU * i as f32 / n as f32;
            let (e, _) = cone_end(p, generator(phi));
            line3(
                sink,
                proj,
                p,
                e,
                col,
                |s| edge(s) * HATCH_GAIN,
                pieces / 2,
                width,
            );
        }
    }

    // Footprint on the screen, as a scanned outline: the arcs of it where neighbouring generators land.
    let pts = if full { RING_POINTS } else { RING_POINTS / 2 };
    let at = |i: usize| {
        cone_end(
            p,
            generator(std::f32::consts::TAU * (i % pts) as f32 / pts as f32),
        )
    };
    // Pull the outline a hair off the glass so the screen-plane clip doesn't eat it.
    let lift = |q: Vec3| [q[0], q[1], q[2] - 1e-3];
    let mut prev = at(0);
    for i in 0..pts {
        let next = at(i + 1);
        if prev.1 && next.1 {
            let s = dot(sub(prev.0, p), sub(prev.0, p)).sqrt();
            let rb = edge(s) * RING_GAIN;
            line3(
                sink,
                proj,
                lift(prev.0),
                lift(next.0),
                col,
                |_| rb,
                1,
                width,
            );
        }
        prev = next;
    }

    // Lens: a small circle and a hot dot, brighter when it faces the viewer.
    if let Some(c) = proj.px(p).filter(|c| proj.inside(*c)) {
        let facing = dot(a, mul(v, -1.0)).max(0.0);
        let glow = 1.0 + FACING * facing * facing;
        let r = (LENS_RADIUS_M * if wash { 1.6 } else { 1.0 } * proj.px_per_m(p)).max(LENS_MIN_PX);
        if full {
            let ring = |i: usize| {
                let t = std::f32::consts::TAU * i as f32 / LENS_RING_POINTS as f32;
                [c[0] + r * t.cos(), c[1] + r * t.sin()]
            };
            for i in 0..LENS_RING_POINTS {
                sink.line(ring(i), ring(i + 1), col, k * LENS_RING_GAIN * glow, 0.8);
            }
        }
        sink.dot(c, col, k * LENS_DOT * glow, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::rig::{Fixture, LaserPattern, LaserShape, SCREEN_HEIGHT};

    const W: f32 = 1600.0;
    const H: f32 = 900.0;

    fn laser(id: u8, count: u8, shape: LaserShape) -> Fixture {
        Fixture {
            kind: FixtureKind::Laser,
            id,
            position: [0.0, -1.0, -0.3],
            direction: norm([0.0, 0.4, 1.0]),
            color: [0.1, 1.0, 0.2],
            intensity: 1.0,
            laser: LaserPattern {
                shape,
                count,
                spread: 1.2,
                ..LaserPattern::default()
            },
            ..Fixture::default()
        }
    }

    fn head(id: u8, kind: FixtureKind, angle: f32) -> Fixture {
        Fixture {
            kind,
            id,
            position: [-0.8 + 0.1 * id as f32, 0.9, -0.5],
            direction: norm([0.3, -1.0, 0.4]),
            color: [1.0, 0.3, 0.8],
            intensity: 1.0,
            beam_angle: angle,
            softness: 0.3,
            ..Fixture::default()
        }
    }

    fn rig(style: ShowStyle, fixtures: &[Fixture]) -> RigState {
        RigState {
            style,
            count: fixtures.len() as u8,
            fixtures: fixtures.to_vec(),
            ..RigState::default()
        }
    }

    #[test]
    fn screen_plane_points_map_to_the_expected_ndc() {
        let p = Projector::new(&Camera::default(), W, H);
        let half_h = SCREEN_HEIGHT * 0.5;
        let half_w = half_h * W / H;
        let close =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
        for (pt, want) in [
            ([0.0, 0.0, 0.0], [0.0, 0.0]),
            ([half_w, 0.0, 0.0], [1.0, 0.0]),
            ([-half_w, half_h, 0.0], [-1.0, 1.0]),
            ([0.25 * half_w, -0.5 * half_h, 0.0], [0.25, -0.5]),
        ] {
            let got = p.ndc(pt).unwrap();
            assert!(close(got, want), "{pt:?}: {got:?} vs {want:?}");
        }
        // Pixels: y down, the corners of the screen are the corners of the output.
        let c = p.px([-half_w, half_h, 0.0]).unwrap();
        assert!(c[0].abs() < 1e-2 && c[1].abs() < 1e-2, "{c:?}");
        let c = p.px([half_w, -half_h, 0.0]).unwrap();
        assert!((c[0] - W).abs() < 0.05 && (c[1] - H).abs() < 0.05, "{c:?}");
        // Closer points spread further: a point at x = 1 nearer the viewer lands further right.
        assert!(p.ndc([1.0, 0.0, -2.0]).unwrap()[0] > p.ndc([1.0, 0.0, 0.0]).unwrap()[0]);
        // Behind the camera: nothing.
        assert!(p.ndc([0.0, 0.0, -5.0]).is_none());
    }

    #[test]
    fn clipping_stops_at_the_screen_and_the_frame() {
        let p = Projector::new(&Camera::default(), W, H);
        // From in front of the screen straight back into it: cut at z = 0, flagged as landing.
        let (t0, t1, screen) = p.clip([0.0, 0.0, -1.0], [0.0, 0.0, 1.0]).unwrap();
        assert!(t0 == 0.0 && (t1 - 0.5).abs() < 1e-3 && screen);
        // Sideways out of the frame: cut at the frame (with margin), not landing.
        let (_, t1, screen) = p.clip([0.0, 0.0, -1.0], [100.0, 0.0, -1.0]).unwrap();
        assert!(!screen);
        let edge = p.ndc([100.0 * t1, 0.0, -1.0]).unwrap();
        assert!((edge[0] - MARGIN).abs() < 1e-3, "{edge:?}");
        // Entirely behind the screen or outside the frame: nothing.
        assert!(p.clip([0.0, 0.0, 0.5], [0.0, 1.0, 1.0]).is_none());
        assert!(p.clip([50.0, 0.0, -1.0], [60.0, 0.0, -1.0]).is_none());
    }

    #[test]
    fn style_decides_the_parts() {
        let f = [
            laser(0, 8, LaserShape::Fan),
            head(1, FixtureKind::MovingHead, 0.1),
        ];
        assert_eq!(vector_parts(&rig(ShowStyle::Scope, &f)), VectorParts::All);
        assert_eq!(
            vector_parts(&rig(ShowStyle::Hybrid, &f)),
            VectorParts::Lasers
        );
        assert_eq!(vector_parts(&rig(ShowStyle::Stage, &f)), VectorParts::None);
        assert_eq!(
            vector_parts(&rig(ShowStyle::Classic, &f)),
            VectorParts::None
        );
        let mut dark = rig(ShowStyle::Scope, &f);
        dark.master = 0.0;
        assert_eq!(vector_parts(&dark), VectorParts::None);
        assert_eq!(vector_parts(&rig(ShowStyle::Scope, &[])), VectorParts::None);

        // Hybrid draws only the lasers; nothing at all draws nothing.
        let mut out = Vec::new();
        let s = VectorRig::build(
            &rig(ShowStyle::Scope, &f[1..]),
            VectorParts::Lasers,
            2.0,
            W,
            H,
            &mut out,
        );
        assert_eq!((s.segments, out.len()), (0, 0));
        let s = VectorRig::build(
            &rig(ShowStyle::Scope, &f),
            VectorParts::None,
            2.0,
            W,
            H,
            &mut out,
        );
        assert_eq!((s.segments, out.len()), (0, 0));
        let lasers_only = VectorRig::build(
            &rig(ShowStyle::Hybrid, &f),
            VectorParts::Lasers,
            2.0,
            W,
            H,
            &mut out,
        )
        .segments;
        out.clear();
        let all = VectorRig::build(
            &rig(ShowStyle::Scope, &f),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        )
        .segments;
        assert!(lasers_only > 8 && all > lasers_only, "{lasers_only} {all}");
    }

    #[test]
    fn build_is_deterministic_appends_and_respects_master() {
        let f = [
            laser(0, 24, LaserShape::Tunnel),
            head(1, FixtureKind::MovingHead, 0.1),
            head(2, FixtureKind::Wash, 0.8),
        ];
        let r = rig(ShowStyle::Scope, &f);
        let pre = Segment {
            a: [1.0, 2.0],
            b: [3.0, 4.0],
            color: [1.0; 3],
            width: 1.0,
        };
        let mut a = vec![pre];
        let mut b = vec![pre];
        let sa = VectorRig::build(&r, VectorParts::All, 2.0, W, H, &mut a);
        let sb = VectorRig::build(&r, VectorParts::All, 2.0, W, H, &mut b);
        assert_eq!(sa, sb);
        assert_eq!(a, b);
        assert_eq!(a[0], pre);
        assert_eq!(sa.segments, a.len() - 1);
        for s in &a[1..] {
            assert!(
                s.a.iter()
                    .chain(&s.b)
                    .chain(&s.color)
                    .all(|x| x.is_finite()),
                "{s:?}"
            );
            assert!(s.width > 0.0);
        }
        // Half the master: the same lines at half the light.
        let mut half = r;
        half.master = 0.5;
        let mut c = vec![pre];
        VectorRig::build(&half, VectorParts::All, 2.0, W, H, &mut c);
        assert_eq!(c.len(), a.len());
        for (x, y) in a[1..].iter().zip(&c[1..]) {
            assert_eq!(x.a, y.a);
            assert!((x.color[1] * 0.5 - y.color[1]).abs() <= 1e-4 * x.color[1].abs().max(1.0));
        }
    }

    #[test]
    fn laser_rays_fall_off_and_land_on_the_screen() {
        // A single beam straight into the screen: pieces get dimmer away from the aperture, then a dot.
        let mut f = laser(0, 1, LaserShape::Single);
        f.position = [0.0, 0.0, -2.0];
        f.direction = norm([0.3, 0.1, 1.0]);
        let mut out = Vec::new();
        let s = VectorRig::build(
            &rig(ShowStyle::Scope, &[f]),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        assert_eq!(s.laser_pieces, 4);
        let lines: Vec<&Segment> = out.iter().filter(|g| g.a != g.b).collect();
        assert_eq!(lines.len(), 4);
        let peak = |g: &Segment| {
            let len = ((g.b[0] - g.a[0]).powi(2) + (g.b[1] - g.a[1]).powi(2)).sqrt();
            g.color[1] / len
        };
        for w in lines.windows(2) {
            assert!(
                peak(w[1]) < peak(w[0]),
                "falloff {} -> {}",
                peak(w[0]),
                peak(w[1])
            );
            assert_eq!(w[0].b, w[1].a, "pieces join");
        }
        // The landing point is where the ray meets z = 0.
        let proj = Projector::new(&Camera::default(), W, H);
        let t = 2.0 / f.direction[2];
        let land = proj.px(add(f.position, mul(f.direction, t))).unwrap();
        let end = lines[3].b;
        assert!((end[0] - land[0]).abs() < 0.5 && (end[1] - land[1]).abs() < 0.5);
        let dots = out.iter().filter(|g| g.a == g.b).count();
        assert_eq!(dots, 2, "screen dot + aperture");
    }

    #[test]
    fn segments_stay_within_the_budget_and_degrade_gracefully() {
        // The worst case: every slot a 48-ray sheet, then every slot a wide wash.
        let lasers: Vec<Fixture> = (0..RECOMMENDED_FIXTURES as u8)
            .map(|i| {
                let mut f = laser(i, MAX_LASER_RAYS as u8, LaserShape::Sheet);
                f.position[0] = -2.0 + 0.17 * i as f32;
                f
            })
            .collect();
        let mut out = Vec::new();
        let s = VectorRig::build(
            &rig(ShowStyle::Scope, &lasers),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        assert!(s.segments <= MAX_VECTOR_SEGMENTS, "{s:?}");
        assert_eq!(s.rays_wanted, RECOMMENDED_FIXTURES * MAX_LASER_RAYS);
        assert!(s.laser_pieces == 1 && s.rays_kept < s.rays_wanted, "{s:?}");
        assert!(
            s.rays_kept >= MAX_VECTOR_SEGMENTS / 3,
            "thinned too far: {s:?}"
        );

        let washes: Vec<Fixture> = (0..RECOMMENDED_FIXTURES as u8)
            .map(|i| head(i, FixtureKind::Wash, 1.2))
            .collect();
        out.clear();
        let s = VectorRig::build(
            &rig(ShowStyle::Scope, &washes),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        assert!(s.segments <= MAX_VECTOR_SEGMENTS && !s.cones_full, "{s:?}");

        // Far over the recommended size, every light is still drawn: 120 cones and 60 lasers.
        let big: Vec<Fixture> = (0..180u8)
            .map(|i| {
                if i < 120 {
                    head(i, FixtureKind::Wash, 1.2)
                } else {
                    laser(i, MAX_LASER_RAYS as u8, LaserShape::Sheet)
                }
            })
            .collect();
        out.clear();
        let s = VectorRig::build(
            &rig(ShowStyle::Scope, &big),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        assert!(s.segments < segment_budget(big.len()), "{s:?}");
        assert!(s.rays_kept >= 60 * 8, "{s:?}");

        // A mixed half-and-half worst case, and a small rig keeps full detail.
        let mixed: Vec<Fixture> = lasers[..12].iter().chain(&washes[12..]).copied().collect();
        out.clear();
        let s = VectorRig::build(
            &rig(ShowStyle::Scope, &mixed),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        assert!(s.segments <= MAX_VECTOR_SEGMENTS, "{s:?}");
        out.clear();
        let s = VectorRig::build(
            &rig(ShowStyle::Scope, &lasers[..3]),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        assert!(s.laser_pieces >= 3 && s.rays_kept == s.rays_wanted, "{s:?}");
    }

    #[test]
    fn cones_draw_edges_hatch_and_lens_and_survive_bad_input() {
        // Aimed back onto the glass, so the whole footprint lands on the screen.
        let into_screen = |angle: f32| Fixture {
            position: [0.0, 0.5, -1.0],
            direction: norm([0.2, -0.4, 1.0]),
            ..head(0, FixtureKind::MovingHead, angle)
        };
        let mut out = Vec::new();
        let narrow = VectorRig::build(
            &rig(ShowStyle::Scope, &[into_screen(0.08)]),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        out.clear();
        let wide = VectorRig::build(
            &rig(ShowStyle::Scope, &[into_screen(0.7)]),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        assert!(narrow.segments >= 10, "{narrow:?}");
        assert!(
            wide.segments > narrow.segments,
            "wider cones get more hatch: {narrow:?} {wide:?}"
        );

        // Aimed straight at the eye: the starburst, no panic.
        let mut f = head(0, FixtureKind::MovingHead, 0.3);
        f.position = [0.0, 0.0, -1.0];
        f.direction = [0.0, 0.0, -1.0];
        out.clear();
        let s = VectorRig::build(
            &rig(ShowStyle::Scope, &[f]),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        assert!(s.segments > 4, "{s:?}");

        // NaNs and out-of-range values draw nothing harmful.
        let mut bad = head(0, FixtureKind::MovingHead, f32::NAN);
        bad.direction = [f32::NAN, 0.0, 1.0];
        let mut bad2 = laser(1, 255, LaserShape::Fan);
        bad2.intensity = f32::INFINITY;
        let mut bad3 = head(2, FixtureKind::Wash, 9.0);
        bad3.color = [-1.0, 2.0, f32::NAN];
        out.clear();
        VectorRig::build(
            &rig(ShowStyle::Scope, &[bad, bad2, bad3]),
            VectorParts::All,
            2.0,
            W,
            H,
            &mut out,
        );
        for s in &out {
            assert!(s.a.iter().chain(&s.b).all(|x| x.is_finite()), "{s:?}");
        }
    }
}
