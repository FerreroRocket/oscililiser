//! The visitor in the church as built: its colliders, and its actual stone.

use osc_cathedral::model::{Collider, Model, Shape, material};
use osc_cathedral::{WalkInput, WalkMode, Walker, build, plan};
use osc_core::cathedral::{CathedralState, Zone};
use osc_core::config::CathedralConfig;
use std::collections::{HashMap, VecDeque};

const R: f32 = 0.35;
/// The walker's `LOOK`: radians per mouse count.
const LOOK: f32 = 0.0022;

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Distance from `p` to the triangle.
fn distance(p: V3, [a, b, c]: [V3; 3]) -> f32 {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let along = |a: V3, b: V3| {
        let d = sub(b, a);
        let t = (dot(sub(p, a), d) / dot(d, d).max(1e-12)).clamp(0.0, 1.0);
        let q = sub(sub(p, a), d.map(|x| x * t));
        dot(q, q).sqrt()
    };
    let n = cross(ab, ac);
    let len = dot(n, n);
    if len > 1e-12 {
        let v = dot(cross(ap, ac), n) / len;
        let w = dot(cross(ab, ap), n) / len;
        if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
            return (dot(ap, n) / len.sqrt()).abs();
        }
    }
    along(a, b).min(along(b, c)).min(along(c, a))
}

/// The stone's triangles, in 1 m cells.
struct Stone {
    tris: Vec<[V3; 3]>,
    cells: HashMap<[i32; 3], Vec<u32>>,
}

fn cell(p: V3) -> [i32; 3] {
    p.map(|x| x.floor() as i32)
}

impl Stone {
    /// Everything solid. Small things (flames, glass, chandelier metal) don't count.
    fn new(m: &Model) -> Stone {
        let mut s = Stone {
            tris: Vec::new(),
            cells: HashMap::new(),
        };
        for module in &m.modules {
            let first = module.first_piece as usize;
            for piece in &m.pieces[first..first + module.piece_count as usize] {
                if piece.zone == Zone::Floor as u32 {
                    continue;
                }
                let q = piece.quat;
                let world = |i: u32| {
                    let v = &m.vertices[i as usize];
                    let p: V3 = std::array::from_fn(|k| v.pos[k] * piece.scale[k]);
                    let u = [q[0], q[1], q[2]];
                    let t = cross(u, p).map(|x| 2.0 * x);
                    let c = cross(u, t);
                    std::array::from_fn(|k| piece.pos[k] + p[k] + q[3] * t[k] + c[k])
                };
                let range = module.lod_first_index as usize
                    ..(module.lod_first_index + module.lod_index_count) as usize;
                for t in m.indices[range].chunks_exact(3) {
                    let glass = m.vertices[t[0] as usize].material == material::FLAME;
                    if !glass {
                        s.add([world(t[0]), world(t[1]), world(t[2])]);
                    }
                }
            }
        }
        s
    }
    fn add(&mut self, t: [V3; 3]) {
        let lo = cell(std::array::from_fn(|i| t[0][i].min(t[1][i]).min(t[2][i])));
        let hi = cell(std::array::from_fn(|i| t[0][i].max(t[1][i]).max(t[2][i])));
        let id = self.tris.len() as u32;
        self.tris.push(t);
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    self.cells.entry([x, y, z]).or_default().push(id);
                }
            }
        }
    }
    /// Distance to the nearest stone, up to `reach` (< 1 m).
    fn near(&self, p: V3, reach: f32) -> f32 {
        let lo = cell(p.map(|x| x - reach));
        let hi = cell(p.map(|x| x + reach));
        let mut best = reach;
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    for &i in self.cells.get(&[x, y, z]).into_iter().flatten() {
                        best = best.min(distance(p, self.tris[i as usize]));
                    }
                }
            }
        }
        best
    }
}

fn free(x: f32, z: f32, colliders: &[Collider], r: f32) -> bool {
    colliders.iter().all(|c| match c.shape {
        Shape::Circle { at, r: cr } => (x - at[0]).hypot(z - at[1]) >= cr + r,
        Shape::Box { min, max } => {
            (x - x.clamp(min[0], max[0])).hypot(z - z.clamp(min[1], max[1])) >= r
        }
    })
}

/// Grid of the floor plan, 25 cm.
const G: f32 = 0.25;

fn key(x: f32, z: f32) -> (i32, i32) {
    ((x / G).round() as i32, (z / G).round() as i32)
}

/// Every place reachable from the start, with where it was reached from.
fn flood(colliders: &[Collider], start: (i32, i32)) -> HashMap<(i32, i32), (i32, i32)> {
    let mut from = HashMap::from([(start, start)]);
    let mut queue = VecDeque::from([start]);
    while let Some(c) = queue.pop_front() {
        for d in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let n = (c.0 + d.0, c.1 + d.1);
            let (x, z) = (n.0 as f32 * G, n.1 as f32 * G);
            if x.abs() < 25.0
                && (-80.0..3.0).contains(&z)
                && !from.contains_key(&n)
                && free(x, z, colliders, R + 0.05)
            {
                from.insert(n, c);
                queue.push_back(n);
            }
        }
    }
    from
}

/// Walk the real [`Walker`] along the cells to `goal`.
fn walk_to(w: &mut Walker, goal: (f32, f32), colliders: &[Collider]) {
    let show = CathedralState::default();
    let start = key(w.eye()[0], w.eye()[2]);
    let from = flood(colliders, start);
    let mut at = key(goal.0, goal.1);
    assert!(from.contains_key(&at), "no way to {goal:?}");
    let mut path = Vec::new();
    while at != start {
        path.push((at.0 as f32 * G, at.1 as f32 * G));
        at = from[&at];
    }
    path.reverse();
    // Aim a metre ahead, and at every last cell near the end.
    let mut next = 0;
    for _ in 0..60 * 120 {
        let p = w.eye();
        while next + 1 < path.len() && (path[next].0 - p[0]).hypot(path[next].1 - p[2]) < 0.45 {
            next += 1;
        }
        if (goal.0 - p[0]).hypot(goal.1 - p[2]) < 0.5 {
            return;
        }
        let (dx, dz) = (path[next].0 - p[0], path[next].1 - p[2]);
        let yaw = w.camera(&show).yaw;
        let turn = ((-dx).atan2(-dz) - yaw + std::f32::consts::PI)
            .rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        let input = WalkInput {
            forward: if turn.abs() < 0.5 { 0.6 } else { 0.1 },
            look: [-turn / LOOK, 0.0],
            ..WalkInput::default()
        };
        w.step(&input, colliders, &show, 1.0 / 60.0);
        let p = w.eye();
        assert!(free(p[0], p[2], colliders, R - 0.01), "inside stone {p:?}");
    }
    panic!("stuck at {:?} on the way to {goal:?}", w.eye());
}

fn walker() -> Walker {
    Walker::new(&CathedralConfig::default())
}

#[test]
fn every_part_of_the_church_can_be_walked_to() {
    let model = build();
    let c = &model.colliders;
    let mut w = walker();
    let start = w.eye();
    assert!(
        free(start[0], start[2], c, R),
        "start inside stone {start:?}"
    );
    let chapel = -1.5 * plan::BAY;
    let cross = (plan::CROSSING_Z0 + plan::CROSSING_Z1) / 2.0;
    let tour = [
        (0.0, -30.0),              // nave
        (-9.5, -24.5),             // left aisle
        (-15.0, chapel),           // a left chapel
        (15.0, chapel),            // a right chapel
        (9.5, -35.0),              // right aisle
        (17.0, cross),             // right transept
        (-17.0, cross),            // left transept
        (-9.5, -59.0),             // beside the choir
        (0.0, plan::APSE_Z - 3.5), // behind the altar
        (9.5, -59.0),              // and round the other side
        (0.0, -5.0),               // back to the door
    ];
    // And nowhere outside it.
    let reached = flood(c, key(start[0], start[2]));
    for (x, z) in [(-19.0, -20.0), (19.0, -62.0), (0.0, 2.0), (0.0, -77.0)] {
        assert!(!reached.contains_key(&key(x, z)), "a way out to {x} {z}");
    }
    for goal in tour {
        walk_to(&mut w, goal, c);
    }
}

/// Where the visitor can stand, their body doesn't poke into stone the colliders forgot.
#[test]
fn colliders_cover_the_stone() {
    let model = build();
    let stone = Stone::new(&model);
    let start = walker().eye();
    let reached = flood(&model.colliders, key(start[0], start[2]));
    let mut bad = Vec::new();
    for &(i, j) in reached.keys() {
        if i % 2 != 0 || j % 2 != 0 {
            continue;
        }
        let (x, z) = (i as f32 * G, j as f32 * G);
        // Chest and head, above the altar's steps.
        for y in [1.3, 1.9] {
            let y = if z < plan::ALTAR_Z + 6.0 { y + 0.9 } else { y };
            if stone.near([x, y, z], 0.2) < 0.15 {
                bad.push((x, y, z));
                break;
            }
        }
    }
    bad.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.total_cmp(&b.0)));
    let some: Vec<_> = bad.iter().step_by((bad.len() / 30).max(1)).collect();
    assert!(
        bad.is_empty(),
        "{} places in stone, e.g. {some:?}",
        bad.len()
    );
}

#[test]
fn the_tour_keeps_clear_of_the_stone() {
    let model = build();
    let stone = Stone::new(&model);
    let mut show = CathedralState::default();
    show.world.energy = 0.5;
    let idle = WalkInput::default();
    let mut w = walker();
    w.set_mode(WalkMode::Tour);
    let mut bad: Vec<(u32, V3)> = Vec::new();
    let (mut cuts, mut last) = (0, w.eye());
    for i in 0..60 * 1500 {
        w.step(&idle, &model.colliders, &show, 1.0 / 60.0);
        let p = w.eye();
        let step = sub(p, last);
        cuts += u32::from(dot(step, step) > 1.0);
        last = p;
        if i % 4 == 0 && stone.near(p, 0.5) < 0.3 {
            bad.push((i, p));
        }
    }
    let some: Vec<_> = bad.iter().step_by((bad.len() / 30).max(1)).collect();
    println!("{cuts} cuts in 25 minutes of tour");
    assert!(cuts < 60, "{cuts} cuts");
    assert!(
        bad.is_empty(),
        "{} frames in stone, e.g. {some:?}",
        bad.len()
    );
}

/// The church opens, the tour flies out, the church closes: the view never passes through it.
#[test]
fn the_tour_never_returns_through_the_roof() {
    let model = build();
    let stone = Stone::new(&model);
    let idle = WalkInput::default();
    let mut outings = 0;
    for length in [9, 14, 19, 23, 27, 33] {
        for n in 0..6 {
            let mut w = walker();
            let mut show = CathedralState::default();
            w.set_mode(WalkMode::Tour);
            let (open, shut) = (60 * (20 + 7 * n), 60 * (20 + 7 * n + length));
            let mut out = false;
            for i in 0..shut + 60 * 15 {
                // Falling shut over one bar.
                let k = if i < open {
                    0.0
                } else if i < shut {
                    1.0
                } else {
                    (1.0 - (i - shut) as f32 / 112.0).max(0.0)
                };
                for z in &mut show.broken.zones[..10] {
                    z.out = 0.8 * k;
                }
                w.step(&idle, &model.colliders, &show, 1.0 / 60.0);
                let p = w.eye();
                out |= p[1] > plan::CROWN + 3.0;
                if k < 0.1 {
                    assert!(stone.near(p, 0.5) >= 0.3, "{length} {n}: in stone {p:?}");
                    assert!(p[1] < plan::CROWN, "{length} {n}: left outside {p:?}");
                }
            }
            outings += u32::from(out);
        }
    }
    assert!(outings > 3, "the outside shot was hardly tried: {outings}");
}

/// Changing mode from outside the closed church cuts to the inside instead of flying through the roof.
#[test]
fn coming_back_from_outside_cuts() {
    let model = build();
    let show = CathedralState::default();
    let mut w = walker();
    w.set_mode(WalkMode::Fly);
    let up = WalkInput {
        up: 1.0,
        run: true,
        ..WalkInput::default()
    };
    for _ in 0..600 {
        w.step(&up, &[], &show, 1.0 / 60.0);
    }
    assert!(w.eye()[1] > 50.0);
    w.set_mode(WalkMode::Walk);
    w.step(&WalkInput::default(), &model.colliders, &show, 1.0 / 60.0);
    assert!(w.eye()[1] < 3.0, "{:?}", w.eye());
}
