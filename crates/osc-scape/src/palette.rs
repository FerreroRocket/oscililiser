//! One colour per voice, from the frame's `SceneColors`.
//!
//! The built-in palettes give the scene its *family*: the scope colour anchors a harmonious hue set, and
//! the palette's own hues pull it their way. Amber stays amber, mono stays cool white. An element that a
//! custom preset sets away from its base colour drives its voice directly.

use crate::math::*;
use osc_core::scene::Rgb;
use osc_core::{ElementSlot, NUM_VOICES, SceneColors};

/// Per voice: hue away from the scope colour (turns), saturation, and the preset slot that overrides it.
const SPEC: [(f32, f32, ElementSlot); NUM_VOICES] = [
    (-0.335, 1.0, ElementSlot::Lissajous),  // bass: hot orange-red
    (-0.225, 1.0, ElementSlot::Zigzag),     // kick: amber
    (0.150, 0.92, ElementSlot::SplitLaser), // snare: cyan-white
    (-0.140, 0.92, ElementSlot::Spotlight), // hats: yellow-lime
    (0.530, 0.97, ElementSlot::SpotBeam),   // vocal: magenta
    (0.020, 0.97, ElementSlot::Lasers),     // lead: the scope's own green
    (0.290, 0.96, ElementSlot::Sweeps),     // pad: blue-violet
];

/// The scene's colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    pub voice: [Rgb; NUM_VOICES],
    /// Lightning cores.
    pub spark: Rgb,
    /// The unlit ground.
    pub ground: Rgb,
}

fn clean(c: Rgb) -> Rgb {
    c.map(|x| {
        if x.is_finite() {
            x.clamp(0.0, 4.0)
        } else {
            0.0
        }
    })
}

/// Hue (turns), saturation.
fn hue_sat(c: Rgb) -> (f32, f32) {
    let hi = c[0].max(c[1]).max(c[2]);
    let lo = c[0].min(c[1]).min(c[2]);
    let d = hi - lo;
    if hi <= 1e-5 || d <= 1e-5 {
        return (0.0, 0.0);
    }
    let h = if hi == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if hi == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    (h / 6.0, d / hi)
}

/// Linear RGB of a hue and saturation, at an even perceived weight (blue is lifted, green held back).
fn paint(h: f32, s: f32) -> Rgb {
    let f = |n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    let c = [f(5.0), f(3.0), f(1.0)];
    let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    mul(c, (0.4 / luma.max(0.05)).powf(0.3).clamp(0.8, 1.45))
}

/// Shortest way from hue `a` to `b`, −0.5..0.5 turns.
fn turn(a: f32, b: f32) -> f32 {
    (b - a + 0.5).rem_euclid(1.0) - 0.5
}

impl Colors {
    pub fn new(sc: &SceneColors) -> Colors {
        let get = |s: ElementSlot| clean(sc.get(s));
        let scope = get(ElementSlot::Scope);
        let accent = get(ElementSlot::Accent);
        let tint = get(ElementSlot::FlashTint);
        let (h0, s0) = hue_sat(scope);
        let family = [scope, accent, tint].map(hue_sat);
        // How warm-only the palette is (amber): every one of its hues sits between red and yellow.
        let warm = family
            .iter()
            .map(|&(h, s)| {
                1.0 - smooth(0.16, 0.20, turn(0.06, h).abs() + 0.06) * smooth(0.05, 0.2, s)
            })
            .fold(1.0f32, f32::min);
        let chroma = smooth(0.12, 0.40, s0);
        let spread = chroma * (1.0 - warm);
        let voice = std::array::from_fn(|i| {
            let (off, sat, slot) = SPEC[i];
            // Full spread around the scope hue, pulled a little towards the palette's nearest hue.
            let mut h = h0 + off;
            if let Some((d, s)) = family
                .iter()
                .map(|&(fh, fs)| (turn(h, fh), fs))
                .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
            {
                h += 0.3 * d * s;
            }
            let wide = paint(h, sat);
            // Amber: red-orange to gold. Mono: white to ice blue.
            let warm_c = paint(h0 + turn(h0, 0.075) * 0.5 + off * 0.10, sat);
            let cool = paint(0.58 + off * 0.12, 0.16 + 0.55 * off.abs());
            let c = mix3(mix3(cool, warm_c, chroma), wide, spread);
            // A preset colour on this voice's element wins.
            let own = get(slot);
            let base = if matches!(slot, ElementSlot::Lissajous | ElementSlot::Zigzag) {
                scope
            } else {
                accent
            };
            let away = (0..3).map(|k| (own[k] - base[k]).abs()).fold(0.0, f32::max);
            let w = smooth(0.03, 0.2, away);
            if w >= 1.0 { own } else { mix3(c, own, w) }
        });
        Colors {
            voice,
            spark: mix3([0.75, 0.88, 1.0], tint, 0.35),
            ground: mix3(mix3(scope, voice[6], 0.45), [0.1, 0.3, 0.5], 0.2 * spread),
        }
    }
}
