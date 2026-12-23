//! A picture for each eye: where they go, and how far apart the eyes are.
//!
//! Both eyes look the same way (no toe-in, which would tilt the edges against each other), and their pictures
//! are shifted so that they agree at `screen` metres.

use osc_core::config::StereoMode;

/// Share of the picture's width by which the two eyes' pictures of something infinitely far away differ, at
/// strength 1. On a 100 inch screen that is 5.5 cm, less than the eyes are apart.
const COMFORT: f32 = 0.025;

/// What to draw for the eyes (`cathedral.stereo`, `stereo_strength`, `stereo_screen_m`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stereo {
    /// How the two pictures are arranged.
    pub mode: StereoMode,
    /// 1 = comfortable.
    pub strength: f32,
    /// What is this far away appears at the screen. m.
    pub screen: f32,
}

impl Default for Stereo {
    fn default() -> Self {
        Stereo {
            mode: StereoMode::Off,
            strength: 1.0,
            screen: 4.0,
        }
    }
}

/// One eye's picture: x, y, width, height in the window, px.
pub type Place = [u32; 4];

/// Where the pictures go in a window; one when there is no 3D. The first is the left (or upper) one.
pub fn places(mode: StereoMode, [w, h]: [u32; 2]) -> Vec<Place> {
    let (half_w, half_h) = ((w / 2).max(1), (h / 2).max(1));
    match mode {
        StereoMode::Off => vec![[0, 0, w, h]],
        StereoMode::TopBottom => vec![[0, 0, w, half_h], [0, h - half_h, w, half_h]],
        _ => vec![[0, 0, half_w, h], [w - half_w, 0, half_w, h]],
    }
}

impl Stereo {
    /// Width by height of what an eye sees: a squeezed picture will be stretched to the whole window again.
    pub fn aspect(&self, [w, h]: [u32; 2], place: Place) -> f32 {
        match self.mode {
            StereoMode::CrossEye | StereoMode::Parallel => place[2] as f32 / place[3] as f32,
            _ => w as f32 / h as f32,
        }
    }

    /// How far to the right of the middle the eye of picture `i` is, m (< 0: left). `tan` = half the picture's
    /// width at 1 m.
    pub fn eye(&self, i: usize, tan: f32) -> f32 {
        let side = match (self.mode, i) {
            (StereoMode::Off, _) => return 0.0,
            // Crossed eyes: the left one looks at the right picture.
            (StereoMode::CrossEye, 0) => 1.0,
            (StereoMode::CrossEye, _) => -1.0,
            (_, 0) => -1.0,
            _ => 1.0,
        };
        side * COMFORT * self.strength.clamp(0.0, 5.0) * self.screen.clamp(1.0, 30.0) * tan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::View;
    use osc_core::cathedral::CathedralState;

    #[test]
    fn the_places_fill_the_window() {
        assert_eq!(places(StereoMode::Off, [1920, 1080]), [[0, 0, 1920, 1080]]);
        for mode in [
            StereoMode::CrossEye,
            StereoMode::Parallel,
            StereoMode::SideBySide,
        ] {
            let half = [[0, 0, 960, 1080], [960, 0, 960, 1080]];
            assert_eq!(places(mode, [1920, 1080]), half);
        }
        let rows = [[0, 0, 1920, 540], [0, 540, 1920, 540]];
        assert_eq!(places(StereoMode::TopBottom, [1920, 1080]), rows);
        // Odd or tiny windows stay inside.
        for size in [[1, 1], [3, 5], [1921, 1081]] {
            for mode in [StereoMode::SideBySide, StereoMode::TopBottom] {
                for [x, y, w, h] in places(mode, size) {
                    assert!(w > 0 && h > 0 && x + w <= size[0] && y + h <= size[1]);
                }
            }
        }
    }

    #[test]
    fn squeezed_pictures_keep_the_windows_shape() {
        let at = |mode, size| {
            let s = Stereo {
                mode,
                ..Default::default()
            };
            s.aspect(size, places(mode, size)[0])
        };
        assert_eq!(at(StereoMode::SideBySide, [1920, 1080]), 16.0 / 9.0);
        assert_eq!(at(StereoMode::TopBottom, [1920, 1080]), 16.0 / 9.0);
        // Nearly square on a 21:9 screen.
        assert!((at(StereoMode::CrossEye, [3440, 1440]) - 1720.0 / 1440.0).abs() < 1e-6);
    }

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
