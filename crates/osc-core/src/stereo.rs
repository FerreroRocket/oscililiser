//! A picture for each eye: where they go, and how far apart the eyes are.
//!
//! Both eyes look the same way (no toe-in, which would tilt the edges against each other), and their pictures
//! are shifted so that they agree at `screen` metres. Shared by the visualiser and the Cathedral.

use crate::config::StereoMode;

/// Share of the picture's width by which the two eyes' pictures of something infinitely far away differ, at
/// strength 1. On a 100 inch screen that is 5.5 cm, less than the eyes are apart.
pub const COMFORT: f32 = 0.025;

/// What to draw for the eyes (`cathedral.stereo…`, `render.stereo…`).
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

    /// [`Stereo::aspect`] of the pictures in this window.
    pub fn view(&self, window: [u32; 2]) -> f32 {
        self.aspect(window, places(self.mode, window)[0])
    }

    /// `steps` stronger or weaker: a quarter more each, so that small and huge strengths are equally easy to set.
    pub fn deeper(self, steps: i32) -> Stereo {
        Stereo {
            strength: (self.strength * 1.25f32.powi(steps)).clamp(0.05, 5.0),
            ..self
        }
    }

    /// For people.
    pub fn describe(&self) -> String {
        let how = match self.mode {
            StereoMode::Off => return "3D off".into(),
            StereoMode::CrossEye => "cross-eye",
            StereoMode::Parallel => "parallel view",
            StereoMode::SideBySide => "side by side, squeezed (3D projector)",
            StereoMode::TopBottom => "top and bottom, squeezed (3D projector)",
        };
        format!("3D: {how}, strength {:.0} %", self.strength * 100.0)
    }

    /// How far things infinitely far away move to the right in picture `i`, in halves of its width (< 0: left).
    pub fn far(&self, i: usize) -> f32 {
        let side = match (self.mode, i) {
            (StereoMode::Off, _) => return 0.0,
            // Crossed eyes: the left one looks at the right picture.
            (StereoMode::CrossEye, 0) => 1.0,
            (StereoMode::CrossEye, _) => -1.0,
            (_, 0) => -1.0,
            _ => 1.0,
        };
        side * COMFORT * self.strength.clamp(0.0, 5.0)
    }

    /// How far to the right of the middle the eye of picture `i` is, m (< 0: left). `tan` = half the picture's
    /// width at 1 m.
    pub fn eye(&self, i: usize, tan: f32) -> f32 {
        self.far(i) * self.screen.clamp(1.0, 30.0) * tan
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
