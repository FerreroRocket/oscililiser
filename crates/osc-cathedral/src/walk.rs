//! Walking, flying and the automatic tour.

mod drone;
mod tour;

use crate::crumble::{Role, front, stands};
use crate::model::{Collider, Shape};
use crate::plan::{
    ALTAR_Z, APSE_R, APSE_Z, CHAPEL_BACK, CROSSING_Z0, CROSSING_Z1, CROWN, TRANSEPT_END,
};
use drone::{Craft, Drone};
pub use drone::{Rates, Sticks};
use osc_core::cathedral::{CathedralCamera, CathedralState, Zone};
use osc_core::config::CathedralConfig;
use std::f32::consts::{PI, TAU};
use tour::Tour;

/// The visitor's radius. m.
const RADIUS: f32 = 0.35;
/// Eye height. m.
const EYE: f32 = 1.7;
/// Height of the altar's steps. m.
const STEP: f32 = 0.9;
/// Time constant of getting up to speed and of stopping. s.
const ACCEL_S: f32 = 0.1;
/// The same in flight. s.
const FLY_ACCEL_S: f32 = 0.25;
/// Flying speed as a multiple of walking.
const FLY_SPEED: f32 = 2.5;
/// Speed multiple when running.
const RUN: f32 = 2.2;
/// Upward speed of a jump and gravity. m/s, m/s².
const JUMP: f32 = 4.0;
const GRAVITY: f32 = 9.8;
/// Longest move checked against the walls in one go. m.
const SUBSTEP: f32 = 0.1;
/// How fast a visitor is eased out of stone that comes back where they stand. m/s.
const EASE_OUT: f32 = 4.5;
/// Head bob height (m) and stride (m).
const BOB: f32 = 0.035;
const STRIDE: f32 = 1.6;
/// Radians of turn per mouse count at sensitivity 1.
const LOOK: f32 = 0.0022;
/// Mouse counts in a frame that take over from a drone.
const LOOK_TAKES: f32 = 3.0;
const PITCH_MAX: f32 = 89.0 * PI / 180.0;
/// The flight bubble: centre and radius. m.
const BUBBLE: ([f32; 3], f32) = ([0.0, 10.0, -35.0], 160.0);
/// Where walking is possible at all (the walls do the rest): x, then z from and to.
/// Nothing flies lower. m
const LOWEST: f32 = 0.3;
const BOUND_X: f32 = TRANSEPT_END - RADIUS;
const BOUND_Z: (f32, f32) = (APSE_Z - APSE_R - 2.0, -RADIUS);

/// How the eye moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WalkMode {
    /// On the floor, with collisions and jumping.
    #[default]
    Walk,
    /// Free flight.
    Fly,
    /// By itself, along slow cinematic paths that suit the moment.
    Tour,
}

/// One frame of input.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WalkInput {
    /// −1 back .. 1 forward.
    pub forward: f32,
    /// −1 left .. 1 right.
    pub right: f32,
    /// −1 down .. 1 up (flying); > 0 = jump (walking).
    pub up: f32,
    /// Mouse movement since the last frame, raw counts: right and down positive.
    pub look: [f32; 2],
    /// Turn by this much, whatever the mouse's speed: right and down positive. Radians.
    pub turn: [f32; 2],
    /// Move faster.
    pub run: bool,
    /// Flying as a drone: the sticks. None: nobody holds them (one in the air stops there).
    pub drone: Option<Sticks>,
}

/// A glide from a frozen view into the current mode.
#[derive(Debug, Clone, Copy)]
struct Glide {
    from: CathedralCamera,
    t: f32,
    dur: f32,
}

/// The visitor.
pub struct Walker {
    speed: f32,
    sensitivity: f32,
    fov: f32,
    mode: WalkMode,
    /// Walking: x, z. Flying: the eye.
    pos: [f32; 3],
    vel: [f32; 3],
    yaw: f32,
    pitch: f32,
    /// Height of the floor underfoot, smoothed; jump height and its speed.
    floor: f32,
    jump: f32,
    rise: f32,
    /// Distance walked (for the bob) and the bob's height now.
    stride: f32,
    bob: f32,
    tour: Tour,
    glide: Option<Glide>,
    /// Flying as a drone, from the first touch of its sticks until a key or the mouse is used.
    drone: Option<Drone>,
    /// Its camera's tilt. Radians.
    tilt: f32,
    craft: Craft,
    view: CathedralCamera,
    reach: Reach,
    /// The church was open: see [`Walker::bring_back`].
    out: bool,
    /// Where the returning stone is easing the visitor to.
    home: Option<[f32; 2]>,
}

fn finite(x: f32, or: f32) -> f32 {
    if x.is_finite() { x } else { or }
}

fn axis(x: f32) -> f32 {
    finite(x, 0.0).clamp(-1.0, 1.0)
}

fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Floor height: the steps before the altar.
fn ground(x: f32, z: f32) -> f32 {
    let along = smooth((ALTAR_Z + 6.0 - z) / 2.0);
    let across = smooth((5.5 - x.abs()) / 1.0);
    STEP * along * across
}

/// Is this collider's stone still there, next to `p`? What has crumbled or flown off, or is only neon,
/// doesn't stop anyone.
fn there(c: &Collider, p: [f32; 2], show: &CathedralState) -> bool {
    let z = &show.broken.zones[c.zone as usize];
    if show.skeleton > 0.5 && c.role != Role::Loose {
        return false;
    }
    if c.role != Role::Loose && front(z, c.role) < 0.0 {
        return true;
    }
    let near = match c.shape {
        Shape::Circle { at, .. } => at,
        Shape::Box { min, max } => [p[0].clamp(min[0], max[0]), p[1].clamp(min[1], max[1])],
    };
    stands(z, c.zone, c.role, near[0], near[1])
}

/// Keep a circle of the visitor's size at `p` (x, z) out of every collider that stands and inside the
/// bounds.
fn resolve(mut p: [f32; 2], colliders: &[Collider], show: &CathedralState) -> [f32; 2] {
    for _ in 0..4 {
        let before = p;
        for c in colliders {
            if !there(c, p, show) {
                continue;
            }
            match c.shape {
                Shape::Circle { at, r } => {
                    let d = [p[0] - at[0], p[1] - at[1]];
                    let len = d[0].hypot(d[1]);
                    let min = r + RADIUS;
                    if len < min {
                        let n = if len > 1e-5 {
                            [d[0] / len, d[1] / len]
                        } else {
                            [1.0, 0.0]
                        };
                        p = [at[0] + n[0] * min, at[1] + n[1] * min];
                    }
                }
                Shape::Box { min, max } => {
                    let near = [p[0].max(min[0]).min(max[0]), p[1].max(min[1]).min(max[1])];
                    let d = [p[0] - near[0], p[1] - near[1]];
                    let len = d[0].hypot(d[1]);
                    if len >= RADIUS {
                        continue;
                    }
                    if len > 1e-5 {
                        p = [near[0] + d[0] / len * RADIUS, near[1] + d[1] / len * RADIUS];
                    } else {
                        // Inside: out through the nearest face.
                        let ways = [
                            (p[0] - min[0], [min[0] - RADIUS, p[1]]),
                            (max[0] - p[0], [max[0] + RADIUS, p[1]]),
                            (p[1] - min[1], [p[0], min[1] - RADIUS]),
                            (max[1] - p[1], [p[0], max[1] + RADIUS]),
                        ];
                        p = ways
                            .iter()
                            .fold(ways[0], |a, &b| if b.0 < a.0 { b } else { a })
                            .1;
                    }
                }
            }
        }
        p = [
            p[0].clamp(-BOUND_X, BOUND_X),
            p[1].clamp(BOUND_Z.0, BOUND_Z.1),
        ];
        if p == before {
            break;
        }
    }
    p
}

/// The floor plan in cells of [`Reach::CELL`]: where a visitor can walk to from the door in the whole church.
/// Someone who walked out through a missing wall is brought back to it when the walls return.
#[derive(Debug, Clone, Default)]
struct Reach {
    ok: Vec<bool>,
    of: usize,
}

impl Reach {
    const CELL: f32 = 0.25;
    const N: (usize, usize) = (161, 325);

    fn at(i: usize, k: usize) -> [f32; 2] {
        [
            (i as f32 - (Self::N.0 / 2) as f32) * Self::CELL,
            -(k as f32) * Self::CELL,
        ]
    }

    fn new(colliders: &[Collider]) -> Reach {
        let whole = CathedralState::default();
        let (w, h) = Self::N;
        let mut ok = vec![false; w * h];
        // The middle of the first bay, clear of the organ.
        let mut todo = vec![(w / 2, 16usize)];
        while let Some((i, k)) = todo.pop() {
            let p = Self::at(i, k);
            if ok[k * w + i] {
                continue;
            }
            let q = resolve(p, colliders, &whole);
            if (q[0] - p[0]).hypot(q[1] - p[1]) > 1e-3 {
                continue;
            }
            ok[k * w + i] = true;
            if i > 0 {
                todo.push((i - 1, k));
            }
            if i + 1 < w {
                todo.push((i + 1, k));
            }
            if k > 0 {
                todo.push((i, k - 1));
            }
            if k + 1 < h {
                todo.push((i, k + 1));
            }
        }
        Reach {
            ok,
            of: colliders.len(),
        }
    }

    /// `None` if `p` is a place to walk to, else the nearest one that is.
    fn back(&self, p: [f32; 2]) -> Option<[f32; 2]> {
        let (w, h) = Self::N;
        let mut best: Option<(f32, [f32; 2])> = None;
        for k in 0..h {
            for i in 0..w {
                if self.ok[k * w + i] {
                    let q = Self::at(i, k);
                    let d = (q[0] - p[0]).hypot(q[1] - p[1]);
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, q));
                    }
                }
            }
        }
        best.filter(|b| b.0 > 2.0 * Self::CELL).map(|b| b.1)
    }
}

/// Within the church's walls and under its roof.
fn indoors(p: [f32; 3]) -> bool {
    let half = if (CROSSING_Z1..=CROSSING_Z0).contains(&p[2]) {
        TRANSEPT_END
    } else {
        CHAPEL_BACK
    };
    p[0].abs() < half && p[1] < CROWN - 1.0 && p[2] < 0.0 && p[2] > APSE_Z - APSE_R
}

/// Where the chandeliers hang down the middle (their z), how wide they are and between which heights.
const CHANDELIERS: ([f32; 3], f32, (f32, f32)) = ([-17.5, -31.5, -58.5], 2.0, (8.8, 13.6));

/// In a chandelier or on its chain.
fn chandelier(p: [f32; 3]) -> bool {
    let (at, wide, (lo, hi)) = CHANDELIERS;
    at.iter().any(|&z| {
        let r = p[0].hypot(p[2] - z);
        (p[1] > lo && p[1] < hi && r < wide) || (p[1] >= hi && r < 0.6)
    })
}

/// Would a gliding eye be in stone here? `tour` glides also keep to the middle vessel, clear of the piers,
/// their statues and the altar's canopy.
fn blocked(p: [f32; 3], tour: bool) -> bool {
    let off_vessel = p[0].abs() > 4.7 || p[0].hypot(p[2] - ALTAR_Z) < 3.0 && p[1] < 14.0;
    chandelier(p) || tour && off_vessel
}

/// Is the stone still (mostly) standing?
fn standing(show: &CathedralState) -> bool {
    show.broken
        .zones
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != Zone::Floor as usize)
        .all(|(_, z)| z.out.max(z.fall).max(z.bones) < 0.1)
}

impl Walker {
    /// The middle of the first bay, clear of the organ. looking at the altar.
    pub fn new(config: &CathedralConfig) -> Walker {
        let view = CathedralCamera::default();
        let mut w = Walker {
            speed: 4.0,
            sensitivity: 1.0,
            fov: view.fov_deg,
            mode: WalkMode::Walk,
            pos: view.pos,
            vel: [0.0; 3],
            yaw: view.yaw,
            pitch: view.pitch,
            floor: 0.0,
            jump: 0.0,
            rise: 0.0,
            stride: 0.0,
            bob: 0.0,
            tour: Tour::default(),
            glide: None,
            drone: None,
            tilt: 0.0,
            craft: Craft {
                thrust: 1.0,
                mass: 1.0,
                rates: Rates {
                    rc_rate: 1.0,
                    super_rate: 0.0,
                    expo: 0.0,
                },
            },
            view,
            reach: Reach::default(),
            out: false,
            home: None,
        };
        w.set_config(config);
        w.view.fov_deg = w.fov;
        w
    }

    /// Apply changed settings.
    pub fn set_config(&mut self, config: &CathedralConfig) {
        self.speed = finite(config.walk_speed, 4.0).clamp(1.0, 12.0);
        self.sensitivity = finite(config.mouse_sensitivity, 1.0).clamp(0.1, 5.0);
        self.fov = finite(config.fov_deg, 72.0).clamp(50.0, 100.0);
        self.tilt = finite(config.drone_camera_tilt_deg, 20.0)
            .clamp(0.0, 60.0)
            .to_radians();
        self.craft = Craft {
            thrust: finite(config.drone_thrust_g, 2300.0).clamp(50.0, 5000.0),
            mass: finite(config.drone_mass_g, 650.0).clamp(25.0, 700.0),
            rates: Rates {
                rc_rate: finite(config.drone_rc_rate, 1.2).clamp(0.01, 2.55),
                super_rate: finite(config.drone_super_rate, 0.75).clamp(0.0, 0.99),
                expo: finite(config.drone_expo, 0.3).clamp(0.0, 1.0),
            },
        };
    }

    /// Current mode.
    pub fn mode(&self) -> WalkMode {
        self.mode
    }

    /// Switch mode, continuing smoothly from the current view.
    pub fn set_mode(&mut self, mode: WalkMode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.glide = None;
        self.drone = None;
        self.vel = [0.0; 3];
        self.yaw = self.view.yaw;
        self.pitch = self.view.pitch.clamp(-PITCH_MAX, PITCH_MAX);
        self.pos = self.view.pos;
        match mode {
            WalkMode::Walk => {
                self.pos[0] = self.pos[0].clamp(-BOUND_X, BOUND_X);
                self.pos[2] = self.pos[2].clamp(BOUND_Z.0, BOUND_Z.1);
                self.floor = ground(self.pos[0], self.pos[2]);
                (self.jump, self.rise, self.bob) = (0.0, 0.0, 0.0);
                let down = (self.view.pos[1] - EYE - self.floor).abs();
                self.glide = (down > 0.05 || self.view.roll != 0.0).then_some(Glide {
                    from: self.view,
                    t: 0.0,
                    dur: (0.4 + down * 0.06).min(2.5),
                });
            }
            WalkMode::Fly => {}
            WalkMode::Tour => {
                self.tour.restart();
                self.glide = Some(Glide {
                    from: self.view,
                    t: 0.0,
                    dur: 4.0,
                });
            }
        }
    }

    /// Eye position.
    pub fn eye(&self) -> [f32; 3] {
        self.view.pos
    }

    fn turn(&mut self, input: &WalkInput) {
        let k = LOOK * self.sensitivity;
        let by = |i: usize| finite(input.look[i], 0.0) * k + finite(input.turn[i], 0.0);
        self.yaw = wrap(self.yaw - by(0));
        self.pitch = (self.pitch - by(1)).clamp(-PITCH_MAX, PITCH_MAX);
    }

    /// Ease the velocity towards `want`; returns how far that moves in `dt`.
    fn push(&mut self, want: [f32; 3], tau: f32, dt: f32) -> [f32; 3] {
        let e = (-dt / tau).exp();
        std::array::from_fn(|i| {
            let off = self.vel[i] - want[i];
            self.vel[i] = want[i] + off * e;
            want[i] * dt + off * tau * (1.0 - e)
        })
    }

    /// Ease the visitor out of stone that has come back where they stand, or back in if they are outside
    /// as the walls close. True while that is going on.
    fn bring_back(&mut self, colliders: &[Collider], show: &CathedralState, dt: f32) -> bool {
        let closed = standing(show) && show.skeleton < 0.5;
        if !closed {
            self.out = true;
            self.home = None;
        } else if self.out {
            self.out = false;
            self.home = self.reach.back([self.pos[0], self.pos[2]]);
        }
        let p = [self.pos[0], self.pos[2]];
        let to = match self.home {
            Some(h) => h,
            None => {
                let q = resolve(p, colliders, show);
                if (q[0] - p[0]).hypot(q[1] - p[1]) < 0.05 {
                    return false;
                }
                q
            }
        };
        let d = [to[0] - p[0], to[1] - p[1]];
        let len = d[0].hypot(d[1]);
        let k = if len > 1e-4 {
            (EASE_OUT * dt / len).min(1.0)
        } else {
            1.0
        };
        (self.pos[0], self.pos[2]) = (p[0] + d[0] * k, p[1] + d[1] * k);
        if k >= 1.0 {
            self.home = None;
        }
        self.vel = [0.0; 3];
        true
    }

    fn walk(&mut self, input: &WalkInput, colliders: &[Collider], show: &CathedralState, dt: f32) {
        let (mut f, mut r) = (axis(input.forward), axis(input.right));
        let len = f.hypot(r);
        if len > 1.0 {
            (f, r) = (f / len, r / len);
        }
        let speed = self.speed * if input.run { RUN } else { 1.0 };
        let (sin, cos) = self.yaw.sin_cos();
        let want = [
            (cos * r - sin * f) * speed,
            0.0,
            (-sin * r - cos * f) * speed,
        ];
        let step = self.push(want, ACCEL_S, dt);
        let start = [self.pos[0], self.pos[2]];
        let n = ((step[0].hypot(step[2]) / SUBSTEP).ceil() as usize).clamp(1, 256);
        let pushed = self.bring_back(colliders, show, dt);
        let mut p = [self.pos[0], self.pos[2]];
        if !pushed {
            p = resolve(p, colliders, show);
        }
        for _ in 0..if pushed { 0 } else { n } {
            let to = [p[0] + step[0] / n as f32, p[1] + step[2] / n as f32];
            let out = resolve(to, colliders, show);
            // Lose the speed that went into a wall, keep what slides along it.
            let push = [out[0] - to[0], out[1] - to[1]];
            let len = push[0].hypot(push[1]);
            if len > 1e-6 {
                let normal = [push[0] / len, push[1] / len];
                let into = self.vel[0] * normal[0] + self.vel[2] * normal[1];
                if into < 0.0 {
                    self.vel[0] -= normal[0] * into;
                    self.vel[2] -= normal[1] * into;
                }
            }
            p = out;
        }
        (self.pos[0], self.pos[2]) = (p[0], p[1]);

        self.floor = {
            let want = ground(p[0], p[1]);
            want + (self.floor - want) * (-dt / 0.12).exp()
        };
        if axis(input.up) > 0.0 && self.jump <= 0.0 {
            self.rise = JUMP;
            self.jump = 1e-4;
        }
        if self.jump > 0.0 {
            self.jump += self.rise * dt - 0.5 * GRAVITY * dt * dt;
            self.rise -= GRAVITY * dt;
            if self.jump <= 0.0 {
                (self.jump, self.rise) = (0.0, 0.0);
            }
        }
        let moved = (p[0] - start[0]).hypot(p[1] - start[1]);
        self.stride = (self.stride + moved / STRIDE).fract();
        let pace = if self.jump > 0.0 || dt <= 0.0 {
            0.0
        } else {
            (moved / dt / self.speed).min(1.0)
        };
        self.bob = BOB * pace + (self.bob - BOB * pace) * (-dt / 0.15).exp();
        self.pos[1] = self.floor + EYE + self.jump + self.bob * (self.stride * TAU).sin();
    }

    /// Fly as a drone, if that is how it is being flown.
    fn pilot(&mut self, input: &WalkInput, dt: f32) -> bool {
        let keys = [input.forward, input.right, input.up].map(axis) != [0.0; 3]
            || input.turn != [0.0; 2]
            || input.look[0].abs() + input.look[1].abs() >= LOOK_TAKES;
        if keys {
            if self.drone.take().is_some() {
                self.pitch = self.pitch.clamp(-PITCH_MAX, PITCH_MAX);
                // Out of the bank it was in.
                self.glide = Some(Glide {
                    from: self.view,
                    t: 0.0,
                    dur: 0.6,
                });
            }
            return false;
        }
        if self.drone.is_none() && input.drone.is_some_and(|s| s.awake) {
            self.drone = Some(Drone::new(&self.view, self.tilt));
            self.pos = self.view.pos;
            self.glide = None;
        }
        let Some(drone) = &mut self.drone else {
            return false;
        };
        let Some(sticks) = input.drone else {
            self.vel = [0.0; 3];
            return true;
        };
        drone.fly(&sticks, &mut self.pos, &mut self.vel, &self.craft, dt);
        [self.yaw, self.pitch, self.view.roll] = drone.look(self.tilt, self.yaw);
        self.fence();
        // Along the floor, not through it.
        if self.pos[1] <= LOWEST {
            self.vel[1] = self.vel[1].max(0.0);
            for v in [0, 2] {
                self.vel[v] *= (-3.0 * dt).exp();
            }
        }
        true
    }

    /// Keep a flight within the world.
    fn fence(&mut self) {
        let (centre, radius) = BUBBLE;
        let off: [f32; 3] = std::array::from_fn(|i| self.pos[i] - centre[i]);
        let len = off.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len > radius {
            self.pos = std::array::from_fn(|i| centre[i] + off[i] * radius / len);
            let out = (0..3).map(|i| self.vel[i] * off[i]).sum::<f32>().max(0.0) / (len * len);
            self.vel = std::array::from_fn(|i| self.vel[i] - off[i] * out);
        }
        self.pos[1] = self.pos[1].max(LOWEST);
    }

    fn fly(&mut self, input: &WalkInput, dt: f32) {
        let (f, r, u) = (axis(input.forward), axis(input.right), axis(input.up));
        let speed = self.speed * FLY_SPEED * if input.run { RUN } else { 1.0 };
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let want = [
            (-sy * cp * f + cy * r) * speed,
            (sp * f + u) * speed,
            (-cy * cp * f - sy * r) * speed,
        ];
        let step = self.push(want, FLY_ACCEL_S, dt);
        for (p, s) in self.pos.iter_mut().zip(step) {
            *p += s;
        }
        self.fence();
    }

    /// Move for `dt` seconds. `show` is the last frame's state (the tour follows the music through it).
    pub fn step(
        &mut self,
        input: &WalkInput,
        colliders: &[Collider],
        show: &CathedralState,
        dt: f32,
    ) {
        let dt = finite(dt, 0.0).clamp(0.0, 0.25);
        if self.reach.of != colliders.len() || self.reach.ok.is_empty() {
            self.reach = Reach::new(colliders);
        }
        let mut cam = self.view;
        cam.fov_deg = self.fov;
        cam.roll = 0.0;
        match self.mode {
            WalkMode::Walk => {
                self.turn(input);
                self.walk(input, colliders, show, dt);
                (cam.pos, cam.yaw, cam.pitch) = (self.pos, self.yaw, self.pitch);
            }
            WalkMode::Fly => {
                if self.pilot(input, dt) {
                    (cam.yaw, cam.pitch, cam.roll) = (self.yaw, self.pitch, self.view.roll);
                } else {
                    self.turn(input);
                    self.fly(input, dt);
                    (cam.yaw, cam.pitch) = (self.yaw, self.pitch);
                }
                cam.pos = self.pos;
            }
            WalkMode::Tour => {
                if self.tour.advance(show, dt) {
                    self.glide = Some(Glide {
                        from: self.view,
                        t: 0.0,
                        dur: 4.0,
                    });
                }
                let (pos, look) = self.tour.pose();
                let d: [f32; 3] = std::array::from_fn(|i| look[i] - pos[i]);
                cam.pos = pos;
                cam.yaw = (-d[0]).atan2(-d[2]);
                cam.pitch = d[1].atan2(d[0].hypot(d[2])).clamp(-PITCH_MAX, PITCH_MAX);
            }
        }
        if let Some(mut g) = self.glide.take() {
            g.t += dt;
            let x = g.t / g.dur;
            if x < 1.0 {
                let k = smooth(x);
                // From high outside: across first, then down.
                let high = g.from.pos[1] > 30.0 && cam.pos[1] < g.from.pos[1];
                let (kh, kv) = if high {
                    (smooth(x * 1.6), smooth((x - 0.35) / 0.65))
                } else {
                    (k, k)
                };
                let (to, aim) = (cam.pos, (cam.yaw, cam.pitch));
                cam.pos = std::array::from_fn(|i| {
                    let k = if i == 1 { kv } else { kh };
                    g.from.pos[i] + (to[i] - g.from.pos[i]) * k
                });
                cam.yaw = wrap(g.from.yaw + wrap(cam.yaw - g.from.yaw) * k);
                cam.pitch = g.from.pitch + (cam.pitch - g.from.pitch) * k;
                cam.roll = wrap(g.from.roll + wrap(cam.roll - g.from.roll) * k);
                let walled = standing(show) && show.skeleton < 0.5;
                // Near the floor, round the piers and pews rather than through them.
                if self.mode == WalkMode::Walk && cam.pos[1] < 3.0 && walled {
                    let p = resolve([cam.pos[0], cam.pos[2]], colliders, show);
                    (cam.pos[0], cam.pos[2]) = (p[0], p[1]);
                }
                // No gliding through stone: if the way leads there, cut instead.
                let through = self.mode != WalkMode::Fly
                    && walled
                    && indoors(to)
                    && (!indoors(g.from.pos) || blocked(cam.pos, self.mode == WalkMode::Tour));
                if through {
                    cam.pos = to;
                    (cam.yaw, cam.pitch) = aim;
                } else {
                    self.glide = Some(g);
                }
            }
        }
        self.view = cam;
    }

    /// The view: the walker's eye plus the Conductor's offsets in `show.camera`.
    pub fn camera(&self, show: &CathedralState) -> CathedralCamera {
        let o = &show.camera;
        let small = |x: f32, max: f32| finite(x, 0.0).clamp(-max, max);
        let mut c = self.view;
        for (p, d) in c.pos.iter_mut().zip(o.pos) {
            // A default state holds an eye, not an offset: it is ignored.
            *p += if d.abs() <= 0.5 { small(d, 0.5) } else { 0.0 };
        }
        c.yaw += small(o.yaw, 0.1);
        c.pitch += small(o.pitch, 0.1);
        if self.drone.is_none() {
            c.pitch = c.pitch.clamp(-PITCH_MAX, PITCH_MAX);
        }
        c.roll += small(o.roll, 0.1);
        let kick = finite(o.fov_deg, 0.0);
        c.fov_deg = self.fov + if kick.abs() <= 8.0 { kick } else { 0.0 };
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_can_leave_the_whole_church() {
        let r = Reach::new(&crate::build().colliders);
        let (w, h) = Reach::N;
        let mut n = 0;
        for k in 0..h {
            for i in 0..w {
                let [x, z] = Reach::at(i, k);
                if r.ok[k * w + i] {
                    n += 1;
                    let inside = x.abs() < CHAPEL_BACK || (CROSSING_Z1..CROSSING_Z0).contains(&z);
                    assert!(inside, "a leak at {x} {z}");
                }
            }
        }
        assert!(n > 5000, "{n}");
    }
}
