//! `osc-lab cathedral-song`: a drum & bass demo song synthesised in code (no audio files in the repo),
//! for trying the show: intro, build with riser and snare roll, drop (break, reese bass, stabs),
//! breakdown pads, a second build and drop. 174 BPM, F minor, 48 kHz stereo, deterministic.

use crate::wav;
use anyhow::Result;
use std::f32::consts::{PI, TAU};
use std::path::Path;

const SR: f32 = 48_000.0;
pub const BPM: f64 = 174.0;
/// Seconds per 16th.
const STEP: f64 = 60.0 / BPM / 4.0;

/// The sections, in bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Intro,
    Build,
    Drop,
    Breakdown,
    Outro,
}

pub const ARRANGEMENT: [(Part, usize); 7] = [
    (Part::Intro, 12),
    (Part::Build, 8),
    (Part::Drop, 16),
    (Part::Breakdown, 8),
    (Part::Build, 4),
    (Part::Drop, 16),
    (Part::Outro, 2),
];

/// When bar `n` starts. Seconds.
pub fn bar_time(n: usize) -> f64 {
    n as f64 * 16.0 * STEP
}

/// When each drop lands. Seconds.
pub fn drop_times() -> Vec<f64> {
    let mut bar = 0;
    let mut out = Vec::new();
    for (part, bars) in ARRANGEMENT {
        if part == Part::Drop {
            out.push(bar_time(bar));
        }
        bar += bars;
    }
    out
}

fn midi(n: f32) -> f32 {
    440.0 * ((n - 69.0) / 12.0).exp2()
}

/// White noise, the same every run.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// A state-variable filter.
#[derive(Default, Clone, Copy)]
struct Svf {
    low: f32,
    band: f32,
}

impl Svf {
    /// (low, band, high) for one sample at cutoff `hz`; `damp` 0.1 (resonant) .. 2 (flat).
    fn run(&mut self, x: f32, hz: f32, damp: f32) -> (f32, f32, f32) {
        // Run twice at half the step: stable up to high cutoffs.
        let f = 2.0 * (PI * hz.min(SR * 0.2) / (2.0 * SR)).sin();
        let mut high = 0.0;
        for _ in 0..2 {
            self.low += f * self.band;
            high = x - self.low - damp * self.band;
            self.band += f * high;
        }
        (self.low, self.band, high)
    }
}

fn saw(phase: f32) -> f32 {
    2.0 * phase.fract() - 1.0
}

struct Mix {
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Mix {
    /// Add `f(seconds since the start)` for `len` seconds from `at`; `pan` −1..1.
    fn add(&mut self, at: f64, len: f32, pan: f32, mut f: impl FnMut(f32) -> f32) {
        let first = (at * f64::from(SR)).round() as usize;
        let n = (len * SR) as usize;
        let (gl, gr) = ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0));
        for i in 0..n {
            let Some(j) = first.checked_add(i).filter(|j| *j < self.left.len()) else {
                break;
            };
            let t = i as f32 / SR;
            // 2 ms in and out: no clicks.
            let edge = (t / 0.002).min((len - t) / 0.002).clamp(0.0, 1.0);
            let x = f(t) * edge;
            self.left[j] += x * gl;
            self.right[j] += x * gr;
        }
    }

    fn kick(&mut self, at: f64, v: f32) {
        let mut phase = 0.0;
        self.add(at, 0.35, 0.0, move |t| {
            let hz = 48.0 + 130.0 * (-t / 0.022).exp();
            phase += hz / SR;
            let body = (TAU * phase).sin() * (-t / 0.11).exp();
            let click = (TAU * 2500.0 * t).sin() * (-t / 0.003).exp() * 0.3;
            v * (body + click) * 0.9
        });
    }

    fn snare(&mut self, at: f64, v: f32, noise: &mut Noise) {
        let mut f = Svf::default();
        self.add(at, 0.25, 0.05, |t| {
            let (_, band, high) = f.run(noise.next(), 2600.0, 1.0);
            let rattle = (band * 0.8 + high * 0.35) * (-t / 0.065).exp();
            let tone = (TAU * 195.0 * t).sin() * (-t / 0.045).exp();
            v * (rattle * 0.65 + tone * 0.5)
        });
    }

    fn hat(&mut self, at: f64, v: f32, decay: f32, pan: f32, noise: &mut Noise) {
        let mut f = Svf::default();
        self.add(at, decay * 4.0, pan, |t| {
            let (_, _, high) = f.run(noise.next(), 8500.0, 1.2);
            v * high * (-t / decay).exp() * 0.28
        });
    }

    fn crash(&mut self, at: f64, v: f32, noise: &mut Noise) {
        for pan in [-0.6, 0.6] {
            let mut f = Svf::default();
            self.add(at, 2.5, pan, |t| {
                let (_, _, high) = f.run(noise.next(), 5000.0, 1.5);
                v * high * (-t / 0.6).exp() * 0.2
            });
        }
        // The boom under it.
        let mut phase = 0.0;
        self.add(at, 1.2, 0.0, move |t| {
            phase += (38.0 + 50.0 * (-t / 0.08).exp()) / SR;
            v * (TAU * phase).sin() * (-t / 0.35).exp() * 0.6
        });
    }

    /// Detuned saws through a moving low-pass, over a pure sub an octave-true below.
    fn reese(&mut self, at: f64, len: f32, note: f32, wobble: f32) {
        let hz = midi(note);
        // The sub in the middle.
        self.add(at, len, 0.0, move |t| (TAU * hz * t).sin() * 0.55);
        for (pan, detune) in [(-0.35, [0.989, 1.006]), (0.35, [0.994, 1.012])] {
            let mut f = Svf::default();
            self.add(at, len, pan, |t| {
                let x: f32 = detune.iter().map(|d| saw(hz * 2.0 * d * t)).sum();
                let cut = 320.0 + 900.0 * (0.5 - 0.5 * (TAU * wobble * t).cos());
                let (low, ..) = f.run(x * 0.5, cut, 0.7);
                (low * 2.2).tanh() * 0.22
            });
        }
    }

    fn sub(&mut self, at: f64, len: f32, note: f32, v: f32) {
        let hz = midi(note);
        self.add(at, len, 0.0, move |t| (TAU * hz * t).sin() * v);
    }

    fn stab(&mut self, at: f64, notes: &[f32], v: f32) {
        for (i, &n) in notes.iter().enumerate() {
            let hz = midi(n);
            let pan = (i as f32 - 1.0) * 0.45;
            let mut f = Svf::default();
            self.add(at, 0.4, pan, move |t| {
                let x = saw(hz * t) + saw(hz * 1.007 * t + 0.3) + saw(hz * 0.994 * t + 0.6);
                let (low, ..) = f.run(x / 3.0, 600.0 + 5000.0 * (-t / 0.08).exp(), 0.6);
                v * low * (-t / 0.13).exp() * 0.42
            });
        }
    }

    /// A slow chord; `bright` opens the filter over its length.
    fn pad(&mut self, at: f64, len: f32, notes: &[f32], v: f32, bright: f32) {
        for (i, &n) in notes.iter().enumerate() {
            let hz = midi(n);
            for (pan, d) in [(-0.7, 0.996), (0.7, 1.004)] {
                let mut f = Svf::default();
                self.add(at, len, pan, move |t| {
                    let x = saw(hz * d * t + i as f32 * 0.37) + saw(hz * d * 2.0 * t) * 0.35;
                    let (low, ..) = f.run(x, 500.0 + bright * 2400.0 * (t / len), 1.3);
                    let env = (t / 0.6).min((len - t) / 0.6).clamp(0.0, 1.0);
                    v * low * env * 0.07
                });
            }
        }
    }

    /// Noise and a tone climbing over `len` seconds.
    fn riser(&mut self, at: f64, len: f32, noise: &mut Noise) {
        for pan in [-0.5, 0.5] {
            let mut f = Svf::default();
            self.add(at, len, pan, |t| {
                let k = t / len;
                let (_, band, _) = f.run(noise.next(), 300.0 * (k * 5.0).exp2(), 0.35);
                band * k * k * 0.22
            });
        }
        let mut phase = 0.0;
        self.add(at, len, 0.0, move |t| {
            let k = t / len;
            phase += 220.0 * (k * 3.0).exp2() / SR;
            (TAU * phase).sin() * k * k * 0.12
        });
    }
}

/// F minor: the bass note of each bar (two-bar phrases) and the stab chord over it.
const BASS: [f32; 4] = [29.0, 29.0, 32.0, 27.0]; // F1 F1 Ab1 Eb1
const CHORDS: [[f32; 3]; 4] = [
    [53.0, 56.0, 60.0], // Fm
    [53.0, 56.0, 60.0], // Fm
    [56.0, 60.0, 63.0], // Ab
    [51.0, 55.0, 58.0], // Eb
];

/// The break: (16th, velocity).
const KICKS: [(usize, f32); 3] = [(0, 1.0), (10, 0.95), (11, 0.4)];
const SNARES: [(usize, f32); 5] = [(4, 1.0), (7, 0.22), (9, 0.3), (12, 1.0), (15, 0.25)];

/// The song, stereo-interleaved at 48 kHz.
pub fn synth() -> Vec<f32> {
    let total_bars: usize = ARRANGEMENT.iter().map(|(_, n)| n).sum();
    let len = (bar_time(total_bars) * f64::from(SR)) as usize + SR as usize;
    let mut m = Mix {
        left: vec![0.0; len],
        right: vec![0.0; len],
    };
    let mut noise = Noise(0x9e37_79b9);
    let mut bar = 0;
    for (part, bars) in ARRANGEMENT {
        for b in 0..bars {
            let at = bar_time(bar + b);
            let step = |s: usize| at + s as f64 * STEP;
            let chord = &CHORDS[b % 4];
            let bar_s = (16.0 * STEP) as f32;
            match part {
                Part::Intro => {
                    if b % 2 == 0 {
                        m.pad(at, bar_s * 2.0, &CHORDS[(b / 2) % 4], 0.8, 0.25);
                    }
                    for s in (0..16).step_by(2) {
                        m.hat(
                            step(s),
                            if s % 4 == 2 { 0.6 } else { 0.35 },
                            0.02,
                            0.3,
                            &mut noise,
                        );
                    }
                    // The break creeps in, so the tempo is known before the drop.
                    if b >= 4 {
                        let v = if b >= 8 { 0.5 } else { 0.32 };
                        for (s, k) in KICKS {
                            m.kick(step(s), k * v);
                        }
                        for (s, k) in [(4, 1.0), (12, 1.0)] {
                            m.snare(step(s), k * v, &mut noise);
                        }
                        if b >= 8 {
                            m.sub(step(0), bar_s * 0.9, BASS[0], 0.3);
                        }
                    }
                }
                Part::Build => {
                    // No kick and no bass: everything climbs, from a dull murmur to a wall.
                    let k = (b as f32 + 0.5) / bars as f32;
                    if b % 2 == 0 {
                        m.pad(at, bar_s * 2.0, &CHORDS[(b / 2) % 4], 0.25 + 1.3 * k, k * k);
                    }
                    if b == 0 {
                        // One beat short: silence before the drop.
                        let len = (bar_time(bars) - STEP * 4.0) as f32;
                        m.riser(at, len, &mut noise);
                    }
                    let last = b + 1 == bars;
                    // The roll: quarters, 8ths, 16ths, then 32nds in the last bar.
                    let every: f64 = match bars - b {
                        1 => 0.5,
                        2 => 1.0,
                        3 | 4 => 2.0,
                        _ => 4.0,
                    };
                    let end = if last { 12.0 } else { 16.0 };
                    let mut s = 0.0;
                    while s < end {
                        let x = (b as f32 + s as f32 / 16.0) / bars as f32;
                        m.snare(at + s * STEP, 0.12 + 0.9 * x * x, &mut noise);
                        s += every;
                    }
                }
                Part::Drop => {
                    if b == 0 {
                        m.crash(at, 1.0, &mut noise);
                    } else if b % 8 == 0 {
                        m.crash(at, 0.6, &mut noise);
                    }
                    for (s, v) in KICKS {
                        m.kick(step(s), v);
                    }
                    for (s, v) in SNARES {
                        m.snare(step(s), v, &mut noise);
                    }
                    for s in 0..16 {
                        let v = if s % 4 == 2 {
                            0.9
                        } else if s % 2 == 0 {
                            0.55
                        } else {
                            0.25
                        };
                        let decay = if s == 14 { 0.07 } else { 0.018 };
                        m.hat(
                            step(s),
                            v,
                            decay,
                            if s % 2 == 0 { 0.35 } else { -0.35 },
                            &mut noise,
                        );
                    }
                    // The bass breathes round the kicks and snares.
                    let note = BASS[b % 4];
                    for (from, steps) in [(0, 3), (3, 4), (7, 3), (10, 6)] {
                        let len = (steps as f64 * STEP - 0.012) as f32;
                        m.reese(step(from), len, note, if b % 4 == 3 { 5.8 } else { 2.9 });
                    }
                    let stabs: &[usize] = if b % 2 == 0 { &[2, 14] } else { &[6] };
                    for &s in stabs {
                        m.stab(step(s), chord, 1.0);
                    }
                }
                Part::Breakdown => {
                    if b % 2 == 0 {
                        let c = &CHORDS[(b / 2) % 4];
                        m.pad(at, bar_s * 2.0, c, 1.6, 0.5);
                        m.pad(at, bar_s * 2.0, &[c[0] + 12.0, c[2] + 12.0], 0.7, 0.8);
                    }
                    // A lonely melody.
                    let tune = [72.0, 68.0, 67.0, 65.0];
                    m.stab(step(0), &[tune[b % 4]], 0.7);
                    m.stab(step(6), &[tune[(b + 1) % 4]], 0.4);
                    for s in [4, 12] {
                        m.hat(step(s), 0.4, 0.05, 0.0, &mut noise);
                    }
                }
                Part::Outro => {
                    if b == 0 {
                        m.crash(at, 0.7, &mut noise);
                        m.pad(at, bar_s * 2.0, &CHORDS[0], 1.2, 0.2);
                    }
                }
            }
        }
        bar += bars;
    }
    // Soft clip, peak below full scale.
    m.left
        .iter()
        .zip(&m.right)
        .flat_map(|(&l, &r)| [(l * 0.8).tanh() * 0.94, (r * 0.8).tanh() * 0.94])
        .collect()
}

/// Write the song to `out` (32-bit float WAV).
pub fn run(out: &Path) -> Result<()> {
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let samples = synth();
    wav::write(out, SR as u32, &samples)?;
    let drops: Vec<String> = drop_times().iter().map(|t| format!("{t:.2} s")).collect();
    println!(
        "wrote {} ({:.1} s, {BPM} BPM, drops at {})",
        out.display(),
        samples.len() as f64 / 2.0 / f64::from(SR),
        drops.join(" and ")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_song_is_about_ninety_seconds_and_loud_at_the_drop() {
        let s = synth();
        let secs = s.len() as f64 / 2.0 / f64::from(SR);
        assert!((85.0..100.0).contains(&secs), "{secs}");
        assert!(s.iter().all(|x| x.is_finite() && x.abs() < 1.0));
        let rms = |a: f64, b: f64| {
            let w = &s[(a * 96_000.0) as usize / 2 * 2..(b * 96_000.0) as usize / 2 * 2];
            (w.iter().map(|x| x * x).sum::<f32>() / w.len() as f32).sqrt()
        };
        for d in drop_times() {
            // A beat of near silence, then the loudest part.
            assert!(rms(d - 0.3, d - 0.02) < 0.25 * rms(d, d + 2.0), "{d}");
        }
        assert_eq!(drop_times().len(), 2);
    }
}
