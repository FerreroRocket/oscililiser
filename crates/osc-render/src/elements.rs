//! Phase 6b elements (PLAN §3.2), CPU side: zigzag bursts, laser fans, flares, harsh beam split and
//! repetition ghosts, all turned into beam [`Segment`]s so they share the phosphor, bloom and CRT look.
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
            // Phase 8 stubs: drawn by the renderer agent.
            SpawnKind::Spotlight | SpawnKind::SplitLaser => FLARE_LIFE,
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
            .retain(|l| ((t - l.born) as f32) < 4.0 * Elements::life(l.kind, scene));
        if self.live.len() > MAX_LIVE {
            let extra = self.live.len() - MAX_LIVE;
            self.live.drain(..extra);
        }
        // A new bar: remember this bar's trace as a ghost.
        let wrapped = self.last_bar_phase > 0.75 && scene.beat.bar_phase < 0.25;
        self.last_bar_phase = scene.beat.bar_phase;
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
                SpawnKind::ShatterGhosts | SpawnKind::Spotlight | SpawnKind::SplitLaser => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::scene::{Beam, Echo, Harsh, Lasers, Scope, Zigzag};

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
}
