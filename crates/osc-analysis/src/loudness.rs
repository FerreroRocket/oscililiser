//! Short-term loudness: ITU-R BS.1770 K-weighting and a sliding mean square (PLAN §2.3).
//!
//! The two K-weighting biquads (high shelf + RLB high-pass) are designed for any sample rate from the
//! standard's analog prototypes (libebur128's derivation), so 44.1 kHz and 48 kHz agree to 0.003 dB.
//! These constants define the standard; they are not tunables.

use std::f64::consts::PI;

/// Direct-form-I biquad, f64 state.
#[derive(Debug, Clone, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Biquad {
        Biquad {
            b: [b[0] / a[0], b[1] / a[0], b[2] / a[0]],
            a: [a[1] / a[0], a[2] / a[0]],
            ..Default::default()
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

fn k_weighting(sample_rate: f64) -> [Biquad; 2] {
    // Stage 1: high shelf, +4 dB above ~1.7 kHz (head acoustics). Derivation as in libebur128;
    // reproduces the BS.1770 48 kHz coefficients exactly.
    let (fc, g, q) = (
        1_681.974_450_955_533,
        3.999_843_853_973_347,
        0.707_175_236_955_419_6,
    );
    let k = (PI * fc / sample_rate).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let shelf = Biquad::new(
        [
            vh + vb * k / q + k * k,
            2.0 * (k * k - vh),
            vh - vb * k / q + k * k,
        ],
        [
            1.0 + k / q + k * k,
            2.0 * (k * k - 1.0),
            1.0 - k / q + k * k,
        ],
    );
    // Stage 2: RLB high-pass at ~38 Hz.
    let (fc, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
    let k = (PI * fc / sample_rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Biquad::new(
        [a0, -2.0 * a0, a0],
        [a0, 2.0 * (k * k - 1.0), 1.0 - k / q + k * k],
    );
    [shelf, hp]
}

/// Lowest loudness reported. LUFS.
pub(crate) const LUFS_FLOOR: f32 = -70.0;

/// K-weighted stereo loudness over a sliding window of whole hops.
#[derive(Debug, Clone)]
pub(crate) struct Loudness {
    filters: [[Biquad; 2]; 2],
    /// Sum of K-weighted squares over both channels in the current hop.
    hop_acc: f64,
    hop_len: usize,
    /// Per-hop mean squares (channel sum) over the window.
    hops: Vec<f64>,
    pos: usize,
}

impl Loudness {
    pub(crate) fn new(sample_rate: u32, hop: usize, window_s: f32) -> Loudness {
        let sr = f64::from(sample_rate);
        let n = ((f64::from(window_s) * sr / hop as f64).round() as usize).max(1);
        Loudness {
            filters: [k_weighting(sr), k_weighting(sr)],
            hop_acc: 0.0,
            hop_len: 0,
            hops: vec![0.0; n],
            pos: 0,
        }
    }

    /// Feed one stereo frame.
    #[inline]
    pub(crate) fn push(&mut self, l: f32, r: f32) {
        for (ch, x) in [l, r].into_iter().enumerate() {
            let [s, h] = &mut self.filters[ch];
            let y = h.run(s.run(f64::from(x)));
            self.hop_acc += y * y;
        }
        self.hop_len += 1;
    }

    /// Close the current hop and return the windowed loudness. LUFS, ≥ `LUFS_FLOOR`.
    pub(crate) fn end_hop(&mut self) -> f32 {
        let ms = self.hop_acc / self.hop_len.max(1) as f64;
        self.hop_acc = 0.0;
        self.hop_len = 0;
        self.hops[self.pos] = ms;
        self.pos = (self.pos + 1) % self.hops.len();
        let mean = self.hops.iter().sum::<f64>() / self.hops.len() as f64;
        if mean <= 0.0 {
            return LUFS_FLOOR;
        }
        ((-0.691 + 10.0 * mean.log10()) as f32).max(LUFS_FLOOR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(sr: u32, freq: f64, amp: f32) -> f32 {
        let mut l = Loudness::new(sr, 256, 0.4);
        let mut lufs = LUFS_FLOOR;
        let n = sr as usize; // 1 s
        for i in 0..n {
            let x = amp * (2.0 * PI * freq * i as f64 / f64::from(sr)).sin() as f32;
            l.push(x, x);
            if i % 256 == 255 {
                lufs = l.end_hop();
            }
        }
        lufs
    }

    /// BS.1770 calibration: a 997 Hz stereo sine at amplitude A reads 20·log10(A) LUFS (within 0.1 dB).
    #[test]
    fn calibrated_at_1khz() {
        for sr in [44_100, 48_000] {
            let v = measure(sr, 997.0, 0.1);
            assert!((v - -20.0).abs() < 0.1, "{sr}: {v}");
        }
    }

    /// The RLB high-pass removes deep sub: 20 Hz reads ~14 dB lower than 1 kHz.
    #[test]
    fn rolls_off_sub() {
        assert!(measure(48_000, 20.0, 0.1) < -30.0);
    }

    #[test]
    fn silence_is_floor() {
        let mut l = Loudness::new(48_000, 256, 0.4);
        for _ in 0..256 {
            l.push(0.0, 0.0);
        }
        assert_eq!(l.end_hop(), LUFS_FLOOR);
    }
}
