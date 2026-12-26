//! Phase 15: draws an Oscilliscape ([`ScapeState`]) through the phosphor beam pipeline.
//!
//! A thin projector: all the choreography is in `osc-scape`. A stroke's points are equal steps in time, so
//! its light spreads by speed as a real beam's does; the stroke's `energy` is its brightness at its own
//! mean speed (1 = the scope trace at its sweep speed), whatever its length or number of points.

use crate::depth::Eye;
use crate::trace::Segment;
use crate::vector::{Projector, glass};
use osc_core::ScapeState;
use osc_core::scape::{MAX_SCAPE_POINTS, Stroke};
use osc_core::scene::Beam;

/// A slow turning point gets at most this many times its stroke's mean light, a fast swing at least the
/// second.
const BLAZE: f32 = 1.8;
const FAINT: f32 = 0.45;
/// Share of a tapered stroke that fades, at each end.
const TAPER: f32 = 0.25;
/// Most glows per frame.
const MAX_GLOWS: usize = 256;
/// Widest a glow gets, as a share of the output height (fill rate).
const MAX_GLOW: f32 = 0.35;

/// Project the scape's strokes and glows and append them as beam segments.
pub fn build(scape: &ScapeState, beam: &Beam, width: f32, height: f32, out: &mut Vec<Segment>) {
    build_for(scape, beam, [width, height], Eye::default(), out);
}

/// [`build`] as one eye sees it.
pub fn build_for(
    scape: &ScapeState,
    beam: &Beam,
    [width, height]: [f32; 2],
    eye: Eye,
    out: &mut Vec<Segment>,
) {
    let level = beam.k * scape.master;
    if !(scape.active && level.is_finite() && level > 0.0) {
        return;
    }
    let cam = Projector::new(&scape.camera, width, height).for_eye(eye, glass(&scape.camera));
    let sigma = (beam.width_px * height / 1080.0).max(0.3);
    let mut px: Vec<Option<[f32; 2]>> = Vec::new();
    let mut left = MAX_SCAPE_POINTS;
    for s in &scape.strokes {
        if s.points.len() < 2 || s.points.len() > left {
            continue;
        }
        left -= s.points.len();
        px.clear();
        px.extend(s.points.iter().map(|&p| {
            cam.px(p)
                .filter(|q| q.iter().all(|x| x.is_finite() && x.abs() < 1e5))
        }));
        stroke(s, &px, level, width, height, out);
    }
    for g in scape.glows.iter().take(MAX_GLOWS) {
        let Some(c) = cam.px(g.position) else {
            continue;
        };
        let r = (g.radius * cam.px_per_m(g.position)).min(MAX_GLOW * height);
        let light = g.color.map(|x| x * level);
        if !(r > 0.0 && light.iter().chain(&c).all(|x| x.is_finite())) {
            continue;
        }
        // A Gaussian spot: a beam that hardly moves. Its 1σ is half the radius, never under the beam's.
        let spot = (0.5 * r).max(sigma);
        // A spot narrower than the beam keeps its total light.
        let small = (0.5 * r / spot).powi(2);
        let reach = 9.0 * spot;
        if c[0] < -reach || c[1] < -reach || c[0] > width + reach || c[1] > height + reach {
            continue;
        }
        let half = 0.25 * spot;
        // Peak of a Gaussian swept over 2·half: ≈ energy × 0.399 / σ (beam.wgsl).
        let e = spot / 0.399 * small;
        out.push(Segment {
            a: [c[0] - half, c[1]],
            b: [c[0] + half, c[1]],
            color: light.map(|x| x * e),
            width: spot / sigma,
        });
    }
}

fn stroke(
    s: &Stroke,
    px: &[Option<[f32; 2]>],
    level: f32,
    width: f32,
    height: f32,
    out: &mut Vec<Segment>,
) {
    let energy = s.energy * level;
    let flat = s.color.iter().flatten().all(|x| x.is_finite());
    if !(flat && energy.is_finite() && energy > 0.0 && s.width.is_finite() && s.width > 0.0) {
        return;
    }
    let dist = |a: [f32; 2], b: [f32; 2]| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let (mut total, mut count) = (0.0f32, 0u32);
    for w in px.windows(2) {
        if let (Some(a), Some(b)) = (w[0], w[1]) {
            total += dist(a, b);
            count += 1;
        }
    }
    let mean = total / count.max(1) as f32;
    if mean <= 0.01 {
        return;
    }
    let n = (px.len() - 1) as f32;
    let margin = 20.0 * s.width;
    let off = |a: f32, b: f32, hi: f32| a.max(b) < -margin || a.min(b) > hi + margin;
    for (k, w) in px.windows(2).enumerate() {
        let (Some(a), Some(b)) = (w[0], w[1]) else {
            continue;
        };
        let len = dist(a, b);
        if len < 0.02 || off(a[0], b[0], width) || off(a[1], b[1], height) {
            continue;
        }
        let t = (k as f32 + 0.5) / n;
        let mut e = energy * (mean / len).clamp(FAINT, BLAZE);
        if s.taper {
            let edge = (t.min(1.0 - t) / TAPER).min(1.0);
            e *= edge * edge * (3.0 - 2.0 * edge);
        }
        // The shader spreads a segment's energy over its length, so brightness × length is its energy.
        let e = e * len;
        let color = [0, 1, 2].map(|i| (s.color[0][i] + (s.color[1][i] - s.color[0][i]) * t) * e);
        out.push(Segment {
            a,
            b,
            color,
            width: s.width,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::scape::Glow;

    fn beam() -> Beam {
        Beam {
            width_px: 1.6,
            k: 2.0,
            min_seg_len: 0.0004,
            jitter: 0.0,
        }
    }

    fn line(n: usize, half: f32) -> Stroke {
        Stroke {
            points: (0..n)
                .map(|k| [half * (2.0 * k as f32 / (n - 1) as f32 - 1.0), 0.0, 0.0])
                .collect(),
            color: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            energy: 0.5,
            width: 1.0,
            taper: false,
        }
    }

    fn draw(state: &ScapeState) -> Vec<Segment> {
        let mut out = Vec::new();
        build(state, &beam(), 1920.0, 1080.0, &mut out);
        out
    }

    fn state(strokes: Vec<Stroke>, glows: Vec<Glow>) -> ScapeState {
        ScapeState {
            active: true,
            master: 1.0,
            strokes,
            glows,
            ..ScapeState::default()
        }
    }

    fn bright(s: &Segment) -> f32 {
        let len = ((s.b[0] - s.a[0]).powi(2) + (s.b[1] - s.a[1]).powi(2)).sqrt();
        (s.color[0] + s.color[1] + s.color[2]) / len
    }

    #[test]
    fn brightness_does_not_depend_on_size_or_point_count() {
        for (n, half) in [(9, 0.2), (200, 0.2), (9, 1.0), (200, 1.0)] {
            let out = draw(&state(vec![line(n, half)], vec![]));
            assert_eq!(out.len(), n - 1);
            for s in &out {
                assert!((bright(s) - 1.0).abs() < 0.02, "{}", bright(s));
            }
            // Red at the left end, blue at the right.
            assert!(out[0].color[0] > out[0].color[2] && out[n - 2].color[2] > out[n - 2].color[0]);
        }
    }

    #[test]
    fn fast_swings_are_fainter_and_tapers_fade_out() {
        let mut s = line(3, 1.0);
        s.points[1][0] = -0.5;
        let out = draw(&state(vec![s], vec![]));
        assert!(bright(&out[0]) > 1.5 * bright(&out[1]));
        let mut s = line(41, 1.0);
        s.taper = true;
        let out = draw(&state(vec![s], vec![]));
        assert!(bright(&out[0]) < 0.05 && bright(&out[39]) < 0.05 && bright(&out[20]) > 0.95);
    }

    #[test]
    fn inactive_dark_and_hostile_frames_are_safe() {
        let mut s = state(vec![line(9, 1.0)], vec![]);
        s.active = false;
        assert!(draw(&s).is_empty());
        s.active = true;
        s.master = 0.0;
        assert!(draw(&s).is_empty());
        for bad in [f32::NAN, f32::INFINITY, -1.0, 1e30] {
            let mut l = line(9, 1.0);
            l.points[4] = [bad, 0.0, bad];
            let mut e = line(9, 1.0);
            e.energy = bad;
            let glow = Glow {
                position: [bad, 0.0, 0.0],
                radius: bad,
                color: [1.0; 3],
            };
            for g in draw(&state(vec![l, e], vec![glow])) {
                assert!(
                    g.a.iter()
                        .chain(&g.b)
                        .chain(&g.color)
                        .all(|x| x.is_finite())
                );
            }
        }
    }

    #[test]
    fn a_glow_is_a_round_spot_where_it_belongs() {
        let g = Glow {
            position: [0.0; 3],
            radius: 0.1,
            color: [0.0, 1.0, 0.0],
        };
        let out = draw(&state(vec![], vec![g]));
        assert_eq!(out.len(), 1);
        let s = out[0];
        assert!((0.5 * (s.a[0] + s.b[0]) - 960.0).abs() < 0.5 && (s.a[1] - 540.0).abs() < 0.5);
        // 0.1 m = 45 px at the screen plane; 1 sigma is half of that.
        assert!((s.width * 1.6 - 22.5).abs() < 0.5, "{}", s.width);
    }

    #[test]
    fn stops_at_the_point_budget() {
        let out = draw(&state(vec![line(1000, 1.0); 20], vec![]));
        assert!(out.len() <= MAX_SCAPE_POINTS);
    }
}
