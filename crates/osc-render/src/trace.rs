//! CPU side of the beam: turns `SceneParams` + `Waveform` into beam segments (pure, testable).
//!
//! A real scope beam deposits the same charge per unit *time*, so a trace is cut into segments that
//! each represent one equal time slice and carry equal energy. The shader spreads a segment's energy
//! over its length (`k / max(seg_len, ε)`), which makes fast swings faint and slow parts blaze.

use bytemuck::{Pod, Zeroable};
use osc_core::{SceneParams, WAVEFORM_LEN, Waveform};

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
/// Brightness of a beam moving at the reference speed, before `Beam::k` and element intensity.
/// (`render.beam_k` in config is the tunable; this just fixes its unit.)
const REFERENCE_LIGHT: f32 = 1.0;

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
    let color = scene.colors.beam;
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
        let points: Vec<[f32; 2]> = (0..=n)
            .map(|j| {
                let f = j as f32 / n as f32;
                let y = lerp_at(&mono, start + f * window);
                place.place(j, x0 + f * span, half_h - y * s.gain * half_h)
            })
            .collect();
        // Equal energy per time slice, calibrated so the beam at the horizontal sweep speed
        // shows REFERENCE_LIGHT · k · intensity.
        let energy = REFERENCE_LIGHT * k * s.intensity * span / n as f32;
        push_polyline(out, &points, color, energy, s.thickness.max(1.0));
        scope.extend_from_slice(&points);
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

    #[test]
    fn zero_intensity_draws_nothing() {
        let mut sc = scene();
        sc.scope.intensity = 0.0;
        let mut segs = vec![Segment::zeroed()];
        build(&sc, &sine_wave(50.0, 0.5), VIEW, &mut segs);
        assert!(segs.is_empty());
    }
}
