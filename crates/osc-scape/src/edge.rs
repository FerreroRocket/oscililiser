//! Edge mode: only a band around the screen shows (crt.wgsl: from 86 % of the way out, fully from 94 %),
//! so the whole scape lives on a track inside it. Links are drawn in the *unrolled* band (x along it,
//! y across, metres) and then bent around the screen.

use crate::dance::Formation;
use crate::ground::{Ground, Pool};
use crate::light::Light;
use crate::links::Body;
use crate::math::*;
use osc_core::NUM_VOICES;
use osc_core::rig::{SCREEN_HEIGHT, Vec3};
use osc_core::scene::Rgb;

/// The track's distance out from the centre, as a share of the half screen.
const TRACK: f32 = 0.935;
/// Half of the usable thickness, as a share of the half screen.
const HALF: f32 = 0.058;
/// Corner radius. Metres.
const CORNER: f32 = 0.16;
/// The orbs' order around the frame, by voice. It never changes, so they never have to pass each other.
pub const RANK: [usize; NUM_VOICES] = [0, 1, 3, 5, 2, 4, 6];
/// The voice at each place in that order.
pub const ORDER: [usize; NUM_VOICES] = [0, 1, 4, 2, 5, 3, 6];
/// Orb size, x the band's half thickness.
pub const SIZE: [f32; NUM_VOICES] = [1.15, 0.95, 0.95, 0.80, 1.0, 1.0, 1.05];

/// The track around an output of a given shape.
#[derive(Debug, Clone, Copy)]
pub struct Rim {
    half: [f32; 2],
    thick: [f32; 2],
    /// Length once round. Metres.
    pub len: f32,
}

impl Rim {
    pub fn new(aspect: f32) -> Rim {
        let h = 0.5 * SCREEN_HEIGHT;
        let half = [TRACK * h * aspect, TRACK * h];
        let straight = 4.0 * (half[0] + half[1] - 2.0 * CORNER);
        Rim {
            half,
            thick: [HALF * h * aspect.min(2.0), HALF * h],
            len: straight + TAU * CORNER,
        }
    }

    /// Where `s` metres along (clockwise from the top left) is: the point, outwards, half thickness.
    pub fn at(&self, s: f32) -> (Vec3, Vec3, f32) {
        let mut s = s.rem_euclid(self.len);
        let (w, h) = (self.half[0] - CORNER, self.half[1] - CORNER);
        let arc = 0.25 * TAU * CORNER;
        for side in 0..4 {
            let run = 2.0 * if side % 2 == 0 { w } else { h };
            // Outwards at the start of this side, a quarter turn clockwise per side.
            let (out, along) = [
                ([0.0, 1.0], [1.0, 0.0]),
                ([1.0, 0.0], [0.0, -1.0]),
                ([0.0, -1.0], [-1.0, 0.0]),
                ([-1.0, 0.0], [0.0, 1.0]),
            ][side];
            let (n, middle, on) = if s <= run {
                let d = s - 0.5 * run;
                (
                    out,
                    [along[0] * d + out[0] * w, along[1] * d + out[1] * h],
                    true,
                )
            } else if s <= run + arc || side == 3 {
                let (sn, cs) = ((s - run) / CORNER).sin_cos();
                let half = 0.5 * run;
                (
                    [out[0] * cs + along[0] * sn, out[1] * cs + along[1] * sn],
                    [along[0] * half + out[0] * w, along[1] * half + out[1] * h],
                    true,
                )
            } else {
                (out, [0.0; 2], false)
            };
            if on {
                let p = [middle[0] + n[0] * CORNER, middle[1] + n[1] * CORNER, 0.0];
                let t = mix(self.thick[1], self.thick[0], n[0] * n[0]);
                return (p, [n[0], n[1], 0.0], t);
            }
            s -= run + arc;
        }
        unreachable!("the fourth side takes the rest")
    }

    /// Bend a point of the unrolled band around the screen; `flat` squashes it across, and whatever
    /// swings further than the band is thick is pressed against its edge.
    pub fn bend(&self, p: Vec3, flat: f32) -> Vec3 {
        let (at, out, thick) = self.at(p[0]);
        mad(at, out, thick * 0.95 * (p[1] * flat / thick).tanh())
    }

    /// `b` seen from `a` the short way round.
    pub fn beside(&self, a: &Body, b: &Body) -> Body {
        let d = (b.at[0] - a.at[0] + 0.5 * self.len).rem_euclid(self.len) - 0.5 * self.len;
        Body {
            at: [a.at[0] + d, b.at[1], b.at[2]],
            ..*b
        }
    }
}

/// How the orbs are spaced round the frame (turns from the bass), by place in the order.
pub fn spacing(f: Formation, k: usize, sway: f32) -> f32 {
    let even = k as f32 / NUM_VOICES as f32;
    match f {
        Formation::Stage | Formation::Ring => even,
        // Neighbours swing together and apart with the beat.
        Formation::Helix => even + 0.022 * sway * if k % 2 == 0 { 1.0 } else { -1.0 },
        // Two groups, opposite each other.
        Formation::Wedge => {
            if k < 4 {
                0.075 * k as f32
            } else {
                0.5 + 0.075 * (k - 4) as f32
            }
        }
        Formation::Constellation => [0.0, 0.07, 0.24, 0.40, 0.47, 0.64, 0.82][k % NUM_VOICES],
        // A train.
        Formation::Cluster => 0.07 * k as f32,
    }
}

/// The landscape's stand-in: a scope trace all the way round, lit by the orbs, with the hits running
/// along it.
pub fn rail(
    light: &mut Light,
    band: &Rim,
    ground: &Ground,
    pools: &[Pool; NUM_VOICES],
    color: Rgb,
    level: f32,
) {
    if level <= 0.001 {
        return;
    }
    const N: usize = 420;
    for t in 0..2u32 {
        let points: Vec<Vec3> = (0..=N)
            .map(|k| {
                let u = k as f32 / N as f32;
                // Same height at both ends, so the loop closes.
                let close = smooth(0.0, 0.02, u) * smooth(1.0, 0.98, u);
                let wave = noise1(970 + t, f64::from(u) * 130.0);
                let swing = 0.012 + 0.10 * ground.level((u * 2.0 - 1.0).abs());
                let pulse = ground.pulse(u * band.len, band.len);
                let y = (wave * swing + 0.05 * pulse * (0.6 - t as f32)) * close;
                band.bend([u * band.len, y, 0.0], 1.0)
            })
            .collect();
        light.shaded(&points, 0.6 * level, 0.8, |k| {
            let s = k as f32 / N as f32 * band.len;
            let mut c = mul(color, 0.10 + 0.5 * ground.pulse(s, band.len));
            for q in pools {
                let d = (s - q.at[0] + 0.5 * band.len).rem_euclid(band.len) - 0.5 * band.len;
                c = mad(c, q.color, 0.6 * q.level * (-(d / 0.55).powi(2)).exp());
            }
            c
        });
    }
}

/// A silky filament that flows along the band out of an orb.
pub fn ribbon(light: &mut Light, band: &Rim, body: &Body, n: u32, time: f64, level: f32) {
    if level <= 0.004 {
        return;
    }
    const N: usize = 60;
    let way = if n % 2 == 0 { 1.0 } else { -1.0 };
    let phase = fract(time * 0.05 + f64::from(h01(n, 5))) * TAU;
    for t in 0..4 {
        let w = t as f32 / 3.0 - 0.5;
        let points = (0..N)
            .map(|j| {
                let s = j as f32 / (N - 1) as f32;
                let y = (s * 7.0 - phase).sin() * 0.055 * s.sqrt()
                    + 0.07 * w * (s * 9.0 + phase * 2.0).sin();
                band.bend([body.at[0] + way * (body.r + 2.6 * s), y, 0.0], 1.0)
            })
            .collect();
        let color = [body.color, mul(body.color, 0.25)];
        light.line(points, color, level * (0.4 - 0.16 * w.abs()), 0.7, true);
    }
}

/// Specks drifting round the frame.
pub fn motes(light: &mut Light, band: &Rim, colors: &[Rgb], time: f64, level: f32) {
    if level <= 0.004 {
        return;
    }
    for n in 0..56u32 {
        let r = |k: u32| h01(n + 700, k);
        let way = if n % 2 == 0 { 1.0 } else { -1.0 };
        let s = fract(way * time * f64::from(mix(0.004, 0.012, r(1))) + f64::from(r(2)));
        let sway = fract(time * f64::from(mix(0.03, 0.08, r(3))) + f64::from(r(4))) * TAU;
        let p = band.bend([s * band.len, 0.07 * sway.sin(), 0.0], 1.0);
        let c = colors[n as usize % colors.len()];
        let twinkle = 0.6 + 0.4 * (sway + r(5) * TAU).cos();
        light.glow(p, mix(0.006, 0.014, r(6)), c, 0.8 * level * twinkle);
    }
}
