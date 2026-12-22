//! Where every stone is: a closed-form rigid pose from its rest place, its seed and the [`Break`].
//!
//! Runs on the CPU (about 0.1 µs a stone), so that every pass sees the very same poses, culling and level of
//! detail stay exact while the building flies, and it can be tested without a GPU.

use bytemuck::{Pod, Zeroable};
use osc_cathedral::model::Piece;
use osc_core::cathedral::{Break, Formation, Zone};
use std::f32::consts::{PI, TAU};

/// A stone now, 48 bytes (mirrors `struct Pose` in geometry.wgsl).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Pose {
    /// Origin.
    pub pos: [f32; 3],
    /// How far it has left home, 0..1 (hot edges, open-air light).
    pub loose: f32,
    /// Rotation.
    pub quat: [f32; 4],
    /// Shrinks the stone: 1 at home, 0 = gone.
    pub shrink: f32,
    /// Unused.
    pub pad: [f32; 3],
}

type V3 = [f32; 3];

/// Closest a loose stone's *surface* may come to the eye. Metres.
pub const EYE_CLEAR: f32 = 3.0;
/// Depth of a whole fall. Metres.
const DEPTH: f32 = 120.0;
/// Half-width a falling stone must clear, so it doesn't sink through the floor. Metres.
const FLOOR_HALF: f32 = 15.0;

fn add(a: V3, b: V3, k: f32) -> V3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}
fn len(a: V3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn unit_or(a: V3, or: V3) -> V3 {
    let l = len(a);
    if l > 1e-4 { a.map(|x| x / l) } else { or }
}
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// 0..1 from a stone's seed and a channel.
fn rnd(seed: f32, i: u32, channel: u32) -> f32 {
    let mut h = seed.to_bits() ^ i.wrapping_mul(0x9E37_79B9) ^ channel.wrapping_mul(0x85EB_CA6B);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}
fn rnd_unit(seed: f32, i: u32, channel: u32) -> V3 {
    let z = rnd(seed, i, channel) * 2.0 - 1.0;
    let (s, c) = (rnd(seed, i, channel + 1) * TAU).sin_cos();
    let r = (1.0 - z * z).max(0.0).sqrt();
    [r * c, z, r * s]
}
fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
fn quat_unit(q: [f32; 4]) -> [f32; 4] {
    let l = q.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    q.map(|x| x / l)
}

impl Pose {
    /// At rest.
    pub fn home(p: &Piece) -> Pose {
        Pose {
            pos: p.pos,
            loose: 0.0,
            quat: p.quat,
            shrink: 1.0,
            pad: [0.0; 3],
        }
    }
}

/// True if any zone is broken up.
pub fn broken(b: &Break) -> bool {
    b.zones
        .iter()
        .any(|z| z.out > 0.0 || z.fall > 0.0 || z.float > 0.0 || z.gather > 0.0)
}

/// Where stone `i` floats in the formation: (position, shrink).
fn slot(b: &Break, seed: f32, i: u32, big: f32) -> (V3, f32) {
    let r = |c| rnd(seed, i, c);
    // Big stones shrink more, so that the shape reads and none of them blocks the view.
    let small = (1.5 / big.max(0.1)).clamp(0.18, 0.85);
    match b.formation {
        Formation::Rings => {
            // Five thin tilted rings, the outer ones slower.
            let k = (r(20) * 5.0).floor().min(4.0);
            let radius = 14.0 + k * 6.5 + (r(21) - 0.5) * 2.4;
            let a = TAU * (r(22) + b.turn * (1.0 - k * 0.13));
            let tilt = -0.42 - 0.04 * k;
            let (s, c) = a.sin_cos();
            let y = (r(23) - 0.5) * 0.9;
            let (x, z) = (radius * c, radius * s);
            // Tilt about x (the near side arches over your head), and a little about z.
            let (st, ct) = tilt.sin_cos();
            let p = [x, y * ct - z * st, z * ct + y * st];
            ([p[0], p[1] + 0.22 * p[0] + 19.0, p[2] - 36.0], small)
        }
        Formation::Helix => {
            let strand = if r(20) < 0.5 { 0.0 } else { PI };
            let h = r(21);
            let a = strand + h * TAU * 3.2 + b.turn * TAU;
            let radius = 10.5 + (r(22) - 0.5) * 2.4;
            let (s, c) = a.sin_cos();
            (
                [
                    radius * c,
                    15.5 + radius * s * 0.95,
                    6.0 - h * 92.0 + (r(23) - 0.5) * 3.0,
                ],
                small,
            )
        }
        Formation::Tunnel => {
            // An open-bottomed tube streaming to the altar.
            let h = (r(21) + b.turn * 0.25).rem_euclid(1.0);
            let a = -0.45 + r(20) * (PI + 0.9) + 0.3 * (b.turn * TAU * 0.25).sin();
            let radius = 13.5 + r(22) * 3.0;
            let (s, c) = a.sin_cos();
            let ends = smooth(0.0, 0.08, h) * smooth(1.0, 0.9, h);
            (
                [radius * c, 7.0 + radius * s * 1.05, 28.0 - h * 150.0],
                small * ends,
            )
        }
        Formation::Sphere => {
            let z = r(20) * 2.0 - 1.0;
            let lat = (z * 9.0).round() / 9.0 * 0.6 + z * 0.4;
            let a = r(21) * TAU + b.turn * TAU * (1.0 - 0.4 * lat.abs());
            let radius = 16.5;
            let rr = radius * (1.0 - lat * lat).max(0.0).sqrt();
            let (s, c) = a.sin_cos();
            ([rr * c, 21.5 + radius * lat, -40.0 + rr * s], small)
        }
    }
}

/// The pose of stone `i`. `radius` = its bounding radius, `eye` = the walker's eye.
pub fn pose(p: &Piece, i: u32, radius: f32, b: &Break, eye: V3) -> Pose {
    let home = Pose::home(p);
    let z = &b.zones[(p.zone as usize).min(b.zones.len() - 1)];
    let floor = p.zone == Zone::Floor as u32;
    let rel = add(p.pos, b.epicentre, -1.0);
    let arrived = smooth(0.0, 7.0, b.shock - len(rel));
    let stagger = |v: f32, lag: f32, c: u32| {
        (v.clamp(0.0, 1.0) * (1.0 + lag) - lag * rnd(p.seed, i, c)).clamp(0.0, 1.0)
    };
    let cap = if floor { 0.15 } else { 1.0 };
    let out = z.out.clamp(0.0, cap) * arrived;
    let float = z.float.clamp(0.0, 1.0) * arrived;
    let (fall, gather) = if floor {
        (0.0, 0.0)
    } else {
        (
            stagger(z.fall * arrived, 0.45, 1),
            stagger(z.gather * arrived, 0.5, 2),
        )
    };
    if out <= 0.0 && float <= 0.0 && fall <= 0.0 && gather <= 0.0 {
        return home;
    }
    let r = |c| rnd(p.seed, i, c);
    let side = if p.pos[0].abs() > 0.3 {
        p.pos[0].signum()
    } else if r(3) < 0.5 {
        -1.0
    } else {
        1.0
    };
    let loose = (out * 2.5 + float * 0.6 + fall * 5.0 + gather * 2.0).min(1.0);
    let jolt = b.jolt.clamp(0.0, 1.0) * loose;
    let wander = rnd_unit(p.seed, i, 4);

    if floor {
        // Slabs only sink and drift apart a little; never up, never far.
        let sink = 0.5 + 0.5 * (b.drift * (0.4 + 0.5 * r(6)) + r(7) * TAU).sin();
        let near = smooth(1.5, 8.0, len(add(p.pos, eye, -1.0)));
        let away = [p.pos[0], 0.0, p.pos[2] + 34.0].map(|x| x * (0.05 * float + 0.5 * out));
        let mut pos = add(p.pos, away, near);
        pos[1] -= (float * (0.03 + 0.16 * sink) + out * 2.0 * r(8)) * near;
        let a = 0.05 * float * near * wander[1];
        let q = quat_unit([wander[0] * a, 0.0, wander[2] * a, 1.0]);
        return Pose {
            pos,
            loose: loose * 0.5,
            quat: quat_unit(quat_mul(q, p.quat)),
            ..home
        };
    }

    // Away from the nave's axis and from the epicentre.
    let axis = unit_or([p.pos[0], (p.pos[1] - 7.0) * 0.9, 0.0], [side, 0.3, 0.0]);
    let blast = unit_or(rel, axis);
    let mut dir: V3 = std::array::from_fn(|k| {
        axis[k] + 0.55 * blast[k] + 0.45 * wander[k] + [side * 0.35, 0.3, 0.0][k]
    });
    if dir[1] < 0.05 {
        dir[1] = 0.05 + 0.3 * r(9);
    }
    let dir = unit_or(dir, axis);
    // Farther ahead means farther aside, or the end of the nave would stay in the middle of the view.
    let far = 22.0 + 46.0 * r(10) + 0.7 * (p.pos[2] - eye[2]).abs();
    let eased = 1.0 - (1.0 - out).powf(2.6);
    let mut pos = add(p.pos, dir, far * eased);

    // Hovering: gaps open, stones bob.
    let hover = float.max(loose * 0.7);
    let w = 0.35 + 0.5 * r(11);
    let bob = |c: u32, k: f32| (b.drift * w * k + r(c) * TAU).sin();
    let gap = [p.pos[0], p.pos[1] - 5.0, (p.pos[2] + 34.0) * 0.45];
    pos = add(pos, gap, 0.2 * float * (0.7 + 0.6 * r(12)));
    let sway = [
        bob(13, 0.7) * 0.35,
        bob(14, 1.0) * 0.55,
        bob(15, 0.8) * 0.35,
    ];
    pos = add(pos, sway, hover);
    pos = add(pos, dir, jolt * (0.6 + 1.6 * r(16)));

    // Falling: slide out past the floor's edge, then drop, faster and faster.
    if fall > 0.0 {
        let need = (FLOOR_HALF + radius + 4.0 * r(17) - pos[0].abs()).max(0.0);
        let slide = 0.30 * (need / FLOOR_HALF).min(1.0);
        let land = (pos[1].max(0.0) / DEPTH).sqrt();
        let wait = (slide - land).clamp(0.0, 0.4);
        if need > 0.0 {
            pos[0] += side * need * smooth(0.0, slide.max(0.02), fall);
        }
        let t = ((fall - wait) / (1.0 - wait)).clamp(0.0, 1.0);
        pos[1] -= DEPTH * t * t;
    }

    // Tumbling. Bounded angles, so slow time never spins a stone that has just come loose.
    let turn = eased * (2.0 + 5.0 * r(18)) + fall * fall * (4.0 + 6.0 * r(19));
    let rock = hover * (0.16 + 0.22 * eased) * bob(24, 0.9) + jolt * 0.12 * wander[0];
    let (s, c) = ((turn + rock) * 0.5).sin_cos();
    let spin_axis = rnd_unit(p.seed, i, 25);
    let mut quat = quat_mul(
        [spin_axis[0] * s, spin_axis[1] * s, spin_axis[2] * s, c],
        p.quat,
    );

    // At the very end of an explosion half of it is only dust, and the view is free.
    let dust = if r(31) < 0.5 { 1.0 } else { 0.35 };
    let mut shrink = smooth(1.0, 0.93, fall) * (1.0 - dust * smooth(0.25, 0.9, out));
    if gather > 0.0 {
        let (mut at, small) = slot(b, p.seed, i, radius);
        let centre = [0.0, 16.0, at[2]];
        at = add(
            at,
            unit_or(add(at, centre, -1.0), dir),
            jolt * (0.8 + 1.4 * r(27)),
        );
        let g = gather * gather * (3.0 - 2.0 * gather);
        // A sweeping path instead of a straight line.
        let arc = (PI * g).sin() * 5.0;
        pos = std::array::from_fn(|k| lerp(pos[k], at[k], g) + arc * dir[k] * (0.5 + r(28)));
        shrink = lerp(shrink, small, g);
        let (s, c) = ((b.drift * (0.1 + 0.2 * r(29)) + r(30) * TAU) * 0.5).sin_cos();
        let slow = quat_mul([wander[0] * s, wander[1] * s, wander[2] * s, c], p.quat);
        let d: f32 = (0..4).map(|k| slow[k] * quat[k]).sum();
        let sign = if d < 0.0 { -1.0 } else { 1.0 };
        quat = std::array::from_fn(|k| lerp(quat[k], slow[k] * sign, g));
    }

    // Never through the eye.
    let keep = EYE_CLEAR + radius * shrink;
    let v = add(pos, eye, -1.0);
    let d = len(v);
    if d < keep {
        let up = unit_or([side * 0.8, 0.6, 0.0], [0.0, 1.0, 0.0]);
        let pushed = add(eye, unit_or(v, up), keep);
        let k = smooth(0.0, 0.25, loose);
        pos = std::array::from_fn(|j| lerp(pos[j], pushed[j], k));
    }
    Pose {
        pos,
        loose,
        quat: quat_unit(quat),
        shrink,
        pad: [0.0; 3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::cathedral::ZoneBreak;

    fn pieces() -> Vec<Piece> {
        (0..600u32)
            .map(|i| {
                let r = |c| rnd(0.37, i, c);
                Piece {
                    pos: [r(0) * 30.0 - 15.0, r(1) * 28.0, -r(2) * 75.0],
                    seed: r(3),
                    quat: quat_unit([r(4) - 0.5, r(5) - 0.5, r(6) - 0.5, 1.0]),
                    scale: [1.0; 3],
                    flow_base: 0.0,
                    flow_scale: 1.0,
                    zone: i % 12,
                    lamps: [255; 8],
                }
            })
            .collect()
    }
    fn all(z: ZoneBreak, formation: Formation) -> Break {
        Break {
            zones: [z; 12],
            epicentre: [0.0, 8.0, -30.0],
            shock: 1000.0,
            formation,
            drift: 412.3,
            turn: 3.7,
            jolt: 0.8,
            ..Break::default()
        }
    }

    #[test]
    fn whole_or_unreached_is_exactly_at_rest() {
        let eye = [0.0, 1.7, -4.0];
        let mut b = all(ZoneBreak::default(), Formation::Rings);
        for (i, p) in pieces().iter().enumerate() {
            assert_eq!(pose(p, i as u32, 1.0, &b, eye), Pose::home(p));
        }
        b.zones = [ZoneBreak {
            out: 1.0,
            fall: 1.0,
            float: 1.0,
            gather: 1.0,
        }; 12];
        b.shock = 0.0;
        for (i, p) in pieces().iter().enumerate() {
            assert_eq!(pose(p, i as u32, 1.0, &b, eye), Pose::home(p));
        }
    }

    #[test]
    fn stones_never_reach_the_eye_and_the_floor_stays() {
        let eye = [1.0, 1.7, -20.0];
        for f in [
            Formation::Rings,
            Formation::Helix,
            Formation::Tunnel,
            Formation::Sphere,
        ] {
            for step in 1..=20 {
                let k = step as f32 / 20.0;
                for (o, d, h, g) in [
                    (k, 0., 0., 0.),
                    (0.3, k, 0.2, 0.),
                    (0.5, 0., 0.5, k),
                    (0., 0., 1., 0.),
                ] {
                    let b = all(
                        ZoneBreak {
                            out: o,
                            fall: d,
                            float: h,
                            gather: g,
                        },
                        f,
                    );
                    for (i, p) in pieces().iter().enumerate() {
                        let q = pose(p, i as u32, 1.0, &b, eye);
                        assert!(q.pos.iter().chain(&q.quat).all(|x| x.is_finite()));
                        if p.zone == Zone::Floor as u32 {
                            assert!(q.pos[1] <= p.pos[1] && p.pos[1] - q.pos[1] < 0.6);
                        } else if q.loose >= 0.25 {
                            let gap = len(add(q.pos, eye, -1.0));
                            assert!(gap >= EYE_CLEAR + q.shrink - 1e-3, "{gap}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn motion_is_continuous() {
        // One percent more of anything never teleports a stone.
        let eye = [0.0, 1.7, -4.0];
        for (i, p) in pieces().iter().enumerate() {
            let mut last: Option<Pose> = None;
            for step in 0..=400 {
                let k = step as f32 / 400.0;
                let z = ZoneBreak {
                    out: k,
                    fall: 0.0,
                    float: k,
                    gather: (k * 1.5 - 0.5).max(0.0),
                };
                let q = pose(p, i as u32, 1.0, &all(z, Formation::Rings), eye);
                if let Some(l) = last {
                    let d = len(add(q.pos, l.pos, -1.0));
                    assert!(d < 6.0, "stone {i} jumped {d} m at {k}");
                }
                last = Some(q);
            }
        }
    }

    #[test]
    fn everything_ends_in_the_depths() {
        let b = all(
            ZoneBreak {
                fall: 1.0,
                ..Default::default()
            },
            Formation::Rings,
        );
        for (i, p) in pieces().iter().enumerate() {
            if p.zone != Zone::Floor as u32 {
                let q = pose(p, i as u32, 1.0, &b, [0.0, 1.7, -4.0]);
                assert!(q.pos[1] < -60.0 && q.shrink < 1e-3);
            }
        }
    }
}
