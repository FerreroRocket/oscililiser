//! Resynthesis: inverse FFT of each masked spectrum, overlap-add of the newest two hops of the frame,
//! decimation and slow peak scaling into the [`VoiceFrame`] waves.

use super::hann;
use super::masks::Masks;
use super::stats::Stats;
use osc_core::{NUM_VOICES, VOICE_WAVE_LEN, VoiceFrame};
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner};
use std::sync::Arc;

/// Decimation at 48 kHz by voice index. The masks of bass and kick are band-limited well below the
/// 3 kHz Nyquist this leaves them, those of vocal, lead and pad below 12 kHz, so no extra filter.
const DECIMATE: [usize; NUM_VOICES] = [8, 8, 1, 1, 2, 2, 2];

pub(super) struct Synth {
    size: usize,
    hop: usize,
    inv: Arc<dyn ComplexToReal<f32>>,
    scratch: Vec<Complex<f32>>,
    spec: Vec<Complex<f32>>,
    time: Vec<f32>,
    /// Synthesis window over the frame's last `2·hop` samples: together with the analysis Hann it makes
    /// a `2·hop` Hann, which overlap-adds to 1.
    window: Vec<f32>,
    /// Second half of each voice's last segment, waiting for the next: `voice × channel × hop`.
    tail: Vec<f32>,
    block: [Vec<f32>; 2],
    factor: [usize; NUM_VOICES],
    peak: [f32; NUM_VOICES],
    mix_peak: f32,
    fall: f32,
    rate: [f32; NUM_VOICES],
}

impl Synth {
    pub fn new(sr: f32, size: usize, hop: usize) -> Synth {
        let inv = RealFftPlanner::<f32>::new().plan_fft_inverse(size);
        let zero = Complex::new(0.0, 0.0);
        let analysis = hann(size);
        let window = hann(2 * hop)
            .iter()
            .zip(&analysis[size - 2 * hop..])
            .map(|(&p, &a)| p / a / size as f32)
            .collect();
        let factor = DECIMATE.map(|d| (d * hop / super::HOP).clamp(1, hop));
        Synth {
            size,
            hop,
            scratch: vec![zero; inv.get_scratch_len()],
            spec: vec![zero; size / 2 + 1],
            time: vec![0.0; size],
            inv,
            window,
            tail: vec![0.0; NUM_VOICES * 2 * hop],
            block: std::array::from_fn(|_| vec![0.0; hop]),
            factor,
            peak: [0.0; NUM_VOICES],
            mix_peak: 0.0,
            fall: (-(hop as f32) / sr / 3.0).exp(),
            rate: factor.map(|d| sr / d as f32),
        }
    }

    pub fn reset(&mut self) {
        self.tail.fill(0.0);
        self.peak = [0.0; NUM_VOICES];
        self.mix_peak = 0.0;
    }

    pub fn run(
        &mut self,
        frame: &mut VoiceFrame,
        spec: &[Vec<Complex<f32>>; 2],
        masks: &Masks,
        stats: &Stats,
        input: &[Vec<f32>; 2],
    ) {
        frame.rate = self.rate;
        let loudest = input.iter().flatten().fold(0.0f32, |a, &x| a.max(x.abs()));
        self.mix_peak = loudest.max(self.mix_peak * self.fall);
        let (hop, bins) = (self.hop, spec[0].len());
        for v in 0..NUM_VOICES {
            // An absent voice with next to no energy costs no inverse FFT.
            let absent = frame.voices[v].presence == 0.0 && stats.energy[v] < 2e-3;
            let mask = &masks.mask[v * bins..(v + 1) * bins];
            #[allow(clippy::needless_range_loop)]
            for ch in 0..2 {
                let tail = &mut self.tail[(v * 2 + ch) * hop..(v * 2 + ch + 1) * hop];
                if absent {
                    self.block[ch].copy_from_slice(tail);
                    tail.fill(0.0);
                    continue;
                }
                for ((y, &x), &m) in self.spec.iter_mut().zip(&spec[ch]).zip(mask) {
                    *y = x * m;
                }
                self.spec[0] = Complex::new(0.0, 0.0);
                self.spec[bins - 1].im = 0.0;
                // Lengths are fixed at construction and DC/Nyquist are real, so this cannot fail.
                let _ = self.inv.process_with_scratch(
                    &mut self.spec,
                    &mut self.time,
                    &mut self.scratch,
                );
                let seg = &self.time[self.size - 2 * hop..];
                for i in 0..hop {
                    self.block[ch][i] = tail[i] + seg[i] * self.window[i];
                    tail[i] = seg[hop + i] * self.window[hop + i];
                }
            }
            let now = self
                .block
                .iter()
                .flatten()
                .fold(0.0f32, |a, &x| a.max(x.abs()));
            self.peak[v] = now.max(self.peak[v] * self.fall);
            // Never amplify what is far below the mix, or near silence.
            let gain = 1.0 / self.peak[v].max(0.1 * self.mix_peak).max(0.02);
            let d = self.factor[v];
            let n = (hop / d).min(VOICE_WAVE_LEN);
            for (ch, wave) in [&mut frame.left[v], &mut frame.right[v]]
                .into_iter()
                .enumerate()
            {
                wave.copy_within(n.., 0);
                let new = &mut wave[VOICE_WAVE_LEN - n..];
                let from = hop / d - n;
                for (i, out) in new.iter_mut().enumerate() {
                    let x = self.block[ch][(from + i) * d] * gain;
                    *out = if x.is_finite() {
                        x.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
        }
    }
}
