//! The live fallback: plausible voices made from `MusicState` alone, for when there are no separated
//! voices (an old recording, or the moment after a style switch). [`frame`] is its only entry.

use crate::math::*;
use osc_core::music::{Band, MusicState};
use osc_core::{NUM_VOICES, VOICE_WAVE_LEN, Voice, VoiceFrame};

/// Harmonic recipes (amplitude, phase in turns) per voice; drums use noise as well.
const RECIPE: [[(f32, f32); 5]; NUM_VOICES] = [
    [
        (1.0, 0.0),
        (0.42, 0.1),
        (0.28, 0.3),
        (0.0, 0.0),
        (0.10, 0.2),
    ],
    [(1.0, 0.0), (0.15, 0.25), (0.0, 0.0), (0.0, 0.0), (0.0, 0.0)],
    [(0.6, 0.0), (0.5, 0.3), (0.4, 0.7), (0.4, 0.1), (0.3, 0.5)],
    [(0.3, 0.0), (0.4, 0.4), (0.5, 0.2), (0.5, 0.8), (0.5, 0.6)],
    [(0.7, 0.0), (0.9, 0.15), (0.55, 0.4), (0.2, 0.6), (0.3, 0.1)],
    [(1.0, 0.0), (0.5, 0.5), (0.33, 0.0), (0.25, 0.5), (0.2, 0.0)],
    [
        (1.0, 0.0),
        (0.12, 0.25),
        (0.35, 0.1),
        (0.05, 0.0),
        (0.0, 0.0),
    ],
];
const NOISE: [f32; NUM_VOICES] = [0.0, 0.03, 0.55, 0.7, 0.03, 0.06, 0.0];
/// Whole periods in the window.
const PERIODS: f32 = 4.0;

/// Fill `out` with voices guessed from the bands, onsets, bass pitch, flow and harshness.
pub fn frame(s: &MusicState, out: &mut VoiceFrame) {
    let band = |b: Band| s.bands[b as usize];
    let live = if s.silent { 0.0 } else { 1.0 };
    let (sub, bass, lowmid) = (band(Band::Sub), band(Band::Bass), band(Band::LowMid));
    let (mid, highmid) = (band(Band::Mid), band(Band::HighMid));
    let (presence, air) = (band(Band::Presence), band(Band::Air));
    let flow = unit01(s.flow.slow);
    let o = s.onsets;
    // Songful when it flows and the mids move; the lead takes over when it is harsh and bright.
    let harsh = unit01(s.harshness.slow);
    let sing = unit01(mid.fast * 0.8 + 0.6 * mid.delta.max(0.0) - 0.15 * harsh);
    let riff = unit01(highmid.fast * 0.85 + 0.5 * highmid.delta.max(0.0) - 0.15);
    let wash = unit01(0.5 * mid.slow + 0.4 * lowmid.slow + 0.5 * flow - 0.25);
    let level = [
        unit01(0.6 * sub.fast + 0.5 * bass.fast - 0.5 * o.kick),
        unit01(o.kick * 1.1),
        unit01(o.snare * 1.1),
        unit01(o.hat * 0.9 + 0.25 * air.fast * presence.fast),
        sing,
        riff,
        wash,
    ];
    let presence_of = [
        0.5 * (sub.slow + bass.slow) * 1.4,
        bass.slow * 1.2,
        highmid.slow * 1.2,
        0.5 * (presence.slow + air.slow) * 1.4,
        mid.slow * 1.2,
        highmid.slow * 1.2,
        wash * 1.2,
    ];
    let onset = [
        bass.delta.max(0.0),
        o.kick,
        o.snare,
        o.hat,
        mid.delta.max(0.0) * 1.5,
        highmid.delta.max(0.0) * 1.5,
        lowmid.delta.max(0.0),
    ];
    // A root from the bass line; the others sit on simple ratios over it, stepping with the brightness.
    let root = if s.sub_pitch_hz.is_finite() && s.sub_pitch_hz > 20.0 && s.sub_pitch_conf > 0.3 {
        s.sub_pitch_hz.min(200.0)
    } else {
        55.0
    };
    let step = |x: f32, r: [f32; 4]| r[((unit01(x) * 3.99) as usize).min(3)];
    let pitch = [
        root,
        0.0,
        0.0,
        0.0,
        root * step(mid.slow, [4.0, 5.0, 6.0, 8.0]),
        root * step(s.centroid.slow, [6.0, 8.0, 9.0, 12.0]),
        root * step(lowmid.slow, [2.0, 3.0, 4.0, 5.0]),
    ];
    out.valid = true;
    out.time = s.time;
    out.harmony = unit01((flow - 0.25) * 2.2) * live;
    let wide = unit01(s.stereo_width.slow);
    for i in 0..NUM_VOICES {
        out.voices[i] = Voice {
            level: unit01(level[i]) * live,
            presence: unit01(presence_of[i]) * live,
            onset: unit01(onset[i]) * live,
            pitch_hz: pitch[i],
            pitch_conf: if pitch[i] > 0.0 {
                0.35 + 0.5 * flow
            } else {
                0.0
            },
            brightness: unit01(s.centroid.slow),
            pan: 0.0,
            width: wide,
        };
        let f0 = if pitch[i] > 0.0 { pitch[i] } else { 110.0 };
        out.rate[i] = f0 * VOICE_WAVE_LEN as f32 / PERIODS;
        let bright = 0.6 + 0.8 * unit01(s.centroid.slow);
        let spread = 0.03 + 0.12 * wide;
        // A smooth wave needs few real samples: every fourth, joined by straight lines.
        const STEP: usize = 4;
        let sample = |n: usize| {
            let u = n as f32 / VOICE_WAVE_LEN as f32 * PERIODS;
            let (mut l, mut r) = (0.0, 0.0);
            for (h, &(a, ph)) in RECIPE[i].iter().enumerate().filter(|(_, q)| q.0 > 0.0) {
                let k = h as f32 + 1.0;
                let a = if h == 0 { a } else { a * bright };
                l += a * ((u * k + ph) * TAU).sin();
                r += a * ((u * k + ph + spread * k) * TAU).sin();
            }
            let hiss = NOISE[i] * h11(i as u32 + 40, n as u32 / 5);
            [0.55 * l + hiss, 0.55 * r + hiss]
        };
        let mut a = sample(0);
        for n in (0..VOICE_WAVE_LEN).step_by(STEP) {
            let b = sample(n + STEP);
            for k in 0..STEP.min(VOICE_WAVE_LEN - n) {
                let f = k as f32 / STEP as f32;
                out.left[i][n + k] = mix(a[0], b[0], f);
                out.right[i][n + k] = mix(a[1], b[1], f);
            }
            a = b;
        }
    }
}
