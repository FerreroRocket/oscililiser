//! The soft masks: causal harmonic/percussive separation by running medians, then bands, drum onset
//! gates, centre-panning and modulation decide which voice each bin belongs to. They sum to 1 per bin.

use super::coeff;
use osc_core::config::VoicesConfig;
use osc_core::{MusicState, NUM_VOICES, VoiceKind};
use realfft::num_complex::Complex;

const BASS: usize = VoiceKind::Bass as usize;
const KICK: usize = VoiceKind::Kick as usize;
const SNARE: usize = VoiceKind::Snare as usize;
const HATS: usize = VoiceKind::Hats as usize;
const VOCAL: usize = VoiceKind::Vocal as usize;
const LEAD: usize = VoiceKind::Lead as usize;
const PAD: usize = VoiceKind::Pad as usize;

/// Most frames a time median can span.
pub(super) const MAX_TIME: usize = 31;
/// Most bins a frequency median can span.
pub(super) const MAX_FREQ: usize = 63;
/// The low end uses a longer time median (a kick must not count as steady), this many frames more.
const LOW_EXTRA: usize = 6;
/// Log-spaced bands the vocal / lead / pad decision is made in.
const BANDS: usize = 20;
const BAND_LO_HZ: f32 = 180.0;
const BAND_HI_HZ: f32 = 10_000.0;

/// 1 below `a`, 0 above `b`, smooth between.
fn fade_down(f: f32, a: f32, b: f32) -> f32 {
    1.0 - smooth(a, b, f)
}

/// Smoothstep from `a` (0) to `b` (1).
pub(super) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Fixed frequency weights of one bin.
#[derive(Clone, Copy, Default)]
struct BinW {
    /// Low region (kick / bass by temporal excess).
    low: f32,
    /// Above the kick's click range is 0.
    click: f32,
    snare: f32,
    /// Percussive content here is hats.
    hat_perc: f32,
    /// Harmonic content here is hats.
    hat_harm: f32,
    /// Harmonic content here is bass.
    bass: f32,
    vocal: f32,
    /// 150 Hz and up (snare body inside the low region).
    body: f32,
    band: usize,
}

#[derive(Clone, Copy, Default)]
struct Band {
    seen: bool,
    db: f32,
    fast: f32,
    slow: f32,
    modulation: f32,
    wander: f32,
    attack: f32,
    centre: f32,
    /// Vocal, lead, pad.
    weights: [f32; 3],
}

pub(super) struct Masks {
    bins: usize,
    time_n: usize,
    freq_n: usize,
    frame_s: f32,
    gate_tau: f32,
    bias: [f32; 3],
    w: Vec<BinW>,
    history: Vec<f32>,
    pos: usize,
    /// |L|², |R|², average power.
    pub power: Vec<f32>,
    pub left_power: Vec<f32>,
    pub right_power: Vec<f32>,
    /// Re(L·conj R).
    pub cross: Vec<f32>,
    smooth_total: Vec<f32>,
    smooth_cross: Vec<f32>,
    /// Each bin's power that has lasted: falls with the signal at once, rises slowly. What pads are made of.
    lasting: Vec<f32>,
    harm: Vec<f32>,
    low_base: Vec<f32>,
    /// Harmonic power normalised within its band, previous frame.
    prev_shape: Vec<f32>,
    shape: Vec<f32>,
    bands: [Band; BANDS],
    /// Kick and snare gates, 0..1.
    kick_gate: f32,
    snare_gate: f32,
    /// `NUM_VOICES × bins`.
    pub mask: Vec<f32>,
}

impl Masks {
    pub fn new(cfg: &VoicesConfig, sr: f32, size: usize, frame_s: f32) -> Masks {
        let bins = size / 2 + 1;
        let time_n = cfg.median_time_frames.clamp(3, MAX_TIME);
        let w = (0..bins)
            .map(|k| {
                let f = k as f32 * sr / size as f32;
                let hats = cfg.hats_low_hz;
                let pos = (f.max(1.0) / BAND_LO_HZ).log2() / (BAND_HI_HZ / BAND_LO_HZ).log2();
                BinW {
                    low: fade_down(f, cfg.kick_top_hz, cfg.bass_top_hz),
                    click: fade_down(f, 2000.0, 2500.0),
                    snare: fade_down(f, hats, hats * 1.4),
                    hat_perc: smooth(hats * 0.85, hats * 1.15, f),
                    hat_harm: smooth(hats, 9_500.0_f32.max(hats * 1.2), f),
                    bass: fade_down(f, cfg.vocal_low_hz, cfg.bass_top_hz * 1.2),
                    vocal: fade_down(f, cfg.vocal_high_hz * 0.8, cfg.vocal_high_hz * 1.2),
                    body: smooth(120.0, 160.0, f),
                    band: ((pos * BANDS as f32).floor().max(0.0) as usize).min(BANDS - 1),
                }
            })
            .collect();
        Masks {
            bins,
            time_n,
            freq_n: cfg.median_freq_bins.clamp(3, MAX_FREQ),
            frame_s,
            gate_tau: cfg.drum_gate_ms / 1000.0,
            bias: [cfg.vocal_bias, cfg.lead_bias, cfg.pad_bias],
            w,
            history: vec![0.0; bins * (time_n + LOW_EXTRA)],
            pos: 0,
            power: vec![0.0; bins],
            left_power: vec![0.0; bins],
            right_power: vec![0.0; bins],
            cross: vec![0.0; bins],
            smooth_total: vec![0.0; bins],
            smooth_cross: vec![0.0; bins],
            lasting: vec![0.0; bins],
            harm: vec![0.0; bins],
            low_base: vec![0.0; bins],
            prev_shape: vec![0.0; bins],
            shape: vec![0.0; bins],
            bands: [Band::default(); BANDS],
            kick_gate: 0.0,
            snare_gate: 0.0,
            mask: vec![0.0; bins * NUM_VOICES],
        }
    }

    pub fn reset(&mut self) {
        for v in [
            &mut self.history,
            &mut self.smooth_total,
            &mut self.smooth_cross,
            &mut self.lasting,
            &mut self.prev_shape,
            &mut self.mask,
        ] {
            v.fill(0.0);
        }
        self.pos = 0;
        self.bands = [Band::default(); BANDS];
        self.kick_gate = 0.0;
        self.snare_gate = 0.0;
    }

    /// Per analyser hop: the drum gates follow the onset detector.
    pub fn hop(&mut self, state: &MusicState, dt: f32) {
        let decay = (-dt / self.gate_tau.max(1e-3)).exp();
        let gate = |s: f32| {
            if s > 0.0 { (0.5 + s).min(1.0) } else { 0.0 }
        };
        self.kick_gate = (self.kick_gate * decay).max(gate(state.onsets.kick));
        self.snare_gate = (self.snare_gate * decay).max(gate(state.onsets.snare));
    }

    pub fn analyse(&mut self, spec: &[Vec<Complex<f32>>; 2]) {
        self.spectra(spec);
        self.medians();
        self.band_weights();
        self.fill_masks();
    }

    fn spectra(&mut self, spec: &[Vec<Complex<f32>>; 2]) {
        let a = coeff(self.frame_s, 0.05);
        let (rise, fall) = (coeff(self.frame_s, 0.5), coeff(self.frame_s, 0.04));
        #[allow(clippy::needless_range_loop)]
        for k in 0..self.bins {
            let (l, r) = (spec[0][k], spec[1][k]);
            let (pl, pr) = (l.norm_sqr(), r.norm_sqr());
            self.left_power[k] = pl;
            self.right_power[k] = pr;
            self.cross[k] = l.re * r.re + l.im * r.im;
            let p = 0.5 * (pl + pr);
            self.power[k] = p;
            let c = if p > self.lasting[k] { rise } else { fall };
            self.lasting[k] += c * (p - self.lasting[k]);
            self.smooth_total[k] += a * (pl + pr - self.smooth_total[k]);
            self.smooth_cross[k] += a * (2.0 * self.cross[k] - self.smooth_cross[k]);
        }
    }

    /// `harm` (0 percussive .. 1 harmonic) and `low_base` (the low end's steady level).
    fn medians(&mut self) {
        let long = self.time_n + LOW_EXTRA;
        let n = self.bins;
        self.history[self.pos * n..(self.pos + 1) * n].copy_from_slice(&self.power);
        let newest = self.pos;
        self.pos = (self.pos + 1) % long;

        // Frequency median: a sorted window slid over the bins (edges repeat).
        let half = self.freq_n / 2;
        let len = 2 * half + 1;
        let mut sorted = [0.0f32; MAX_FREQ + 2];
        let at = |p: &[f32], i: isize| p[i.clamp(0, n as isize - 1) as usize];
        for (j, v) in sorted[..len].iter_mut().enumerate() {
            *v = at(&self.power, j as isize - half as isize);
        }
        sorted[..len].sort_unstable_by(f32::total_cmp);

        let mut times = [0.0f32; MAX_TIME + LOW_EXTRA];
        for k in 0..n {
            if k > 0 {
                let old = at(&self.power, k as isize - 1 - half as isize);
                let new = at(&self.power, (k + half) as isize);
                let i = sorted[..len]
                    .iter()
                    .position(|x| x.total_cmp(&old).is_eq())
                    .unwrap_or(0);
                sorted.copy_within(i + 1..len, i);
                let j = sorted[..len - 1]
                    .iter()
                    .position(|x| x.total_cmp(&new).is_gt())
                    .unwrap_or(len - 1);
                sorted.copy_within(j..len - 1, j + 1);
                sorted[j] = new;
            }
            let freq_median = sorted[half];

            let frames = if self.w[k].low > 0.0 {
                long
            } else {
                self.time_n
            };
            for (j, t) in times[..frames].iter_mut().enumerate() {
                *t = self.history[((newest + long - j) % long) * n + k];
            }
            let time_median = *times[..frames]
                .select_nth_unstable_by(frames / 2, f32::total_cmp)
                .1;
            self.low_base[k] = time_median;
            let ratio = time_median / (freq_median + 1e-12);
            let r2 = (ratio * ratio).min(1e12);
            self.harm[k] = r2 / (r2 + 4.0);
        }
    }

    /// Vocal / lead / pad weights per band, from how the band's harmonic content behaves.
    fn band_weights(&mut self) {
        let mut energy = [0.0f32; BANDS];
        let mut centre = [0.0f32; BANDS];
        for k in 0..self.bins {
            let b = self.w[k].band;
            if self.w[k].low >= 1.0 {
                continue;
            }
            let ph = self.power[k] * self.harm[k];
            let c = (self.smooth_cross[k] / (self.smooth_total[k] + 1e-12)).clamp(0.0, 1.0);
            energy[b] += ph;
            centre[b] += ph * c;
        }
        let mut change = [0.0f32; BANDS];
        for k in 0..self.bins {
            let b = self.w[k].band;
            let ph = self.power[k] * self.harm[k];
            self.shape[k] = if self.w[k].low >= 1.0 || energy[b] <= 1e-9 {
                0.0
            } else {
                ph / energy[b]
            };
            change[b] += 0.5 * (self.shape[k] - self.prev_shape[k]).abs();
        }
        std::mem::swap(&mut self.shape, &mut self.prev_shape);

        let dt = self.frame_s;
        let (fast, slow) = (coeff(dt, 0.025), coeff(dt, 0.2));
        let (long, wander) = (coeff(dt, 0.6), coeff(dt, 0.4));
        let top = energy.iter().copied().fold(0.0f32, f32::max);
        let (mut sum, mut mean) = (0.0f32, [0.0f32; 4]);
        for (b, band) in self.bands.iter_mut().enumerate() {
            let db = 10.0 * (energy[b] + 1e-9).log10();
            let audible = energy[b] > 1e-4 * top && energy[b] > 1e-3;
            if !band.seen {
                *band = Band {
                    seen: audible,
                    db,
                    fast: db,
                    slow: db,
                    centre: 1.0,
                    weights: [0.0, 0.5, 0.5],
                    ..Band::default()
                };
                continue;
            }
            let jump = ((db - band.db - 4.0) / 12.0).clamp(0.0, 1.0);
            band.db = db;
            band.attack = (band.attack * (1.0 - coeff(dt, 0.35))).max(jump);
            // Silence is not syllables: the envelopes are floored under the loudest band.
            let floor = 10.0 * (top * 1e-3 + 1e-9).log10();
            let e = db.max(floor);
            band.fast += fast * (e - band.fast);
            band.slow += slow * (e - band.slow);
            let dev = if audible {
                (band.fast - band.slow).abs()
            } else {
                0.0
            };
            band.modulation += long * (dev - band.modulation);
            if audible {
                if jump == 0.0 {
                    band.wander += wander * (change[b].min(1.0) - band.wander);
                }
                band.centre += wander * (centre[b] / energy[b] - band.centre);
            }
            sum += energy[b];
            for (m, x) in
                mean.iter_mut()
                    .zip([band.modulation, band.wander, band.attack, band.centre])
            {
                *m += energy[b] * x;
            }
        }
        if sum > 0.0 {
            mean = mean.map(|m| m / sum);
        }
        let bias = self.bias;
        let score = |m: f32, w: f32, a: f32, c: f32| {
            let vibrato = smooth(0.035, 0.11, w);
            let syllabic = smooth(1.0, 4.0, m);
            let sustain = (1.0 - 0.6 * syllabic) * (1.0 - vibrato) * (1.0 - smooth(0.1, 0.5, a));
            let v = smooth(0.55, 0.9, c) * (0.9 * vibrato + 0.4 * syllabic) * (1.0 - 0.6 * a);
            let l = 0.1 + 0.8 * a + 0.2 * syllabic * (1.0 - vibrato);
            let p = sustain * (0.6 + 1.2 * (1.0 - c));
            // Squared: a clear winner takes most of the band, so the orbs do not blur together.
            let s = [v * v * bias[0], l * l * bias[1], p * p * bias[2]];
            let total = (s[0] + s[1] + s[2]).max(1e-6);
            s.map(|x| x / total)
        };
        let global = score(mean[0], mean[1], mean[2], mean[3]);
        let a = coeff(dt, 0.2);
        for band in &mut self.bands {
            let own = score(band.modulation, band.wander, band.attack, band.centre);
            for i in 0..3 {
                let target = 0.5 * (own[i] + global[i]);
                band.weights[i] += a * (target - band.weights[i]);
            }
        }
    }

    fn fill_masks(&mut self) {
        let n = self.bins;
        let (gk, gs) = (self.kick_gate, self.snare_gate);
        for k in 0..n {
            let w = self.w[k];
            let mut m = [0.0f32; NUM_VOICES];
            let [wv, wl, wp] = self.bands[w.band].weights;
            let wv = wv / (wv + wl + wp).max(1e-6);
            // Pad is what has lasted (more so when it is wide); the vocal and the lead share the rest.
            let held = (self.lasting[k] / (self.power[k] + 1e-12)).min(1.0);
            let c = self.smooth_cross[k] / (self.smooth_total[k] + 1e-12);
            let wide = 1.0 - smooth(0.55, 0.9, c);
            let pad = (smooth(0.2, 0.7, held) * (0.75 + 0.25 * wide) * (1.0 - wv) * self.bias[2])
                .min(1.0);
            let v = (1.0 - pad) * wv * w.vocal;
            let (wp, wl) = (pad, 1.0 - pad - v);

            if w.low > 0.0 {
                let excess = (1.0 - self.low_base[k] / (self.power[k] + 1e-12)).clamp(0.0, 1.0);
                let kick = gk * (0.25 + 0.75 * excess);
                let snare = (1.0 - kick) * gs * excess * w.body;
                m[KICK] += w.low * kick;
                m[SNARE] += w.low * snare;
                m[BASS] += w.low * (1.0 - kick - snare);
            }
            let mid = 1.0 - w.low;
            if mid > 0.0 {
                let h = self.harm[k];
                let perc = 1.0 - h;
                let kick = perc * gk * 0.6 * w.click;
                let snare = (perc - kick) * gs * w.snare;
                let rest = perc - kick - snare;
                m[KICK] += mid * kick;
                m[SNARE] += mid * snare;
                m[HATS] += mid * rest * w.hat_perc;
                let other = rest * (1.0 - w.hat_perc);
                let hats = h * w.hat_harm;
                m[HATS] += mid * hats;
                let h = h - hats;
                let bass = h * w.bass;
                m[BASS] += mid * bass;
                let h = h - bass;
                m[VOCAL] += mid * (h * v + other * 0.4 * v);
                m[LEAD] += mid * (h * wl + other * (0.6 + 0.4 * wl));
                m[PAD] += mid * (h * wp + other * 0.4 * wp);
            }
            let sum: f32 = m.iter().sum::<f32>().max(1e-6);
            for (voice, x) in m.iter().enumerate() {
                self.mask[voice * n + k] = x / sum;
            }
        }
    }
}
