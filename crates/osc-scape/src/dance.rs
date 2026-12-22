//! Where the orbs are: formations, beat-locked steps, call and response, gathering, no collisions.

use crate::math::*;
use osc_core::NUM_VOICES;
use osc_core::rig::{Camera, Vec3};

/// Orb radius at full bloom. Metres.
pub const RADIUS: [f32; NUM_VOICES] = [0.80, 0.42, 0.43, 0.31, 0.58, 0.56, 0.68];
/// Height of the ground plane.
pub const GROUND: f32 = -1.2;
/// Where the formations are centred.
pub const CENTRE: Vec3 = [0.0, 0.22, 1.2];

/// How the orbs stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Formation {
    /// Bass low and central, drums around it, singers above: the home picture.
    Stage,
    /// A tilted carousel around the bass.
    Ring,
    /// A V, the bass at its point.
    Wedge,
    /// A turning double-ended helix.
    Helix,
    /// Scattered deep and high.
    Constellation,
    /// Pulled in tight around the bass.
    Cluster,
}

use Formation::*;

/// Places in a row (Wedge, Helix), by voice.
const ROW: [f32; NUM_VOICES] = [0.0, -1.0, 1.0, 3.0, -2.0, 2.0, -3.0];
/// Places around the carousel, by voice (the bass is the hub).
const SEAT: [f32; NUM_VOICES] = [0.0, 3.6, 5.4, 0.3, 1.5, 0.95, 2.4];
const STAGE: [Vec3; NUM_VOICES] = [
    [0.0, -0.22, 1.0],
    [-1.42, -0.62, -0.1],
    [1.42, -0.60, -0.1],
    [2.55, -0.12, 0.7],
    [0.12, 1.28, 1.3],
    [2.0, 0.98, 1.5],
    [-2.15, 0.82, 1.9],
];
const STARS: [Vec3; NUM_VOICES] = [
    [-0.55, -0.15, 1.7],
    [-2.05, -0.62, 0.0],
    [1.10, -0.70, -0.2],
    [2.95, 1.40, 2.6],
    [0.75, 1.02, 0.7],
    [2.45, 0.18, 1.3],
    [-2.25, 1.10, 2.4],
];

impl Formation {
    /// The next formation for the mood, different from this one.
    pub fn next(self, seed: u32, soft: f32, hard: f32) -> Formation {
        let list: [Formation; 4] = if soft > 0.55 {
            [Constellation, Ring, Helix, Stage]
        } else if hard > 0.6 {
            [Stage, Wedge, Ring, Cluster]
        } else {
            [Stage, Ring, Wedge, Constellation]
        };
        let k = hash(seed, 77) as usize % 4;
        if list[k] == self {
            list[(k + 1) % 4]
        } else {
            list[k]
        }
    }

    /// Voice `i`'s place. `turn` is the carousel's rotation (turns), `flip` mirrors the scatter.
    pub fn slot(self, i: usize, turn: f32, step: f32, flip: bool) -> Vec3 {
        let row = ROW[i] / 3.0;
        match self {
            Stage => STAGE[i],
            Cluster => {
                let p = STAGE[i];
                [p[0] * 0.68, p[1] * 0.82 + 0.05, p[2] * 0.6 + 0.2]
            }
            Constellation => {
                let p = STARS[i];
                [if flip { -p[0] } else { p[0] }, p[1], p[2]]
            }
            Ring if i == 0 => [0.0, 0.12, 1.5],
            Ring => {
                let (s, c) = ((SEAT[i] / 6.0 + turn) * TAU).sin_cos();
                [2.45 * c, 0.24 + 0.72 * s, 1.5 + 1.25 * s]
            }
            Wedge => {
                let up = if (ROW[i] as i32).rem_euclid(2) == 0 {
                    1.0
                } else {
                    -1.0
                };
                let out = row.abs();
                [
                    3.15 * row,
                    // Every other one higher: room for seven in a row.
                    0.02 + 0.75 * out + (0.46 + 0.08 * step) * up,
                    0.7 + 1.5 * out,
                ]
            }
            Helix => {
                let (s, c) = ((turn + ROW[i] * 0.16) * TAU).sin_cos();
                [2.7 * row, 0.24 + 0.72 * s, 1.5 + 1.0 * c]
            }
        }
    }
}

/// The view, drifting slightly (an arc of a few centimetres, never a zoom pulse).
pub fn camera(phase: f32, motion: f32, aspect: f32) -> Camera {
    let (s, c) = (phase * TAU).sin_cos();
    // A tall output backs off so that the row still fits.
    let back = (1.5 / aspect.max(0.3)).clamp(1.0, 2.6);
    Camera {
        position: [
            0.22 * s * motion,
            0.42 + 0.05 * c * motion,
            1.2 - 6.6 * back,
        ],
        look_at: [0.0, 0.16, 1.2],
        fov_deg: 36.0,
    }
}

/// Keep the orbs apart on screen and inside the frame. `r` are the current radii.
pub fn settle(
    p: &mut [Vec3; NUM_VOICES],
    r: &[f32; NUM_VOICES],
    cam: &Camera,
    aspect: f32,
    gap: f32,
) {
    let tan = (cam.fov_deg.to_radians() * 0.5).tan();
    let depth = |z: f32| (z - cam.position[2]).max(1.0);
    for _ in 0..16 {
        for i in 0..NUM_VOICES {
            for j in i + 1..NUM_VOICES {
                let (di, dj) = (depth(p[i][2]), depth(p[j][2]));
                let mut d = [
                    p[j][0] / dj - p[i][0] / di,
                    (p[j][1] - 0.4) / dj - (p[i][1] - 0.4) / di,
                ];
                let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
                let want = (r[i] / di + r[j] / dj) * gap;
                if l >= want {
                    continue;
                }
                if l < 1e-4 {
                    d = [1e-4, 0.0];
                }
                let push = 0.5 * (want - l) / l.max(1e-4);
                // The bigger orb gives way less.
                let w = r[i] / (r[i] + r[j]);
                for k in 0..2 {
                    p[i][k] -= d[k] * push * (1.0 - w) * di;
                    p[j][k] += d[k] * push * w * dj;
                }
            }
        }
        for (q, r) in p.iter_mut().zip(r) {
            let d = depth(q[2]);
            let half = d * tan;
            let x = (half * aspect * 0.96 - r * 1.1).max(0.05);
            let top = (cam.position[1]
                + (cam.look_at[1] - cam.position[1]) * d / depth(1.2)
                + half * 0.95
                - r * 1.1)
                .max(GROUND + r + 0.02);
            q[0] = q[0].clamp(-x, x);
            q[1] = q[1].clamp(GROUND + r * 0.9, top);
        }
    }
}
