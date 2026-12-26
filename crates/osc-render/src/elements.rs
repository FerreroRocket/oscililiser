//! Phase 6b elements (PLAN §3.2), CPU side: zigzag bursts, laser fans, flares, harsh beam split and
//! repetition ghosts, all turned into beam [`Segment`]s so they share the phosphor, bloom and CRT look.
//! Phase 8c adds spotlight pools (beam-shader pool mode, [`Segment::pool`]), split lasers that fork
//! into a fan as they live, and sweep beams from a bottom-edge rig. Phase 9b: the sweeps flash on and off
//! with sweeping sounds and whip fast in the sound's direction (rising = tips travel up, falling = down).
//!
//! The Director decides *what* happens (`SceneParams` levels plus one-shot [`Spawn`]s); this module owns
//! the lifetimes and animation of what was spawned. It is deterministic: shapes come from each spawn's
//! seed and the scene time, never from a random generator or a clock.

use crate::depth::{Layer, Layers};
use crate::trace::{ScopePaint, Segment};
use osc_core::scene::{Spawn, SpawnKind, Sweeps};
use osc_core::{ElementSlot, SceneParams};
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
/// Spotlight ("looking into a lamp"): peak of the blinding hot core relative to a scope beam. Far above 1
/// so it clips to white and drives bloom / halation; the core is tiny, so the area stays small.
const SPOT_CORE_GAIN: f32 = 12.0;
/// Spotlight inner disc (the lens) peak, and its radius as a share of `spotlights.size · height`.
const SPOT_DISC_GAIN: f32 = 1.2;
const SPOT_DISC_R: f32 = 0.18;
/// Hot core radius as a share of the disc radius.
const SPOT_CORE_R: f32 = 0.5;
/// Lens glare: anamorphic horizontal streak (half-length × height) and its brightness relative to the core.
const SPOT_STREAK_LEN: f32 = 0.22;
const SPOT_STREAK_GAIN: f32 = 0.7;
/// Starburst spikes: count, length (× height) and brightness relative to the core.
const SPOT_SPIKES: usize = 6;
const SPOT_SPIKE_LEN: f32 = 0.1;
const SPOT_SPIKE_GAIN: f32 = 0.45;
/// Faint lens ring: radius (× disc radius) and brightness relative to the core.
const SPOT_RING_R: f32 = 4.0;
const SPOT_RING_GAIN: f32 = 0.025;
/// Spotlight decay: the core dies faster than the glare (env^SPOT_CORE_POW).
const SPOT_CORE_POW: f32 = 1.5;
/// Spot beams: hold time at strength 0 / 1, then a fade with this time constant (kept 4×). Seconds.
const BEAM_HOLD_MIN: f32 = 0.15;
const BEAM_HOLD_MAX: f32 = 0.4;
const BEAM_FADE: f32 = 0.07;
/// Spot beam brightness of the cone near its source, relative to a scope beam (spread over its width).
const BEAM_GAIN: f32 = 0.35;
/// Spot beam cone half-angle range (radians) and the most it pans over its life (radians per second).
const BEAM_HALF_MIN: f32 = 0.06;
const BEAM_HALF_MAX: f32 = 0.14;
const BEAM_PAN: f32 = 0.12;
/// Rays across a spot beam's cone and pieces along each ray.
const BEAM_RAYS: usize = 7;
const BEAM_PIECES: usize = 12;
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
/// Each sub-beam also widens (towards the tip) to cover its share of the gap, so very fast whips smear
/// into a continuous fan instead of strobing stripes.
const SWEEP_BLUR_PX: f32 = 4.0;
const SWEEP_MAX_SUBS: usize = 16;
/// Share of a moving beam's light in its crisp head (the current position); the rest goes to the smear
/// trail behind it, ramping from 0 at the previous frame's position up to the head.
const SWEEP_HEAD: f32 = 0.35;
/// Most sweep beams.
const MAX_SWEEPS: usize = 8;
/// Sweep beam core brightness relative to a scope beam.
const SWEEP_GAIN: f32 = 1.2;
/// Switch-on / switch-off ramps of the sweep level (a flash, not a fade). Seconds.
const SWEEP_ATTACK_S: f32 = 0.012;
const SWEEP_RELEASE_S: f32 = 0.025;
/// Hot "strike" at switch-on: extra brightness (× the sustained level) decaying with this time constant.
const SWEEP_STRIKE: f32 = 1.2;
const SWEEP_STRIKE_TAU: f32 = 0.06;
/// Share of each swing cycle at each end where the beam blanks (it whips across, vanishes, and
/// re-enters at the start, like a scanning laser), so the direction of travel is unambiguous.
const SWEEP_BLANK: f32 = 0.1;
/// Lowest elevation of a sweep beam above the floor. Radians.
const SWEEP_FLOOR: f32 = 0.04;
/// Laser/sweep volumetric sheath: width (× beam σ) and brightness relative to the core.
const SHEATH_WIDTH: f32 = 9.0;
const SHEATH_GAIN: f32 = 0.05;
/// One sweep fixture on the bottom edge.
#[derive(Debug, Clone, Copy)]
struct SweepSlot {
    /// x as a fraction of the width.
    x: f32,
    /// +1 = the beam leans right, −1 = left (elevation is measured from the floor on that side).
    lean: f32,
    /// Centre of the elevation range. Radians above the floor.
    mid: f32,
    /// Swing phase lag in cycles (a slight chase between fixtures).
    lag: f32,
}

/// Sweep rig slots, in the order beams are added: corners, a centre pair leaning out, then pairs moving
/// inwards that cross. Rising sounds lift every beam from the floor towards (and past) vertical; falling
/// sounds bring them down.
const SWEEP_SLOTS: [SweepSlot; MAX_SWEEPS] = [
    SweepSlot {
        x: 0.0,
        lean: 1.0,
        mid: 0.55,
        lag: 0.0,
    },
    SweepSlot {
        x: 1.0,
        lean: -1.0,
        mid: 0.55,
        lag: 0.0,
    },
    SweepSlot {
        x: 0.5,
        lean: -1.0,
        mid: 0.95,
        lag: 0.04,
    },
    SweepSlot {
        x: 0.5,
        lean: 1.0,
        mid: 0.95,
        lag: 0.04,
    },
    SweepSlot {
        x: 0.3,
        lean: 1.0,
        mid: 0.8,
        lag: 0.08,
    },
    SweepSlot {
        x: 0.7,
        lean: -1.0,
        mid: 0.8,
        lag: 0.08,
    },
    SweepSlot {
        x: 0.15,
        lean: 1.0,
        mid: 1.0,
        lag: 0.12,
    },
    SweepSlot {
        x: 0.85,
        lean: -1.0,
        mid: 1.0,
        lag: 0.12,
    },
];
/// Largest `lag` in SWEEP_SLOTS.
const SWEEP_MAX_LAG: f64 = 0.12;

/// One spawned element in flight.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Live {
    kind: SpawnKind,
    strength: f32,
    born: f64,
    seed: u32,
    /// Phase 13: a sound rule's colour for this spawn (else its element colour).
    color: Option<[f32; 3]>,
}

/// Element state carried between frames.
#[derive(Debug, Clone, Default)]
pub struct Elements {
    live: Vec<Live>,
    ghosts: VecDeque<Vec<[f32; 2]>>,
    last_bar_phase: f32,
    last_time: Option<f64>,
    /// Continuous signed sweep phase in cycles: runs forward for speed > 0, backward for < 0.
    sweep_phase: f64,
    /// Sweep phase at the previous frame (sub-frame motion blur between the two).
    sweep_prev: f64,
    /// Sweep envelope 0..1 (×intensity): snaps on in SWEEP_ATTACK_S, off in SWEEP_RELEASE_S.
    sweep_level: f32,
    /// Seconds since the sweep last struck (switched on or retriggered).
    sweep_age: f32,
    /// True while the Director asks for sweeps.
    sweep_on: bool,
    /// The last sweep the Director asked for (sanitised); kept through the switch-off ramp.
    sweep: Sweeps,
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
            SpawnKind::SpotBeam => BEAM_FADE,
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
            SpawnKind::SpotBeam => BEAM_HOLD_MAX + 4.0 * BEAM_FADE,
            _ => 4.0 * Elements::life(kind, scene),
        }
    }

    /// Brightness envelope of a spawned element `age` seconds after its `Spawn::at` (the time factor
    /// that `build` multiplies its brightness by; `strength` matters for spot beams' hold). Every kind
    /// peaks at age 0 (attack ≤ 1 frame). Public so `osc-lab latency` can measure what the first visible
    /// frame of a hit shows.
    pub fn envelope(kind: SpawnKind, age: f32, scene: &SceneParams, strength: f32) -> f32 {
        if age < 0.0 || !age.is_finite() {
            return 0.0;
        }
        match kind {
            SpawnKind::ShatterGhosts => 0.0,
            SpawnKind::Spotlight => (-age / sane(scene.spotlights.decay).max(0.02)).exp(),
            SpawnKind::SplitLaser => {
                let u = age / Elements::split_life(scene);
                if u >= 1.0 {
                    return 0.0;
                }
                // Instant attack (Phase 10A): full in the first frame that shows it.
                (-(u - 0.3).max(0.0) * 5.0).exp()
            }
            SpawnKind::SpotBeam => {
                let hold = Elements::spot_beam_hold(strength);
                let env = if age <= hold {
                    1.0 - 0.15 * age / hold // a slight sag while it holds
                } else {
                    0.85 * (-(age - hold) / BEAM_FADE).exp()
                };
                // a short hot "strike" at the hit
                env * (1.0 + 0.8 * (-age / 0.04).exp())
            }
            _ => {
                // Instant attack (Phase 10A): the peak is the first frame that shows it; a soft
                // rise here would land the peak a frame or two after the hit.
                (-age / Elements::life(kind, scene)).exp()
            }
        }
    }

    /// Continuous sweep phase in cycles (for tests and debugging).
    pub fn sweep_phase(&self) -> f64 {
        self.sweep_phase
    }

    /// Current sweep envelope 0..1 including the switch-on strike (for tests and debugging).
    pub fn sweep_level(&self) -> f32 {
        self.sweep_level * self.sweep_strike()
    }

    fn sweep_strike(&self) -> f32 {
        1.0 + SWEEP_STRIKE * (-self.sweep_age / SWEEP_STRIKE_TAU).exp()
    }

    /// Sweeps: switch on/off within a frame or two, strike on (re)trigger, and advance the signed phase
    /// by the wrap-corrected bar-phase step × speed (continuous: never jumps while visible).
    fn update_sweeps(&mut self, scene: &SceneParams) {
        let dt = sane(scene.dt).min(0.5);
        let w = scene.sweeps;
        let want = Sweeps {
            intensity: sane(w.intensity).min(1.0),
            count: sane(w.count).min(MAX_SWEEPS as f32),
            speed: if w.speed.is_finite() {
                w.speed.clamp(-16.0, 16.0)
            } else {
                0.0
            },
            spread: sane(w.spread).min(std::f32::consts::PI),
        };
        let on = want.intensity > 0.0 && want.count > 0.0;
        if on {
            let flipped = want.speed * self.sweep.speed < 0.0;
            let jumped = want.intensity > self.sweep.intensity + 0.1;
            if !self.sweep_on || flipped || jumped {
                self.sweep_age = 0.0;
            }
            if !self.sweep_on && self.sweep_level <= 0.0 {
                // From dark: start the scan at its beginning (bottom for rising, top for falling) so the
                // first whip reads in the sound's direction. Invisible, so not a jump.
                self.sweep_phase = if want.speed >= 0.0 {
                    f64::from(SWEEP_BLANK) + SWEEP_MAX_LAG
                } else {
                    1.0 - f64::from(SWEEP_BLANK)
                };
                self.sweep_prev = self.sweep_phase;
            }
            self.sweep = want;
        }
        self.sweep_on = on;
        let target = if on { self.sweep.intensity } else { 0.0 };
        let up = dt / SWEEP_ATTACK_S;
        let down = dt / SWEEP_RELEASE_S;
        self.sweep_level += (target - self.sweep_level).clamp(-down, up);
        self.sweep_age += dt;
        // Phase step: the bar-phase step when the clock runs forward, else dt over a 4-beat bar.
        let bar = scene.beat.bar_phase;
        let mut d = if bar.is_finite() && self.last_bar_phase.is_finite() {
            let mut d = bar - self.last_bar_phase;
            if d < -0.5 {
                d += 1.0;
            } else if d > 0.5 {
                d -= 1.0;
            }
            d
        } else {
            0.0
        };
        if d <= 0.0 {
            let period = scene.beat.beat_period;
            let bar_s = if period.is_finite() && period > 0.05 {
                4.0 * period.min(2.0)
            } else {
                2.0
            };
            d = dt / bar_s;
        }
        self.sweep_prev = self.sweep_phase;
        if self.sweep_level > 0.0 {
            let step = f64::from((d * self.sweep.speed).clamp(-0.25, 0.25));
            self.sweep_phase += step;
            if self.sweep_phase.abs() > 1.0e6 {
                let f = self.sweep_phase.fract();
                self.sweep_phase = f;
                self.sweep_prev = f - step;
            }
        }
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
        self.update_sweeps(scene);
        if self.live.len() > MAX_LIVE {
            let extra = self.live.len() - MAX_LIVE;
            self.live.drain(..extra);
        }
        // A new bar: remember this bar's trace as a ghost.
        let bar = scene.beat.bar_phase;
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
            color: s
                .color
                .filter(|c| c.iter().all(|x| x.is_finite() && *x >= 0.0)),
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
        self.build_layered(scene, scope, width, height, out, &mut Layers::default());
    }

    /// [`Elements::build`], also noting how far away each piece is.
    pub fn build_layered(
        &self,
        scene: &SceneParams,
        scope: &[[f32; 2]],
        width: f32,
        height: f32,
        out: &mut Vec<Segment>,
        layers: &mut Layers,
    ) {
        let k = scene.beam.k.max(0.0);
        let t = scene.time;
        let sc = &scene.scene_colors;
        let accent = sc.get(ElementSlot::Accent);
        let cy = height * 0.5;

        // ---- harsh split: noisy parallel copies of the scope trace.
        let hs = &scene.harsh;
        if hs.amount > 0.01 && scope.len() >= 2 {
            let copies = (hs.split.round() as i32 - 1).clamp(0, 4);
            let pull = 0.5 + 0.5 * hs.hue_shift;
            let paint = ScopePaint::new(scene, width, height, scope);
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
                layers.from(
                    out.len(),
                    Layer::Relief(1.0 + side * (0.12 + 0.12 * (c / 2) as f32)),
                );
                match paint.solid() {
                    Some(c) => polyline(out, &pts, mix3(c, accent, pull), energy, 1.0),
                    None if energy > 0.0 => {
                        paint.polyline(out, &pts, energy, 1.0, |c| mix3(c, accent, pull))
                    }
                    None => {}
                }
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
                layers.from(out.len(), Layer::Relief(1.25 + 0.15 * gi as f32));
                polyline(out, &pts, sc.get(ElementSlot::Ghosts), energy, 1.0);
            }
        }

        // ---- sweeps: continuous waving beams from a bottom-edge rig.
        self.build_sweeps(scene, width, height, out, layers);

        // ---- spawned elements.
        for l in &self.live {
            let age = (t - l.born) as f32;
            if age < 0.0 {
                continue; // scheduled for a predicted beat
            }
            let env = Elements::envelope(l.kind, age, scene, l.strength);
            // The lasers' layers start where they do.
            let layer = match l.kind {
                SpawnKind::Zigzag => Layer::Relief(0.8),
                SpawnKind::Spotlight => Layer::Flat(0.55 + 0.45 * h01(l.seed ^ 0xDE97)),
                _ => Layer::Relief(1.0),
            };
            layers.from(out.len(), layer);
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
                    let col = l.color.unwrap_or(sc.get(ElementSlot::Zigzag));
                    polyline(out, &pts, col, energy, 1.0);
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
                    layers.from(out.len(), Layer::Ray(o));
                    let count = lz.count.round().clamp(1.0, 16.0) as usize;
                    let sweep = h11(l.seed ^ 11) * 0.9 * age; // fans drift as they fade
                    let len = (width * width + height * height).sqrt() * 1.2;
                    let col = l.color.unwrap_or(sc.get(ElementSlot::Lasers));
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
                        line(out, o, tip, col, b, 0.7);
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
                    let col = l.color.unwrap_or(sc.get(ElementSlot::Flares));
                    line(out, [x - half, y], [x + half, y], col, b, 1.6);
                    // a faint vertical cross for the hot core
                    let v = height * 0.03 * l.strength;
                    line(out, [x, y - v], [x, y + v], col, b * 1.5, 1.2);
                }
                SpawnKind::Spotlight => {
                    Elements::build_spotlight(scene, l, age, width, height, out)
                }
                SpawnKind::SplitLaser => {
                    Elements::build_split_laser(scene, l, age, width, height, out, layers)
                }
                SpawnKind::SpotBeam => {
                    Elements::build_spot_beam(scene, l, age, width, height, out, layers)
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

    /// Looking into a lamp: a tiny blinding core that clips to white (bloom and halation make the big
    /// glow), a tight bright lens disc, an anamorphic horizontal streak, starburst spikes and a faint ring.
    /// Instant attack, quick exponential decay; the core dies fastest.
    fn build_spotlight(
        scene: &SceneParams,
        l: &Live,
        age: f32,
        width: f32,
        height: f32,
        out: &mut Vec<Segment>,
    ) {
        let sp = &scene.spotlights;
        let env = Elements::envelope(SpawnKind::Spotlight, age, scene, l.strength);
        let peak = sane(scene.beam.k) * sane(sp.intensity).min(1.0) * l.strength.powf(0.7) * env;
        if peak <= 0.002 {
            return;
        }
        let c = Elements::spotlight_centre(l.seed, width, height);
        let col = Elements::spawn_color(scene, l, ElementSlot::Spotlight, 0x5107_0003);
        let white = mix3(col, [1.0; 3], 0.75);
        let size = sane(sp.size).clamp(0.005, 0.5);
        let disc = SPOT_DISC_R * size * height * (0.8 + 0.4 * l.strength);
        let core = SPOT_CORE_R * disc;
        let core_peak = peak * env.powf(SPOT_CORE_POW - 1.0) * SPOT_CORE_GAIN;
        // lens disc, then the blinding core on top
        out.push(Segment::pool(
            c,
            disc,
            1.0,
            scale3(col, peak * SPOT_DISC_GAIN),
        ));
        out.push(Segment::pool(c, core, 1.0, scale3(white, core_peak)));
        let sigma = (sane(scene.beam.width_px) * height / 1080.0).max(0.3);
        // Glare elements taper: each is drawn as pieces that dim away from the centre.
        let ray =
            |out: &mut Vec<Segment>, dir: [f32; 2], len: f32, b: f32, w: f32, col: [f32; 3]| {
                const N: usize = 4;
                for p in 0..N {
                    let t0 = p as f32 / N as f32;
                    let t1 = (p + 1) as f32 / N as f32;
                    let fall = (1.0 - 0.5 * (t0 + t1)).powi(2);
                    let a = [c[0] + dir[0] * len * t0, c[1] + dir[1] * len * t0];
                    let b2 = [c[0] + dir[0] * len * t1, c[1] + dir[1] * len * t1];
                    line(out, a, b2, col, b * fall, w);
                }
            };
        let glare = peak * SPOT_CORE_GAIN;
        // anamorphic streak: a thin hot line and a softer wide one, both ways
        let streak = SPOT_STREAK_LEN * height * (0.6 + 0.4 * l.strength) * (0.7 + 0.3 * env);
        let tint = if Elements::own_color(scene, l, ElementSlot::Spotlight) {
            col
        } else {
            unit3(mix3(
                col,
                unit3(scene.scene_colors.get(ElementSlot::FlashTint)),
                0.5,
            ))
        };
        for dx in [1.0f32, -1.0] {
            ray(out, [dx, 0.0], streak, glare * SPOT_STREAK_GAIN, 1.0, white);
            ray(
                out,
                [dx, 0.0],
                streak * 0.7,
                glare * SPOT_STREAK_GAIN * 0.25,
                (core * 0.5 / sigma).max(2.0),
                tint,
            );
        }
        // starburst spikes, rotated by the seed
        let rot = h01(l.seed ^ 0x5107_0006) * std::f32::consts::PI / SPOT_SPIKES as f32;
        let spike = SPOT_SPIKE_LEN * height * (0.6 + 0.4 * l.strength) * (0.6 + 0.4 * env);
        for i in 0..SPOT_SPIKES {
            let a = rot + std::f32::consts::TAU * i as f32 / SPOT_SPIKES as f32;
            ray(
                out,
                [a.cos(), a.sin()],
                spike,
                glare * SPOT_SPIKE_GAIN,
                0.9,
                white,
            );
        }
        // faint lens ring
        let rr = SPOT_RING_R * disc;
        const RING: usize = 24;
        let pts: Vec<[f32; 2]> = (0..=RING)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / RING as f32;
                [c[0] + rr * a.cos(), c[1] + rr * a.sin()]
            })
            .collect();
        for w2 in pts.windows(2) {
            line(out, w2[0], w2[1], tint, glare * SPOT_RING_GAIN, 1.5);
        }
    }

    /// A colour chosen by `seed` (built-in variety): the element's colour 45 %, flash tint 30 %, scope 25 %
    /// (unit peak).
    fn seed_color(scene: &SceneParams, slot: ElementSlot, seed: u32) -> [f32; 3] {
        let pick = h01(seed);
        let sc = &scene.scene_colors;
        unit3(if pick < 0.45 {
            sc.get(slot)
        } else if pick < 0.75 {
            sc.get(ElementSlot::FlashTint)
        } else {
            sc.get(ElementSlot::Scope)
        })
    }

    /// True when a spawn is drawn in one set colour (a sound rule's, or a preset's element colour)
    /// rather than the built-in per-seed variety.
    fn own_color(scene: &SceneParams, l: &Live, slot: ElementSlot) -> bool {
        l.color.is_some() || !scene.scene_colors.is_varied(slot)
    }

    /// A spawn's colour (unit peak): its sound-rule colour, else its element colour, else (built-in
    /// palettes) a seeded pick, see [`Elements::seed_color`].
    fn spawn_color(scene: &SceneParams, l: &Live, slot: ElementSlot, salt: u32) -> [f32; 3] {
        match l.color {
            Some(c) => unit3(c),
            None if scene.scene_colors.is_varied(slot) => {
                Elements::seed_color(scene, slot, l.seed ^ salt)
            }
            None => unit3(scene.scene_colors.get(slot)),
        }
    }

    /// Origin (px), aim (radians, screen space with y down) and cone half-angle of a spot beam, from its
    /// seed: top edge 60 %, left / right edge 20 % each, aimed into the lower-middle of the screen.
    pub fn spot_beam_geometry(seed: u32, width: f32, height: f32) -> ([f32; 2], f32, f32) {
        let edge = h01(seed ^ 0xB3A0_0001);
        let u = h01(seed ^ 0xB3A0_0002);
        // just inside the edge, so the source glint shows
        let o = if edge < 0.6 {
            [(0.08 + 0.84 * u) * width, 0.015 * height]
        } else if edge < 0.8 {
            [0.01 * width, (0.05 + 0.4 * u) * height]
        } else {
            [0.99 * width, (0.05 + 0.4 * u) * height]
        };
        let target = [
            (0.2 + 0.6 * h01(seed ^ 0xB3A0_0003)) * width,
            (0.55 + 0.4 * h01(seed ^ 0xB3A0_0004)) * height,
        ];
        let aim = (target[1] - o[1]).atan2(target[0] - o[0]);
        let half = BEAM_HALF_MIN + (BEAM_HALF_MAX - BEAM_HALF_MIN) * h01(seed ^ 0xB3A0_0005);
        (o, aim, half)
    }

    /// Hold time of a spot beam of this strength. Seconds.
    fn spot_beam_hold(strength: f32) -> f32 {
        BEAM_HOLD_MIN + (BEAM_HOLD_MAX - BEAM_HOLD_MIN) * strength.clamp(0.0, 1.0)
    }

    /// A wide stationary stage beam: a soft cone of rays (Gaussian across the cone, widening and dimming
    /// along it) with a haze sheath and a bright glint at the source. On at once, holds, fades fast, and
    /// pans slightly.
    fn build_spot_beam(
        scene: &SceneParams,
        l: &Live,
        age: f32,
        width: f32,
        height: f32,
        out: &mut Vec<Segment>,
        layers: &mut Layers,
    ) {
        // holds, sags slightly, fades; a short hot "strike" at the hit
        let env_strike = Elements::envelope(SpawnKind::SpotBeam, age, scene, l.strength);
        let b = sane(scene.beam.k)
            * (0.4 + 0.6 * sane(scene.spotlights.intensity).min(1.0))
            * (0.5 + 0.5 * l.strength)
            * env_strike
            * BEAM_GAIN;
        if b <= 0.002 {
            return;
        }
        let (o, aim0, half) = Elements::spot_beam_geometry(l.seed, width, height);
        layers.from(out.len(), Layer::Ray(o));
        let aim = aim0 + h11(l.seed ^ 0xB3A0_0006) * BEAM_PAN * age;
        let col = Elements::spawn_color(scene, l, ElementSlot::SpotBeam, 0xB3A0_0007);
        let len = (width * width + height * height).sqrt() * 0.95;
        let sigma = (sane(scene.beam.width_px) * height / 1080.0).max(0.3);
        let haze = 0.5 + sane(scene.post.haze).min(1.0) + 0.5 * sane(scene.lasers.haze).min(1.0);
        for r in 0..BEAM_RAYS {
            // -1..1 across the cone, Gaussian weight (soft edges)
            let x = 2.0 * r as f32 / (BEAM_RAYS - 1) as f32 - 1.0;
            let wgt = (-2.0 * x * x).exp();
            let a = aim + x * half;
            let dir = [a.cos(), a.sin()];
            // spacing between rays at distance d: 2·half/(rays−1)·d; each ray widens to fill it
            let gap = 2.0 * half / (BEAM_RAYS - 1) as f32 * len;
            for p in 0..BEAM_PIECES {
                let t0 = p as f32 / BEAM_PIECES as f32;
                let t1 = (p + 1) as f32 / BEAM_PIECES as f32;
                let tm = 0.5 * (t0 + t1);
                let pa = [o[0] + dir[0] * len * t0, o[1] + dir[1] * len * t0];
                let pb = [o[0] + dir[0] * len * t1, o[1] + dir[1] * len * t1];
                let wide = (0.6 * gap * tm / sigma).max(1.2);
                // brighter near the source, extinction along the beam
                let fall = (-2.0 * tm).exp() * (1.0 + 1.5 * (-tm / 0.08).exp());
                line(out, pa, pb, col, b * wgt * fall * haze / wide.sqrt(), wide);
            }
        }
        // source glint: a hot white point with a small coloured halo
        let g = b * 6.0;
        out.push(Segment::pool(o, 0.02 * height, 1.0, scale3(col, 1.2 * b)));
        out.push(Segment::pool(
            o,
            0.008 * height,
            1.0,
            scale3(mix3(col, [1.0; 3], 0.7), g),
        ));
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
        layers: &mut Layers,
    ) {
        let lz = &scene.lasers;
        let life = Elements::split_life(scene);
        let u = age / life;
        let env = Elements::envelope(SpawnKind::SplitLaser, age, scene, l.strength);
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
        layers.from(out.len(), Layer::Ray(o));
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
        let base = l.color.map_or_else(|| lz_color(scene), unit3);
        let color = mix3(base, [1.0, 1.0, 1.0], 0.15 * (1.0 - p));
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

    /// Sweep beams from bottom-edge fixtures (corners first, then inward). Each beam scans its elevation
    /// range once per cycle in the phase's direction and blanks at the ends; sub-frame copies between the
    /// previous and current phase (widened towards the tip) give the motion blur.
    fn build_sweeps(
        &self,
        scene: &SceneParams,
        width: f32,
        height: f32,
        out: &mut Vec<Segment>,
        layers: &mut Layers,
    ) {
        let level = self.sweep_level;
        let count = self.sweep.count;
        if level <= 0.002 || count <= 0.002 {
            return;
        }
        let strike = self.sweep_strike();
        // Many beams share the light a little, so a 6-beam whip doesn't wash the screen out.
        let share = (count / 3.0).max(1.0).powf(-0.35);
        let hot = (strike - 1.0) / SWEEP_STRIKE; // 1 at the strike, → 0
        let k = sane(scene.beam.k);
        let spread = self.sweep.spread;
        let haze =
            SHEATH_GAIN * (0.4 + sane(scene.lasers.haze).min(1.0) + sane(scene.post.haze).min(1.0));
        let len = (width * width + height * height).sqrt() * 1.1;
        let sigma = (sane(scene.beam.width_px) * height / 1080.0).max(0.3);
        let sc = &scene.scene_colors;
        let accent = unit3(sc.get(ElementSlot::Sweeps));
        let tint = unit3(sc.get(ElementSlot::FlashTint));
        let varied = sc.is_varied(ElementSlot::Sweeps);
        let p1 = self.sweep_phase;
        let step = (p1 - self.sweep_prev).clamp(-0.25, 0.25);
        // Tip travel this frame (the scan covers `spread` per cycle).
        let tip_px = spread * step.abs() as f32 * len;
        let subs = ((tip_px / SWEEP_BLUR_PX).ceil() as usize).clamp(1, SWEEP_MAX_SUBS);
        let sub_arc = spread * step.abs() as f32 / subs as f32; // radians between sub-beams
        const PIECES: usize = 6;
        for (j, slot) in SWEEP_SLOTS.iter().enumerate() {
            let w = (count - j as f32).clamp(0.0, 1.0);
            let b = k * level * strike * w * SWEEP_GAIN * share;
            if b <= 0.002 {
                break;
            }
            let o = [slot.x * width, height + 2.0];
            layers.from(out.len(), Layer::Ray(o));
            let lo = (slot.mid - 0.5 * spread).max(SWEEP_FLOOR);
            let base = mix3(accent, tint, if j % 2 == 0 || !varied { 0.0 } else { 0.35 });
            let color = mix3(base, [1.0; 3], 0.5 * hot);
            // trail weights 1..subs-1 (linear ramp), normalised to (1 − head)
            let trail_n = (subs - 1) as f32;
            let trail_sum = 0.5 * trail_n * (trail_n + 1.0);
            let mut lit = 0.0f32;
            for sub in 0..subs {
                // Oldest sub first: from the previous frame's phase to this one's.
                let back = step * (subs - 1 - sub) as f64 / subs as f64;
                let x = (p1 - back - f64::from(slot.lag)).rem_euclid(1.0) as f32;
                let env = smoothstep01(x / SWEEP_BLANK) * smoothstep01((1.0 - x) / SWEEP_BLANK);
                if env <= 0.002 {
                    continue;
                }
                lit = lit.max(env);
                let head = sub + 1 == subs;
                let bs = if head {
                    b * if subs > 1 { SWEEP_HEAD } else { 1.0 }
                } else {
                    b * (1.0 - SWEEP_HEAD) * (sub + 1) as f32 / trail_sum
                };
                let elev = lo + spread * x;
                // elevation above the floor on the lean side; y grows downwards
                let dir = [slot.lean * elev.cos(), -elev.sin()];
                // Cut the beam into pieces that dim with distance (haze extinction) and widen (cone);
                // fast subs also widen to fill the arc gap to the next sub (energy kept: brightness / width).
                for p in 0..PIECES {
                    let t0 = p as f32 / PIECES as f32;
                    let t1 = (p + 1) as f32 / PIECES as f32;
                    let tm = 0.5 * (t0 + t1);
                    let pa = [o[0] + dir[0] * len * t0, o[1] + dir[1] * len * t0];
                    let pb = [o[0] + dir[0] * len * t1, o[1] + dir[1] * len * t1];
                    let fall = (-2.2 * tm).exp();
                    let gap = sub_arc * len * tm; // px between neighbouring subs here
                    let wide = if head {
                        0.9
                    } else {
                        (0.45 * gap / sigma).max(0.9)
                    };
                    line(out, pa, pb, color, bs * env * fall * 0.9 / wide, wide);
                    if head {
                        // the haze sheath only around the head: a smeared sheath turns into a wash
                        line(
                            out,
                            pa,
                            pb,
                            color,
                            b * env * fall * haze / (1.0 + 0.15 * trail_n),
                            SHEATH_WIDTH * (1.0 + 2.5 * tm),
                        );
                    }
                }
            }
            if lit > 0.0 {
                out.push(Segment::pool(
                    o,
                    0.018 * height * (1.0 + 0.5 * hot),
                    0.7,
                    scale3(mix3(color, [1.0; 3], 0.35), b * 0.35 * lit),
                ));
            }
        }
    }
}

/// Split-laser colour: its element colour at unit peak.
fn lz_color(scene: &SceneParams) -> [f32; 3] {
    unit3(scene.scene_colors.get(ElementSlot::SplitLaser))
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
            color: None,
        }
    }

    #[test]
    fn every_spawn_attacks_within_one_frame() {
        // Phase 10A: the first frame that shows a spawn (age 0) is its peak; nothing ramps up after.
        let s = scene(1.0);
        for kind in [
            SpawnKind::Zigzag,
            SpawnKind::Laser,
            SpawnKind::Flare,
            SpawnKind::Spotlight,
            SpawnKind::SplitLaser,
            SpawnKind::SpotBeam,
        ] {
            for strength in [0.2, 1.0] {
                let first = Elements::envelope(kind, 0.0, &s, strength);
                assert!(first > 0.0, "{kind:?} visible at once");
                for i in 1..400 {
                    let later = Elements::envelope(kind, i as f32 * 0.001, &s, strength);
                    assert!(
                        later <= first + 1e-6,
                        "{kind:?} brighter at {i} ms ({later}) than at its first frame ({first})"
                    );
                }
            }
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
        s.scene_colors = osc_core::SceneColors::from_palette(&s.colors);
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
            color: None,
        }];
        e.update(&s, &[]);
        let mut out = Vec::new();
        e.build(&phase8_scene(1.05), &[], 1280.0, 720.0, &mut out);
        let p = pools(&out);
        assert_eq!(p.len(), 2, "pool + hot centre");
        let c = Elements::spotlight_centre(42, 1280.0, 720.0);
        assert_eq!(p[0].a, c);
        assert!(c[0] > 0.0 && c[0] < 1280.0 && c[1] > 0.0 && c[1] < 720.0);
        // the lens disc radius follows spotlights.size (fraction of height), within the strength range
        let r = p[0].b[0];
        let unit = SPOT_DISC_R * 0.08 * 720.0;
        assert!(r > unit * 0.8 && r < unit * 1.2, "radius {r}");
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
            color: None,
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
            color: None,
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
            count: 4.0,
            speed: 3.0,
            spread: 1.0,
        };
        s
    }

    /// Core (thin) sweep segment end points, excluding pools.
    fn sweep_tips(e: &Elements, s: &SceneParams) -> Vec<[f32; 2]> {
        let mut o = Vec::new();
        e.build(s, &[], 1280.0, 720.0, &mut o);
        o.iter()
            .filter(|g| !g.is_pool() && g.width < SHEATH_WIDTH)
            .map(|g| g.b)
            .collect()
    }

    #[test]
    fn sweep_phase_is_continuous_both_ways() {
        for (speed, sign) in [(3.0f32, 1.0f64), (-3.0, -1.0)] {
            let mut e = Elements::default();
            let mut s = sweep_scene(0.0, 1.5);
            s.sweeps.speed = speed;
            e.update(&s, &[]);
            let first = e.sweep_phase();
            let mut last = first;
            for i in 1..600 {
                let t = i as f64 / 60.0;
                let mut s = sweep_scene(t, 1.5);
                s.sweeps.speed = speed;
                e.update(&s, &[]);
                let d = (e.sweep_phase() - last) * sign;
                // 3 cycles per 1.5 s bar = 2 cycles/s = 1/30 cycle per frame, across bar wraps too
                assert!((d - 1.0 / 30.0).abs() < 1e-3, "step {d} at {t} ({speed})");
                last = e.sweep_phase();
            }
            assert!(
                ((last - first) * sign - 599.0 / 30.0).abs() < 0.02,
                "{last}"
            );
        }
        // a direction flip mid-sweep turns the phase around without a jump
        let mut e = Elements::default();
        let mut last = None;
        for i in 0..120 {
            let t = i as f64 / 60.0;
            let mut s = sweep_scene(t, 1.5);
            if i >= 60 {
                s.sweeps.speed = -3.0;
            }
            e.update(&s, &[]);
            if let Some(l) = last {
                let d: f64 = e.sweep_phase() - l;
                assert!(d.abs() < 0.04, "jump {d} at {i}");
                assert_eq!(d > 0.0, i < 60, "direction at {i}");
            }
            last = Some(e.sweep_phase());
        }
    }

    #[test]
    fn rising_sweeps_lift_and_falling_sweeps_drop() {
        // The corner beam (slot 0, from the bottom-left) tip height over a quarter second.
        let tip_y = |speed: f32| {
            let mut e = Elements::default();
            let mut ys = Vec::new();
            for i in 0..8 {
                let t = i as f64 / 60.0;
                let mut s = sweep_scene(t, 2.0);
                s.sweeps.speed = speed;
                s.sweeps.count = 1.0;
                e.update(&s, &[]);
                // last core piece of the newest sub-beam: the far end of the beam
                let tips = sweep_tips(&e, &s);
                ys.push(tips[tips.len() - 1][1]);
            }
            ys
        };
        let up = tip_y(2.0);
        let down = tip_y(-2.0);
        assert!(
            up.windows(2).all(|w| w[1] < w[0]),
            "rising: tip y falls {up:?}"
        );
        assert!(
            down.windows(2).all(|w| w[1] > w[0]),
            "falling: tip y grows {down:?}"
        );
    }

    #[test]
    fn sweeps_flash_on_and_off_crisply() {
        let mut e = Elements::default();
        let off = |t: f64| {
            let mut s = sweep_scene(t, 2.0);
            s.sweeps = Sweeps::default();
            s
        };
        for i in 0..30 {
            e.update(&off(i as f64 / 60.0), &[]);
        }
        assert_eq!(e.sweep_level(), 0.0);
        // on: full within the first frame, with a strike above the sustained level
        let s = sweep_scene(0.5, 2.0);
        e.update(&s, &[]);
        assert!(e.sweep_level() > 0.8 * 1.5, "strike {}", e.sweep_level());
        let mut o = Vec::new();
        e.build(&s, &[], 1280.0, 720.0, &mut o);
        assert!(!o.is_empty());
        // strike settles to the sustained level within ~0.2 s
        for i in 31..48 {
            e.update(&sweep_scene(i as f64 / 60.0, 2.0), &[]);
        }
        assert!((e.sweep_level() - 0.8).abs() < 0.05, "{}", e.sweep_level());
        // off: gone within 2 frames (25 ms ramp)
        e.update(&off(48.0 / 60.0), &[]);
        assert!(e.sweep_level() < 0.4, "dims at once: {}", e.sweep_level());
        e.update(&off(49.0 / 60.0), &[]);
        assert_eq!(e.sweep_level(), 0.0);
        let mut o = Vec::new();
        e.build(&off(49.0 / 60.0), &[], 1280.0, 720.0, &mut o);
        assert!(o.is_empty(), "nothing drawn when off");
    }

    #[test]
    fn fast_sweeps_smear_into_a_fan() {
        // 6 cycles per 1 s bar: neighbouring sub-beams must touch at the tip.
        let mut e = Elements::default();
        let mut s = sweep_scene(0.0, 1.0);
        for i in 0..20 {
            s = sweep_scene(i as f64 / 60.0, 1.0);
            s.sweeps.speed = 6.0;
            s.sweeps.count = 1.0;
            e.update(&s, &[]);
        }
        let mut o = Vec::new();
        e.build(&s, &[], 1280.0, 720.0, &mut o);
        let cores: Vec<&Segment> = o
            .iter()
            .filter(|g| !g.is_pool() && g.width < SHEATH_WIDTH)
            .collect();
        let subs = cores.len() / 6;
        assert!(subs >= 8, "{subs} sub-beams");
        // far pieces are wide enough to cover the gap between subs
        let far: Vec<&&Segment> = cores.iter().skip(5).step_by(6).collect();
        let gap = far
            .windows(2)
            .map(|w| (w[0].b[0] - w[1].b[0]).hypot(w[0].b[1] - w[1].b[1]))
            .fold(0.0f32, f32::max);
        let sigma = 1.5 * 720.0 / 1080.0;
        assert!(
            far[0].width * sigma * 2.5 >= gap * 0.6,
            "width {} gap {gap}",
            far[0].width
        );
    }

    fn spawn_at(kind: SpawnKind, at: f64, seed: u32, strength: f32) -> Spawn {
        Spawn {
            kind,
            strength,
            at,
            seed,
            color: None,
        }
    }

    #[test]
    fn spot_beam_holds_then_fades_and_keeps_its_seed() {
        let build_at = |seed: u32, strength: f32, age: f64| {
            let mut e = Elements::default();
            let mut s = phase8_scene(1.0);
            s.spawns = vec![spawn_at(SpawnKind::SpotBeam, 1.0, seed, strength)];
            e.update(&s, &[]);
            let mut s2 = phase8_scene(1.0 + age);
            s2.spawns.clear();
            e.update(&s2, &[]);
            let mut o = Vec::new();
            e.build(&s2, &[], 1280.0, 720.0, &mut o);
            (o, e.live_count())
        };
        let energy = |o: &[Segment]| o.iter().map(|g| max3(g.color)).sum::<f32>();
        // on at once, holds (little sag), then gone
        let hold = Elements::spot_beam_hold(1.0) as f64;
        let (on, _) = build_at(7, 1.0, 0.0);
        let (mid, _) = build_at(7, 1.0, hold * 0.9);
        let (late, _) = build_at(7, 1.0, hold + 3.0 * f64::from(BEAM_FADE));
        assert!(!on.is_empty() && energy(&mid) > 0.4 * energy(&on), "holds");
        assert!(energy(&late) < 0.1 * energy(&mid), "fades fast");
        let (_, n) = build_at(7, 1.0, f64::from(BEAM_HOLD_MAX + 4.0 * BEAM_FADE) + 0.01);
        assert_eq!(n, 0, "retired");
        // weaker hits hold shorter
        assert!(f64::from(Elements::spot_beam_hold(0.0)) < hold);
        // same seed → same beam; different seed → different beam; source on screen
        let (a, _) = build_at(42, 0.7, 0.1);
        let (b, _) = build_at(42, 0.7, 0.1);
        let (c, _) = build_at(43, 0.7, 0.1);
        assert_eq!(a, b);
        assert_ne!(a, c);
        for seed in 0..64 {
            let (o, aim, half) = Elements::spot_beam_geometry(seed, 1280.0, 720.0);
            assert!((0.0..=1280.0).contains(&o[0]) && (0.0..=720.0).contains(&o[1]));
            assert!(aim.sin() > 0.0, "aims down into the screen: {aim}");
            assert!((BEAM_HALF_MIN..=BEAM_HALF_MAX).contains(&half));
        }
    }

    #[test]
    fn spotlight_core_is_blinding_but_small() {
        let mut e = Elements::default();
        let mut s = phase8_scene(1.0);
        s.spawns = vec![spawn_at(SpawnKind::Spotlight, 1.0, 9, 1.0)];
        e.update(&s, &[]);
        let mut o = Vec::new();
        e.build(&s, &[], 1280.0, 720.0, &mut o);
        let pools: Vec<&Segment> = o.iter().filter(|g| g.is_pool()).collect();
        let core = pools
            .iter()
            .max_by(|a, b| max3(a.color).total_cmp(&max3(b.color)))
            .unwrap();
        // instant attack: full brightness in the hit frame, well above the bloom range
        assert!(max3(core.color) > 4.0, "{core:?}");
        // small: the core and disc are a few percent of the height
        assert!(pools.iter().all(|p| p.b[0] < 0.05 * 720.0), "{pools:?}");
        // quick decay
        let mut s2 = phase8_scene(1.0 + 4.0 * f64::from(s.spotlights.decay));
        s2.spawns.clear();
        e.update(&s2, &[]);
        let mut o2 = Vec::new();
        e.build(&s2, &[], 1280.0, 720.0, &mut o2);
        let late = o2.iter().map(|g| max3(g.color)).fold(0.0, f32::max);
        assert!(late < 0.05 * max3(core.color), "{late}");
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
                    kind: [
                        SpawnKind::Spotlight,
                        SpawnKind::SplitLaser,
                        SpawnKind::SpotBeam,
                        SpawnKind::Spotlight,
                    ][j as usize],
                    strength: [1.0, 0.0, f32::NAN, 5.0][j as usize],
                    at: t,
                    seed: i * 4 + j,
                    color: None,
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
                        kind: [
                            SpawnKind::SplitLaser,
                            SpawnKind::Spotlight,
                            SpawnKind::SpotBeam,
                        ][j as usize],
                        strength: 0.9,
                        at: t,
                        seed: i * 3 + j,
                        color: None,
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

    #[test]
    fn spawn_colour_overrides_the_element_colour() {
        let mut s = phase8_scene(1.0);
        s.zigzag = Zigzag {
            intensity: 1.0,
            amplitude: 0.1,
            density: 6.0,
            sharpness: 0.5,
            decay: 0.3,
        };
        s.lasers.intensity = 1.0;
        s.lasers.count = 3.0;
        s.lasers.decay = 0.3;
        let light_blue = [0.25, 0.6, 1.0];
        let unit = |c: [f32; 3]| unit3(c);
        for (kind, slot) in [
            (SpawnKind::Zigzag, ElementSlot::Zigzag),
            (SpawnKind::Laser, ElementSlot::Lasers),
            (SpawnKind::Flare, ElementSlot::Flares),
            (SpawnKind::Spotlight, ElementSlot::Spotlight),
            (SpawnKind::SpotBeam, ElementSlot::SpotBeam),
            (SpawnKind::SplitLaser, ElementSlot::SplitLaser),
        ] {
            let draw = |color: Option<[f32; 3]>, s: &SceneParams| {
                let mut e = Elements::default();
                let mut sp = spawn(kind, 1.0, 1);
                sp.color = color;
                let mut s1 = s.clone();
                s1.spawns = vec![sp];
                e.update(&s1, &[]);
                let mut s2 = s.clone();
                s2.time = 1.02;
                let mut out = Vec::new();
                e.build(&s2, &[], 1280.0, 720.0, &mut out);
                assert!(!out.is_empty(), "{kind:?} draws");
                out
            };
            // a sound rule's colour: most pieces are light blue (glints and a split laser's young fork whiten it a
            // little)
            let out = draw(Some(light_blue), &s);
            let lb = unit(light_blue);
            let hit = out
                .iter()
                .filter(|g| {
                    let c = unit(g.color);
                    (c[0] - lb[0]).abs() < 0.15 && (c[1] - lb[1]).abs() < 0.15 && c[2] > 0.99
                })
                .count();
            assert!(hit * 2 >= out.len(), "{kind:?}: {hit}/{}", out.len());
            // a preset element colour (no variety) is used as is
            let mut s3 = s.clone();
            s3.scene_colors.elements[slot as usize] = [1.0, 0.5, 0.0];
            s3.scene_colors.varied = 0;
            let out = draw(None, &s3);
            let hit = out
                .iter()
                .filter(|g| {
                    let c = unit(g.color);
                    c[0] > 0.99 && (c[1] - 0.5).abs() < 0.1 && c[2] < 0.15
                })
                .count();
            assert!(hit * 2 >= out.len(), "{kind:?} slot: {hit}/{}", out.len());
        }
    }
}
