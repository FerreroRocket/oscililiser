//! Stereoscopic 3D: where things are in depth.
//!
//! The stage, the vector rig and the Oscilliscape have real positions; an [`Eye`] looks at them from beside the
//! camera. The scope and its zigzags, ghosts and lasers are flat, so every piece gets a [`Layer`] that says how
//! far away it is. Depths are shares of the way from the eyes to the scope's glass.

use crate::trace::Segment;

/// How much nearer the trace comes at the top and bottom of the picture: loud peaks reach out.
const RELIEF: f32 = 0.45;
/// Lasers start this near and end this far, `RAY_REACH` picture heights from their projector.
const RAY_NEAR: f32 = 0.6;
const RAY_FAR: f32 = 1.5;
const RAY_REACH: f32 = 1.2;

/// One eye.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Eye {
    /// How far things infinitely far away move to the right, in halves of the picture's width.
    pub far: f32,
    /// The depth that appears at the screen, as a share of the way to the scope.
    pub screen: f32,
}

impl Eye {
    /// How far something at `depth` moves to the right in a picture `width` px wide.
    fn shift(&self, depth: f32, width: f32) -> f32 {
        self.far * 0.5 * width * (1.0 - self.screen / depth.max(0.05))
    }
}

/// How far away flat pieces are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Layer {
    /// A trace whose peaks reach out; the factor puts the whole of it nearer or further.
    Relief(f32),
    /// All at one depth.
    Flat(f32),
    /// Light from a projector at this point (px), going away from the viewer.
    Ray([f32; 2]),
}

impl Layer {
    fn depth(self, [x, y]: [f32; 2], height: f32) -> f32 {
        match self {
            Layer::Relief(at) => {
                let loud = ((2.0 * y / height - 1.0).abs()).min(1.0);
                at * (1.0 - RELIEF * loud)
            }
            Layer::Flat(at) => at,
            Layer::Ray(o) => {
                let gone = ((x - o[0]).powi(2) + (y - o[1]).powi(2)).sqrt() / (RAY_REACH * height);
                RAY_NEAR + (RAY_FAR - RAY_NEAR) * gone.min(1.0)
            }
        }
    }
}

/// Which layer each stretch of the segments is in: where it starts, and what it is.
#[derive(Debug, Clone, Default)]
pub struct Layers(Vec<(usize, Layer)>);

impl Layers {
    /// Start over, with everything in `first` until the next [`Layers::from`].
    pub fn reset(&mut self, first: Layer) {
        self.0.clear();
        self.0.push((0, first));
    }

    /// Segments from number `start` on are in `layer`.
    pub fn from(&mut self, start: usize, layer: Layer) {
        self.0.push((start, layer));
    }

    /// Append `flat` as `eye` sees it.
    pub fn seen(&self, flat: &[Segment], eye: Eye, size: [f32; 2], out: &mut Vec<Segment>) {
        let [width, height] = [size[0].max(1.0), size[1].max(1.0)];
        for (k, &(start, layer)) in self.0.iter().enumerate() {
            let end = self.0.get(k + 1).map_or(flat.len(), |n| n.0);
            let Some(run) = flat.get(start..end) else {
                continue;
            };
            out.extend(run.iter().map(|s| {
                let mut s = *s;
                s.a[0] += eye.shift(layer.depth(s.a, height), width);
                // A pool's `b` is its size.
                if !s.is_pool() {
                    s.b[0] += eye.shift(layer.depth(s.b, height), width);
                }
                s
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYES: [Eye; 2] = [
        Eye {
            far: -0.025,
            screen: 0.75,
        },
        Eye {
            far: 0.025,
            screen: 0.75,
        },
    ];

    fn segment(a: [f32; 2], b: [f32; 2]) -> Segment {
        Segment {
            a,
            b,
            color: [1.0; 3],
            width: 1.0,
        }
    }

    /// Right minus left eye, px: < 0 = in front of the screen.
    fn gaps(layer: Layer, s: Segment) -> [f32; 2] {
        let mut layers = Layers::default();
        layers.reset(layer);
        let [l, r] = EYES.map(|e| {
            let mut out = Vec::new();
            layers.seen(&[s], e, [1000.0, 500.0], &mut out);
            out[0]
        });
        assert_eq!((l.a[1], l.b[1]), (s.a[1], s.b[1]), "never up or down");
        [r.a[0] - l.a[0], r.b[0] - l.b[0]]
    }

    #[test]
    fn peaks_reach_out_and_lasers_go_away() {
        let [quiet, loud] = gaps(Layer::Relief(1.0), segment([300.0, 250.0], [310.0, 10.0]));
        assert!(quiet > 1.0 && loud < -1.0, "{quiet} {loud}");
        let o = [500.0, 500.0];
        let [near, far] = gaps(Layer::Ray(o), segment(o, [900.0, -400.0]));
        assert!(near < -1.0 && far > 5.0, "{near} {far}");
        // Never further apart than infinity.
        assert!(gaps(Layer::Flat(1e9), segment(o, o))[0] <= 25.0 + 1e-3);
    }

    #[test]
    fn a_pool_keeps_its_size() {
        let p = Segment::pool([400.0, 200.0], 30.0, 0.7, [1.0; 3]);
        let mut layers = Layers::default();
        layers.reset(Layer::Flat(2.0));
        let mut out = Vec::new();
        layers.seen(&[p], EYES[1], [1000.0, 500.0], &mut out);
        assert!(out[0].a[0] > p.a[0]);
        assert_eq!(out[0].b, p.b);
    }

    #[test]
    fn every_segment_is_seen_once() {
        let flat: Vec<Segment> = (0..10)
            .map(|i| segment([i as f32, 0.0], [i as f32, 1.0]))
            .collect();
        let mut layers = Layers::default();
        layers.reset(Layer::Relief(1.0));
        layers.from(4, Layer::Flat(1.0));
        layers.from(4, Layer::Flat(2.0));
        layers.from(10, Layer::Flat(3.0));
        let mut out = Vec::new();
        layers.seen(&flat, Eye::default(), [1000.0, 500.0], &mut out);
        assert_eq!(out, flat);
    }
}
