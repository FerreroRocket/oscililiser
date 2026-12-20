//! CPU side of the beam: turns `SceneParams` + `Waveform` into beam segments (pure, testable).
//!
//! A real scope beam deposits the same charge per unit *time*, so a trace is cut into segments that
//! each represent one equal time slice and carry equal energy. The shader spreads a segment's energy
//! over its length (`k / max(seg_len, ε)`), which makes fast swings faint and slow parts blaze.

use bytemuck::{Pod, Zeroable};
use osc_core::color::GradientMode;
use osc_core::{ElementSlot, SceneColors, SceneParams, WAVEFORM_LEN, Waveform};

/// One beam segment as uploaded to the GPU (instance data). Positions in target pixels, y down.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Segment {
    /// Start point. px.
    pub a: [f32; 2],
    /// End point. px.
    pub b: [f32; 2],
    /// Linear colour already multiplied by the segment's energy.
    pub color: [f32; 3],
    /// Beam width multiplier (≥ 1). Negative marks a light **pool** (see [`Segment::pool`]).
    pub width: f32,
}

impl Segment {
    /// A soft round pool of light (spotlights) drawn by the beam shader's pool mode: `a` is the centre,
    /// `b = [radius px, vertical squash]`, and `color` is the peak light (not divided by a length).
    pub fn pool(centre: [f32; 2], radius: f32, squash: f32, color: [f32; 3]) -> Segment {
        Segment {
            a: centre,
            b: [radius.max(0.5), squash],
            color,
            width: -1.0,
        }
    }

    /// True for a [`Segment::pool`].
    pub fn is_pool(&self) -> bool {
        self.width < 0.0
    }
}

/// Peak intensity of a segment as the shader computes it: `energy / max(len, ε)`. Mirrors `swept()` in beam.wgsl.
pub fn segment_intensity(energy: f32, len: f32, min_seg: f32) -> f32 {
    energy / len.max(min_seg)
}

/// The fraction of the target width the scope's time base sweeps across.
const SCOPE_SPAN: f32 = 0.9;
/// Number of samples drawn by the free-running scope when there's no trigger frequency.
const FREE_RUN_SAMPLES: usize = WAVEFORM_LEN / 2;
/// Samples drawn for the XY figure (≈21 ms at 48 kHz).
const XY_SAMPLES: usize = 1024;
/// Dense-trace handling ("living blob"), see [`trace_busyness`]. Sparse traces are drawn exactly as before.
const BUSY_LO: f32 = 10.0;
const BUSY_HI: f32 = 40.0;
const BUSY_BINS: usize = 24;
const FLAT_LO: f32 = 0.6;
const FLAT_HI: f32 = 0.76;
/// Busy: the raw trace dims by this share and a smoothed copy (moving average of ≈ n / BUSY_SMOOTH_DIV
/// samples) is drawn on top with BUSY_SMOOTH_GAIN of the raw energy, so individual lines stay readable.
const BUSY_DIM: f32 = 0.45;
const BUSY_SMOOTH_DIV: f32 = 90.0;
const BUSY_SMOOTH_GAIN: f32 = 0.7;
/// Busy: the band height wobbles along x (two slow sines moving with the bar) by up to this share.
const BUSY_WOBBLE: f32 = 0.22;
/// Transient overshoot: up to OVERSHOOT_BUMPS Gaussian bumps (width OVERSHOOT_WIDTH of the span) that
/// lift the trace by up to OVERSHOOT_GAIN × on hits; re-placed OVERSHOOT_RATE times per second.
const OVERSHOOT_BUMPS: u32 = 3;
const OVERSHOOT_WIDTH: f32 = 0.035;
const OVERSHOOT_GAIN: f32 = 0.9;
const OVERSHOOT_RATE: f64 = 6.0;
/// Escaped fragments: up to FRAG_MAX short thin pieces of the trace (FRAG_LEN of the window) drawn
/// FRAG_SCALE_MIN..MAX × taller, with FRAG_GAIN of the raw energy.
const FRAG_MAX: f32 = 4.0;
const FRAG_LEN: f32 = 0.05;
const FRAG_SCALE_MIN: f32 = 1.5;
const FRAG_SCALE_MAX: f32 = 2.3;
const FRAG_GAIN: f32 = 0.6;
/// Soft knee of the trace's vertical deflection: linear up to KNEE, then approaches LIMIT (× half height).
const KNEE: f32 = 0.75;
const LIMIT: f32 = 0.98;
/// Brightness of a beam moving at the reference speed, before `Beam::k` and element intensity.
/// (`render.beam_k` in config is the tunable; this just fixes its unit.)
const REFERENCE_LIGHT: f32 = 1.0;

/// Phase 13: colours the scope trace per segment from [`SceneColors`]: the gradient (by screen position,
/// distance from the centre, or amplitude) and the sound-rule tint over it, interpolated in linear RGB.
/// Solid and untinted traces skip it and use one colour, exactly as before Phase 13.
#[derive(Clone, Copy, Debug)]
pub struct ScopePaint<'a> {
    colors: &'a SceneColors,
    width: f32,
    height: f32,
    /// Amplitude mode: the trace's centre line (px) and its band (largest distance from it, px).
    centre_y: f32,
    band: f32,
    /// Corner distance from the screen centre, px.
    corner: f32,
}

impl<'a> ScopePaint<'a> {
    /// A painter for a trace drawn around the screen's horizontal centre line; `points` is the trace
    /// (its largest excursion sets the amplitude band, at least a quarter of the screen half-height).
    pub fn new(scene: &'a SceneParams, width: f32, height: f32, points: &[[f32; 2]]) -> Self {
        let centre_y = height * 0.5;
        let reach = points
            .iter()
            .map(|p| (p[1] - centre_y).abs())
            .filter(|d| d.is_finite())
            .fold(0.0f32, f32::max);
        ScopePaint {
            colors: &scene.scene_colors,
            width: width.max(1.0),
            height: height.max(1.0),
            centre_y,
            band: reach.max(0.25 * LIMIT * centre_y).max(1.0),
            corner: (0.25 * (width * width + height * height)).sqrt().max(1.0),
        }
    }

    /// One colour for the whole trace (no gradient, no tint): the scope slot colour.
    pub fn solid(&self) -> Option<[f32; 3]> {
        self.colors
            .scope_is_solid()
            .then(|| self.colors.get(ElementSlot::Scope))
    }

    /// Gradient position 0..1 of a point.
    pub fn position(&self, p: [f32; 2]) -> f32 {
        let t = match self.colors.scope_mode {
            GradientMode::Solid => 0.0,
            GradientMode::Horizontal => p[0] / self.width,
            GradientMode::Vertical => 1.0 - p[1] / self.height,
            GradientMode::Radial => {
                let (dx, dy) = (p[0] - 0.5 * self.width, p[1] - 0.5 * self.height);
                (dx * dx + dy * dy).sqrt() / self.corner
            }
            GradientMode::Amplitude => (p[1] - self.centre_y).abs() / self.band,
        };
        if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// The colour of the segment `a`–`b` (at its midpoint).
    pub fn at(&self, a: [f32; 2], b: [f32; 2]) -> [f32; 3] {
        let m = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
        self.colors.scope_at(self.position(m))
    }

    /// Push a scope polyline: one colour when solid, else a colour per segment. `map` post-processes
    /// each colour (e.g. the harsh split's pull towards the accent).
    pub fn polyline(
        &self,
        out: &mut Vec<Segment>,
        points: &[[f32; 2]],
        energy: f32,
        width: f32,
        map: impl Fn([f32; 3]) -> [f32; 3],
    ) {
        if let Some(c) = self.solid() {
            push_polyline(out, points, map(c), energy, width);
            return;
        }
        out.extend(points.windows(2).map(|w| {
            let c = map(self.at(w[0], w[1]));
            Segment {
                a: w[0],
                b: w[1],
                color: [c[0] * energy, c[1] * energy, c[2] * energy],
                width,
            }
        }));
    }
}

/// Viewport geometry for one frame.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Target width. px.
    pub width: f32,
    /// Target height. px.
    pub height: f32,
}

/// Small deterministic hash → −1..1 (beam jitter, shake).
fn hash(x: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// Index (fractional) of the latest rising zero crossing of the low-passed mono signal that still
/// leaves `window` samples after it. `None` if there is none (free-run instead).
pub fn find_trigger(mono: &[f32], window: f32, cutoff_hz: f32, sample_rate: f32) -> Option<f32> {
    if mono.len() < 4 {
        return None;
    }
    // Centred moving average (zero phase, no settling time) so the trigger follows the
    // fundamental, not hats and hiss. First null at `2 · cutoff_hz`.
    let n = mono.len();
    let half = ((sample_rate / (4.0 * cutoff_hz.max(1.0))) as usize).clamp(0, n / 4);
    let mut prefix = Vec::with_capacity(n + 1);
    prefix.push(0.0f64);
    for &x in mono {
        prefix.push(prefix.last().unwrap() + f64::from(x));
    }
    let lp: Vec<f32> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(n));
            ((prefix[b] - prefix[a]) / (b - a) as f64) as f32
        })
        .collect();
    let last_start = n as f32 - 1.0 - window;
    if last_start < 1.0 {
        return None;
    }
    let mut i = last_start.floor() as usize;
    while i >= 1 {
        let (p, c) = (lp[i - 1], lp[i]);
        if p < 0.0 && c >= 0.0 {
            return Some((i - 1) as f32 + p / (p - c));
        }
        i -= 1;
    }
    None
}

/// Deterministic hash → 0..1.
fn hash01(x: u32) -> f32 {
    0.5 * (hash(x) + 1.0)
}

/// Soft knee: identity up to KNEE, then a tanh shoulder towards LIMIT (keeps overshoots on screen).
fn soft_knee(u: f32) -> f32 {
    let a = u.abs();
    if a <= KNEE {
        u
    } else {
        let room = LIMIT - KNEE;
        u.signum() * (KNEE + room * ((a - KNEE) / room).tanh())
    }
}

/// How dense ("blob-like") a scope window is, 0..1. Two cues, both needed: the trace swings up and down
/// many times (path length / (2·peak) between BUSY_LO and BUSY_HI), and its peaks sit at one level all
/// along x (mean of BUSY_BINS per-bin maxima / peak between FLAT_LO and FLAT_HI) — a loud, limited,
/// dense mix whose persistence fills a flat-topped band. Sparse or dynamic traces score 0.
pub fn trace_busyness(ys: &[f32]) -> f32 {
    let peak = ys.iter().fold(0.0f32, |m, y| m.max(y.abs()));
    if peak < 1e-4 || ys.len() < 2 * BUSY_BINS {
        return 0.0;
    }
    let path: f32 = ys.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
    let per = ys.len() / BUSY_BINS;
    let flat = ys
        .chunks(per)
        .take(BUSY_BINS)
        .map(|c| c.iter().fold(0.0f32, |m, y| m.max(y.abs())))
        .sum::<f32>()
        / (BUSY_BINS as f32 * peak);
    let step = |lo: f32, hi: f32, x: f32| {
        let x = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let b = step(BUSY_LO, BUSY_HI, path / (2.0 * peak)) * step(FLAT_LO, FLAT_HI, flat);
    if b.is_finite() { b } else { 0.0 }
}

/// Linear interpolation into `x` at fractional index `t`.
fn lerp_at(x: &[f32], t: f32) -> f32 {
    let i = (t.floor() as usize).min(x.len() - 1);
    let j = (i + 1).min(x.len() - 1);
    let f = t - i as f32;
    x[i] + (x[j] - x[i]) * f
}

/// Everything that moves the whole picture: bass-body scale pulse and shake, plus beam jitter.
struct Placement {
    cx: f32,
    cy: f32,
    scale: f32,
    shake: [f32; 2],
    jitter_px: f32,
    seed: u32,
}

impl Placement {
    fn new(scene: &SceneParams, view: View) -> Placement {
        let frame_seed = (scene.time * 1000.0) as u32;
        let shake_px = scene.bass_body.shake * view.height;
        Placement {
            cx: view.width * 0.5,
            cy: view.height * 0.5,
            scale: 1.0 + scene.bass_body.scale_pulse,
            shake: [
                hash(frame_seed) * shake_px,
                hash(frame_seed ^ 0xABCD) * shake_px,
            ],
            jitter_px: scene.beam.jitter * view.height * 0.004,
            seed: frame_seed,
        }
    }

    fn place(&self, i: usize, x: f32, y: f32) -> [f32; 2] {
        let j = if self.jitter_px > 0.0 {
            let s = self.seed.wrapping_add(i as u32 * 2);
            [hash(s) * self.jitter_px, hash(s + 1) * self.jitter_px]
        } else {
            [0.0, 0.0]
        };
        [
            self.cx + (x - self.cx) * self.scale + self.shake[0] + j[0],
            self.cy + (y - self.cy) * self.scale + self.shake[1] + j[1],
        ]
    }
}

fn push_polyline(
    out: &mut Vec<Segment>,
    points: &[[f32; 2]],
    color: [f32; 3],
    energy: f32,
    width: f32,
) {
    let c = [color[0] * energy, color[1] * energy, color[2] * energy];
    out.extend(points.windows(2).map(|w| Segment {
        a: w[0],
        b: w[1],
        color: c,
        width,
    }));
}

/// The dense-trace envelope along x: a slow per-bar wobble of the band height plus transient bumps.
struct Shape {
    busy: f32,
    excite: f32,
    bar: f32,
    /// Changes OVERSHOOT_RATE times per second: where the bumps and fragments sit.
    epoch: u32,
}

impl Shape {
    fn new(scene: &SceneParams, busy: f32, excite: f32) -> Shape {
        let bar = scene.beat.bar_phase;
        let t = if scene.time.is_finite() {
            scene.time.max(0.0)
        } else {
            0.0
        };
        Shape {
            busy,
            excite,
            bar: if bar.is_finite() { bar } else { 0.0 },
            epoch: (t * OVERSHOOT_RATE) as u32,
        }
    }

    /// Gain factor at x fraction `f` (1 when not busy).
    fn envelope(&self, f: f32) -> f32 {
        if self.busy <= 0.0 {
            return 1.0;
        }
        use std::f32::consts::TAU;
        let wobble = 0.6 * (TAU * (1.3 * f + self.bar)).sin()
            + 0.4 * (TAU * (3.1 * f - 2.0 * self.bar + 0.3)).sin();
        let mut bumps = 0.0;
        if self.excite > 0.0 {
            for b in 0..OVERSHOOT_BUMPS {
                let h = self.epoch.wrapping_mul(OVERSHOOT_BUMPS).wrapping_add(b);
                let c = 0.08 + 0.84 * hash01(h ^ 0xB0B0);
                let d = (f - c) / OVERSHOOT_WIDTH;
                bumps += (0.5 + 0.5 * hash01(h ^ 0x1234)) * (-0.5 * d * d).exp();
            }
        }
        1.0 + self.busy * (BUSY_WOBBLE * wobble + OVERSHOOT_GAIN * self.excite * bumps)
    }
}

/// Build every beam segment for one frame. Clears `out` first.
pub fn build(scene: &SceneParams, wave: &Waveform, view: View, out: &mut Vec<Segment>) {
    let mut scope = Vec::new();
    build_with_scope(scene, wave, view, out, &mut scope);
}

/// [`build`], also returning the scope polyline (px) in `scope` (empty when the scope is off), for the
/// elements that ride it. `master` is not applied here: the CRT pass applies it once, via exposure.
pub fn build_with_scope(
    scene: &SceneParams,
    wave: &Waveform,
    view: View,
    out: &mut Vec<Segment>,
    scope: &mut Vec<[f32; 2]>,
) {
    out.clear();
    scope.clear();
    let place = Placement::new(scene, view);
    let k = scene.beam.k;
    let mono: Vec<f32> = wave
        .left
        .iter()
        .zip(&wave.right)
        .map(|(l, r)| 0.5 * (l + r))
        .collect();
    let sr = wave.sample_rate.max(1.0);

    // ---- scope trace: Y-t, triggered on the sub so it stands still on steady bass.
    let s = &scene.scope;
    if s.intensity > 0.0 {
        let window = if s.trigger_hz > 0.0 {
            // Whole periods only, and leave at least one period before the window to search for
            // the trigger in; otherwise the trace can't lock and wanders.
            let period = sr / s.trigger_hz;
            let fit = ((WAVEFORM_LEN - 2) as f32 / period - 1.0).floor().max(1.0);
            (s.periods.max(1.0).min(fit) * period).clamp(64.0, (WAVEFORM_LEN - 2) as f32)
        } else {
            FREE_RUN_SAMPLES as f32
        };
        let cutoff = if s.trigger_hz > 0.0 {
            s.trigger_hz * 1.5
        } else {
            150.0
        };
        // Auto-trigger like a real scope: lock to a rising zero crossing when there is one.
        let start =
            find_trigger(&mono, window, cutoff, sr).unwrap_or(WAVEFORM_LEN as f32 - 1.0 - window);
        let n = window.round().max(2.0) as usize;
        let span = view.width * SCOPE_SPAN;
        let x0 = (view.width - span) * 0.5;
        let half_h = view.height * 0.5;
        let ys: Vec<f32> = (0..=n)
            .map(|j| lerp_at(&mono, start + j as f32 / n as f32 * window))
            .collect();
        let busy = trace_busyness(&ys);
        // Hits: onsets / snares (beam jitter), kicks (chroma kick) and harshness excite the overshoots.
        let fin = |x: f32| if x.is_finite() { x.max(0.0) } else { 0.0 };
        let excite = (1.5 * fin(scene.beam.jitter)
            + 0.25 * fin(scene.bass_body.chroma_kick)
            + 0.3 * fin(scene.harsh.amount))
        .min(1.0);
        let shape = Shape::new(scene, busy, excite);
        let gain = s.gain;
        let y_px = |j: usize, f: f32, y: f32, extra: f32| {
            let u = soft_knee(y * gain * shape.envelope(f) * extra);
            place.place(j, x0 + f * span, half_h - u * half_h)
        };
        let points: Vec<[f32; 2]> = ys
            .iter()
            .enumerate()
            .map(|(j, &y)| y_px(j, j as f32 / n as f32, y, 1.0))
            .collect();
        // Equal energy per time slice, calibrated so the beam at the horizontal sweep speed
        // shows REFERENCE_LIGHT · k · intensity.
        let energy = REFERENCE_LIGHT * k * s.intensity * span / n as f32;
        let thick = s.thickness.max(1.0);
        let paint = ScopePaint::new(scene, view.width, view.height, &points);
        let same = |c: [f32; 3]| c;
        paint.polyline(out, &points, energy * (1.0 - BUSY_DIM * busy), thick, same);
        scope.extend_from_slice(&points);
        if busy > 0.01 {
            // a smoothed copy on top: the shape of the music, readable inside the dense band
            let w = ((n as f32 / BUSY_SMOOTH_DIV).round() as usize).max(1);
            let mut prefix = Vec::with_capacity(ys.len() + 1);
            prefix.push(0.0f32);
            for &y in &ys {
                prefix.push(prefix.last().unwrap() + y);
            }
            let smooth: Vec<[f32; 2]> = (0..ys.len())
                .map(|j| {
                    let (a, b) = (j.saturating_sub(w), (j + w + 1).min(ys.len()));
                    let y = (prefix[b] - prefix[a]) / (b - a) as f32;
                    y_px(j, j as f32 / n as f32, y * 1.6, 1.0)
                })
                .collect();
            paint.polyline(out, &smooth, energy * BUSY_SMOOTH_GAIN * busy, thick, same);
            // escaped fragments: short thin pieces of the trace that leave the band
            let frags = (FRAG_MAX * busy * (0.35 + 0.65 * excite)).round() as u32;
            let len = ((FRAG_LEN * n as f32) as usize).max(2);
            for i in 0..frags {
                let h = shape.epoch.wrapping_mul(31).wrapping_add(i * 7 + 0xF4A6);
                let j0 = ((0.05 + 0.85 * hash01(h)) * (n - len) as f32) as usize;
                let sc = FRAG_SCALE_MIN + (FRAG_SCALE_MAX - FRAG_SCALE_MIN) * hash01(h ^ 0x55);
                let pts: Vec<[f32; 2]> = (j0..=(j0 + len).min(n))
                    .map(|j| y_px(j + 0x10000, j as f32 / n as f32, ys[j], sc))
                    .collect();
                paint.polyline(out, &pts, energy * FRAG_GAIN * busy, 1.0, same);
            }
        }
    }

    // ---- Lissajous / XY: left vs right, rotated.
    let l = &scene.lissajous;
    if l.intensity > 0.0 {
        let n = XY_SAMPLES;
        let first = WAVEFORM_LEN - n;
        let (sin, cos) = l.rotation.sin_cos();
        let half_h = view.height * 0.5;
        let points: Vec<[f32; 2]> = (first..WAVEFORM_LEN)
            .map(|i| {
                let (x, y) = (wave.left[i], wave.right[i]);
                let (xr, yr) = (x * cos - y * sin, x * sin + y * cos);
                place.place(
                    i + 7919,
                    place.cx + xr * l.scale * half_h,
                    place.cy - yr * l.scale * half_h,
                )
            })
            .collect();
        // Reference: one screen-height of travel per window.
        let energy = REFERENCE_LIGHT * k * l.intensity * view.height / n as f32;
        let color = scene.scene_colors.get(ElementSlot::Lissajous);
        push_polyline(out, &points, color, energy, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::scene::{Beam, Lissajous, Scope};

    fn sine_wave(hz: f32, amp: f32) -> Waveform {
        let mut w = Waveform::default();
        for i in 0..WAVEFORM_LEN {
            let x = amp * (std::f32::consts::TAU * hz * i as f32 / w.sample_rate).sin();
            w.left[i] = x;
            w.right[i] = x;
        }
        w
    }

    fn scene() -> SceneParams {
        SceneParams {
            master: 1.0,
            beam: Beam {
                k: 1.0,
                width_px: 1.5,
                min_seg_len: 0.001,
                jitter: 0.0,
            },
            scope: Scope {
                intensity: 1.0,
                gain: 0.8,
                thickness: 1.0,
                trigger_hz: 50.0,
                periods: 2.0,
            },
            ..Default::default()
        }
    }

    const VIEW: View = View {
        width: 1920.0,
        height: 1080.0,
    };

    #[test]
    fn faster_segments_are_dimmer() {
        assert_eq!(segment_intensity(1.0, 2.0, 0.5), 0.5);
        assert_eq!(segment_intensity(1.0, 8.0, 0.5), 0.125);
        // Below ε the intensity is capped instead of blowing up.
        assert_eq!(segment_intensity(1.0, 0.01, 0.5), 2.0);
    }

    #[test]
    fn scope_segments_carry_equal_energy() {
        let mut segs = Vec::new();
        build(&scene(), &sine_wave(50.0, 0.5), VIEW, &mut segs);
        assert!(segs.len() > 100);
        let e0 = segs[0].color;
        assert!(segs.iter().all(|s| s.color == e0));
        // Steep parts of the sine are longer segments, so dimmer than the peaks.
        let lens: Vec<f32> = segs
            .iter()
            .map(|s| ((s.b[0] - s.a[0]).powi(2) + (s.b[1] - s.a[1]).powi(2)).sqrt())
            .collect();
        let max = lens.iter().cloned().fold(0.0, f32::max);
        let min = lens.iter().cloned().fold(f32::MAX, f32::min);
        // Steepest part: 1.4 px/sample vertical on top of the 1.8 px/sample sweep → ~1.27× longer.
        assert!(max > 1.2 * min, "max {max} min {min}");
        let dim = segment_intensity(1.0, max, 0.5);
        let bright = segment_intensity(1.0, min, 0.5);
        assert!(bright > dim);
    }

    #[test]
    fn triggered_scope_shows_whole_periods_and_stands_still() {
        // Two different phases of the same sine must give the same picture.
        let mut a = Vec::new();
        let mut b = Vec::new();
        let w1 = sine_wave(50.0, 0.5);
        let mut w2 = sine_wave(50.0, 0.5);
        w2.left.rotate_left(137);
        w2.right.rotate_left(137);
        build(&scene(), &w1, VIEW, &mut a);
        build(&scene(), &w2, VIEW, &mut b);
        assert_eq!(a.len(), b.len());
        // Starts at a rising zero crossing: first point on the centre line, heading up (y down).
        assert!((a[0].a[1] - 540.0).abs() < 2.0, "{:?}", a[0]);
        assert!(a[3].b[1] < a[0].a[1]);
        for (x, y) in a.iter().zip(&b).step_by(50) {
            assert!((x.a[1] - y.a[1]).abs() < 2.0);
        }
        // 2 periods were asked for, but only 1 period of 50 Hz (960 samples) fits while leaving
        // a period of search room in the 2048-sample buffer.
        assert_eq!(a.len(), 960);
    }

    #[test]
    fn find_trigger_finds_rising_crossing() {
        let w = sine_wave(100.0, 1.0);
        let t = find_trigger(&w.left, 480.0, 150.0, 48_000.0).unwrap();
        // Zero-phase filter: the crossing is on a multiple of the 480-sample period.
        let phase = t % 480.0;
        assert!(!(1.0..=479.0).contains(&phase), "trigger at {t}");
        assert!(find_trigger(&[0.0; 2048], 480.0, 150.0, 48_000.0).is_none());
    }

    #[test]
    fn mono_lissajous_is_a_vertical_line_at_45_degrees() {
        let mut sc = scene();
        sc.scope.intensity = 0.0;
        sc.lissajous = Lissajous {
            intensity: 1.0,
            scale: 0.7,
            rotation: std::f32::consts::FRAC_PI_4,
        };
        let mut segs = Vec::new();
        build(&sc, &sine_wave(55.0, 0.5), VIEW, &mut segs);
        assert_eq!(segs.len(), XY_SAMPLES - 1);
        assert!(segs.iter().all(|s| (s.a[0] - 960.0).abs() < 1e-3));
    }

    /// A loud, limited, dense mix: hash noise pushed through a hard limiter at ±0.9.
    fn brickwall() -> Waveform {
        let mut w = Waveform::default();
        let mut lp = 0.0f32;
        for i in 0..WAVEFORM_LEN {
            lp += 0.5 * (3.0 * hash(i as u32 * 3 + 1) - lp);
            let x = lp.clamp(-0.9, 0.9);
            w.left[i] = x;
            w.right[i] = x;
        }
        w
    }

    #[test]
    fn sparse_traces_are_untouched_and_dense_ones_come_alive() {
        let view = View {
            width: 1280.0,
            height: 720.0,
        };
        // a clean 2-period sine: not busy, one polyline, nothing escapes
        let mut out = Vec::new();
        let sine = sine_wave(50.0, 0.5);
        build(&scene(), &sine, view, &mut out);
        let ys: Vec<f32> = sine.left.iter().take(1920).copied().collect();
        assert_eq!(trace_busyness(&ys), 0.0);
        let n_sine = out.len();
        // dense limited noise, free-running, with a hit: busy, extra lines, overshoots past the band
        let mut sc = scene();
        sc.scope.trigger_hz = 0.0;
        sc.beam.jitter = 0.6;
        sc.time = 3.3;
        let dense = brickwall();
        let ys: Vec<f32> = dense.left[..1024].to_vec();
        assert!(trace_busyness(&ys) > 0.8, "{}", trace_busyness(&ys));
        let mut a = Vec::new();
        build(&sc, &dense, view, &mut a);
        assert!(a.len() > 2 * 1024, "smoothed copy + fragments: {}", a.len());
        let band = 0.9 * sc.scope.gain * 360.0;
        let reach = a
            .iter()
            .map(|g| (g.a[1] - 360.0).abs().max((g.b[1] - 360.0).abs()))
            .fold(0.0f32, f32::max);
        assert!(
            reach > 1.3 * band,
            "something leaves the band: {reach} vs {band}"
        );
        assert!(
            reach <= LIMIT * 360.0 + 4.0,
            "but stays on screen (+ jitter): {reach}"
        );
        // the band's top edge is not straight: per-bin maxima of the main trace vary along x
        let main = &a[..1024];
        let tops: Vec<f32> = main
            .chunks(64)
            .map(|c| c.iter().map(|g| 360.0 - g.a[1]).fold(0.0f32, f32::max))
            .collect();
        let (lo, hi) = tops
            .iter()
            .fold((f32::MAX, 0.0f32), |(l, h), &t| (l.min(t), h.max(t)));
        assert!(hi - lo > 0.2 * band, "edge varies: {lo}..{hi}");
        // deterministic
        let mut b = Vec::new();
        build(&sc, &dense, view, &mut b);
        assert_eq!(a, b);
        assert!(n_sine > 0);
    }

    #[test]
    fn zero_intensity_draws_nothing() {
        let mut sc = scene();
        sc.scope.intensity = 0.0;
        let mut segs = vec![Segment::zeroed()];
        build(&sc, &sine_wave(50.0, 0.5), VIEW, &mut segs);
        assert!(segs.is_empty());
    }

    fn gradient_scene(mode: GradientMode) -> SceneParams {
        let mut sc = scene();
        let c = &mut sc.scene_colors;
        c.elements = [[0.0, 1.0, 0.0]; osc_core::ElementSlot::COUNT];
        c.scope_mode = mode;
        c.scope_stop_count = 2;
        c.scope_stops[0] = (0.0, [0.0, 0.0, 1.0]);
        c.scope_stops[1] = (1.0, [1.0, 0.0, 0.0]);
        sc
    }

    /// Red share of a segment's colour (energy divides out).
    fn redness(g: &Segment) -> f32 {
        g.color[0] / (g.color[0] + g.color[2]).max(1e-9)
    }

    #[test]
    fn scope_gradient_follows_its_mode() {
        let wave = sine_wave(50.0, 0.5);
        // horizontal: blue on the left, red on the right
        let mut segs = Vec::new();
        build(
            &gradient_scene(GradientMode::Horizontal),
            &wave,
            VIEW,
            &mut segs,
        );
        let (l, r) = (&segs[0], &segs[segs.len() - 1]);
        assert!(l.a[0] < r.a[0]);
        assert!(redness(l) < 0.1 && redness(r) > 0.9, "{l:?} {r:?}");
        assert!(
            segs.iter().all(|g| g.color[1] == 0.0),
            "the solid colour is unused"
        );
        // radial: the middle of the trace is bluer than its ends
        build(
            &gradient_scene(GradientMode::Radial),
            &wave,
            VIEW,
            &mut segs,
        );
        let mid = segs
            .iter()
            .min_by(|a, b| {
                let d = |g: &Segment| (g.a[0] - 960.0).abs() + (g.a[1] - 540.0).abs();
                d(a).total_cmp(&d(b))
            })
            .unwrap();
        assert!(redness(mid) < 0.1 && redness(&segs[0]) > 0.6);
        // amplitude: the peaks are red, the zero crossings blue
        build(
            &gradient_scene(GradientMode::Amplitude),
            &wave,
            VIEW,
            &mut segs,
        );
        let peak = segs
            .iter()
            .max_by(|a, b| (a.a[1] - 540.0).abs().total_cmp(&(b.a[1] - 540.0).abs()))
            .unwrap();
        assert!(redness(peak) > 0.95 && redness(&segs[0]) < 0.05);
        // vertical: higher is redder
        build(
            &gradient_scene(GradientMode::Vertical),
            &wave,
            VIEW,
            &mut segs,
        );
        let top = segs
            .iter()
            .min_by(|a, b| a.a[1].total_cmp(&b.a[1]))
            .unwrap();
        let bot = segs
            .iter()
            .max_by(|a, b| a.a[1].total_cmp(&b.a[1]))
            .unwrap();
        assert!(redness(top) > redness(bot));
        // the tint mixes over the gradient
        let mut sc = gradient_scene(GradientMode::Horizontal);
        sc.scene_colors.scope_tint = [0.0, 1.0, 0.0];
        sc.scene_colors.scope_tint_mix = 1.0;
        build(&sc, &wave, VIEW, &mut segs);
        assert!(
            segs.iter()
                .all(|g| g.color[0] == 0.0 && g.color[2] == 0.0 && g.color[1] > 0.0)
        );
        // solid: one colour, the scope slot's
        let mut sc = gradient_scene(GradientMode::Solid);
        sc.scene_colors.elements[0] = [0.2, 0.4, 0.6];
        build(&sc, &wave, VIEW, &mut segs);
        let c0 = segs[0].color;
        assert!(segs.iter().all(|g| g.color == c0));
        assert!((c0[1] / c0[0] - 2.0).abs() < 1e-4);
    }
}
