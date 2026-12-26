//! A picture for each eye: see [`osc_core::stereo`]. Here: that this crate's camera follows it.

pub use osc_core::stereo::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::View;
    use osc_core::cathedral::CathedralState;
    use osc_core::config::StereoMode;

    /// Where a point `ahead` metres in front of the head lands in each picture, -1..1.
    fn seen(mode: StereoMode, strength: f32, ahead: f32) -> [f32; 2] {
        let stereo = Stereo {
            mode,
            strength,
            screen: 4.0,
        };
        let head = View::camera(&CathedralState::default(), 1.5);
        let p: [f32; 3] = std::array::from_fn(|i| head.eye[i] + head.fwd[i] * ahead);
        [0, 1].map(|i| {
            let m = head
                .for_eye(stereo.eye(i, head.tan[0]), stereo.screen)
                .view_proj();
            let c = |r: usize| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r];
            c(0) / c(3)
        })
    }

    #[test]
    fn near_things_stand_out_and_far_ones_lie_behind() {
        for mode in [
            StereoMode::Parallel,
            StereoMode::SideBySide,
            StereoMode::TopBottom,
        ] {
            let gap = |z| {
                let [left, right] = seen(mode, 1.0, z);
                right - left
            };
            assert!(gap(4.0).abs() < 1e-5, "at the screen: {}", gap(4.0));
            assert!(gap(1.5) < -0.01, "in front: {}", gap(1.5));
            // The far limit, in halves of the width.
            assert!((gap(1e5) - 2.0 * COMFORT).abs() < 1e-4, "{}", gap(1e5));
        }
        // Swapped for crossed eyes.
        let [a, b] = seen(StereoMode::CrossEye, 1.0, 1e5);
        assert!(b < a);
        // Stronger is deeper.
        let far = |s| {
            let [l, r] = seen(StereoMode::Parallel, s, 1e5);
            r - l
        };
        assert!(far(0.05) > 0.0 && far(0.05) < far(1.0) && far(1.0) < far(5.0));
    }
}
