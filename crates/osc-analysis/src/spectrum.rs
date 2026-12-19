//! Main spectrum: Hann-windowed FFT of the mid signal and the spectral features derived from it.
//!
//! Power is scaled so that a band's power is the mean square of the signal in that band
//! (Parseval): a sine of amplitude A reads A²/2, i.e. `20·log10(A) − 3.01` dB.

use realfft::RealToComplex;
use realfft::num_complex::Complex;
use std::sync::Arc;

use osc_core::NUM_BANDS;

/// Raw (unnormalised) spectral features of one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpectralFrame {
    /// Band power per band. dB re full scale (mean square; floor −140).
    pub band_db: [f32; NUM_BANDS],
    /// Power-weighted mean frequency over the band range. Hz (0 when silent).
    pub centroid_hz: f32,
    /// Frequency below which 85% of the power lies. Hz (0 when silent).
    pub rolloff_hz: f32,
    /// Spectral flatness (geometric/arithmetic mean of power) over the band range. 0..1.
    pub flatness: f32,
}

/// Lowest band level reported. dB.
pub(crate) const DB_FLOOR: f32 = -140.0;

pub(crate) fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos()) as f32)
        .collect()
}

pub(crate) fn power_db(p: f64) -> f32 {
    if p > 0.0 {
        ((10.0 * p.log10()) as f32).max(DB_FLOOR)
    } else {
        DB_FLOOR
    }
}

/// The FFT and its buffers. Allocation-free after construction.
pub(crate) struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    /// Power per bin, scaled as described in the module docs.
    pub(crate) power: Vec<f32>,
    /// Bin range of each band, `[start, end)`.
    pub(crate) band_bins: [(usize, usize); NUM_BANDS],
    /// Bin range covered by all bands.
    pub(crate) range: (usize, usize),
    /// ~⅓-octave bin groups `(band, start, end)` inside each band, for filterbank flux.
    pub(crate) groups: Vec<(usize, usize, usize)>,
    /// `ln(1 + λ·A)` of each group, where A is the group's RMS amplitude ×√2 (1 for a full-scale sine).
    pub(crate) group_level: Vec<f32>,
    bin_hz: f32,
    power_scale: f32,
    compression: f32,
    /// Linear gain applied before the log compression (onset gain normalisation). 1 = none.
    gain: f32,
}

impl Spectrum {
    pub(crate) fn new(
        planner: &mut realfft::RealFftPlanner<f32>,
        size: usize,
        sample_rate: u32,
        band_edges_hz: &[f32],
        compression: f32,
    ) -> Spectrum {
        let fft = planner.plan_fft_forward(size);
        let window = hann(size);
        let sum_w2: f64 = window.iter().map(|&w| f64::from(w) * f64::from(w)).sum();
        let bin_hz = sample_rate as f32 / size as f32;
        let nyq_bin = size / 2;
        let to_bin = |hz: f32| ((hz / bin_hz).round() as usize).clamp(1, nyq_bin);
        let mut band_bins = [(0, 0); NUM_BANDS];
        for (b, w) in band_bins.iter_mut().zip(band_edges_hz.windows(2)) {
            // Every band gets at least one bin, even the narrow sub band.
            let (s, e) = (to_bin(w[0]), to_bin(w[1]));
            *b = (s.min(nyq_bin - 1), e.max(s + 1).min(nyq_bin));
        }
        let range = (band_bins[0].0, band_bins[NUM_BANDS - 1].1);
        let mut groups = Vec::new();
        for (band, &(s, e)) in band_bins.iter().enumerate() {
            let mut start = s;
            for k in s..e {
                // Close a group when the next bin is ⅓ octave above the group's first bin.
                let f0 = (start as f32).max(0.5) * bin_hz;
                if k > start && (k as f32 * bin_hz) >= f0 * 2f32.powf(1.0 / 3.0) {
                    groups.push((band, start, k));
                    start = k;
                }
            }
            groups.push((band, start, e));
        }
        Spectrum {
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            power: vec![0.0; nyq_bin + 1],
            group_level: vec![0.0; groups.len()],
            groups,
            fft,
            window,
            band_bins,
            range,
            bin_hz,
            power_scale: (2.0 / (size as f64 * sum_w2)) as f32,
            compression,
            gain: 1.0,
        }
    }

    pub(crate) fn size(&self) -> usize {
        self.window.len()
    }

    /// Set the gain applied before the log compression of the group levels, so onset flux does not
    /// depend on mastering level (rule 4).
    pub(crate) fn set_gain(&mut self, gain: f32) {
        self.gain = gain;
    }

    /// The gain applied before the log compression.
    pub(crate) fn gain(&self) -> f32 {
        self.gain
    }

    /// Width of one FFT bin. Hz.
    pub(crate) fn bin_hz(&self) -> f32 {
        self.bin_hz
    }

    pub(crate) fn input_mut(&mut self) -> &mut [f32] {
        &mut self.input
    }

    /// Window and transform `input` (filled by the caller via [`Spectrum::input_mut`]), then compute features.
    pub(crate) fn analyse(&mut self) -> SpectralFrame {
        for (x, w) in self.input.iter_mut().zip(&self.window) {
            *x *= w;
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .expect("FFT buffer sizes are fixed at construction");
        for (c, p) in self.output.iter().zip(&mut self.power) {
            *p = c.norm_sqr() * self.power_scale;
        }

        for (lvl, &(_, s, e)) in self.group_level.iter_mut().zip(&self.groups) {
            let ms: f32 = self.power[s..e].iter().sum();
            *lvl = (self.compression * self.gain * (2.0 * ms).sqrt()).ln_1p();
        }

        let mut f = SpectralFrame::default();
        for (db, &(s, e)) in f.band_db.iter_mut().zip(&self.band_bins) {
            *db = power_db(self.power[s..e].iter().map(|&p| f64::from(p)).sum());
        }

        let (s, e) = self.range;
        let bins = &self.power[s..e];
        let total: f64 = bins.iter().map(|&p| f64::from(p)).sum();
        if total > 1e-14 {
            let weighted: f64 = bins
                .iter()
                .enumerate()
                .map(|(i, &p)| f64::from(p) * (s + i) as f64)
                .sum();
            f.centroid_hz = (weighted / total) as f32 * self.bin_hz;
            let target = 0.85 * total;
            let mut acc = 0.0;
            for (i, &p) in bins.iter().enumerate() {
                acc += f64::from(p);
                if acc >= target {
                    f.rolloff_hz = (s + i) as f32 * self.bin_hz;
                    break;
                }
            }
            // Flatness with a tiny relative floor so empty bins don't send the geometric mean to 0.
            let eps = total / bins.len() as f64 * 1e-10;
            let log_mean: f64 =
                bins.iter().map(|&p| (f64::from(p) + eps).ln()).sum::<f64>() / bins.len() as f64;
            f.flatness = (log_mean.exp() / (total / bins.len() as f64)).clamp(0.0, 1.0) as f32;
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDGES: [f32; 8] = [20.0, 60.0, 150.0, 400.0, 2000.0, 6000.0, 12000.0, 20000.0];

    fn spectrum() -> Spectrum {
        Spectrum::new(
            &mut realfft::RealFftPlanner::new(),
            2048,
            48_000,
            &EDGES,
            100.0,
        )
    }

    fn analyse(s: &mut Spectrum, mut signal: impl FnMut(usize) -> f32) -> SpectralFrame {
        for (i, x) in s.input_mut().iter_mut().enumerate() {
            *x = signal(i);
        }
        s.analyse()
    }

    fn sine(freq: f64, amp: f32) -> impl Fn(usize) -> f32 {
        move |i| amp * (std::f64::consts::TAU * freq * i as f64 / 48_000.0).sin() as f32
    }

    #[test]
    fn sine_band_power_is_calibrated() {
        let mut s = spectrum();
        let f = analyse(&mut s, sine(1000.0, 0.5));
        let expect = 20.0 * 0.5f32.log10() - 3.0103;
        assert!((f.band_db[3] - expect).abs() < 0.1, "{:?}", f.band_db);
        // Leakage into the neighbouring bands is at least 60 dB down.
        assert!(f.band_db[2] < expect - 60.0 && f.band_db[4] < expect - 60.0);
        assert!((f.centroid_hz - 1000.0).abs() < 10.0, "{}", f.centroid_hz);
        assert!(f.flatness < 0.01, "{}", f.flatness);
    }

    #[test]
    fn white_noise_is_flat_and_bright() {
        let mut s = spectrum();
        let mut seed = 0x1234_5678u32;
        let f = analyse(&mut s, move |_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32 * 0.5
        });
        // Flatness of a periodogram of white noise is e^−γ ≈ 0.56.
        assert!((f.flatness - 0.56).abs() < 0.06, "{}", f.flatness);
        // Centroid over 20 Hz–20 kHz ≈ 10 kHz; rolloff ≈ 20 + 0.85·19980 Hz.
        assert!(
            (f.centroid_hz - 10_000.0).abs() < 500.0,
            "{}",
            f.centroid_hz
        );
        assert!((f.rolloff_hz - 17_000.0).abs() < 500.0, "{}", f.rolloff_hz);
    }

    #[test]
    fn full_scale_sine_group_level() {
        let mut s = spectrum();
        analyse(&mut s, sine(1500.0, 1.0)); // exactly bin 64, well inside one group
        let peak = s.group_level.iter().cloned().fold(0.0, f32::max);
        assert!((peak - 101f32.ln()).abs() < 0.01, "{peak}");
    }

    #[test]
    fn groups_tile_the_bands() {
        let s = spectrum();
        for (b, &(bs, be)) in s.band_bins.iter().enumerate() {
            let g: Vec<_> = s.groups.iter().filter(|g| g.0 == b).collect();
            assert_eq!(g.first().unwrap().1, bs);
            assert_eq!(g.last().unwrap().2, be);
            assert!(g.windows(2).all(|w| w[0].2 == w[1].1 && w[0].1 < w[0].2));
        }
        // ~3 groups per octave over 20 Hz–20 kHz, fewer at the bottom where a group is one bin.
        assert!((20..=35).contains(&s.groups.len()), "{}", s.groups.len());
    }

    #[test]
    fn every_band_has_bins() {
        let s = spectrum();
        assert!(s.band_bins.iter().all(|&(a, b)| b > a));
        assert_eq!(s.band_bins[0], (1, 3)); // 23.4 and 46.9 Hz
    }
}
