//! Phase 15: splits the music into voices for the Oscilliscape (see [`osc_core::voice`]).
//!
//! A stereo STFT (2048 window, 512 hop at 48 kHz) gets one soft mask per voice and bin ([`masks`]);
//! the masked spectra give the per-voice features ([`stats`]) and are resynthesised into each voice's
//! own wave ([`synth`]). Everything is allocated up front; nothing here reads a clock.
//!
//! Synthesis uses only the newest `2·hop` samples of each frame (a low-latency asymmetric window pair),
//! so the waves lag the input by one hop (10.7 ms) plus the wait for the next frame, not by a window.

mod masks;
mod stats;
mod synth;

use osc_core::config::{NormalisationConfig, VoicesConfig};
use osc_core::{MusicState, NUM_VOICES, VoiceFrame};
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// Window and hop at 48 kHz; scaled with the sample rate like the rest of the analyser.
const FFT_SIZE: usize = 2048;
const HOP: usize = 512;

/// Periodic Hann.
fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
        .collect()
}

/// One-pole coefficient: the share of the gap closed in one step of `dt` seconds.
fn coeff(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau.max(1e-4)).exp()
}

/// The voice separator. Does nothing until enabled.
pub(crate) struct Voices {
    enabled: bool,
    frame: Box<VoiceFrame>,
    sample_rate: f32,
    size: usize,
    hop: usize,
    window: Vec<f32>,
    fwd: Arc<dyn RealToComplex<f32>>,
    fwd_scratch: Vec<Complex<f32>>,
    time_buf: Vec<f32>,
    /// The newest `size` input samples per channel, oldest first.
    input: [Vec<f32>; 2],
    /// Samples of the next hop collected so far, per channel.
    fill: usize,
    next: [Vec<f32>; 2],
    spec: [Vec<Complex<f32>>; 2],
    masks: masks::Masks,
    stats: stats::Stats,
    synth: synth::Synth,
}

impl Voices {
    pub fn new(sample_rate: u32, cfg: &VoicesConfig, norm: &NormalisationConfig) -> Voices {
        let scale = crate::size_scale(sample_rate);
        let sized = |n: usize| ((n as f64 * scale).round() as usize).next_power_of_two();
        let (size, hop) = (sized(FFT_SIZE), sized(HOP));
        let sr = sample_rate as f32;
        let bins = size / 2 + 1;
        let fwd = RealFftPlanner::<f32>::new().plan_fft_forward(size);
        let zero = Complex::new(0.0, 0.0);
        let frame_s = hop as f32 / sr;
        Voices {
            enabled: false,
            frame: Box::default(),
            sample_rate: sr,
            size,
            hop,
            window: hann(size),
            fwd_scratch: vec![zero; fwd.get_scratch_len()],
            fwd,
            time_buf: vec![0.0; size],
            input: std::array::from_fn(|_| vec![0.0; size]),
            fill: 0,
            next: std::array::from_fn(|_| vec![0.0; hop]),
            spec: std::array::from_fn(|_| vec![zero; bins]),
            masks: masks::Masks::new(cfg, sr, size, frame_s),
            stats: stats::Stats::new(cfg, norm, sr, size, frame_s),
            synth: synth::Synth::new(sr, size, hop),
        }
    }

    pub fn set_enabled(&mut self, on: bool) {
        if on != self.enabled {
            self.enabled = on;
            self.reset();
        }
    }

    /// A new song after a long silence: relearn the levels, as the rest of the analyser does.
    pub fn new_song(&mut self) {
        self.stats.reset();
    }

    fn reset(&mut self) {
        *self.frame = VoiceFrame::default();
        self.fill = 0;
        for c in &mut self.input {
            c.fill(0.0);
        }
        self.masks.reset();
        self.stats.reset();
        self.synth.reset();
    }

    pub fn frame(&self) -> &VoiceFrame {
        &self.frame
    }

    /// Each voice's share of the latest frame's spectral power (lab diagnostics). Sums to about 1.
    pub fn energy(&self) -> [f32; NUM_VOICES] {
        self.stats.energy
    }

    /// One hop: `hop` is its stereo-interleaved samples, `state` the hop's finished MusicState.
    pub fn update(&mut self, samples: &[f32], state: &MusicState) {
        if !self.enabled {
            return;
        }
        let dt = (samples.len() / 2) as f32 / self.sample_rate;
        self.stats.hop(&mut self.frame, state, dt);
        self.masks.hop(state, dt);
        for (i, lr) in samples.chunks_exact(2).enumerate() {
            for (ch, &x) in lr.iter().enumerate() {
                self.next[ch][self.fill] = if x.is_finite() {
                    x.clamp(-8.0, 8.0)
                } else {
                    0.0
                };
            }
            self.fill += 1;
            if self.fill == self.hop {
                self.fill = 0;
                let left_over = samples.len() / 2 - 1 - i;
                self.run_frame(state.time - left_over as f64 / f64::from(self.sample_rate));
            }
        }
    }

    /// One STFT frame ending at stream time `end`.
    fn run_frame(&mut self, end: f64) {
        for ch in 0..2 {
            self.input[ch].copy_within(self.hop.., 0);
            self.input[ch][self.size - self.hop..].copy_from_slice(&self.next[ch]);
            for ((t, &x), &w) in self
                .time_buf
                .iter_mut()
                .zip(&self.input[ch])
                .zip(&self.window)
            {
                *t = x * w;
            }
            // Lengths are fixed at construction, so this cannot fail.
            let _ = self.fwd.process_with_scratch(
                &mut self.time_buf,
                &mut self.spec[ch],
                &mut self.fwd_scratch,
            );
        }
        self.masks.analyse(&self.spec);
        self.stats.analyse(&mut self.frame, &self.spec, &self.masks);
        self.synth.run(
            &mut self.frame,
            &self.spec,
            &self.masks,
            &self.stats,
            &self.next,
        );
        self.frame.time = (end - self.hop as f64 / f64::from(self.sample_rate)).max(0.0);
        self.frame.valid = true;
    }
}

#[cfg(test)]
mod tests;
