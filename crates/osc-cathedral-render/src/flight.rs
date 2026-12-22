//! Where every stone is: a closed-form rigid pose from its rest place, its seed and the [`Break`].
//!
//! Runs on the CPU (about 0.1 µs a stone), so that every pass sees the very same poses, culling and level of
//! detail stay exact while the building flies, and it can be tested without a GPU.

use bytemuck::{Pod, Zeroable};
use osc_cathedral::crumble::{self, Role};
use osc_cathedral::model::Piece;
use osc_cathedral::plan;
use osc_core::cathedral::{Break, FloorShow, Formation, Zone, ZoneBreak};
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
    /// How much of it has crumbled ([`osc_cathedral::crumble`]), below 0 = nothing.
    pub worn: f32,
    /// Its [`Role`].
    pub role: f32,
    /// Unused.
    pub pad: f32,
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
            worn: -1.0,
            role: 0.0,
            pad: 0.0,
        }
    }
}

/// True if any zone is broken up.
pub fn broken(b: &Break) -> bool {
    b.zones
        .iter()
        .any(|z| z.out > 0.0 || z.fall > 0.0 || z.float > 0.0 || z.gather > 0.0 || z.bones > 0.0)
}

/// A stone's place in a formation.
struct Slot {
    at: V3,
    /// Direction of its lane (unit); the stone's long axis lies along it.
    along: V3,
    /// Its size, 0 = not needed: a formation is a few clean lanes, not a cloud.
    size: f32,
}

/// Where stone `i` belongs in the formation. Lanes are evenly filled (golden-ratio spacing), and the way
/// to the altar stays open below or through the shape.
fn slot(b: &Break, seed: f32, i: u32, big: f32) -> Slot {
    let every = if b.formation == Formation::Helix {
        5
    } else {
        4
    };
    if i % every != 0 {
        // Unused stones shrink away towards their neighbour's place.
        let mut s = slot(b, seed, i - i % every, big);
        s.size = 0.0;
        return s;
    }
    let n = i / every;
    let spread = |lanes: u32| (f64::from(n / lanes) * 0.618_033_988_749_895).fract() as f32;
    let jitter = |c| rnd(seed, i, c) - 0.5;
    let mut size = (0.85 / big.max(0.1)).min(1.0);
    let (at, along) = match b.formation {
        Formation::Rings => {
            // Four wide rings in one tilted plane, like Saturn's: low behind you, high above the altar.
            const LANE: [u8; 13] = [3, 2, 3, 1, 2, 3, 0, 2, 3, 1, 0, 1, 2];
            let k = f32::from(LANE[(n % 13) as usize]);
            let radius = 21.0 + 7.5 * k + jitter(21) * 0.9;
            let a = TAU * (spread(13) + b.turn * (1.0 - 0.16 * k));
            let (s, c) = a.sin_cos();
            let at = [
                radius * s,
                9.0 + (21.0 + 7.5 * k) * 0.40 * (1.0 + c) + jitter(23) * 0.7,
                -34.0 - radius * c,
            ];
            (at, [c, -0.40 * s, s])
        }
        Formation::Helix => {
            // Two strands winding round the nave's axis towards the altar.
            let strand = if n % 2 == 0 { 0.0 } else { PI };
            let h = spread(2);
            let a = strand + h * TAU * 2.6 + b.turn * TAU;
            let (s, c) = a.sin_cos();
            let (rx, ry) = (17.0 + jitter(22) * 1.2, 11.5 + jitter(23) * 1.2);
            let at = [rx * c, 17.0 + ry * s, 8.0 - h * 118.0];
            let w = TAU * 2.6;
            (at, [-17.0 * s * w, 11.5 * c * w, -118.0])
        }
        Formation::Tunnel => {
            // Hoops, one behind the other, flying to the altar.
            const HOOPS: u32 = 13;
            let h = ((n % HOOPS) as f32 / HOOPS as f32 + b.turn * 0.25).rem_euclid(1.0);
            let a = -0.25 + spread(HOOPS) * (PI + 0.5);
            let (s, c) = a.sin_cos();
            let radius = 17.0 + jitter(22) * 0.8;
            size *= smooth(0.0, 0.06, h) * smooth(1.0, 0.92, h);
            let at = [
                radius * c,
                4.0 + radius * s * 1.25,
                20.0 - h * 130.0 + jitter(23) * 0.6,
            ];
            (at, [-s, 1.25 * c, 0.0])
        }
        Formation::Sphere => {
            // A globe of parallels and two meridians over the altar.
            const LAT: [i8; 17] = [0, 1, -1, 2, -2, 0, 3, -3, 1, -1, 4, -4, 2, -2, 0, 9, 9];
            let k = LAT[(n % 17) as usize];
            let turn = b.turn * TAU;
            let radius = 20.0 + jitter(22) * 0.6;
            let centre = [0.0, 29.0, -62.0];
            if k == 9 {
                let a = TAU * spread(17) + if n % 17 == 15 { 0.0 } else { PI * 0.5 };
                let (s, c) = a.sin_cos();
                let (st, ct) = (turn + if n % 17 == 15 { 0.0 } else { PI * 0.5 }).sin_cos();
                let at = [
                    centre[0] + radius * c * ct,
                    centre[1] + radius * s,
                    centre[2] + radius * c * st,
                ];
                (at, [-s * ct, c, -s * st])
            } else {
                let (sl, cl) = (f32::from(k) * 0.33).sin_cos();
                let (s, c) = (TAU * spread(17) + turn).sin_cos();
                let at = [
                    centre[0] + radius * cl * c,
                    centre[1] + radius * sl,
                    centre[2] + radius * cl * s,
                ];
                (at, [-s, 0.0, c])
            }
        }
    };
    Slot {
        at,
        along: unit_or(along, [0.0, 1.0, 0.0]),
        size,
    }
}

/// Rotation that lays the y axis along `d`, rolled by `roll`.
fn lay_along(d: V3, roll: f32) -> [f32; 4] {
    let q = if d[1] > -0.999 {
        quat_unit([d[2], 0.0, -d[0], 1.0 + d[1]])
    } else {
        [1.0, 0.0, 0.0, 0.0]
    };
    let (s, c) = (roll * 0.5).sin_cos();
    quat_mul(q, [0.0, s, 0.0, c])
}

/// From this `gather` on every stone is in its place: a shape that is only half there reads as rubble,
/// and the default `destruction` holds it at 0.6.
const GATHERED: f32 = 0.55;

/// How far the dancing slabs sink. Metres.
const DANCE: f32 = 1.3;

/// How deep a floor slab has sunk with the music: rings of waves, still under the visitor's feet and round
/// the piers that stand on it. Only ever down, so nothing on it is run through.
fn dance(p: &Piece, i: u32, f: &FloorShow, eye: V3) -> f32 {
    if f.dance <= 0.0 {
        return 0.0;
    }
    let [x, _, z] = p.pos;
    let off = |n: f32| (n / plan::BAY - (n / plan::BAY).round()) * plan::BAY;
    let pier = (x.abs() - plan::NAVE_HALF).hypot(off(z));
    let altar = x.hypot(z - plan::ALTAR_Z);
    let free = smooth(1.6, 3.0, pier) * smooth(6.5, 9.0, altar);
    let near = smooth(2.2, 7.0, (x - eye[0]).hypot(z - eye[2]));
    // Whole waves every two beats, over a loose chequer that steps on the beat.
    let d = x.hypot(z + 34.0);
    let wave = 0.5 - 0.5 * (TAU * (f.beat * 0.5 - d * 0.055)).cos();
    let step = 0.5 - 0.5 * (TAU * (f.beat * 0.25 + rnd(p.seed, i, 40))).cos();
    DANCE * f.dance * free * near * (0.7 * wave * wave + 0.3 * step)
}

/// The pose of stone `i`. `radius` = its bounding radius, `eye` = the walker's eye.
pub fn pose(
    p: &Piece,
    i: u32,
    radius: f32,
    role: Role,
    b: &Break,
    fs: &FloorShow,
    eye: V3,
) -> Pose {
    let mut home = Pose::home(p);
    let z = &b.zones[(p.zone as usize).min(b.zones.len() - 1)];
    let floor = p.zone == Zone::Floor as u32;
    let rel = add(p.pos, b.epicentre, -1.0);
    let mut arrived = smooth(0.0, 7.0, b.shock - len(rel));
    if role != Role::Loose {
        // What stands stays put to the millimetre and only crumbles at the holes; the rest flies.
        let k = arrived;
        let z = ZoneBreak {
            out: z.out * k,
            fall: z.fall * k,
            float: z.float * k,
            gather: z.gather * k,
            bones: z.bones * k,
        };
        let front = crumble::front(&z, role);
        let (free, worn) = crumble::let_go(p.pos, p.zone, role, front);
        (home.worn, home.role) = (worn, role as u32 as f32);
        arrived *= free;
    }
    let stagger = |v: f32, lag: f32, c: u32| {
        (v.clamp(0.0, 1.0) * (1.0 + lag) - lag * rnd(p.seed, i, c)).clamp(0.0, 1.0)
    };
    let cap = if floor { 0.15 } else { 1.0 };
    let gathering = (z.gather / GATHERED).clamp(0.0, 1.0);
    let out = z.out.clamp(0.0, cap) * arrived;
    let float = z.float.clamp(0.0, 1.0) * arrived;
    let (fall, gather) = if floor {
        (0.0, 0.0)
    } else {
        (
            stagger(z.fall * arrived, if b.heavy { 0.8 } else { 0.45 }, 1),
            stagger(gathering * arrived, 0.5, 2),
        )
    };
    if out <= 0.0 && float <= 0.0 && fall <= 0.0 && gather <= 0.0 {
        if floor {
            home.pos[1] -= dance(p, i, fs, eye);
        }
        return home;
    }
    let r = |c| rnd(p.seed, i, c);
    // With weight, stones set off one after the other.
    let out = if b.heavy {
        stagger(out / cap, 0.35, 41) * cap
    } else {
        out
    };
    let mass = smooth(0.4, 3.0, radius);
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
        pos[1] -= (float * (0.03 + 0.16 * sink) + out * 2.0 * r(8)) * near + dance(p, i, fs, eye);
        let a = 0.05 * float * near * wander[1];
        let q = quat_unit([wander[0] * a, 0.0, wander[2] * a, 1.0]);
        return Pose {
            pos,
            loose: loose * 0.5,
            quat: quat_unit(quat_mul(q, p.quat)),
            ..home
        };
    }

    // Away from the nave's axis and from the epicentre. A few big stones only drift to the sides, where
    // they frame the view; the rest is flung far out sideways, so the sky ahead and above lies open.
    let axis = unit_or([p.pos[0], (p.pos[1] - 7.0) * 0.9, 0.0], [side, 0.3, 0.0]);
    let blast = unit_or(rel, axis);
    let eased = if b.heavy {
        // From a standstill, the big ones last; the conductor's curve does the rest.
        (out / 0.8).min(1.0).powf(1.2 + 0.4 * mass)
    } else {
        1.0 - (1.0 - (out / 0.8).min(1.0)).powf(1.9)
    };
    let frames = radius > 1.1 && r(32) < 0.06;
    let aside = [side, 0.02 + 0.50 * r(9), 0.25 * wander[2]];
    let burst: V3 = std::array::from_fn(|k| axis[k] + 0.55 * blast[k] + 0.4 * wander[k]);
    let bend = smooth(0.0, 0.45, eased);
    let dir = unit_or(
        std::array::from_fn(|k| lerp(burst[k], aside[k] * 1.6, bend)),
        axis,
    );
    let far = if frames {
        13.0 + 9.0 * r(10) - 0.4 * p.pos[0].abs().min(14.0)
    } else if b.heavy {
        32.0 + 46.0 * r(10) + 0.35 * (p.pos[2] - eye[2]).abs()
    } else {
        70.0 + 110.0 * r(10) + 0.6 * (p.pos[2] - eye[2]).abs()
    };
    let mut pos = add(p.pos, dir, far * eased);
    if b.heavy {
        // It slips out of its joint first, then its weight bends the way down.
        let slump = 0.30 * smooth(0.0, 0.2, loose) * (1.0 - 0.7 * b.blast);
        pos[1] -= slump * (0.4 + 0.6 * mass) + 9.0 * eased * eased * (0.4 + 0.6 * r(42));
    }
    if frames {
        // Not overhead: come down beside the nave.
        pos[1] = lerp(pos[1], 2.0 + 13.0 * r(33), 0.8 * bend);
    }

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
    let kick = if b.heavy { 0.30 - 0.18 * mass } else { 1.0 };
    pos = add(pos, dir, jolt * kick * (0.6 + 1.6 * r(16)));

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
    let mut turn = eased * (2.0 + 5.0 * r(18)) + fall * fall * (4.0 + 6.0 * r(19));
    if b.heavy {
        turn *= 0.8 - 0.45 * mass;
    }
    let rock = hover * (0.16 + 0.22 * eased) * bob(24, 0.9) + jolt * 0.12 * wander[0];
    let (s, c) = ((turn + rock) * 0.5).sin_cos();
    let spin_axis = rnd_unit(p.seed, i, 25);
    let mut quat = quat_mul(
        [spin_axis[0] * s, spin_axis[1] * s, spin_axis[2] * s, c],
        p.quat,
    );

    let mut shrink = smooth(1.0, 0.93, fall);
    if !frames {
        // The far ones become a fine swarm, not confetti.
        shrink *= lerp(1.0, 0.55, smooth(0.3, 1.0, eased));
    }
    if gather > 0.0 {
        let slot = slot(b, p.seed, i, radius);
        let centre = [0.0, 16.0, slot.at[2]];
        let outward = unit_or(add(slot.at, centre, -1.0), dir);
        let at = add(slot.at, outward, jolt * 1.6);
        let g = gather * gather * (3.0 - 2.0 * gather);
        // A sweeping path instead of a straight line.
        let arc = (PI * g).sin() * 5.0;
        pos = std::array::from_fn(|k| lerp(pos[k], at[k], g) + arc * dir[k] * (0.5 + r(28)));
        shrink = lerp(shrink, slot.size, g);
        let slow = lay_along(slot.along, b.drift * 0.25 + r(30) * TAU);
        let d: f32 = (0..4).map(|k| slow[k] * quat[k]).sum();
        let sign = if d < 0.0 { -1.0 } else { 1.0 };
        quat = std::array::from_fn(|k| lerp(quat[k], slow[k] * sign, g));
    }

    // Never through the eye.
    let keep = EYE_CLEAR + radius * shrink.min(1.0);
    let v = add(pos, eye, -1.0);
    let d = len(v);
    if d < keep {
        let up = unit_or([side * 0.8, 0.6, 0.0], [0.0, 1.0, 0.0]);
        let pushed = add(eye, unit_or(v, up), keep);
        let k = smooth(0.0, 0.25, loose);
        pos = std::array::from_fn(|j| lerp(pos[j], pushed[j], k));
    }
    if b.heavy && home.worn > 0.0 {
        // In the air it goes on falling apart, brick by brick.
        home.worn += (0.10 + 0.16 * r(43)) * smooth(0.05, 1.0, eased.max(fall));
    }
    Pose {
        pos,
        loose,
        quat: quat_unit(quat),
        shrink,
        ..home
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
    fn pose(p: &Piece, i: u32, radius: f32, b: &Break, eye: V3) -> Pose {
        super::pose(p, i, radius, Role::Loose, b, &FloorShow::default(), eye)
    }
    fn all(z: ZoneBreak, formation: Formation, heavy: bool) -> Break {
        Break {
            zones: [z; 12],
            epicentre: [0.0, 8.0, -30.0],
            shock: 1000.0,
            formation,
            drift: 412.3,
            turn: 3.7,
            jolt: 0.8,
            heavy,
            ..Break::default()
        }
    }

    #[test]
    fn whole_or_unreached_is_exactly_at_rest() {
        for heavy in [false, true] {
            let eye = [0.0, 1.7, -4.0];
            let mut b = all(ZoneBreak::default(), Formation::Rings, heavy);
            for (i, p) in pieces().iter().enumerate() {
                assert_eq!(pose(p, i as u32, 1.0, &b, eye), Pose::home(p));
            }
            b.zones = [ZoneBreak {
                out: 1.0,
                fall: 1.0,
                float: 1.0,
                gather: 1.0,
                bones: 1.0,
            }; 12];
            b.shock = 0.0;
            for (i, p) in pieces().iter().enumerate() {
                assert_eq!(pose(p, i as u32, 1.0, &b, eye), Pose::home(p));
            }
        }
    }

    #[test]
    fn stones_never_reach_the_eye_and_the_floor_stays() {
        for heavy in [false, true] {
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
                                bones: 1.0,
                            },
                            f,
                            heavy,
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
    }

    #[test]
    fn motion_is_continuous() {
        for heavy in [false, true] {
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
                        bones: k,
                    };
                    let q = pose(p, i as u32, 1.0, &all(z, Formation::Rings, heavy), eye);
                    if let Some(l) = last {
                        let d = len(add(q.pos, l.pos, -1.0));
                        assert!(d < 6.0, "stone {i} jumped {d} m at {k}");
                    }
                    last = Some(q);
                }
            }
        }
    }

    #[test]
    fn everything_ends_in_the_depths() {
        for heavy in [false, true] {
            let b = all(
                ZoneBreak {
                    fall: 1.0,
                    ..Default::default()
                },
                Formation::Rings,
                heavy,
            );
            for (i, p) in pieces().iter().enumerate() {
                if p.zone != Zone::Floor as u32 {
                    let q = pose(p, i as u32, 1.0, &b, [0.0, 1.7, -4.0]);
                    assert!(q.pos[1] < -60.0 && q.shrink < 1e-3);
                }
            }
        }
    }

    #[test]
    fn standing_stone_does_not_stir() {
        for heavy in [false, true] {
            let eye = [0.0, 1.7, -4.0];
            let z = ZoneBreak {
                out: 0.3,
                float: 0.5,
                ..ZoneBreak::default()
            };
            let b = all(z, Formation::Rings, heavy);
            let (mut left, mut worn) = (0, 0);
            for (i, p) in pieces().iter().enumerate().filter(|(_, p)| p.zone < 10) {
                let fly =
                    |role| super::pose(p, i as u32, 1.0, role, &b, &FloorShow::default(), eye);
                let rib = fly(Role::Bone);
                assert_eq!((rib.pos, rib.quat), (p.pos, p.quat));
                assert!(rib.worn < 0.0);
                let panel = fly(Role::Panel);
                left += u32::from(panel.pos != p.pos);
                worn += u32::from(panel.worn > 0.0);
            }
            assert!(left > 50 && worn >= left, "{left} {worn}");
        }
    }

    #[test]
    fn dancing_slabs_only_sink_and_never_underfoot() {
        let mut deepest = 0.0f32;
        for step in 0..256 {
            let f = FloorShow {
                dance: 1.0,
                beat: step as f32 * 0.25,
                ..FloorShow::default()
            };
            for k in 0..39 {
                for j in -9..9 {
                    let mut p = pieces()[0];
                    p.zone = Zone::Floor as u32;
                    p.pos = [j as f32 * 2.0 + 1.0, 0.0, -(k as f32) * 2.0 - 1.0];
                    let eye = [0.0, 1.7, -20.0];
                    let q = super::pose(&p, 7, 1.4, Role::Loose, &Break::default(), &f, eye);
                    let down = p.pos[1] - q.pos[1];
                    assert!((0.0..=DANCE + 1e-3).contains(&down));
                    let near = (p.pos[0] - eye[0]).hypot(p.pos[2] - eye[2]) < 2.2;
                    assert!(!near || down == 0.0);
                    deepest = deepest.max(down);
                }
            }
        }
        assert!(deepest > 0.8, "{deepest}");
        // Beats wrap without a jump.
        assert!((1.0 - (TAU * 64.0 * 0.25).cos()).abs() < 1e-4);
    }
}
