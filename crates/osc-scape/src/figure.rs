//! What an orb looks like: a messy splat of trace, as on an XY scope fed with the voice. It is a Lissajous
//! figure drawn several times over while its phase drifts, so the passes never line up, with the voice's
//! real wave on both axes. Every beat or hit throws a new one: another ratio, stretch, size and tangle.

use crate::math::*;
use osc_core::rig::Vec3;
use osc_core::{NUM_VOICES, VOICE_WAVE_LEN, VoiceFrame, VoiceKind};

/// Points of the wave wrapped along a figure.
pub const SHAPE: usize = 256;
/// Curve points per voice.
pub const POINTS: [usize; NUM_VOICES] = [640, 340, 420, 216, 460, 460, 560];
/// How many times the wave repeats along the trace.
const REPEATS: [f32; NUM_VOICES] = [5.0, 7.0, 5.0, 3.0, 6.0, 7.0, 7.0];
/// How far a full-scale wave moves the trace, × radius.
const DEPTH: [f32; NUM_VOICES] = [0.16, 0.12, 0.26, 0.24, 0.15, 0.16, 0.10];
/// Passes over the figure.
const PASSES: [f32; NUM_VOICES] = [3.3, 3.6, 1.6, 1.15, 2.4, 1.6, 2.6];
/// Frequency ratios (x : y) each voice picks from: low and fat for the bass, fine and spiky for the hats.
const RATIOS: [[(f32, f32); 5]; NUM_VOICES] = [
    [(1.0, 2.0), (2.0, 1.0), (2.0, 3.0), (1.0, 3.0), (3.0, 2.0)],
    [(1.0, 1.0), (1.0, 2.0), (2.0, 1.0), (3.0, 2.0), (1.0, 3.0)],
    [(5.0, 4.0), (5.0, 3.0), (4.0, 3.0), (6.0, 5.0), (3.0, 5.0)],
    [(4.0, 5.0), (7.0, 3.0), (5.0, 2.0), (3.0, 7.0), (5.0, 6.0)],
    [(2.0, 3.0), (3.0, 4.0), (3.0, 2.0), (4.0, 3.0), (1.0, 2.0)],
    [(3.0, 5.0), (4.0, 5.0), (5.0, 3.0), (3.0, 4.0), (5.0, 2.0)],
    [(1.0, 2.0), (2.0, 3.0), (1.0, 3.0), (3.0, 2.0), (3.0, 1.0)],
];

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

/// One throw of a voice's figure.
#[derive(Debug, Clone, Copy)]
struct Splat {
    freq: (f32, f32),
    /// Starting phases: x, y, the two overtones, depth, the envelope.
    phase: [f32; 6],
    /// Overtone share: 0 is a clean Lissajous figure.
    mess: f32,
    /// How far the phase drifts from the first pass to the last. Radians.
    drift: f32,
    stretch: (f32, f32),
    /// Lobes of the size along the trace, and how deep they cut.
    lobes: (f32, f32),
    /// Spikes a hit throws out along the trace.
    spikes: f32,
}

impl Splat {
    /// `calm` 0..1: 1 is cleaner, rounder and closer to full size.
    fn new(kind: VoiceKind, seed: u32, calm: f32) -> Splat {
        let i = kind as usize;
        let r = |n: u32| h01(seed, n);
        let wild = 1.0 - 0.7 * calm;
        let size = 1.0 - 0.34 * wild * r(1);
        let lean = 0.36 * wild * h11(seed, 2);
        Splat {
            freq: RATIOS[i][(r(3) * 4.999) as usize],
            phase: [r(4), r(5), r(6), r(7), r(8), r(9)].map(|x| x * TAU),
            mess: (0.12 + 0.34 * r(10)) * wild,
            drift: 0.5 + (0.5 + 1.6 * r(11)) * wild,
            stretch: (size * (1.0 + lean), size * (1.0 - lean)),
            lobes: (0.7 + 2.0 * r(12), (0.25 + 0.4 * r(13)) * wild),
            spikes: 3.0 + (r(14) * 6.0).floor(),
        }
    }

    /// The trace at `u` (0..1 along it), `live` radians into its slow roll. Within about 1.36.
    fn at(&self, passes: f32, u: f32, live: f32) -> Vec3 {
        let t = u * TAU * passes;
        let (a, b) = self.freq;
        let [px, py, qx, qy, pz, pe] = self.phase;
        let slip = (u - 0.5) * self.drift;
        let x =
            (a * t + px + slip + live).sin() + self.mess * ((a + b) * t + qx - 2.0 * live).sin();
        let y = (b * t + py - 0.6 * slip).sin() + self.mess * ((b + 2.0) * t + qy + live).sin();
        let env = 1.0 - self.lobes.1 * (0.5 + 0.5 * (self.lobes.0 * u * TAU + pe).sin());
        let k = env / (1.0 + self.mess);
        [
            x * k * self.stretch.0,
            y * k * self.stretch.1,
            0.30 * k * (t * 0.5 + pz + live).sin(),
        ]
    }
}

/// The figure on show, and the one it is snapping from.
#[derive(Debug, Clone)]
pub struct Figure {
    kind: VoiceKind,
    from: Splat,
    to: Splat,
    /// 0..1 through the change, and its speed. Per second.
    morph: f32,
    speed: f32,
}

impl Figure {
    pub fn new(kind: VoiceKind) -> Figure {
        let s = Splat::new(kind, 77 + kind as u32, 0.5);
        Figure {
            kind,
            from: s,
            to: s,
            morph: 1.0,
            speed: 1.0,
        }
    }

    /// Change to the splat of `seed` (the same seed is the same splat) within `time` seconds.
    pub fn throw(&mut self, seed: u32, calm: f32, time: f32) {
        // Mid-change, go on from whichever is nearer.
        if self.morph > 0.5 {
            self.from = self.to;
        }
        self.to = Splat::new(self.kind, seed, calm);
        self.morph = 0.0;
        self.speed = 1.0 / time.max(0.02);
    }

    pub fn update(&mut self, dt: f32) {
        self.morph = (self.morph + dt * self.speed).min(1.0);
    }

    /// The figure with the wave on it, `amp` 0..~1.5, its phase rolled by `slide` turns, `kick` 0..1
    /// throwing spikes out. About unit size.
    pub fn points(&self, shape: &Shape, amp: f32, slide: f32, kick: f32, out: &mut Vec<Vec3>) {
        out.clear();
        let i = self.kind as usize;
        let n = POINTS[i];
        let a = DEPTH[i] * amp;
        // Fast off the mark, easing in.
        let w = 1.0 - (1.0 - self.morph) * (1.0 - self.morph);
        let live = slide * TAU;
        for k in 0..n {
            let u = k as f32 / (n - 1) as f32;
            let mut p = self.to.at(PASSES[i], u, live);
            if w < 1.0 {
                p = mix3(self.from.at(PASSES[i], u, live), p, w);
            }
            let spike = (self.to.spikes * u * TAU + self.to.phase[5])
                .sin()
                .max(0.0)
                .powi(24);
            let (m, q) = shape.at(u * REPEATS[i] + slide);
            let out_by = 1.0 + 0.55 * kick * spike;
            let q3 = [p[0] * out_by + a * m, p[1] * out_by + a * q, p[2]];
            // A soft limit, so nothing leaves the orb's own room.
            let l = len(q3);
            out.push(mul(q3, if l > 1.0 { (2.0 - 1.0 / l) / l } else { 1.0 }));
        }
    }
}
