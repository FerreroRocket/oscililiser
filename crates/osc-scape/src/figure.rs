//! What an orb looks like: a closed curve on a sphere-like volume (each voice has its own family, like
//! the figures of an XY scope), carrying the voice's real wave as ripples along it.

use crate::math::*;
use osc_core::rig::Vec3;
use osc_core::{NUM_VOICES, VOICE_WAVE_LEN, VoiceFrame, VoiceKind};

/// Points of the wave wrapped along a figure.
pub const SHAPE: usize = 256;
/// Curve points per voice (all rings together).
pub const POINTS: [usize; NUM_VOICES] = [640, 340, 420, 216, 460, 460, 560];
/// Separate closed curves per voice.
pub const RINGS: [usize; NUM_VOICES] = [4, 1, 1, 2, 1, 1, 1];
/// How many times the wave repeats along each curve.
const REPEATS: [f32; NUM_VOICES] = [3.0, 7.0, 5.0, 2.0, 5.0, 6.0, 7.0];
/// How far a full-scale wave moves the curve, × radius.
const DEPTH: [f32; NUM_VOICES] = [0.085, 0.045, 0.20, 0.17, 0.085, 0.085, 0.05];
/// Figure variants per voice (pitch picks one).
pub const VARIANTS: u32 = 6;

/// A voice's wave, triggered (it starts on a rising crossing and spans whole periods, so it stands still
/// on the phosphor), joined into a loop and eased from frame to frame. `m` is mid, `q` a quarter period
/// later plus the stereo difference: together they coil around the curve as an XY scope would.
#[derive(Debug, Clone)]
pub struct Shape {
    pub m: [f32; SHAPE],
    pub q: [f32; SHAPE],
    gain: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Shape {
            m: [0.0; SHAPE],
            q: [0.0; SHAPE],
            gain: 1.0,
        }
    }
}

impl Shape {
    /// Take in the voice's latest wave.
    pub fn update(&mut self, f: &VoiceFrame, i: usize, pitch: f32, dt: f32) {
        let clean = |x: f32| {
            if x.is_finite() {
                x.clamp(-2.0, 2.0)
            } else {
                0.0
            }
        };
        let mid = |n: usize| 0.5 * (clean(f.left[i][n]) + clean(f.right[i][n]));
        // Whole periods in about two thirds of the window, else that much of it.
        let n = VOICE_WAVE_LEN as f32;
        let rate = if f.rate[i].is_finite() {
            f.rate[i].max(1.0)
        } else {
            48_000.0
        };
        let (window, period) = {
            let p = if pitch > 1.0 { rate / pitch } else { 0.0 };
            if p >= 8.0 && p < 0.7 * n {
                ((0.75 * n / p).floor().clamp(1.0, 4.0) * p, p)
            } else {
                (0.5 * n, 0.125 * n)
            }
        };
        // Trigger on the smoothed wave: the steepest rising zero crossing in the first period of slack.
        let slack = ((n - 1.0 - window).max(1.0) as usize).min((period * 1.2) as usize + 2);
        let half = ((period * 0.12) as usize).clamp(1, 48);
        let mut total = [0.0f32; VOICE_WAVE_LEN + 1];
        for k in 0..VOICE_WAVE_LEN {
            total[k + 1] = total[k] + mid(k);
        }
        let smoothed = |c: usize| {
            let (a, b) = (c.saturating_sub(half), (c + half + 1).min(VOICE_WAVE_LEN));
            (total[b] - total[a]) / (b - a) as f32
        };
        let (mut start, mut best, mut before) = (0.0f32, 0.0f32, smoothed(0));
        for c in 1..=slack {
            let now = smoothed(c);
            if before < 0.0 && now >= 0.0 && now - before > best * 1.25 {
                best = now - before;
                start = c as f32 - now / (now - before).max(1e-9);
            }
            before = now;
        }
        let at = |x: f32| {
            let x = x.clamp(0.0, n - 1.001);
            let k = x as usize;
            let g = x - k as f32;
            let k1 = (k + 1).min(VOICE_WAVE_LEN - 1);
            (
                mix(clean(f.left[i][k]), clean(f.left[i][k1]), g),
                mix(clean(f.right[i][k]), clean(f.right[i][k1]), g),
            )
        };
        let join = SHAPE / 8;
        let mut m = [0.0; SHAPE];
        let mut side = [0.0; SHAPE];
        for (k, (m, s)) in m.iter_mut().zip(&mut side).enumerate() {
            let x = start + window * k as f32 / SHAPE as f32;
            let (mut l, mut r) = at(x);
            // Fade the end into what comes before the start, so the loop closes.
            if k >= SHAPE - join && x - window >= 0.0 {
                let w = smooth(0.0, 1.0, (k - (SHAPE - join)) as f32 / join as f32);
                let (l0, r0) = at(x - window);
                (l, r) = (mix(l, l0, w), mix(r, r0, w));
            } else if k >= SHAPE - join {
                let w = smooth(0.0, 1.0, (k - (SHAPE - join)) as f32 / join as f32);
                let (l0, r0) = at(start);
                (l, r) = (mix(l, l0, w), mix(r, r0, w));
            }
            *m = 0.5 * (l + r);
            *s = l - r;
        }
        let rms = (m.iter().map(|x| x * x).sum::<f32>() / SHAPE as f32).sqrt();
        // The figure's own size follows the voice's level; here only the *shape* matters.
        follow(&mut self.gain, 0.6 / rms.max(0.05), dt, 0.25, 0.05);
        let quarter = ((SHAPE as f32 * 0.25 * period / window) as usize).clamp(1, SHAPE / 4);
        let k = ease(dt, 0.045);
        for j in 0..SHAPE {
            let a = (m[j] * self.gain).clamp(-1.4, 1.4);
            let b = ((m[(j + quarter) % SHAPE] + 0.7 * side[j]) * self.gain).clamp(-1.4, 1.4);
            self.m[j] += (a - self.m[j]) * k;
            self.q[j] += (b - self.q[j]) * k;
        }
    }

    /// `(m, q)` at a phase in turns.
    fn at(&self, phase: f32) -> (f32, f32) {
        let x = phase.rem_euclid(1.0) * SHAPE as f32;
        let k = x as usize % SHAPE;
        let (g, j) = (x - x.floor(), (k + 1) % SHAPE);
        (mix(self.m[k], self.m[j], g), mix(self.q[k], self.q[j], g))
    }
}

/// The bare curve of `kind`'s figure at `u` (0..1 along ring `ring`), about unit size.
fn carrier(kind: VoiceKind, variant: u32, ring: usize, u: f32) -> Vec3 {
    let t = u * TAU;
    let v = (variant % VARIANTS) as usize;
    match kind {
        // Four gimbal rings, each a circular scope.
        VoiceKind::Bass => {
            // Their axes are a cube's four diagonals: from any side it is a ball, never edge-on.
            let axis = [
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, -1.0],
            ];
            let k = 0.577_35;
            let (a, b) = frame(mul(axis[ring % 4], k));
            // The note leans the outer rings and sizes the inner ones.
            let lean = [0.0, 0.30, -0.25, 0.45, -0.40, 0.15][v] * (ring as f32 - 1.5);
            let r = 1.0 - 0.05 * ((ring + v) % 4) as f32;
            let (s, c) = t.sin_cos();
            Rot::new(lean, 0.5 * lean, 0.0).apply(mul(mad(mul(a, c), b, s), r))
        }
        // A coil wound over a ball, pole to pole.
        VoiceKind::Kick => {
            let (sp, cp) = (u * std::f32::consts::PI).sin_cos();
            let (s, c) = (t * 7.0).sin_cos();
            [sp * c, cp, sp * s]
        }
        // A many-petalled rose folded over the ball.
        VoiceKind::Snare => {
            let (a, b) = [
                (5.0, 4.0),
                (7.0, 3.0),
                (5.0, 3.0),
                (7.0, 4.0),
                (5.0, 2.0),
                (7.0, 5.0),
            ][v];
            let (sl, cl) = (1.15 * (t * a).sin()).sin_cos();
            let (s, c) = (t * b).sin_cos();
            [cl * c, sl, cl * s]
        }
        // Two star polygons, crossed.
        VoiceKind::Hats => {
            let (n, k) = [(5, 2), (7, 3), (7, 2), (8, 3), (5, 2), (9, 4)][v];
            let x = u * n as f32;
            let (i, g) = (x.floor(), x - x.floor());
            let corner = |i: f32| (i * k as f32 / n as f32 * TAU).sin_cos();
            let ((s0, c0), (s1, c1)) = (corner(i), corner(i + 1.0));
            let p = [mix(c0, c1, g), mix(s0, s1, g), 0.0];
            Rot::new(1.57 * ring as f32, 0.0, 0.3 * ring as f32).apply(p)
        }
        // A true Lissajous figure in three axes, inflated towards a ball.
        VoiceKind::Vocal => {
            let (a, b, c) = [
                (1.0, 2.0, 3.0),
                (2.0, 3.0, 1.0),
                (3.0, 4.0, 1.0),
                (3.0, 2.0, 5.0),
                (2.0, 5.0, 3.0),
                (4.0, 3.0, 5.0),
            ][v];
            let p = [
                (a * t + 0.9).sin(),
                (b * t).sin(),
                (c * t + 0.4).sin() * 0.8,
            ];
            let l = len(p).max(0.2);
            mul(p, 0.98 / l.powf(0.62))
        }
        // A torus knot.
        VoiceKind::Lead => {
            let (p, q) = [
                (2.0, 3.0),
                (2.0, 5.0),
                (3.0, 4.0),
                (3.0, 5.0),
                (3.0, 7.0),
                (4.0, 7.0),
            ][v];
            let (sq, cq) = (q * t).sin_cos();
            let (s, c) = (p * t).sin_cos();
            let r = 0.66 + 0.36 * cq;
            [r * c, 0.5 * sq, r * s]
        }
        // A great circle whose plane turns as it goes: a woven ball.
        VoiceKind::Pad => {
            let (m, n) = [
                (5.0, 2.0),
                (7.0, 2.0),
                (6.0, 1.0),
                (7.0, 3.0),
                (8.0, 3.0),
                (9.0, 2.0),
            ][v];
            let (s, c) = (m * t).sin_cos();
            Rot::new(n * t, 0.0, 0.0).apply([c, s * 0.88, s * 0.47])
        }
    }
}

/// A figure's curve points, and the one it is changing from.
#[derive(Debug, Clone)]
pub struct Figure {
    kind: VoiceKind,
    /// Current points and their coil direction, ring after ring; the last point of a ring is its first.
    base: Vec<Vec3>,
    from: Vec<Vec3>,
    to: Vec<Vec3>,
    variant: u32,
    /// 0..1 through the change.
    morph: f32,
}

impl Figure {
    pub fn new(kind: VoiceKind) -> Figure {
        let base = curve(kind, 0);
        Figure {
            kind,
            from: base.clone(),
            to: base.clone(),
            base,
            variant: 0,
            morph: 1.0,
        }
    }

    /// The variant shown or being changed to.
    pub fn variant(&self) -> u32 {
        self.variant
    }

    /// Points per ring.
    pub fn ring_len(&self) -> usize {
        POINTS[self.kind as usize] / RINGS[self.kind as usize]
    }

    /// Glide towards `variant` (a change under way finishes first).
    pub fn update(&mut self, variant: u32, dt: f32, time: f32) {
        let variant = variant % VARIANTS;
        if self.morph >= 1.0 {
            if variant == self.variant {
                return;
            }
            self.variant = variant;
            self.from.clone_from(&self.to);
            self.to = curve(self.kind, variant);
            self.morph = 0.0;
        }
        self.morph = (self.morph + dt / time.max(0.05)).min(1.0);
        let w = smooth(0.0, 1.0, self.morph);
        for ((b, &f), &t) in self.base.iter_mut().zip(&self.from).zip(&self.to) {
            *b = mix3(f, t, w);
        }
    }

    /// The figure with the wave on it, `amp` 0..~1.5, sliding `slide` turns along the curve. Unit size.
    pub fn points(&self, shape: &Shape, amp: f32, slide: f32, squash: f32, out: &mut Vec<Vec3>) {
        out.clear();
        let i = self.kind as usize;
        let n = self.ring_len();
        let a = DEPTH[i] * amp;
        for ring in self.base.chunks_exact(n) {
            for (k, &p) in ring.iter().enumerate() {
                // Neighbours around the loop (first == last).
                let next = ring[if k + 1 < n { k + 1 } else { 1 }];
                let along = unit(sub(next, p), [1.0, 0.0, 0.0]);
                let outward = unit(p, [0.0, 1.0, 0.0]);
                let across = cross(along, outward);
                let u = k as f32 / (n - 1) as f32;
                let (m, q) = shape.at(u * REPEATS[i] + slide);
                let p = mad(mad(p, outward, a * m), across, a * q);
                out.push([
                    p[0] * (1.0 + 0.5 * squash),
                    p[1] * (1.0 - squash),
                    p[2] * (1.0 + 0.5 * squash),
                ]);
            }
        }
    }
}

fn curve(kind: VoiceKind, variant: u32) -> Vec<Vec3> {
    let rings = RINGS[kind as usize];
    let n = POINTS[kind as usize] / rings;
    let mut v = Vec::with_capacity(n * rings);
    for r in 0..rings {
        v.extend((0..n).map(|k| carrier(kind, variant, r, k as f32 / (n - 1) as f32)));
    }
    v
}
