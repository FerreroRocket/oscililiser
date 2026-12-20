//! Small pure helpers: hashing, value noise, angles and vectors.

use osc_core::rig::Vec3;
use osc_core::scene::Rgb;

/// SplitMix64 finaliser.
pub(crate) fn hash(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Hash of two values.
pub(crate) fn hash2(a: u64, b: u64) -> u64 {
    hash(a ^ hash(b.wrapping_add(0x5851_F42D_4C95_7F2D)))
}

/// A hash mapped to 0..1.
pub(crate) fn unit(h: u64) -> f32 {
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Smooth 1D value noise, -1..1, continuous in `x` (C1: smoothstep between lattice values).
pub(crate) fn vnoise(seed: u64, x: f64) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let i = x.floor();
    let f = (x - i) as f32;
    let k = i as i64 as u64;
    let a = unit(hash2(seed, k)) * 2.0 - 1.0;
    let b = unit(hash2(seed, k.wrapping_add(1))) * 2.0 - 1.0;
    let s = f * f * (3.0 - 2.0 * f);
    a + (b - a) * s
}

/// `x` if finite, clamped to `lo..=hi`; else `or`.
pub(crate) fn fin(x: f32, lo: f32, hi: f32) -> f32 {
    if x.is_finite() {
        x.clamp(lo, hi)
    } else {
        lo.max(0.0).min(hi)
    }
}

/// Wrap an angle to -π..π.
pub(crate) fn wrap_pi(x: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    if !x.is_finite() {
        return 0.0;
    }
    (x + PI).rem_euclid(TAU) - PI
}

/// Direction from pan (azimuth; 0 = towards the viewer, −z; +π/2 = +x) and tilt (elevation; +π/2 = up).
pub(crate) fn dir_from(pan: f32, tilt: f32) -> Vec3 {
    let (sp, cp) = pan.sin_cos();
    let (st, ct) = tilt.sin_cos();
    [ct * sp, st, -ct * cp]
}

/// Pan and tilt that aim from `from` at `to`.
pub(crate) fn aim_at(from: Vec3, to: Vec3) -> (f32, f32) {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let h = (d[0] * d[0] + d[2] * d[2]).sqrt();
    (d[0].atan2(-d[2]), d[1].atan2(h.max(1e-6)))
}

/// Push a colour's saturation by `k` (1 = unchanged, 0 = grey) around its luminance.
pub(crate) fn saturate(c: Rgb, k: f32) -> Rgb {
    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    [
        (l + (c[0] - l) * k).max(0.0),
        (l + (c[1] - l) * k).max(0.0),
        (l + (c[2] - l) * k).max(0.0),
    ]
}

/// Sanitise a colour (finite, ≥ 0, ≤ 16).
pub(crate) fn fin_rgb(c: Rgb) -> Rgb {
    [
        fin(c[0], 0.0, 16.0),
        fin(c[1], 0.0, 16.0),
        fin(c[2], 0.0, 16.0),
    ]
}

/// Ping-pong position of `step` over `n` places (0,1,..,n−1,n−2,..,1,0,..).
pub(crate) fn pingpong(step: u64, n: usize) -> usize {
    if n <= 1 {
        return 0;
    }
    let period = 2 * (n as u64 - 1);
    let k = (step % period) as usize;
    if k < n { k } else { period as usize - k }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pingpong_walks_both_ways() {
        let v: Vec<usize> = (0..8).map(|s| pingpong(s, 4)).collect();
        assert_eq!(v, [0, 1, 2, 3, 2, 1, 0, 1]);
        assert_eq!(pingpong(5, 1), 0);
    }

    #[test]
    fn aim_round_trips() {
        for (p, t) in [(0.3f32, -0.8f32), (-1.2, 0.4), (2.9, 0.1)] {
            let d = dir_from(p, t);
            let (p2, t2) = aim_at([0.0; 3], d);
            assert!(wrap_pi(p2 - p).abs() < 1e-4 && (t2 - t).abs() < 1e-4);
        }
    }

    #[test]
    fn noise_is_continuous_and_bounded() {
        let mut prev = vnoise(7, 0.0);
        for i in 1..2000 {
            let x = vnoise(7, i as f64 * 0.01);
            assert!((-1.0..=1.0).contains(&x));
            assert!((x - prev).abs() < 0.05);
            prev = x;
        }
    }
}
