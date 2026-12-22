//! Collects strokes and glows into the frame, within the point budget.

use crate::math::*;
use osc_core::rig::Vec3;
use osc_core::scape::{Glow, MAX_SCAPE_POINTS, ScapeState, Stroke};
use osc_core::scene::Rgb;

/// Segments per piece of a shaded curve (each piece carries a colour gradient).
const PIECE: usize = 14;

pub struct Light<'a> {
    state: &'a mut ScapeState,
    left: usize,
    /// Points kept back for what is drawn later (the orbs and the lightning matter most).
    pub reserve: usize,
}

impl<'a> Light<'a> {
    pub fn new(state: &'a mut ScapeState) -> Light<'a> {
        let used: usize = state.strokes.iter().map(|s| s.points.len()).sum();
        Light {
            state,
            left: MAX_SCAPE_POINTS.saturating_sub(used),
            reserve: 0,
        }
    }

    /// One line with a colour gradient from end to end.
    pub fn line(
        &mut self,
        points: Vec<Vec3>,
        color: [Rgb; 2],
        energy: f32,
        width: f32,
        taper: bool,
    ) {
        let peak = color.iter().flatten().fold(0.0f32, |m, &x| m.max(x));
        if points.len() < 2 || points.len() + self.reserve > self.left || energy * peak < 0.002 {
            return;
        }
        self.left -= points.len();
        self.state.strokes.push(Stroke {
            points,
            color,
            energy,
            width,
            taper,
        });
    }

    /// Where the next stroke and glow will go.
    pub fn mark(&self) -> (usize, usize) {
        (self.state.strokes.len(), self.state.glows.len())
    }

    /// Move every point drawn since `mark`.
    pub fn bend(&mut self, mark: (usize, usize), f: impl Fn(Vec3) -> Vec3) {
        for p in self.state.strokes[mark.0..]
            .iter_mut()
            .flat_map(|s| &mut s.points)
        {
            *p = f(*p);
        }
        for g in &mut self.state.glows[mark.1..] {
            g.position = f(g.position);
        }
    }

    /// A curve whose light varies along it: `light(k)` is the colour at point `k`.
    pub fn shaded(
        &mut self,
        points: &[Vec3],
        energy: f32,
        width: f32,
        light: impl Fn(usize) -> Rgb,
    ) {
        let mut a = 0;
        while a + 1 < points.len() {
            let b = (a + PIECE).min(points.len() - 1);
            self.line(
                points[a..=b].to_vec(),
                [light(a), light(b)],
                energy,
                width,
                false,
            );
            a = b;
        }
    }

    pub fn glow(&mut self, position: Vec3, radius: f32, color: Rgb, level: f32) {
        let color = mul(color, level);
        if color.iter().all(|&x| x < 0.001) || radius <= 0.0 {
            return;
        }
        self.state.glows.push(Glow {
            position,
            radius,
            color,
        });
    }
}
