//! Phase 6b elements (PLAN §3.2), CPU side: zigzag bursts, laser fans, flares, harsh beam split and
//! repetition ghosts, all turned into beam [`Segment`]s so they share the phosphor, bloom and CRT look.
//! Phase 8c adds spotlight pools (beam-shader pool mode, [`Segment::pool`]), split lasers that fork
//! into a fan as they live, and continuous beat-locked sweep beams from a bottom-edge rig.
//!
//! The Director decides *what* happens (`SceneParams` levels plus one-shot [`Spawn`]s); this module owns
//! the lifetimes and animation of what was spawned. It is deterministic: shapes come from each spawn's
//! seed and the scene time, never from a random generator or a clock.

use crate::trace::Segment;
use osc_core::SceneParams;
use osc_core::scene::{Spawn, SpawnKind};
use std::collections::VecDeque;

/// Most live spawns kept; the oldest are dropped first.
const MAX_LIVE: usize = 96;
/// Most ghost bars remembered.
const MAX_GHOSTS: usize = 4;
/// Points kept per ghost (the scope polyline is decimated to this).
const GHOST_POINTS: usize = 256;
/// Flare lifetime. Seconds.
const FLARE_LIFE: f32 = 0.35;
/// Lasers are thin and bright: brightness relative to a scope beam at the reference speed.
const LASER_GAIN: f32 = 2.2;
/// Flares: brightness relative to a scope beam at the reference speed.
const FLARE_GAIN: f32 = 1.5;
/// Zigzag teeth brightness relative to the scope.
const ZIGZAG_GAIN: f32 = 1.4;
/// Spotlight pool peak brightness relative to a scope beam (pools are large: keep below beams).
const SPOT_GAIN: f32 = 0.4;
/// Spotlight haze shaft brightness relative to the pool.
const SPOT_SHAFT_GAIN: f32 = 0.05;
/// Split laser lifetime as a multiple of `lasers.decay` (clamped to SPLIT_LIFE_MIN..MAX seconds).
const SPLIT_LIFE_MUL: f32 = 5.0;
const SPLIT_LIFE_MIN: f32 = 0.4;
const SPLIT_LIFE_MAX: f32 = 1.6;
/// Share of a split laser's life over which it forks from one beam into the full fan.
const SPLIT_AT: f32 = 0.35;
/// Share of each fork step spent holding before the beams snap apart.
const SPLIT_HOLD: f32 = 0.55;
/// Split laser brightness relative to a scope beam (total; branches share it).
const SPLIT_GAIN: f32 = 2.4;
/// Sweep motion blur: one sub-frame beam per this many px of tip travel per frame, at most SWEEP_MAX_SUBS.
const SWEEP_BLUR_PX: f32 = 3.0;
const SWEEP_MAX_SUBS: usize = 8;
/// Most sweep beams.
const MAX_SWEEPS: usize = 8;
/// Sweep beam core brightness relative to a scope beam.
const SWEEP_GAIN: f32 = 1.1;
/// Time constant of the sweep level/count fades. Seconds.
const SWEEP_SMOOTH: f32 = 0.35;
/// Laser/sweep volumetric sheath: width (× beam σ) and brightness relative to the core.
const SHEATH_WIDTH: f32 = 9.0;
const SHEATH_GAIN: f32 = 0.05;
/// Sweep rig slots, in the order beams are added: (x as a fraction of the width, swing phase offset).
/// Sources sit on the bottom edge; mirrored pairs swing mirrored (scissor), like a stage rig.
const SWEEP_SLOTS: [(f32, f32); MAX_SWEEPS] = [
    (0.0, 0.0),
    (1.0, 0.0),
    (0.5, 0.25),
    (0.5, 0.75),
    (0.3, 0.125),
    (0.7, 0.125),
    (0.15, 0.375),
    (0.85, 0.375),
];

/// One spawned element in flight.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Live {
    kind: SpawnKind,
    strength: f32,
    born: f64,
    seed: u32,
}

/// Element state carried between frames.
#[derive(Debug, Clone, Default)]
pub struct Elements {
    live: Vec<Live>,
    ghosts: VecDeque<Vec<[f32; 2]>>,
    last_bar_phase: f32,
    last_time: Option<f64>,
    /// Continuous sweep phase in cycles (never wraps with the bar).
    sweep_phase: f64,
    /// Sweep phase at the previous frame (sub-frame motion blur between the two).
    sweep_prev: f64,
    /// Smoothed sweep brightness and beam count (fades).
    sweep_level: f32,
    sweep_count: f32,
}

/// Finite and ≥ 0, else 0.
fn sane(x: f32) -> f32 {
    if x.is_finite() { x.max(0.0) } else { 0.0 }
}

fn max3(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2])
}

/// Colour normalised to a peak component of 1 (black stays black).
fn unit3(c: [f32; 3]) -> [f32; 3] {
    let m = max3(c);
    if m > 1e-6 && m.is_finite() {
        scale3(c, 1.0 / m)
    } else {
        [0.0; 3]
    }
}

fn smoothstep01(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Deterministic hash → 0..1.
fn h01(x: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h as f32 / u32::MAX as f32
}

/// Deterministic hash → −1..1.
fn h11(x: u32) -> f32 {
    h01(x) * 2.0 - 1.0
}

fn scale3(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Push a polyline whose segments each carry `energy` (equal time per segment, like the scope).
fn polyline(out: &mut Vec<Segment>, pts: &[[f32; 2]], color: [f32; 3], energy: f32, width: f32) {
    if energy <= 0.0 || pts.len() < 2 {
        return;
    }
    let c = scale3(color, energy);
    out.extend(pts.windows(2).map(|w| Segment {
        a: w[0],
        b: w[1],
        color: c,
        width,
    }));
}

/// A straight beam of uniform brightness `brightness` (the shader divides energy by length).
fn line(
    out: &mut Vec<Segment>,
    a: [f32; 2],
    b: [f32; 2],
    color: [f32; 3],
    brightness: f32,
    width: f32,
) {
    if brightness <= 0.0 {
        return;
    }
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    out.push(Segment {
        a,
        b,
        color: scale3(color, brightness * len),
        width,
    });
}

/// Height of the scope trace at x (px), or the screen centre if there is no trace there.
fn scope_y(scope: &[[f32; 2]], x: f32, fallback: f32) -> f32 {
    if scope.len() < 2 {
        return fallback;
    }
    let (x0, x1) = (scope[0][0], scope[scope.len() - 1][0]);
    if x1 <= x0 || x < x0 || x > x1 {
        return fallback;
    }
    let f = (x - x0) / (x1 - x0) * (scope.len() - 1) as f32;
    let i = (f as usize).min(scope.len() - 2);
    let t = f - i as f32;
    scope[i][1] + (scope[i + 1][1] - scope[i][1]) * t
}

impl Elements {
    /// Forget everything (seek / restart).
    pub fn reset(&mut self) {
        *self = Elements::default();
    }

    /// Number of live spawned elements (for tests and the debug overlay).
    pub fn live_count(&self) -> usize {
        self.live.len()
    }

    /// Number of remembered ghost bars.
    pub fn ghost_count(&self) -> usize {
        self.ghosts.len()
    }

    fn life(kind: SpawnKind, scene: &SceneParams) -> f32 {
        match kind {
            SpawnKind::Zigzag => scene.zigzag.decay.max(0.02),
            SpawnKind::Laser => scene.lasers.decay.max(0.02),
            SpawnKind::Flare => FLARE_LIFE,
            SpawnKind::ShatterGhosts => 0.0,
            SpawnKind::Spotlight => sane(scene.spotlights.decay).max(0.02),
            SpawnKind::SplitLaser => Elements::split_life(scene),
        }
    }

    /// Full lifetime of a split laser (it is gone after this, not exponentially fading).
    fn split_life(scene: &SceneParams) -> f32 {
        (sane(scene.lasers.decay) * SPLIT_LIFE_MUL).clamp(SPLIT_LIFE_MIN, SPLIT_LIFE_MAX)
    }

    /// How long a spawn is kept: 4 time constants for exponential fades, the full life for split lasers.
    fn ttl(kind: SpawnKind, scene: &SceneParams) -> f32 {
        match kind {
            SpawnKind::SplitLaser => Elements::split_life(scene),
            _ => 4.0 * Elements::life(kind, scene),
        }
    }

    /// Continuous sweep phase in cycles (for tests and debugging).
    pub fn sweep_phase(&self) -> f64 {
        self.sweep_phase
    }

    /// Advance to this frame: take new spawns, retire finished ones, capture a ghost at each bar.
    /// `scope` is this frame's scope polyline in target px (may be empty).
    pub fn update(&mut self, scene: &SceneParams, scope: &[[f32; 2]]) {
        if self.last_time.is_some_and(|t| scene.time < t) {
            self.reset();
        }
        self.last_time = Some(scene.time);
        for s in &scene.spawns {
            self.take(s);
        }
        let t = scene.time;
        self.live
            .retain(|l| ((t - l.born) as f32) < Elements::ttl(l.kind, scene));
        // Sweeps: advance a continuous phase by the bar-phase step (wrap-corrected, never backwards),
        // and fade level and count smoothly.
        let bar = scene.beat.bar_phase;
        if bar.is_finite() && self.last_bar_phase.is_finite() {
            let mut d = bar - self.last_bar_phase;
            if d < -0.5 {
                d += 1.0;
            } else if d > 0.5 {
                d -= 1.0;
            }
            let speed = sane(scene.sweeps.speed).min(16.0);
            self.sweep_prev = self.sweep_phase;
            self.sweep_phase = (self.sweep_phase + f64::from(d.max(0.0) * speed)) % 1.0e6;
        }
        let a = 1.0 - (-sane(scene.dt) / SWEEP_SMOOTH).exp();
        let want_level = sane(scene.sweeps.intensity).min(1.0);
        let want_count = sane(scene.sweeps.count).min(MAX_SWEEPS as f32);
        self.sweep_level += (want_level - self.sweep_level) * a;
        self.sweep_count += (want_count - self.sweep_count) * a;
        if self.live.len() > MAX_LIVE {
            let extra = self.live.len() - MAX_LIVE;
            self.live.drain(..extra);
        }
        // A new bar: remember this bar's trace as a ghost.
        let wrapped = self.last_bar_phase > 0.75 && scene.beat.bar_phase < 0.25;
        self.last_bar_phase = if bar.is_finite() { bar } else { 0.0 };
        if wrapped && scope.len() >= 2 {
            // Evenly resample to at most GHOST_POINTS (no repeated points for short traces).
            let n = scope.len().min(GHOST_POINTS);
            let pts: Vec<[f32; 2]> = (0..n)
                .map(|i| scope[i * (scope.len() - 1) / (n - 1).max(1)])
                .collect();
            self.ghosts.push_front(pts);
            self.ghosts.truncate(MAX_GHOSTS);
        }
    }

    fn take(&mut self, s: &Spawn) {
        let visible = s.strength.is_finite() && s.strength > 0.0;
        if s.kind == SpawnKind::ShatterGhosts || !visible || !s.at.is_finite() {
            return;
        }
        self.live.push(Live {
            kind: s.kind,
            strength: s.strength.clamp(0.0, 1.0),
            born: s.at,
            seed: s.seed,
        });
    }

    /// Append this frame's element segments to `out`.
    ///
    /// `scope` is this frame's scope polyline (px): zigzags ride it, harsh mode splits it.
    /// Brightness follows `beam.k` like the scope; `master` is applied once, by the CRT pass's exposure.
    pub fn build(
        &self,
        scene: &SceneParams,
        scope: &[[f32; 2]],
        width: f32,
        height: f32,
        out: &mut Vec<Segment>,
    ) {
        let k = scene.beam.k.max(0.0);
        let t = scene.time;
        let beam = scene.colors.beam;
        let accent = scene.colors.accent;
        let cy = height * 0.5;

        // ---- harsh split: noisy parallel copies of the scope trace.
        let hs = &scene.harsh;
        if hs.amount > 0.01 && scope.len() >= 2 {
            let copies = (hs.split.round() as i32 - 1).clamp(0, 4);
            let color = mix3(beam, accent, 0.5 + 0.5 * hs.hue_shift);
            let n = scope.len();
            let frame = (t * 60.0) as u32;
            for c in 0..copies {
                let side = if c % 2 == 0 { 1.0 } else { -1.0 };
                let off = side * hs.spread * height * (1.0 + (c / 2) as f32);
                let pts: Vec<[f32; 2]> = scope
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let n1 = h11(frame.wrapping_mul(7919) ^ (i as u32 * 31 + c as u32));
                        [p[0], p[1] + off + n1 * hs.spread * height * 0.5]
                    })
                    .collect();
                let span = (scope[n - 1][0] - scope[0][0]).abs().max(1.0);
                let energy = k * scene.scope.intensity * hs.amount * 0.45 * span / n as f32;
                polyline(out, &pts, color, energy, 1.0);
            }
        }

        // ---- repetition ghosts.
        let e = &scene.echo;
        let shown = e.ghosts.floor().clamp(0.0, MAX_GHOSTS as f32) as usize;
        if e.intensity > 0.01 && shown > 0 {
            let fade = (1.0 - e.shatter).max(0.0);
            for (gi, g) in self.ghosts.iter().take(shown).enumerate() {
                let w = 0.6f32.powi(gi as i32) * e.intensity * fade;
                if w <= 0.005 || g.len() < 2 {
                    continue;
                }
                let lift = (gi + 1) as f32 * 0.012 * height;
                let pts: Vec<[f32; 2]> = g
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let s = (gi as u32) << 16 | i as u32;
                        let burst = e.shatter * 0.18 * height;
                        [p[0] + h11(s) * burst, p[1] - lift + h11(s ^ 0xBEEF) * burst]
                    })
                    .collect();
                let span = (g[g.len() - 1][0] - g[0][0]).abs().max(1.0);
                let energy = k * scene.scope.intensity * w * span / g.len() as f32;
                polyline(
                    out,
                    &pts,
                    mix3(beam, scene.colors.flash_tint, 0.3),
                    energy,
                    1.0,
                );
            }
        }

        // ---- sweeps: continuous waving beams from a bottom-edge rig.
        self.build_sweeps(scene, width, height, out);

        // ---- spawned elements.
        for l in &self.live {
            let age = (t - l.born) as f32;
            if age < 0.0 {
                continue; // scheduled for a predicted beat
            }
            let life = Elements::life(l.kind, scene);
            let env = (-age / life).exp() * (1.0 - (-age / 0.012).exp() * 0.5);
            match l.kind {
                SpawnKind::Zigzag => {
                    let z = &scene.zigzag;
                    let b = k * z.intensity * l.strength * env * ZIGZAG_GAIN;
                    if b <= 0.002 {
                        continue;
                    }
                    let x0 = (0.08 + 0.74 * h01(l.seed)) * width;
                    let span = (0.05 + 0.10 * h01(l.seed ^ 1)) * width;
                    let teeth = z.density.round().clamp(1.0, 24.0) as usize;
                    let amp = z.amplitude * height * (0.6 + 0.4 * l.strength) * (0.4 + 0.6 * env);
                    let sharp = z.sharpness.clamp(0.0, 1.0);
                    let per_tooth = 8;
                    let n = teeth * per_tooth;
                    let pts: Vec<[f32; 2]> = (0..=n)
                        .map(|i| {
                            let f = i as f32 / n as f32;
                            let x = x0 + f * span;
                            let ph = f * teeth as f32;
                            let tri = 1.0 - 4.0 * (ph.fract() - 0.5).abs(); // −1..1 triangle
                            let sine = (ph * std::f32::consts::TAU).sin();
                            let shape = sine + (tri - sine) * sharp;
                            // taper the ends so the burst grows out of the beam
                            let taper = (std::f32::consts::PI * f).sin();
                            [x, scope_y(scope, x, cy) - shape * amp * taper]
                        })
                        .collect();
                    // equal energy per time slice across the burst, scaled to span
                    let energy = b * span / n as f32;
                    polyline(out, &pts, beam, energy, 1.0);
                }
                SpawnKind::Laser => {
                    let lz = &scene.lasers;
                    let b = k * lz.intensity * l.strength * env * LASER_GAIN;
                    if b <= 0.002 {
                        continue;
                    }
                    // Origin on an edge (mostly the bottom, like a stage rig), aimed up into the screen.
                    let edge = h01(l.seed ^ 7);
                    let (o, aim) = if edge < 0.6 {
                        (
                            [(0.15 + 0.7 * h01(l.seed ^ 3)) * width, height + 2.0],
                            -std::f32::consts::FRAC_PI_2,
                        )
                    } else if edge < 0.8 {
                        ([-2.0, (0.2 + 0.6 * h01(l.seed ^ 3)) * height], -0.15)
                    } else {
                        (
                            [width + 2.0, (0.2 + 0.6 * h01(l.seed ^ 3)) * height],
                            std::f32::consts::PI + 0.15,
                        )
                    };
                    let count = lz.count.round().clamp(1.0, 16.0) as usize;
                    let sweep = h11(l.seed ^ 11) * 0.9 * age; // fans drift as they fade
                    let len = (width * width + height * height).sqrt() * 1.2;
                    for i in 0..count {
                        let f = if count == 1 {
                            0.5
                        } else {
                            i as f32 / (count - 1) as f32
                        };
                        let a = aim
                            + sweep
                            + (f - 0.5) * lz.fan
                            + h11(l.seed ^ (i as u32 + 100)) * 0.03;
                        let tip = [o[0] + a.cos() * len, o[1] + a.sin() * len];
                        line(out, o, tip, accent, b, 0.7);
                    }
                }
                SpawnKind::Flare => {
                    let b = k * l.strength * env * FLARE_GAIN;
                    if b <= 0.002 {
                        continue;
                    }
                    let x = (0.2 + 0.6 * h01(l.seed)) * width;
                    let y = scope_y(scope, x, cy);
                    let half = width * (0.15 + 0.25 * l.strength) * (0.6 + 0.4 * env);
                    line(
                        out,
                        [x - half, y],
                        [x + half, y],
                        scene.colors.flash_tint,
                        b,
                        1.6,
                    );
                    // a faint vertical cross for the hot core
                    let v = height * 0.03 * l.strength;
                    line(
                        out,
                        [x, y - v],
                        [x, y + v],
                        scene.colors.flash_tint,
                        b * 1.5,
                        1.2,
                    );
                }
                SpawnKind::Spotlight => {
                    Elements::build_spotlight(scene, l, age, width, height, out)
                }
                SpawnKind::SplitLaser => {
                    Elements::build_split_laser(scene, l, age, width, height, out)
                }
                SpawnKind::ShatterGhosts => {}
            }
        }
    }

    /// Where a spotlight with this seed lands, px (the same seed always lights the same spot).
    pub fn spotlight_centre(seed: u32, width: f32, height: f32) -> [f32; 2] {
        [
            (0.1 + 0.8 * h01(seed ^ 0x5107_0001)) * width,
            (0.15 + 0.7 * h01(seed ^ 0x5107_0002)) * height,
        ]
    }

    /// A soft pool of stage light: flat core with a lens rim, a hot centre, a wide halo, and a faint
    /// haze shaft from a fixture above the screen.
    fn build_spotlight(
        scene: &SceneParams,
        l: &Live,
        age: f32,
        width: f32,
        height: f32,
        out: &mut Vec<Segment>,
    ) {
        let sp = &scene.spotlights;
        let decay = sane(sp.decay).max(0.02);
        let attack = 1.0 - (-age / 0.008).exp();
        let env = attack * (-age / decay).exp();
        let peak = sane(scene.beam.k)
            * sane(sp.intensity).min(1.0)
            * l.strength.powf(0.7)
            * env
            * SPOT_GAIN;
        if peak <= 0.002 {
            return;
        }
        let c = Elements::spotlight_centre(l.seed, width, height);
        let pick = h01(l.seed ^ 0x5107_0003);
        let colors = &scene.colors;
        let col = unit3(if pick < 0.45 {
            colors.accent
        } else if pick < 0.75 {
            colors.flash_tint
        } else {
            colors.beam
        });
        // the pool spreads a little as it fades (light diffusing in the haze)
        let size = sane(sp.size).clamp(0.005, 0.5);
        let r = size * height * (0.75 + 0.5 * l.strength) * (1.0 + 0.06 * (1.0 - env));
        let squash = 0.88 + 0.24 * h01(l.seed ^ 0x5107_0004);
        out.push(Segment::pool(c, r, squash, scale3(col, peak)));
        // hot, whiter centre that dies faster
        let white = mix3(col, [1.0, 1.0, 1.0], 0.55);
        out.push(Segment::pool(
            c,
            r * 0.32,
            1.0,
            scale3(white, peak * 0.5 * env),
        ));
        // haze shaft: a few wide faint rays from a fixture above the screen down onto the pool
        let shaft = peak * SPOT_SHAFT_GAIN * (0.3 + sane(scene.post.haze).min(1.0));
        if shaft > 0.001 {
            let src = [
                c[0] + h11(l.seed ^ 0x5107_0005) * 0.35 * width,
                -0.08 * height,
            ];
            let sigma = (sane(scene.beam.width_px) * height / 1080.0).max(0.3);
            for (i, off) in [-0.7f32, 0.0, 0.7].iter().enumerate() {
                let tip = [c[0] + off * r, c[1]];
                let w = (r * 0.45 / sigma).clamp(1.0, 200.0);
                line(
                    out,
                    src,
                    tip,
                    col,
                    shaft * if i == 1 { 1.0 } else { 0.6 },
                    w,
                );
            }
        }
    }

    /// Edge origin and aim of a split laser, from its seed.
    fn split_origin(seed: u32, width: f32, height: f32) -> ([f32; 2], f32) {
        let edge = h01(seed ^ 0x5911_0001);
        let u = h01(seed ^ 0x5911_0002);
        let o = if edge < 0.55 {
            [(0.1 + 0.8 * u) * width, height + 2.0]
        } else if edge < 0.7 {
            [(0.1 + 0.8 * u) * width, -2.0]
        } else if edge < 0.85 {
            [-2.0, (0.2 + 0.6 * u) * height]
        } else {
            [width + 2.0, (0.2 + 0.6 * u) * height]
        };
        let target = [
            (0.3 + 0.4 * h01(seed ^ 0x5911_0003)) * width,
            (0.3 + 0.4 * h01(seed ^ 0x5911_0004)) * height,
        ];
        (o, (target[1] - o[1]).atan2(target[0] - o[0]))
    }

    /// One thin beam that forks (1 → 2 → 4 → 8) into a fan over the first SPLIT_AT of its life, then fades.
    fn build_split_laser(
        scene: &SceneParams,
        l: &Live,
        age: f32,
        width: f32,
        height: f32,
        out: &mut Vec<Segment>,
    ) {
        let lz = &scene.lasers;
        let life = Elements::split_life(scene);
        let u = age / life;
        let attack = 1.0 - (-age / 0.01).exp();
        let env = attack * (-(u - 0.3).max(0.0) * 5.0).exp();
        let total =
            sane(scene.beam.k) * sane(lz.intensity).min(1.0) * l.strength * env * SPLIT_GAIN;
        if total <= 0.002 || u >= 1.0 {
            return;
        }
        let n = (2.0 + (6.0 * l.strength).round()).clamp(2.0, 8.0) as usize;
        let levels = (n as f32).log2().ceil() as u32; // 1..=3
        let p = (u / SPLIT_AT).clamp(0.0, 1.0);
        let lp = p * levels as f32;
        let lvl = (lp.floor() as u32).min(levels);
        // hold the previous split, then snap open (short moves leave short phosphor trails)
        let frac = smoothstep01((lp - lvl as f32 - SPLIT_HOLD) / (1.0 - SPLIT_HOLD));
        let fan = (sane(lz.fan).max(0.15) * (0.6 + 0.6 * l.strength)).min(2.5);
        let (o, aim) = Elements::split_origin(l.seed, width, height);
        let drift = h11(l.seed ^ 0x5911_0005) * 0.25 * age;
        let len = (width * width + height * height).sqrt() * 1.2;
        // Final fan positions −0.5..0.5 with a little seeded irregularity.
        let fpos = |i: usize| {
            i as f32 / (n - 1) as f32 - 0.5
                + h11(l.seed ^ (0x5911_0100 + i as u32)) * 0.12 / n as f32
        };
        // Position of branch i when the beam has split `level` times: the mean of its group.
        let at_level = |i: usize, level: u32| {
            let groups = 1usize << level.min(levels);
            let g = i * groups / n;
            let (mut sum, mut cnt) = (0.0f32, 0.0f32);
            for j in 0..n {
                if j * groups / n == g {
                    sum += fpos(j);
                    cnt += 1.0;
                }
            }
            sum / cnt.max(1.0)
        };
        // Branches share the light, but the fan stays bright (light isn't strictly conserved by eye).
        let b = total / (n as f32).powf(0.6);
        let color = mix3(lz_color(scene), [1.0, 1.0, 1.0], 0.15 * (1.0 - p));
        let haze = SHEATH_GAIN * (0.2 + sane(lz.haze).min(1.0));
        for i in 0..n {
            let f = at_level(i, lvl) + (at_level(i, lvl + 1) - at_level(i, lvl)) * frac;
            let a = aim + drift + f * fan;
            let tip = [o[0] + a.cos() * len, o[1] + a.sin() * len];
            line(out, o, tip, color, b, 0.7);
            line(out, o, tip, color, b * haze, SHEATH_WIDTH);
        }
        // the projector's hot spot on the edge
        let r = 0.012 * height * (0.6 + 0.4 * l.strength);
        out.push(Segment::pool(
            o,
            r,
            1.0,
            scale3(mix3(color, [1.0; 3], 0.4), total * 0.25),
        ));
    }

    /// Continuous beat-locked sweep beams from bottom-edge fixtures (corners first, then inward).
    fn build_sweeps(&self, scene: &SceneParams, width: f32, height: f32, out: &mut Vec<Segment>) {
        let level = self.sweep_level;
        let count = self.sweep_count;
        if level <= 0.002 || count <= 0.002 {
            return;
        }
        let k = sane(scene.beam.k);
        let spread = sane(scene.sweeps.spread).min(std::f32::consts::PI);
        let haze =
            SHEATH_GAIN * (0.4 + sane(scene.lasers.haze).min(1.0) + sane(scene.post.haze).min(1.0));
        let len = (width * width + height * height).sqrt() * 1.1;
        let accent = unit3(scene.colors.accent);
        let tint = unit3(scene.colors.flash_tint);
        // Phase step this frame (≥ 0, wrap-safe), drawn as sub-frame beams so fast swings
        // smear into a continuous fan in the phosphor instead of discrete copies.
        let p1 = self.sweep_phase;
        let step = ((p1 - self.sweep_prev).max(0.0) as f32).min(0.25);
        let gap_px = std::f32::consts::PI * spread * step * len * 0.5;
        let subs = ((gap_px / SWEEP_BLUR_PX).ceil() as usize).clamp(1, SWEEP_MAX_SUBS);
        const PIECES: usize = 6;
        for (j, &(fx, off)) in SWEEP_SLOTS.iter().enumerate() {
            let w = (count - j as f32).clamp(0.0, 1.0);
            let b = k * level * w * SWEEP_GAIN;
            if b <= 0.002 {
                break;
            }
            // mirrored pairs swing mirrored; the two centre beams swing against each other
            let side = if fx < 0.5 || (fx == 0.5 && off >= 0.5) {
                -1.0
            } else {
                1.0
            };
            let o = [fx * width, height + 2.0];
            let base = -std::f32::consts::FRAC_PI_2 - (fx - 0.5) * 1.1;
            let color = if j % 2 == 0 || fx == 0.5 {
                accent
            } else {
                mix3(accent, tint, 0.5)
            };
            let bs = b / subs as f32;
            for sub in 0..subs {
                let ph = (p1 - f64::from(step) * (subs - 1 - sub) as f64 / subs as f64) % 1.0;
                let swing = (std::f32::consts::TAU * (ph as f32 + off)).sin();
                let a = base + side * 0.5 * spread * swing;
                let dir = [a.cos(), a.sin()];
                // Cut the beam into pieces that dim with distance (haze extinction) and widen (cone).
                for p in 0..PIECES {
                    let t0 = p as f32 / PIECES as f32;
                    let t1 = (p + 1) as f32 / PIECES as f32;
                    let tm = 0.5 * (t0 + t1);
                    let pa = [o[0] + dir[0] * len * t0, o[1] + dir[1] * len * t0];
                    let pb = [o[0] + dir[0] * len * t1, o[1] + dir[1] * len * t1];
                    let fall = (-2.2 * tm).exp();
                    line(out, pa, pb, color, bs * fall, 0.9);
                    line(
                        out,
                        pa,
                        pb,
                        color,
                        bs * fall * haze,
                        SHEATH_WIDTH * (1.0 + 2.5 * tm),
                    );
                }
            }
            out.push(Segment::pool(
                o,
                0.018 * height,
                0.7,
                scale3(mix3(color, [1.0; 3], 0.35), b * 0.35),
            ));
        }
    }
}

/// Laser colour: the palette accent at unit peak.
fn lz_color(scene: &SceneParams) -> [f32; 3] {
    unit3(scene.colors.accent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::scene::{Beam, Echo, Harsh, Lasers, Scope, Spotlights, Sweeps, Zigzag};

    fn scene(t: f64) -> SceneParams {
        SceneParams {
            time: t,
            dt: 1.0 / 60.0,
            master: 1.0,
            beam: Beam {
                width_px: 1.5,
                k: 1.0,
                min_seg_len: 0.002,
                jitter: 0.0,
            },
            scope: Scope {
                intensity: 0.8,
                gain: 1.0,
                thickness: 1.0,
                trigger_hz: 0.0,
                periods: 1.0,
            },
            zigzag: Zigzag {
                intensity: 0.8,
                amplitude: 0.1,
                density: 6.0,
                sharpness: 1.0,
                decay: 0.2,
            },
            lasers: Lasers {
                intensity: 0.8,
                fan: 0.8,
                count: 5.0,
                haze: 0.3,
                decay: 0.15,
            },
            ..Default::default()
        }
    }

    fn flat_scope() -> Vec<[f32; 2]> {
        (0..=100)
            .map(|i| [64.0 + i as f32 * 11.52, 360.0])
            .collect()
    }

    fn spawn(kind: SpawnKind, at: f64, seed: u32) -> Spawn {
        Spawn {
            kind,
            strength: 1.0,
            at,
            seed,
        }
    }

    #[test]
    fn spawns_live_then_fade_out() {
        let mut e = Elements::default();
        let scope = flat_scope();
        let mut s = scene(1.0);
        s.spawns = vec![
            spawn(SpawnKind::Zigzag, 1.0, 1),
            spawn(SpawnKind::Laser, 1.0, 2),
        ];
        e.update(&s, &scope);
        assert_eq!(e.live_count(), 2);
        let mut out = Vec::new();
        e.build(&scene(1.02), &scope, 1280.0, 720.0, &mut out);
        let zig = out.len();
        assert!(zig > 20, "zigzag + 5 laser beams, got {zig}");
        // A second later both are gone.
        let mut late = scene(2.0);
        late.spawns.clear();
        e.update(&late, &scope);
        assert_eq!(e.live_count(), 0);
        out.clear();
        e.build(&late, &scope, 1280.0, 720.0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn zigzag_rides_the_scope_and_respects_amplitude() {
        let mut e = Elements::default();
        let scope = flat_scope();
        let mut s = scene(0.0);
        s.spawns = vec![spawn(SpawnKind::Zigzag, 0.0, 9)];
        e.update(&s, &scope);
        let mut out = Vec::new();
        e.build(&scene(0.01), &scope, 1280.0, 720.0, &mut out);
        let max_dev = out
            .iter()
            .flat_map(|g| [g.a[1], g.b[1]])
            .map(|y| (y - 360.0).abs())
            .fold(0.0f32, f32::max);
        assert!(max_dev > 10.0, "teeth visible: {max_dev}");
        assert!(max_dev <= 0.1 * 720.0 + 1.0, "within amplitude: {max_dev}");
    }

    #[test]
    fn future_spawns_wait_for_their_beat() {
        let mut e = Elements::default();
        let mut s = scene(1.0);
        s.spawns = vec![spawn(SpawnKind::Flare, 1.2, 3)];
        e.update(&s, &[]);
        let mut out = Vec::new();
        e.build(&scene(1.1), &[], 1280.0, 720.0, &mut out);
        assert!(out.is_empty());
        e.build(&scene(1.21), &[], 1280.0, 720.0, &mut out);
        assert!(!out.is_empty());
    }

    #[test]
    fn ghosts_are_captured_per_bar_and_shatter() {
        let mut e = Elements::default();
        let scope = flat_scope();
        for i in 0..400 {
            let t = i as f64 / 60.0;
            let mut s = scene(t);
            s.beat.bar_phase = ((t / 1.5) % 1.0) as f32;
            e.update(&s, &scope);
        }
        assert_eq!(e.ghost_count(), MAX_GHOSTS);
        let mut s = scene(7.0);
        s.echo = Echo {
            intensity: 0.6,
            ghosts: 3.0,
            shatter: 0.0,
        };
        let mut intact = Vec::new();
        e.build(&s, &scope, 1280.0, 720.0, &mut intact);
        assert!(!intact.is_empty());
        s.echo.shatter = 1.0;
        let mut gone = Vec::new();
        e.build(&s, &scope, 1280.0, 720.0, &mut gone);
        assert!(gone.is_empty(), "fully shattered ghosts are invisible");
    }

    #[test]
    fn harsh_split_adds_noisy_copies() {
        let e = Elements::default();
        let scope = flat_scope();
        let mut s = scene(0.5);
        s.harsh = Harsh {
            amount: 1.0,
            split: 4.0,
            spread: 0.012,
            hue_shift: 1.0,
        };
        let mut out = Vec::new();
        e.build(&s, &scope, 1280.0, 720.0, &mut out);
        assert_eq!(out.len(), 3 * (scope.len() - 1));
        s.harsh.amount = 0.0;
        out.clear();
        e.build(&s, &scope, 1280.0, 720.0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn deterministic_and_bounded() {
        let run = || {
            let mut e = Elements::default();
            let scope = flat_scope();
            let mut segs = 0;
            for i in 0..600 {
                let t = i as f64 / 60.0;
                let mut s = scene(t);
                s.spawns = (0..5)
                    .map(|j| spawn(SpawnKind::Laser, t, i * 10 + j))
                    .collect();
                e.update(&s, &scope);
                assert!(e.live_count() <= MAX_LIVE);
                let mut out = Vec::new();
                e.build(&s, &scope, 1280.0, 720.0, &mut out);
                for g in &out {
                    assert!(
                        g.a.iter()
                            .chain(&g.b)
                            .chain(&g.color)
                            .all(|x| x.is_finite())
                    );
                }
                segs += out.len();
            }
            segs
        };
        assert_eq!(run(), run());
    }

    fn phase8_scene(t: f64) -> SceneParams {
        let mut s = scene(t);
        s.colors.accent = [1.0, 0.05, 0.1];
        s.colors.flash_tint = [0.55, 0.2, 1.0];
        s.colors.beam = [0.45, 1.0, 0.1];
        s.spotlights = Spotlights {
            intensity: 0.8,
            size: 0.08,
            decay: 0.25,
        };
        s
    }

    fn pools(out: &[Segment]) -> Vec<Segment> {
        out.iter().filter(|g| g.is_pool()).copied().collect()
    }

    #[test]
    fn spotlight_seed_picks_its_spot_and_fades() {
        let mut e = Elements::default();
        let mut s = phase8_scene(1.0);
        s.spawns = vec![Spawn {
            kind: SpawnKind::Spotlight,
            strength: 0.7,
            at: 1.0,
            seed: 42,
        }];
        e.update(&s, &[]);
        let mut out = Vec::new();
        e.build(&phase8_scene(1.05), &[], 1280.0, 720.0, &mut out);
        let p = pools(&out);
        assert_eq!(p.len(), 2, "pool + hot centre");
        let c = Elements::spotlight_centre(42, 1280.0, 720.0);
        assert_eq!(p[0].a, c);
        assert!(c[0] > 0.0 && c[0] < 1280.0 && c[1] > 0.0 && c[1] < 720.0);
        // radius follows spotlights.size (fraction of height), within the strength range
        let r = p[0].b[0];
        assert!(
            r > 0.08 * 720.0 * 0.7 && r < 0.08 * 720.0 * 1.4,
            "radius {r}"
        );
        // same seed, same spot, every time; another seed elsewhere
        assert_eq!(Elements::spotlight_centre(42, 1280.0, 720.0), c);
        assert_ne!(Elements::spotlight_centre(43, 1280.0, 720.0), c);
        // brighter early than late; gone after its ttl
        let peak = |t: f64| {
            let mut o = Vec::new();
            e.build(&phase8_scene(t), &[], 1280.0, 720.0, &mut o);
            pools(&o).first().map_or(0.0, |g| max3(g.color))
        };
        assert!(peak(1.02) > peak(1.4));
        e.update(&phase8_scene(2.1), &[]);
        assert_eq!(e.live_count(), 0);
    }

    #[test]
    fn split_laser_forks_over_its_life() {
        let mut e = Elements::default();
        let mut s = phase8_scene(0.0);
        s.spawns = vec![Spawn {
            kind: SpawnKind::SplitLaser,
            strength: 1.0,
            at: 0.0,
            seed: 7,
        }];
        e.update(&s, &[]);
        let life = Elements::split_life(&s) as f64;
        // distinct beam directions (core beams only: width 0.7)
        let dirs = |t: f64| {
            let mut o = Vec::new();
            e.build(&phase8_scene(t), &[], 1280.0, 720.0, &mut o);
            let mut d: Vec<i32> = o
                .iter()
                .filter(|g| !g.is_pool() && g.width < 1.0)
                .map(|g| ((g.b[1] - g.a[1]).atan2(g.b[0] - g.a[0]) * 1000.0).round() as i32)
                .collect();
            d.sort_unstable();
            d.dedup();
            d.len()
        };
        assert_eq!(dirs(0.005), 1, "starts as one beam");
        assert_eq!(dirs(life * 0.5), 8, "full strength forks into 8");
        // weak hits fork less
        let mut e2 = Elements::default();
        let mut s2 = phase8_scene(0.0);
        s2.spawns = vec![Spawn {
            kind: SpawnKind::SplitLaser,
            strength: 0.1,
            at: 0.0,
            seed: 7,
        }];
        e2.update(&s2, &[]);
        let mut o = Vec::new();
        e2.build(&phase8_scene(life * 0.5), &[], 1280.0, 720.0, &mut o);
        let cores = o.iter().filter(|g| !g.is_pool() && g.width < 1.0).count();
        assert!((2..=3).contains(&cores), "weak: {cores}");
        // gone at the end of its life
        e.update(&phase8_scene(life + 0.01), &[]);
        assert_eq!(e.live_count(), 0);
    }

    fn sweep_scene(t: f64, bar_s: f64) -> SceneParams {
        let mut s = phase8_scene(t);
        s.beat.bar_phase = ((t / bar_s) % 1.0) as f32;
        s.sweeps = Sweeps {
            intensity: 0.8,
            count: 3.5,
            speed: 0.5,
            spread: 0.9,
        };
        s
    }

    #[test]
    fn sweeps_are_continuous_across_bar_wraps() {
        let mut e = Elements::default();
        let mut last = 0.0;
        for i in 0..600 {
            let t = i as f64 / 60.0;
            e.update(&sweep_scene(t, 1.5), &[]);
            let p = e.sweep_phase();
            let d = p - last;
            assert!((0.0..0.01).contains(&d), "phase step {d} at {t}");
            last = p;
        }
        // 10 s at 1.5 s per bar and 0.5 cycles per bar
        assert!((last - 10.0 / 1.5 * 0.5).abs() < 0.02, "{last}");
        // beams near-identical between consecutive frames across a wrap
        let tips = |e: &Elements, t: f64| {
            let mut o = Vec::new();
            e.build(&sweep_scene(t, 1.5), &[], 1280.0, 720.0, &mut o);
            o.iter()
                .filter(|g| !g.is_pool())
                .map(|g| g.b)
                .collect::<Vec<_>>()
        };
        let mut e = Elements::default();
        let mut prev: Option<Vec<[f32; 2]>> = None;
        for i in 0..200 {
            let t = 1.0 + i as f64 / 60.0;
            e.update(&sweep_scene(t, 1.5), &[]);
            let now = tips(&e, t);
            if let Some(p) = &prev {
                if p.len() == now.len() {
                    let worst = p
                        .iter()
                        .zip(&now)
                        .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
                        .fold(0.0f32, f32::max);
                    assert!(worst < 40.0, "jump of {worst}px at {t}");
                }
            }
            prev = Some(now);
        }
    }

    #[test]
    fn sweeps_fade_in_and_out_smoothly() {
        let mut e = Elements::default();
        let count_beams = |e: &Elements, s: &SceneParams| {
            let mut o = Vec::new();
            e.build(s, &[], 1280.0, 720.0, &mut o);
            o.iter().filter(|g| g.is_pool()).count()
        };
        let mut s = sweep_scene(0.0, 2.0);
        e.update(&s, &[]);
        assert!(e.sweep_level < 0.1, "fades in, not on at once");
        for i in 1..180 {
            s = sweep_scene(i as f64 / 60.0, 2.0);
            e.update(&s, &[]);
        }
        assert_eq!(count_beams(&e, &s), 4, "3.5 beams = 3 full + 1 fading");
        for i in 180..600 {
            s = sweep_scene(i as f64 / 60.0, 2.0);
            s.sweeps.intensity = 0.0;
            e.update(&s, &[]);
        }
        assert_eq!(count_beams(&e, &s), 0);
    }

    #[test]
    fn phase8_is_finite_for_hostile_input() {
        let mut e = Elements::default();
        for i in 0..120 {
            let t = i as f64 / 60.0;
            let mut s = sweep_scene(t, 2.0);
            s.sweeps.speed = f32::NAN;
            s.sweeps.count = f32::INFINITY;
            s.sweeps.spread = -3.0;
            s.beat.bar_phase = if i % 7 == 0 {
                f32::NAN
            } else {
                s.beat.bar_phase
            };
            s.spotlights.size = f32::INFINITY;
            s.spotlights.decay = f32::NAN;
            s.lasers.decay = f32::NAN;
            s.lasers.fan = f32::INFINITY;
            s.post.haze = f32::NAN;
            s.dt = if i % 5 == 0 { f32::NAN } else { 1.0 / 60.0 };
            s.spawns = (0..4)
                .map(|j| Spawn {
                    kind: if j % 2 == 0 {
                        SpawnKind::Spotlight
                    } else {
                        SpawnKind::SplitLaser
                    },
                    strength: [1.0, 0.0, f32::NAN, 5.0][j as usize],
                    at: t,
                    seed: i * 4 + j,
                })
                .collect();
            e.update(&s, &[]);
            assert!(e.live_count() <= MAX_LIVE);
            let mut out = Vec::new();
            e.build(&s, &[], 1280.0, 720.0, &mut out);
            for g in &out {
                assert!(
                    g.a.iter()
                        .chain(&g.b)
                        .chain(&g.color)
                        .all(|x| x.is_finite()),
                    "{g:?}"
                );
                assert!(g.color.iter().all(|&c| c >= 0.0));
            }
        }
    }

    #[test]
    fn phase8_deterministic_and_bounded() {
        let run = || {
            let mut e = Elements::default();
            let mut all = Vec::new();
            for i in 0..600u32 {
                let t = f64::from(i) / 60.0;
                let mut s = sweep_scene(t, 1.6);
                s.spawns = (0..3)
                    .map(|j| Spawn {
                        kind: if j == 0 {
                            SpawnKind::SplitLaser
                        } else {
                            SpawnKind::Spotlight
                        },
                        strength: 0.9,
                        at: t,
                        seed: i * 3 + j,
                    })
                    .collect();
                e.update(&s, &[]);
                assert!(e.live_count() <= MAX_LIVE);
                let mut out = Vec::new();
                e.build(&s, &[], 1280.0, 720.0, &mut out);
                assert!(out.len() < 6000, "{} segments", out.len());
                all.extend(out);
            }
            all
        };
        assert_eq!(run(), run());
    }
}
