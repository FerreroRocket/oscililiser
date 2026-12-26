//! Flying like an FPV drone: thrust along its own up, gravity, air drag, and a camera tilted up on its nose.

use super::{axis, finite};
use osc_core::cathedral::CathedralCamera;

const G: f32 = 9.8;
/// The mass that the lag and the drag are for, a 5" with its battery. g
const USUAL: f32 = 650.0;
/// The most thrust over weight.
const PUNCH: f32 = 12.0;
/// The motors take this long to change a turn. s
const LAG: f32 = 0.02;
/// Air drag, 1/s and 1/m.
const DRAG: (f32, f32) = (0.25, 0.035);
/// The boost button: this much more thrust.
const BOOST: f32 = 1.5;
/// Longest step of the sums. s
const STEP: f32 = 1.0 / 240.0;

/// The sticks. Right and forward are positive.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sticks {
    /// 0 is motors off, 1 is full thrust.
    pub throttle: f32,
    /// −1..1, as the next two.
    pub yaw: f32,
    /// Forward puts the nose down.
    pub pitch: f32,
    pub roll: f32,
    /// More thrust.
    pub boost: bool,
    /// Somebody is moving them (a radio's throttle stays where it is left).
    pub awake: bool,
}

/// What is flown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Craft {
    /// Full thrust, grams.
    pub thrust: f32,
    /// Grams.
    pub mass: f32,
    pub rates: Rates,
}

/// How fast it turns for how far a stick is pushed: Betaflight's rates, by its names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rates {
    pub rc_rate: f32,
    pub super_rate: f32,
    pub expo: f32,
}

impl Rates {
    /// Radians per second at `x`, −1..1.
    pub fn at(&self, x: f32) -> f32 {
        let far = x.abs();
        let eased = x * (far.powi(3) * self.expo + 1.0 - self.expo);
        // Betaflight's own bend, so that high numbers mean the same here.
        let rc = self.rc_rate + 14.54 * (self.rc_rate - 2.0).max(0.0);
        let boost = (1.0 - far * self.super_rate).clamp(0.01, 1.0);
        (200.0 * rc * eased / boost).to_radians()
    }
}

type V = [f32; 3];

fn add(a: V, b: V, k: f32) -> V {
    std::array::from_fn(|i| a[i] + b[i] * k)
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: V, or: V) -> V {
    let len = dot(a, a).sqrt();
    if len > 1e-6 { a.map(|x| x / len) } else { or }
}

/// Which way something points: right, up, forward.
#[derive(Debug, Clone, Copy)]
struct Pose([V; 3]);

impl Pose {
    fn of(yaw: f32, pitch: f32, roll: f32) -> Pose {
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let (sr, cr) = roll.sin_cos();
        let fwd = [-sy * cp, sp, -cy * cp];
        let right = [cy, 0.0, -sy];
        let up = cross(right, fwd);
        let zero = [0.0; 3];
        Pose([
            add(add(zero, right, cr), up, sr),
            add(add(zero, up, cr), right, -sr),
            fwd,
        ])
    }

    /// Yaw, pitch and roll; `yaw` for looking straight up or down, where any would do.
    fn angles(&self, yaw: f32) -> [f32; 3] {
        let [right, _, fwd] = self.0;
        let flat = fwd[0].hypot(fwd[2]);
        let yaw = if flat > 1e-4 {
            (-fwd[0]).atan2(-fwd[2])
        } else {
            yaw
        };
        let (sy, cy) = yaw.sin_cos();
        let level = [cy, 0.0, -sy];
        let roll = dot(right, cross(level, fwd)).atan2(dot(right, level));
        [yaw, fwd[1].atan2(flat), roll]
    }

    /// Turned by `by` (axis × angle, in the world).
    fn turned(&self, by: V) -> Pose {
        let angle = dot(by, by).sqrt();
        if angle < 1e-9 {
            return *self;
        }
        let k = by.map(|x| x / angle);
        let (s, c) = angle.sin_cos();
        let turn = |v: V| {
            let v2 = add(v.map(|x| x * c), cross(k, v), s);
            add(v2, k, dot(k, v) * (1.0 - c))
        };
        let fwd = unit(turn(self.0[2]), self.0[2]);
        let right = unit(cross(fwd, turn(self.0[1])), self.0[0]);
        Pose([right, cross(right, fwd), fwd])
    }

    /// Nose up by `a`.
    fn nose_up(&self, a: f32) -> Pose {
        self.turned(self.0[0].map(|x| x * a))
    }
}

/// A drone in the air. Where it is and how fast are the walker's.
#[derive(Debug, Clone, Copy)]
pub struct Drone {
    body: Pose,
    /// Turning about its own right, up and forward. Radians per second.
    spin: V,
}

impl Drone {
    /// Take off with the camera, tilted up by `tilt`, seeing what `view` sees.
    pub fn new(view: &CathedralCamera, tilt: f32) -> Drone {
        Drone {
            body: Pose::of(view.yaw, view.pitch, view.roll).nose_up(-tilt),
            spin: [0.0; 3],
        }
    }

    /// The camera's yaw, pitch and roll. `yaw`: the last one.
    pub fn look(&self, tilt: f32, yaw: f32) -> [f32; 3] {
        self.body.nose_up(tilt).angles(yaw)
    }

    /// Fly for `dt` seconds.
    pub fn fly(&mut self, s: &Sticks, pos: &mut V, vel: &mut V, craft: &Craft, dt: f32) {
        let n = (dt / STEP).ceil().max(1.0);
        for _ in 0..n as usize {
            self.step(s, pos, vel, craft, dt / n);
        }
    }

    fn step(&mut self, s: &Sticks, pos: &mut V, vel: &mut V, craft: &Craft, dt: f32) {
        let throttle = axis(s.throttle).max(0.0);
        let want = [-s.pitch, -s.yaw, s.roll].map(|x| craft.rates.at(axis(x)));
        // Small ones answer sooner, and are held back more by the air.
        let heavy = craft.mass / USUAL;
        let ease = (-dt / (LAG * heavy.sqrt())).exp();
        self.spin = std::array::from_fn(|i| want[i] + (self.spin[i] - want[i]) * ease);
        let [r, u, f] = self.body.0;
        let by = add(
            add(r.map(|x| x * self.spin[0]), u, self.spin[1]),
            f,
            self.spin[2],
        );
        self.body = self.body.turned(by.map(|x| x * dt));

        let up = self.body.0[1];
        let speed = dot(*vel, *vel).sqrt();
        let drag = (DRAG.0 + DRAG.1 * speed) / heavy.cbrt();
        let full = (craft.thrust / craft.mass).min(PUNCH) * if s.boost { BOOST } else { 1.0 };
        let lift = throttle * full;
        let mut push = up.map(|x| x * lift * G);
        push[1] -= G;
        for i in [0, 1, 2] {
            // The drag exactly, so that no frame rate is too low for it.
            let still = push[i] / drag;
            let v = still + (vel[i] - still) * (-drag * dt).exp();
            pos[i] = finite(pos[i] + (vel[i] + v) * 0.5 * dt, pos[i]);
            vel[i] = finite(v, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_are_betaflights() {
        let r = Rates {
            rc_rate: 1.2,
            super_rate: 0.75,
            expo: 0.3,
        };
        let deg = |x| r.at(x).to_degrees();
        // What its configurator shows for these.
        assert!((deg(1.0) - 960.0).abs() < 0.1 && (deg(-1.0) + 960.0).abs() < 0.1);
        assert!((deg(0.5) - 141.6).abs() < 0.1, "{}", deg(0.5));
        assert_eq!(deg(0.0), 0.0);
    }

    #[test]
    fn angles_round_trip_however_it_turns() {
        let mut p = Pose::of(0.4, 0.3, 0.0);
        let mut yaw = 0.4;
        for i in 0..4000 {
            let by = if i % 900 < 500 {
                p.0[0].map(|x| x * 0.03)
            } else {
                add(p.0[2].map(|x| x * 0.02), p.0[1], 0.01)
            };
            p = p.turned(by);
            let [y, pitch, roll] = p.angles(yaw);
            yaw = y;
            let q = Pose::of(y, pitch, roll);
            for (a, b) in p.0.iter().zip(&q.0) {
                assert!(dot(*a, *b) > 0.99999, "{i}: {p:?} {q:?}");
            }
        }
        // Looking straight up as well.
        let p = Pose::of(0.4, std::f32::consts::FRAC_PI_2, 0.3);
        let [y, pitch, roll] = p.angles(0.4);
        let q = Pose::of(y, pitch, roll);
        assert!(p.0.iter().zip(&q.0).all(|(a, b)| dot(*a, *b) > 0.99999));
    }
}
