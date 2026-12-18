//! Sub-bass pitch: harmonic sum on the 8192-point spectrum picks the octave, then a low-passed,
//! window-corrected autocorrelation refines the period (PLAN §2.3).
//!
//! 1. Hann-window the newest `bass_fft_size` mid samples and FFT them.
//! 2. **Harmonic sum**: for candidate f0 on a quarter-bin grid in `[min_hz, max_hz]`, score
//!    `Σ_h |X(h·f0)| / h` over `harmonics` harmonics (1/h weights make the true f0 beat its sub-octaves).
//! 3. **Autocorrelation**: zero the spectrum above `lowpass_hz` and inverse-FFT only the low bins, which
//!    yields the low-passed windowed signal decimated exactly (sample rate ≈ 8·`lowpass_hz`). Its
//!    autocorrelation is divided by the window's own autocorrelation (Boersma 1993) so the peak is unbiased.
//!    The peak nearest the harmonic-sum period is refined by parabolic interpolation.
//! 4. Confidence is the normalised autocorrelation at that peak (1 = perfectly periodic), gated to 0 when
//!    the low band is below the level floor.
//!
//! The estimate describes the centre of the analysis window, i.e. it lags the newest sample by
//! `bass_fft_size / 2` samples (≈85 ms at 48 kHz): see [`SubPitch::latency_s`].

use crate::spectrum::{hann, power_db};
use osc_core::config::SubPitchConfig;
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealToComplex};
use std::sync::Arc;

/// Result of one pitch analysis.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct PitchEstimate {
    /// Hz; 0 when below `min_conf`.
    pub hz: f32,
    /// 0..1.
    pub conf: f32,
}

pub(crate) struct SubPitch {
    fft: Arc<dyn RealToComplex<f32>>,
    ifft: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    spec: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    low: Vec<Complex<f32>>,
    low_scratch: Vec<Complex<f32>>,
    decimated: Vec<f32>,
    /// Autocorrelation of the decimated window, per lag.
    window_acf: Vec<f32>,
    mag: Vec<f32>,
    sample_rate: f32,
    dec_rate: f32,
    bin_hz: f32,
    lowpass_bin: usize,
    cfg: SubPitchConfig,
    floor_db: f32,
    power_scale: f32,
}

impl SubPitch {
    pub(crate) fn new(
        planner: &mut realfft::RealFftPlanner<f32>,
        size: usize,
        sample_rate: u32,
        cfg: &SubPitchConfig,
        floor_db: f32,
    ) -> SubPitch {
        let sr = sample_rate as f32;
        let bin_hz = sr / size as f32;
        // Decimated length: smallest power of two whose rate is ≥ 8 × the low-pass.
        let m = ((size as f32 * 8.0 * cfg.lowpass_hz / sr).ceil() as usize)
            .next_power_of_two()
            .clamp(64, size);
        let dec_rate = sr * m as f32 / size as f32;
        let fft = planner.plan_fft_forward(size);
        let ifft = planner.plan_fft_inverse(m);
        let window = hann(size);
        let stride = size / m;
        let dw: Vec<f32> = (0..m).map(|i| window[i * stride]).collect();
        let max_lag = (2.0 * dec_rate / cfg.min_hz).ceil() as usize + 2;
        let window_acf = (0..=max_lag.min(m - 1))
            .map(|lag| (0..m - lag).map(|n| dw[n] * dw[n + lag]).sum())
            .collect();
        let sum_w2: f64 = window.iter().map(|&w| f64::from(w * w)).sum();
        SubPitch {
            input: fft.make_input_vec(),
            spec: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            low: ifft.make_input_vec(),
            low_scratch: ifft.make_scratch_vec(),
            decimated: ifft.make_output_vec(),
            mag: vec![0.0; size / 2 + 1],
            fft,
            ifft,
            window,
            window_acf,
            sample_rate: sr,
            dec_rate,
            bin_hz,
            lowpass_bin: ((cfg.lowpass_hz / bin_hz) as usize).min(m / 2 - 1),
            cfg: cfg.clone(),
            floor_db,
            power_scale: (2.0 / (size as f64 * sum_w2)) as f32,
        }
    }

    pub(crate) fn size(&self) -> usize {
        self.window.len()
    }

    /// How far the estimate lags the newest sample. Seconds.
    pub(crate) fn latency_s(&self) -> f64 {
        self.size() as f64 / 2.0 / f64::from(self.sample_rate)
    }

    pub(crate) fn input_mut(&mut self) -> &mut [f32] {
        &mut self.input
    }

    /// Interpolated magnitude at `hz`.
    fn mag_at(&self, hz: f32) -> f32 {
        let x = hz / self.bin_hz;
        let i = x as usize;
        if i + 1 >= self.mag.len() {
            return 0.0;
        }
        let t = x - i as f32;
        self.mag[i] * (1.0 - t) + self.mag[i + 1] * t
    }

    /// Window-corrected autocorrelation of the decimated signal at an integer lag.
    fn acf(&self, lag: usize) -> f32 {
        let y = &self.decimated;
        let r: f32 = (0..y.len() - lag).map(|i| y[i] * y[i + lag]).sum();
        r / self.window_acf[lag]
    }

    /// Highest autocorrelation peak within ±8% of `lag0`, parabolically interpolated:
    /// `(fractional lag, peak value)`. `None` if the range is outside the computed lags.
    fn refine(&self, lag0: f32) -> Option<(f32, f32)> {
        let lo = ((lag0 / 1.08).floor() as usize).max(2);
        let hi = ((lag0 * 1.08).ceil() as usize).min(self.window_acf.len() - 2);
        if lo > hi {
            return None;
        }
        let (mut peak_lag, mut peak) = (lo, f32::NEG_INFINITY);
        for lag in lo..=hi {
            let r = self.acf(lag);
            if r > peak {
                (peak_lag, peak) = (lag, r);
            }
        }
        let (ra, rb) = (self.acf(peak_lag - 1), self.acf(peak_lag + 1));
        let denom = ra - 2.0 * peak + rb;
        let shift = if denom < 0.0 {
            (0.5 * (ra - rb) / denom).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        Some((peak_lag as f32 + shift, peak - 0.25 * (ra - rb) * shift))
    }

    pub(crate) fn analyse(&mut self) -> PitchEstimate {
        for (x, w) in self.input.iter_mut().zip(&self.window) {
            *x *= w;
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.spec, &mut self.scratch)
            .expect("fixed sizes");

        // Level gate on the low band.
        let low_power: f64 = self.spec[1..=self.lowpass_bin]
            .iter()
            .map(|c| f64::from(c.norm_sqr() * self.power_scale))
            .sum();
        if power_db(low_power) < self.floor_db {
            return PitchEstimate::default();
        }

        // 2. Harmonic sum.
        for (m, c) in self.mag.iter_mut().zip(&self.spec) {
            *m = c.norm();
        }
        let step = self.bin_hz / 4.0;
        let (mut best_f, mut best_score) = (0.0f32, f32::NEG_INFINITY);
        let mut f = self.cfg.min_hz;
        while f <= self.cfg.max_hz {
            let score: f32 = (1..=self.cfg.harmonics.max(1))
                .map(|h| self.mag_at(f * h as f32) / h as f32)
                .sum();
            if score > best_score {
                (best_f, best_score) = (f, score);
            }
            f += step;
        }

        // 3. Low-passed, decimated autocorrelation.
        self.low.fill(Complex::new(0.0, 0.0));
        self.low[1..=self.lowpass_bin].copy_from_slice(&self.spec[1..=self.lowpass_bin]);
        self.ifft
            .process_with_scratch(&mut self.low, &mut self.decimated, &mut self.low_scratch)
            .expect("fixed sizes, DC and Nyquist are zero");
        let r0 = self.acf(0);
        if r0 <= 0.0 {
            return PitchEstimate::default();
        }
        let lag0 = self.dec_rate / best_f;
        let Some((mut lag, mut peak_val)) = self.refine(lag0) else {
            return PitchEstimate::default();
        };
        // The harmonic sum can land an octave high when the fundamental is weak or missing;
        // the autocorrelation settles it: prefer the sub-octave period if it is clearly more periodic.
        if let Some((lag2, val2)) = self.refine(2.0 * lag0) {
            if val2 > peak_val + 0.2 * r0 {
                (lag, peak_val) = (lag2, val2);
            }
        }
        let conf = (peak_val / r0).clamp(0.0, 1.0);
        let hz = self.dec_rate / lag;
        if conf < self.cfg.min_conf
            || !(self.cfg.min_hz * 0.9..=self.cfg.max_hz * 1.1).contains(&hz)
        {
            return PitchEstimate { hz: 0.0, conf };
        }
        PitchEstimate { hz, conf }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn cfg() -> SubPitchConfig {
        SubPitchConfig {
            min_hz: 25.0,
            max_hz: 200.0,
            harmonics: 5,
            min_conf: 0.3,
            lowpass_hz: 300.0,
        }
    }

    fn estimate(mut signal: impl FnMut(f64) -> f64) -> PitchEstimate {
        let mut p = SubPitch::new(
            &mut realfft::RealFftPlanner::new(),
            8192,
            48_000,
            &cfg(),
            -80.0,
        );
        for (i, x) in p.input_mut().iter_mut().enumerate() {
            *x = signal(i as f64 / 48_000.0) as f32;
        }
        p.analyse()
    }

    #[test]
    fn pure_sines_within_0_1_hz() {
        for f in [30.0, 40.0, 45.0, 55.0, 63.3, 80.0, 120.0, 180.0] {
            let e = estimate(|t| 0.5 * (TAU * f * t).sin());
            assert!((f64::from(e.hz) - f).abs() < 0.1, "{f}: {e:?}");
            assert!(e.conf > 0.95, "{f}: {e:?}");
        }
    }

    #[test]
    fn saw_like_reese_finds_fundamental_not_harmonic() {
        // Five harmonics with 1/h amplitudes, two slightly detuned voices.
        let e = estimate(|t| {
            (1..=5)
                .map(|h| {
                    let h = f64::from(h);
                    (0.3 / h) * ((TAU * 43.0 * h * t).sin() + (TAU * 43.4 * h * t).sin())
                })
                .sum()
        });
        assert!((e.hz - 43.2).abs() < 0.5, "{e:?}");
    }

    #[test]
    fn missing_fundamental_is_recovered() {
        let e = estimate(|t| 0.3 * ((TAU * 100.0 * t).sin() + (TAU * 150.0 * t).sin()));
        assert!((e.hz - 50.0).abs() < 0.5, "{e:?}");
    }

    #[test]
    fn noise_and_silence_have_no_pitch() {
        assert_eq!(estimate(|_| 0.0), PitchEstimate::default());
        let mut seed = 0x9e37_79b9u32;
        let e = estimate(move |_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f64 / u32::MAX as f64 - 0.5) * 0.5
        });
        assert!(e.conf < 0.5, "{e:?}");
    }
}
