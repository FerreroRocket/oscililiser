use super::*;
use crate::Analyzer;
use osc_core::{Config, VOICE_WAVE_LEN, VoiceKind};
use std::f64::consts::TAU;

const SR: u32 = 48_000;

fn config() -> Config {
    toml::from_str(osc_core::config::DEFAULT_TOML).unwrap()
}

/// Deterministic white noise, −1..1.
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

fn stereo(secs: f64, mut f: impl FnMut(f64) -> (f64, f64)) -> Vec<f32> {
    (0..(secs * f64::from(SR)) as usize)
        .flat_map(|i| {
            let (l, r) = f(i as f64 / f64::from(SR));
            [l as f32, r as f32]
        })
        .collect()
}

fn bass(t: f64) -> (f64, f64) {
    let x = 0.4 * (TAU * 55.0 * t).sin();
    (x, x)
}

/// A 160 → 50 Hz thump with a click, twice a second.
fn kick(t: f64) -> (f64, f64) {
    let u = t % 0.5;
    let phase = TAU * (50.0 * u + 110.0 * 0.03 * (1.0 - (-u / 0.03).exp()));
    let x = 0.7 * (-u / 0.08).exp() * phase.sin() * (u / 0.002).min(1.0);
    (x, x)
}

fn hats() -> impl FnMut(f64) -> (f64, f64) {
    let (mut n, mut prev, mut prev2) = (Noise(7), 0.0, 0.0);
    move |t| {
        let u = (t + 0.125) % 0.25;
        let w = n.next();
        // Second difference: a steep high-pass.
        let hp = (w - 2.0 * prev + prev2) / 4.0;
        (prev2, prev) = (prev, w);
        let x = 0.3 * (-u / 0.03).exp() * hp;
        (x, x)
    }
}

/// Centred harmonic tone with vibrato, sung in syllables.
fn vocal() -> impl FnMut(f64) -> (f64, f64) {
    let mut phase = 0.0;
    move |t| {
        let f = 392.0 * (1.0 + 0.04 * (TAU * 5.5 * t).sin());
        phase += TAU * f / f64::from(SR);
        let env = 0.55 + 0.45 * (TAU * 3.5 * t).sin();
        let x: f64 = (1..=8).map(|h| (h as f64 * phase).sin() / h as f64).sum();
        let x = 0.2 * env * x;
        (x, x)
    }
}

/// A held chord, different detuning and phases left and right.
fn pad(t: f64) -> (f64, f64) {
    let side = |detune: f64, ph: f64| -> f64 {
        [220.0, 277.18, 329.63, 440.0, 554.37]
            .iter()
            .enumerate()
            .map(|(i, f)| {
                (TAU * (f + detune) * t + ph * i as f64).sin()
                    + 0.3 * (TAU * 2.0 * (f + detune) * t).sin()
            })
            .sum::<f64>()
            * 0.07
    };
    (side(-1.1, 1.7), side(1.3, 4.1))
}

/// Short plucked saw notes, slightly off centre.
fn lead(t: f64) -> (f64, f64) {
    const NOTES: [f64; 8] = [
        440.0, 523.25, 659.26, 587.33, 493.88, 783.99, 659.26, 523.25,
    ];
    let step = (t / 0.3) as usize;
    let u = t % 0.3;
    let f = NOTES[step % 8];
    let x: f64 = (1..=10)
        .map(|h| (TAU * h as f64 * f * u).sin() / h as f64)
        .sum();
    let x = 0.3 * (-u / 0.09).exp() * (u / 0.003).min(1.0) * x;
    (0.8 * x, x)
}

struct Outcome {
    /// Power-weighted mean share of each voice.
    share: [f32; NUM_VOICES],
    last: VoiceFrame,
    mean_presence: [f32; NUM_VOICES],
    max_harmony: f32,
}

fn run(samples: &[f32], block: usize) -> Outcome {
    let mut a = Analyzer::new(SR, &config());
    a.set_voices_enabled(true);
    let mut share = [0.0f64; NUM_VOICES];
    let mut presence = [0.0f64; NUM_VOICES];
    let (mut weight, mut n, mut time, mut max_harmony) = (0.0f64, 0.0, 0.0, 0.0f32);
    for chunk in samples.chunks(2 * block) {
        a.process(chunk);
        let f = a.voices();
        if f.time <= time || f.time < 1.5 {
            continue;
        }
        time = f.time;
        max_harmony = max_harmony.max(f.harmony);
        let w: f64 = chunk.iter().map(|&x| f64::from(x * x)).sum::<f64>() + 1e-9;
        for i in 0..NUM_VOICES {
            share[i] += w * f64::from(a.voice_energy()[i]);
            presence[i] += f64::from(f.voices[i].presence);
        }
        weight += w;
        n += 1.0;
    }
    Outcome {
        share: share.map(|s| (s / weight) as f32),
        last: a.voices().clone(),
        mean_presence: presence.map(|p| (p / f64::max(n, 1.0)) as f32),
        max_harmony,
    }
}

fn check_own(name: &str, samples: &[f32], voice: VoiceKind, min: f32) -> Outcome {
    let o = run(samples, 256);
    let s = o.share[voice as usize];
    println!("{name}: shares {:?}", o.share);
    assert!(s > min, "{name}: share {s} of {:?}", o.share);
    assert!(
        o.mean_presence[voice as usize] > 0.6,
        "{name}: presence {:?}",
        o.mean_presence
    );
    o
}

#[test]
fn each_source_goes_mostly_to_its_own_voice() {
    let b = check_own("bass", &stereo(5.0, bass), VoiceKind::Bass, 0.9);
    let v = b.last.get(VoiceKind::Bass);
    assert!((v.pitch_hz - 55.0).abs() < 3.0, "{}", v.pitch_hz);
    check_own("kick", &stereo(5.0, kick), VoiceKind::Kick, 0.55);
    check_own("hats", &stereo(5.0, hats()), VoiceKind::Hats, 0.75);
    let v = check_own("vocal", &stereo(5.0, vocal()), VoiceKind::Vocal, 0.5);
    let p = v.last.get(VoiceKind::Vocal).pitch_hz;
    assert!((p / 392.0).log2().abs() < 0.1, "vocal pitch {p}");
    assert!(v.last.get(VoiceKind::Vocal).pan.abs() < 0.05);
    let p = check_own("pad", &stereo(5.0, pad), VoiceKind::Pad, 0.55);
    assert!(p.last.get(VoiceKind::Pad).width > 0.3);
    let l = check_own("lead", &stereo(5.0, lead), VoiceKind::Lead, 0.5);
    assert!(l.last.get(VoiceKind::Lead).pan > 0.0);
    for o in [b, v, p, l] {
        assert!(o.last.valid);
    }
}

#[test]
fn a_full_mix_keeps_every_voice_apart() {
    let (mut h, mut v) = (hats(), vocal());
    let mix = stereo(8.0, |t| {
        let parts = [bass(t), kick(t), h(t), v(t), pad(t), lead(t)];
        parts
            .iter()
            .fold((0.0, 0.0), |a, p| (a.0 + 0.45 * p.0, a.1 + 0.45 * p.1))
    });
    let o = run(&mix, 256);
    println!("mix: shares {:?}\npresence {:?}", o.share, o.mean_presence);
    use VoiceKind::*;
    for k in [Bass, Kick, Hats, Vocal, Lead, Pad] {
        assert!(o.share[k as usize] > 0.003, "{k:?}: {:?}", o.share);
        assert!(
            o.mean_presence[k as usize] > 0.4,
            "{k:?}: {:?}",
            o.mean_presence
        );
    }
    assert!(o.share[Bass as usize] > 0.15);
    assert!(o.max_harmony > 0.3, "harmony {}", o.max_harmony);
}

#[test]
fn absent_voices_go_to_zero_and_one_pitch_is_no_harmony() {
    let o = run(&stereo(5.0, bass), 256);
    for k in [VoiceKind::Hats, VoiceKind::Vocal, VoiceKind::Snare] {
        assert_eq!(o.last.get(k).presence, 0.0, "{k:?}");
        assert!(o.last.get(k).level < 0.05, "{k:?}");
    }
    assert!(o.last.harmony < 0.05, "{}", o.last.harmony);
    // And a voice that stops goes away.
    let mut s = stereo(4.0, pad);
    s.extend(stereo(5.0, bass));
    let o = run(&s, 256);
    assert_eq!(o.last.get(VoiceKind::Pad).presence, 0.0);
}

#[test]
fn masks_sum_to_one_so_the_voices_add_up_to_the_input() {
    let mut a = Analyzer::new(SR, &config());
    a.set_voices_enabled(true);
    let (mut h, mut v) = (hats(), vocal());
    let mix = stereo(2.0, |t| {
        let p = [kick(t), h(t), v(t), pad(t)];
        p.iter()
            .fold((0.0, 0.0), |a, p| (a.0 + 0.4 * p.0, a.1 + 0.4 * p.1))
    });
    for chunk in mix.chunks(512) {
        a.process(chunk);
        let m = &a.voices.masks;
        let bins = m.power.len();
        if !a.voices().valid {
            continue;
        }
        for k in 0..bins {
            let sum: f32 = (0..NUM_VOICES).map(|i| m.mask[i * bins + k]).sum();
            assert!((sum - 1.0).abs() < 1e-4, "bin {k}: {sum}");
            assert!((0..NUM_VOICES).all(|i| m.mask[i * bins + k] >= -1e-6));
        }
    }
}

/// With a voice's mask at 1, its wave is the input itself, one hop late: the window pair is exact.
#[test]
fn resynthesis_reconstructs_the_input() {
    let mut a = Analyzer::new(SR, &config());
    a.set_voices_enabled(true);
    let tone = |i: usize| (0.5 * (TAU * 997.0 * i as f64 / f64::from(SR)).sin()) as f32;
    let v = &mut a.voices;
    let bins = v.masks.power.len();
    let snare = VoiceKind::Snare as usize;
    v.masks.mask[snare * bins..(snare + 1) * bins].fill(1.0);
    let zero = Complex::new(0.0, 0.0);
    let mut pos = 0;
    for _ in 0..40 {
        for i in 0..v.hop {
            v.next[0][i] = tone(pos + i);
            v.next[1][i] = tone(pos + i);
        }
        pos += v.hop;
        for ch in 0..2 {
            v.input[ch].copy_within(v.hop.., 0);
            v.input[ch][v.size - v.hop..].copy_from_slice(&v.next[ch]);
            for ((t, &x), &w) in v.time_buf.iter_mut().zip(&v.input[ch]).zip(&v.window) {
                *t = x * w;
            }
            v.spec[ch].fill(zero);
            v.fwd
                .process_with_scratch(&mut v.time_buf, &mut v.spec[ch], &mut v.fwd_scratch)
                .unwrap();
        }
        v.frame.voices[snare].presence = 1.0;
        v.synth
            .run(&mut v.frame, &v.spec, &v.masks, &v.stats, &v.next);
    }
    // Peak 0.5 is scaled to 1; the newest sample is one hop old.
    let end = pos - v.hop;
    for (i, &got) in v.frame.left[snare].iter().enumerate() {
        let want = 2.0 * tone(end - VOICE_WAVE_LEN + i);
        assert!((got - want).abs() < 0.01, "{i}: {got} vs {want}");
    }
}

#[test]
fn deterministic_and_block_size_independent() {
    let (mut h, mut v) = (hats(), vocal());
    let mix = stereo(3.0, |t| {
        let p = [kick(t), h(t), v(t), pad(t)];
        p.iter()
            .fold((0.0, 0.0), |a, p| (a.0 + 0.4 * p.0, a.1 + 0.4 * p.1))
    });
    let last = |block: usize| run(&mix, block).last;
    let a = last(256);
    assert!(a.valid && a.time > 2.9 && a.time < 3.0, "{}", a.time);
    assert_eq!(a, last(256));
    assert_eq!(a, last(97));
    assert_eq!(a, last(4096));
}

fn finite(f: &VoiceFrame) -> bool {
    f.harmony.is_finite()
        && f.time.is_finite()
        && f.voices.iter().all(|v| {
            let x = [
                v.level,
                v.presence,
                v.onset,
                v.brightness,
                v.width,
                v.pitch_conf,
            ];
            x.iter().all(|x| (0.0..=1.0).contains(x))
                && (-1.0..=1.0).contains(&v.pan)
                && v.pitch_hz.is_finite()
        })
        && f.left
            .iter()
            .chain(&f.right)
            .flatten()
            .all(|x| (-1.0..=1.0).contains(x))
}

#[test]
fn hostile_input_stays_finite() {
    let square = |t: f64| {
        let x = if (t * 400.0).fract() < 0.5 { 1.0 } else { -1.0 };
        (x, -x)
    };
    let cases: [Vec<f32>; 5] = [
        vec![0.0; SR as usize],
        vec![f32::NAN; SR as usize],
        vec![f32::INFINITY; SR as usize],
        vec![f32::MAX; SR as usize],
        stereo(1.0, square),
    ];
    for c in &cases {
        for sr in [44_100, 48_000, 96_000, 192_000, 8_000] {
            let mut a = Analyzer::new(sr, &config());
            a.set_voices_enabled(true);
            for chunk in c.chunks(1000) {
                a.process(chunk);
                assert!(finite(a.voices()), "at {sr}");
            }
        }
    }
    // Silence: nothing is present and no wave is blown up.
    let o = run(&vec![0.0; 2 * 3 * SR as usize], 256);
    assert!(
        o.last
            .voices
            .iter()
            .all(|v| v.presence == 0.0 && v.level == 0.0)
    );
    let quiet = run(&stereo(3.0, |t| (1e-5 * (TAU * 440.0 * t).sin(), 0.0)), 256);
    assert!(quiet.last.left.iter().flatten().all(|x| x.abs() < 0.01));
}

#[test]
fn disabled_is_the_default_frame() {
    let mut a = Analyzer::new(SR, &config());
    let mix = stereo(1.0, pad);
    a.process(&mix);
    assert_eq!(*a.voices(), VoiceFrame::default());
    a.set_voices_enabled(true);
    a.process(&mix);
    assert!(a.voices().valid);
    a.set_voices_enabled(false);
    a.process(&mix);
    assert_eq!(*a.voices(), VoiceFrame::default());
}
