//! Per-voice features from the masked spectra: level, presence, onset, pitch, brightness, stereo
//! position, and how consonant the pitched voices are.

use super::coeff;
use super::masks::{Masks, smooth};
use crate::norm::{Normaliser, Scale};
use osc_core::config::{NormalisationConfig, VoicesConfig};
use osc_core::{MusicState, NUM_VOICES, VoiceFrame, VoiceKind};
use realfft::num_complex::Complex;

const FLOOR_DB: f32 = -70.0;
/// A voice this far below the mix's usual top reads as level 0. dB.
const SPAN_DB: f32 = 30.0;
/// A voice is present when its recent peak power is within this of the mix's, and absent again 4 dB
/// further down. By voice index. dB.
const ON_DB: [f32; NUM_VOICES] = [-16.0, -16.0, -20.0, -28.0, -19.0, -20.0, -21.0];
/// Fundamental search range by voice index (drums have none). Hz.
const PITCH_HZ: [Option<(f32, f32)>; NUM_VOICES] = [
    Some((30.0, 250.0)),
    None,
    None,
    None,
    Some((90.0, 1000.0)),
    Some((90.0, 1500.0)),
    Some((60.0, 1000.0)),
];
const PEAKS: usize = 8;

/// Consonance of an interval by semitones above the lower note, mod 12.
const CONSONANCE: [f32; 13] = [
    1.0, 0.05, 0.25, 0.8, 0.85, 0.9, 0.15, 0.95, 0.75, 0.8, 0.35, 0.15, 1.0,
];

struct One {
    level_norm: Normaliser,
    bright_norm: Normaliser,
    level_target: f32,
    /// Recent peak power.
    peak: f32,
    on: bool,
    /// Slow average level, for rises. dB.
    slow_db: f32,
}

pub(super) struct Stats {
    one: [One; NUM_VOICES],
    mix_norm: Normaliser,
    mix_peak: f32,
    silent: bool,
    /// The analyser's sub pitch is confident: the bass uses it instead of its own estimate.
    sub_pitched: bool,
    bin_hz: f32,
    frame_s: f32,
    /// Power of a full-scale sine's peak bin.
    full_scale: f32,
    presence_s: f32,
    presence_offset_db: f32,
    release_s: f32,
    onset_s: f32,
    /// Masked magnitude of the voice being measured.
    mag: Vec<f32>,
    pub energy: [f32; NUM_VOICES],
}

impl Stats {
    pub fn new(
        cfg: &VoicesConfig,
        n: &NormalisationConfig,
        sr: f32,
        size: usize,
        frame_s: f32,
    ) -> Stats {
        let hops = (n.window_s / frame_s).round() as usize;
        let norm = |min_range, scale| {
            Normaliser::new(
                hops,
                n.low_percentile,
                n.high_percentile,
                min_range,
                scale,
                8,
            )
        };
        let level = || {
            norm(
                24.0,
                Scale::Top {
                    floor: FLOOR_DB,
                    span: SPAN_DB + 6.0,
                },
            )
        };
        Stats {
            one: std::array::from_fn(|_| One {
                level_norm: level(),
                bright_norm: norm(
                    1.0,
                    Scale::Top {
                        floor: 0.0,
                        span: f32::INFINITY,
                    },
                ),
                level_target: 0.0,
                peak: 0.0,
                on: false,
                slow_db: FLOOR_DB,
            }),
            mix_norm: level(),
            mix_peak: 0.0,
            silent: false,
            sub_pitched: false,
            bin_hz: sr / size as f32,
            frame_s,
            full_scale: (size as f32 / 4.0).powi(2),
            presence_s: cfg.presence_s,
            presence_offset_db: cfg.presence_offset_db,
            release_s: cfg.level_release_ms / 1000.0,
            onset_s: cfg.onset_decay_ms / 1000.0,
            mag: vec![0.0; size / 2 + 1],
            energy: [0.0; NUM_VOICES],
        }
    }

    pub fn reset(&mut self) {
        for o in &mut self.one {
            o.level_norm.reset();
            o.bright_norm.reset();
            o.level_target = 0.0;
            o.peak = 0.0;
            o.on = false;
            o.slow_db = FLOOR_DB;
        }
        self.mix_norm.reset();
        self.mix_peak = 0.0;
        self.silent = false;
        self.sub_pitched = false;
        self.energy = [0.0; NUM_VOICES];
    }

    /// Per analyser hop: level envelopes, onset decay and the drums' onsets.
    pub fn hop(&mut self, frame: &mut VoiceFrame, state: &MusicState, dt: f32) {
        self.silent = state.silent;
        let (attack, release) = (coeff(dt, 0.005), coeff(dt, self.release_s));
        let decay = (-dt / self.onset_s.max(1e-3)).exp();
        for (i, (v, o)) in frame.voices.iter_mut().zip(&self.one).enumerate() {
            let c = if o.level_target > v.level {
                attack
            } else {
                release
            };
            v.level += c * (o.level_target - v.level);
            v.onset *= decay;
            if v.onset < 1e-3 {
                v.onset = 0.0;
            }
            let hit = match VoiceKind::ALL[i] {
                VoiceKind::Kick => state.onsets.kick,
                VoiceKind::Snare => state.onsets.snare,
                VoiceKind::Hats => state.onsets.hat,
                _ => 0.0,
            };
            if hit > 0.0 {
                v.onset = v.onset.max((0.3 + 0.7 * hit).min(1.0));
            }
        }
        self.sub_pitched = state.sub_pitch_conf > 0.5 && state.sub_pitch_hz > 0.0;
        if self.sub_pitched {
            let v = &mut frame.voices[VoiceKind::Bass as usize];
            v.pitch_hz = state.sub_pitch_hz;
            v.pitch_conf = state.sub_pitch_conf.min(1.0);
        }
    }

    /// Per STFT frame.
    pub fn analyse(
        &mut self,
        frame: &mut VoiceFrame,
        spec: &[Vec<Complex<f32>>; 2],
        masks: &Masks,
    ) {
        let bins = spec[0].len();
        let db = |p: f32, full: f32| 10.0 * (p / full + 1e-12).log10();
        let total: f32 = masks.power[1..].iter().sum();
        let mix_db = db(total, self.full_scale);
        self.mix_norm.process(mix_db, !self.silent);
        let floor = if self.mix_norm.learned() {
            self.mix_norm.hi() - SPAN_DB
        } else {
            FLOOR_DB
        };
        let fall = (-self.frame_s / 0.6).exp();
        self.mix_peak = total.max(self.mix_peak * fall);
        let dt = self.frame_s;

        for (i, (o, v)) in self.one.iter_mut().zip(&mut frame.voices).enumerate() {
            let m = &masks.mask[i * bins..(i + 1) * bins];
            let (mut e, mut el, mut er, mut cross, mut logf) = (0.0, 0.0, 0.0, 0.0, 0.0);
            #[allow(clippy::needless_range_loop)]
            for k in 1..bins {
                let g = m[k] * m[k];
                let p = g * masks.power[k];
                e += p;
                el += g * masks.left_power[k];
                er += g * masks.right_power[k];
                cross += g * masks.cross[k];
                logf += p * (k as f32 * self.bin_hz);
                self.mag[k] = p.sqrt();
            }
            self.energy[i] = if total > 0.0 { e / total } else { 0.0 };
            let level_db = db(e, self.full_scale);

            // Level.
            o.level_norm.set_floor_extra(floor);
            o.level_target = o.level_norm.process(level_db, !self.silent);

            // Presence, with hysteresis.
            o.peak = e.max(o.peak * fall);
            let rel = 10.0 * (o.peak / (self.mix_peak + 1e-12) + 1e-12).log10();
            let on_db = ON_DB[i] + self.presence_offset_db;
            let audible = !self.silent && db(o.peak, self.full_scale) > -55.0;
            o.on = audible && rel > if o.on { on_db - 4.0 } else { on_db };
            let target = if o.on { 1.0 } else { 0.0 };
            v.presence += coeff(dt, self.presence_s / 2.0) * (target - v.presence);
            if !o.on && v.presence < 0.03 {
                v.presence = 0.0;
            }

            // Onset: a rise over the voice's own recent level.
            if !VoiceKind::ALL[i].is_drum() && o.on && level_db > floor {
                let rise = level_db - o.slow_db.max(floor);
                if rise > 4.0 {
                    v.onset = v.onset.max(((rise - 4.0) / 8.0).min(1.0));
                }
            }
            o.slow_db += coeff(dt, 0.12) * (level_db - o.slow_db);

            // Stereo and brightness, held while the voice is quiet.
            if e > 0.0 && level_db > floor {
                let (l, r) = (el.sqrt(), er.sqrt());
                let pan = ((r - l) / (r + l + 1e-12)).clamp(-1.0, 1.0);
                let width = (1.0 - cross / ((el * er).sqrt() + 1e-12)).clamp(0.0, 1.0);
                let a = coeff(dt, 0.15);
                v.pan += a * (pan - v.pan);
                v.width += a * (width - v.width);
                let b = o.bright_norm.process((logf / e).max(1.0).log2(), true);
                v.brightness += coeff(dt, 0.08) * (b - v.brightness);
            }

            if let Some((lo, hi)) = PITCH_HZ[i] {
                if !(i == VoiceKind::Bass as usize && self.sub_pitched && o.on) {
                    let (hz, conf) = if o.on && level_db > floor {
                        pitch(&self.mag, self.bin_hz, lo, hi)
                    } else {
                        (0.0, 0.0)
                    };
                    v.pitch_conf += coeff(dt, 0.08) * (conf - v.pitch_conf);
                    if conf > 0.2 {
                        v.pitch_hz = hz;
                    }
                }
                if !o.on && v.pitch_conf < 0.05 {
                    v.pitch_hz = 0.0;
                    v.pitch_conf = 0.0;
                }
                v.pitch_conf = v.pitch_conf.clamp(0.0, 1.0);
            }
        }

        let target = harmony(frame);
        frame.harmony += coeff(dt, 0.25) * (target - frame.harmony);
    }
}

/// Harmonic sum over the strongest spectral peaks: (Hz, confidence 0..1).
fn pitch(mag: &[f32], bin_hz: f32, lo: f32, hi: f32) -> (f32, f32) {
    let top = ((hi * 6.0 / bin_hz) as usize).min(mag.len() - 2);
    let mut peaks = [(0.0f32, 0.0f32); PEAKS];
    let mut total = 0.0;
    let first = ((lo / bin_hz) as usize).max(1);
    for k in first..=top {
        total += mag[k] * mag[k];
        let (a, b, c) = (mag[k - 1], mag[k], mag[k + 1]);
        if b > a && b >= c && b > peaks[PEAKS - 1].1 {
            let d = a - 2.0 * b + c;
            let off = if d < 0.0 { 0.5 * (a - c) / d } else { 0.0 };
            let mut j = PEAKS - 1;
            while j > 0 && peaks[j - 1].1 < b {
                peaks[j] = peaks[j - 1];
                j -= 1;
            }
            peaks[j] = ((k as f32 + off) * bin_hz, b);
        }
    }
    if total <= 1e-6 {
        return (0.0, 0.0);
    }
    let near = |hz: f32| {
        let k = (hz / bin_hz).round() as usize;
        if k >= 1 && k + 1 < mag.len() {
            mag[k - 1].max(mag[k]).max(mag[k + 1])
        } else {
            0.0
        }
    };
    let (mut best, mut best_score) = (0.0, 0.0);
    for &(f, amp) in &peaks {
        if amp <= 0.0 {
            break;
        }
        for div in 1..=4 {
            let f0 = f / div as f32;
            if f0 < lo || f0 > hi {
                continue;
            }
            let (mut score, mut weight) = (0.0, 1.0);
            for h in 1..=6 {
                score += weight * near(h as f32 * f0);
                weight *= 0.75;
            }
            if score > best_score * 1.05 {
                (best, best_score) = (f0, score);
            }
        }
    }
    if best <= 0.0 {
        return (0.0, 0.0);
    }
    // Confidence: the share of the voice's power on this fundamental's harmonics.
    let mut on = 0.0;
    let mut used = 0;
    for h in 1..=10 {
        let k = (h as f32 * best / bin_hz).round() as usize;
        let from = k.saturating_sub(1).max(used).max(first);
        let to = (k + 1).min(top);
        for m in mag.iter().take(to + 1).skip(from) {
            on += m * m;
        }
        used = used.max(to + 1);
    }
    (best, smooth(0.25, 0.85, on / total))
}

/// Mean consonance of every pair of confident pitched voices, 0 with fewer than two.
fn harmony(frame: &VoiceFrame) -> f32 {
    let weight = |i: usize| {
        let v = &frame.voices[i];
        if PITCH_HZ[i].is_some() && v.pitch_hz > 0.0 {
            v.presence * smooth(0.2, 0.6, v.pitch_conf)
        } else {
            0.0
        }
    };
    let (mut sum, mut weights) = (0.0, 0.0);
    for i in 0..NUM_VOICES {
        for j in i + 1..NUM_VOICES {
            let w = weight(i) * weight(j);
            if w <= 0.0 {
                continue;
            }
            let semis = (12.0 * (frame.voices[i].pitch_hz / frame.voices[j].pitch_hz).log2())
                .rem_euclid(12.0);
            let k = (semis as usize).min(11);
            let t = semis - k as f32;
            sum += w * (CONSONANCE[k] * (1.0 - t) + CONSONANCE[k + 1] * t);
            weights += w;
        }
    }
    if weights <= 0.0 {
        0.0
    } else {
        (sum / weights * smooth(0.0, 0.3, weights)).clamp(0.0, 1.0)
    }
}
