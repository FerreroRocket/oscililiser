//! The landscape: scope lines receding to a horizon. The spectrum rolls away over them, kicks and snares
//! send rings out, and the orbs' light pools on them.

use crate::dance::GROUND;
use crate::light::Light;
use crate::math::*;
use osc_core::NUM_VOICES;
use osc_core::music::NUM_BANDS;
use osc_core::rig::Vec3;
use osc_core::scene::Rgb;

const ROWS: usize = 25;
const COLS: usize = 99;
const HISTORY: usize = 96;
/// History samples per second.
const RATE: f64 = 30.0;
/// Eye distance of the nearest and farthest line.
const NEAR: f32 = 4.0;
const FAR: f32 = 21.0;
const EYE_Z: f32 = -5.4;
const MAX_RINGS: usize = 8;
/// How long a ring runs. Seconds.
const RING_LIFE: f32 = 1.1;

/// A ring running out over the ground.
#[derive(Debug, Clone, Copy)]
struct Ring {
    centre: [f32; 2],
    age: f32,
    strength: f32,
    color: Rgb,
}

impl Ring {
    fn radius(&self) -> f32 {
        // Fast out of the orb, then slowing.
        3.6 * (1.0 - (-1.5 * self.age).exp()) + 0.15
    }

    fn level(&self) -> f32 {
        self.strength * (1.0 - self.age / RING_LIFE).max(0.0).powi(2) * smooth(0.0, 0.05, self.age)
    }
}

/// A pool of an orb's light.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pool {
    pub at: Vec3,
    pub color: Rgb,
    pub level: f32,
}

#[derive(Debug, Clone)]
pub struct Ground {
    history: Vec<[f32; NUM_BANDS]>,
    /// Samples written so far (fractional: how far into the next).
    head: f64,
    rings: Vec<Ring>,
    /// The fixed ridge pattern of every line, and the picture shape it was made for.
    ridges: Vec<f32>,
    ridges_for: f32,
}

impl Ground {
    pub fn new() -> Ground {
        Ground {
            history: vec![[0.0; NUM_BANDS]; HISTORY],
            head: 0.0,
            rings: Vec::new(),
            ridges: Vec::new(),
            ridges_for: 0.0,
        }
    }

    pub fn ring(&mut self, at: Vec3, strength: f32, color: Rgb) {
        if self.rings.len() >= MAX_RINGS {
            self.rings.remove(0);
        }
        self.rings.push(Ring {
            centre: [at[0], at[2]],
            age: 0.0,
            strength,
            color,
        });
    }

    /// Forget the rings under way.
    pub fn clear(&mut self) {
        self.rings.clear();
    }

    pub fn update(&mut self, bands: [f32; NUM_BANDS], dt: f32) {
        let before = self.head.floor() as u64;
        self.head += f64::from(dt) * RATE;
        let now = self.head.floor() as u64;
        for k in (before + 1..=now).rev().take(HISTORY) {
            self.history[(k % HISTORY as u64) as usize] = bands;
        }
        for r in &mut self.rings {
            r.age += dt;
        }
        self.rings.retain(|r| r.age < RING_LIFE);
    }

    /// The bands `delay` seconds ago.
    fn past(&self, delay: f32) -> [f32; NUM_BANDS] {
        let x = (self.head - 1.0 - f64::from(delay) * RATE)
            .max(self.head - HISTORY as f64 + 2.0)
            .max(0.0);
        let k = x.floor() as u64;
        let f = (x - x.floor()) as f32;
        let a = self.history[(k % HISTORY as u64) as usize];
        let b = self.history[((k + 1) % HISTORY as u64) as usize];
        std::array::from_fn(|i| mix(a[i], b[i], f))
    }

    /// How loud the spectrum is now, `x` 0 (lows) .. 1 (highs).
    pub fn level(&self, x: f32) -> f32 {
        let bands = self.past(0.0);
        let b = (unit01(x) * (NUM_BANDS as f32 - 1.0)).min(NUM_BANDS as f32 - 1.001);
        let k = b as usize;
        mix(bands[k], bands[k + 1], b - k as f32)
    }

    /// Edge mode: the rings as pulses running both ways along a loop of length `round`, at `s`.
    pub fn pulse(&self, s: f32, round: f32) -> f32 {
        self.rings
            .iter()
            .map(|r| {
                let d = (s - r.centre[0] + 0.5 * round).rem_euclid(round) - 0.5 * round;
                let u = (d.abs() - 0.6 * r.radius()) / 0.12;
                r.level() * (-u * u).exp()
            })
            .sum::<f32>()
            .min(1.0)
    }

    pub fn draw(
        &mut self,
        light: &mut Light,
        pools: &[Pool; NUM_VOICES],
        color: Rgb,
        aspect: f32,
        level: f32,
    ) {
        if level <= 0.001 {
            return;
        }
        let half = 0.345 * aspect.clamp(0.4, 3.6);
        if self.ridges_for != half {
            self.ridges_for = half;
            self.ridges = (0..ROWS * COLS)
                .map(|k| {
                    ridge(
                        (k / COLS) as u32,
                        across(k % COLS) * line(k / COLS).1 * half,
                    )
                })
                .collect();
        }
        for row in 0..ROWS {
            let (f, d) = line(row);
            let z = EYE_Z + d;
            let bands = self.past((d - NEAR) * 0.075);
            let points: Vec<Vec3> = (0..COLS)
                .map(|c| {
                    let s = across(c);
                    let x = s * d * half;
                    let y = self.height(x, z, s, self.ridges[row * COLS + c], &bands);
                    [x, GROUND + y, z]
                })
                .collect();
            // Near lines fall off the bottom of the picture; far ones melt into the horizon.
            let fade = smooth(0.0, 0.14, f + 0.02) * (1.0 - 0.72 * f);
            light.shaded(&points, 0.5 * level, 0.85, |k| {
                let p = points[k];
                let edge = 1.0 - 0.6 * across(k).abs().powi(3);
                let mut c = mul(color, 0.085 * edge * fade);
                for q in pools {
                    let (dx, dz) = (p[0] - q.at[0], p[2] - q.at[2]);
                    let h = (q.at[1] - GROUND).max(0.2);
                    // A light over a plane: falls with the distance to the orb itself.
                    let r2 = (dx * dx + dz * dz) / (h * h);
                    let e = 0.42 * q.level / ((1.0 + r2) * (1.0 + r2).sqrt() * (0.6 + 0.6 * h));
                    c = mad(c, q.color, e * (0.35 + 0.65 * fade));
                }
                c
            });
        }
        for r in &self.rings {
            let rad = r.radius();
            let points = (0..73)
                .map(|k| {
                    let (s, c) = (k as f32 / 72.0 * TAU).sin_cos();
                    let (x, z) = (r.centre[0] + rad * c, r.centre[1] + rad * s);
                    let y = self.height(x, z, 0.0, 0.0, &[0.0; NUM_BANDS]);
                    [x, GROUND + 0.02 + y, z]
                })
                .collect();
            light.line(points, [r.color; 2], 0.55 * level * r.level(), 1.1, false);
        }
    }

    fn height(&self, x: f32, z: f32, s: f32, ridge: f32, bands: &[f32; NUM_BANDS]) -> f32 {
        // Lows roll down the middle, highs crackle out on the flanks.
        let b = (s.abs() * (NUM_BANDS as f32 - 1.0)).min(NUM_BANDS as f32 - 1.001);
        let k = b as usize;
        let lev = mix(bands[k], bands[k + 1], smooth(0.0, 1.0, b - k as f32));
        let hill = 0.05 + 0.42 * smooth(0.35, 1.0, s.abs()) * smooth(-1.0, 8.0, z);
        let mut h = hill * lev * ridge;
        for r in &self.rings {
            let (dx, dz) = (x - r.centre[0], z - r.centre[1]);
            let u = ((dx * dx + dz * dz).sqrt() - r.radius()) / 0.20;
            if u.abs() < 3.0 {
                h += 0.11 * r.level() * (-u * u).exp();
            }
        }
        h
    }
}

/// Line `row`: (0..1 from near to far, distance from the eye).
fn line(row: usize) -> (f32, f32) {
    let f = (row as f32 / (ROWS - 1) as f32).powf(0.85);
    (f, 1.0 / mix(1.0 / NEAR, 1.0 / FAR, f))
}

/// Column `c` across the line, -1..1.
fn across(c: usize) -> f32 {
    c as f32 / (COLS - 1) as f32 * 2.0 - 1.0
}

/// The peaks along a line: a few big ones with a finer crackle.
fn ridge(row: u32, x: f32) -> f32 {
    let big = noise1(900 + row, f64::from(x) * 2.6) * 0.5 + 0.5;
    let fine = noise1(950 + row, f64::from(x) * 7.0) * 0.5 + 0.5;
    0.15 + 0.85 * big * big + 0.25 * fine * big
}
