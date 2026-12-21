//! Rig layouts: where the fixtures hang, in world metres (see `osc_core::rig` for the conventions).
//!
//! Phase 14G: the rig is built from the user's [`RigPlacement`] (`[show.rig]`): per position (top truss,
//! front truss, floor, side towers) how many spotlights, lasers, blinders and washes. Each position spreads
//! its fixtures evenly across its width with the kinds interleaved symmetrically (4 spotlights + 2 lasers →
//! S L S S L S), and every lens stays inside the default camera's frame.

use osc_core::config::RigPlacement;
use osc_core::rig::{Camera, FixtureKind, MAX_FIXTURES, SCREEN_HEIGHT, Vec3};
use std::f32::consts::PI;

/// What a fixture does in the show. Each group follows its own band and behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// Moving heads on the main (top) truss (follow the mids / snare).
    Heads,
    /// Moving heads on the front truss, nearer the viewer (counter-moving, for parallax).
    NearHeads,
    /// Phase 14G: moving heads on the floor, shooting up through the haze (kick / bass driven,
    /// counter-moving against the truss heads).
    FloorHeads,
    /// Phase 14G: moving heads on the side towers, aimed inward.
    SideHeads,
    /// Lasers on the floor (follow the kick / bass).
    FloorLasers,
    /// Lasers on the trusses and towers (follow the hats / top end).
    TrussLasers,
    /// Washes on the trusses and towers, down onto the floor (follow the pads / sustain).
    Washes,
    /// Floor uplights washing the screen (follow the pads / sustain).
    Uplights,
    /// Phase 14G: blinders (flash lamps facing the viewer). Their flashes are gated by the Director's
    /// FlashLimiter rules (see [`crate::Desk::resolve_blinders`]).
    Blinders,
}

/// Event accents reserved for a fixture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reserve {
    /// None.
    None,
    /// `Shape` events (recognised sound shapes).
    Shape,
    /// `Motif` events (recurring sounds).
    Motif,
}

/// Where a fixture hangs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Position {
    /// The main truss above the screen.
    Top,
    /// The front truss, nearer the viewer.
    Front,
    /// The floor, aimed up.
    Floor,
    /// A side tower.
    Side,
}

/// One fixture of a layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    /// Kind.
    pub kind: FixtureKind,
    /// Group.
    pub group: Group,
    /// Where it hangs.
    pub place: Position,
    /// Lens position, world metres.
    pub position: Vec3,
    /// Rest pan (0 = towards the viewer), radians.
    pub home_pan: f32,
    /// Rest tilt (elevation, + = up), radians.
    pub home_tilt: f32,
    /// Where it is across the stage, -1 (−x) .. 1 (+x).
    pub side: f32,
    /// Index within its group (left to right).
    pub gi: usize,
    /// Size of its group.
    pub gn: usize,
    /// Reserved accents.
    pub reserve: Reserve,
}

/// Half the visible height of the default camera's frame at depth `z`.
pub fn visible_half_height(z: f32) -> f32 {
    let c = Camera::default();
    (c.fov_deg.to_radians() * 0.5).tan() * (z - c.position[2])
}

/// Kinds in slot order: spotlights, lasers, blinders, washes.
const KINDS: [FixtureKind; 4] = [
    FixtureKind::MovingHead,
    FixtureKind::Laser,
    FixtureKind::Blinder,
    FixtureKind::Wash,
];

/// A symmetric interleave of `counts` (per [`KINDS`]): the left half spreads every kind evenly (largest
/// deficit first), the odd ones sit in the centre, and the right half mirrors the left.
pub fn interleave(counts: [usize; 4]) -> Vec<FixtureKind> {
    let half: Vec<usize> = counts.iter().map(|c| c / 2).collect();
    let h: usize = half.iter().sum();
    let mut placed = [0usize; 4];
    let mut left = Vec::with_capacity(h);
    for i in 0..h {
        let mut best = (f32::MIN, 0);
        for k in 0..4 {
            if placed[k] >= half[k] {
                continue;
            }
            let deficit = half[k] as f32 * (i + 1) as f32 / h as f32 - placed[k] as f32;
            if deficit > best.0 + 1e-6 {
                best = (deficit, k);
            }
        }
        placed[best.1] += 1;
        left.push(KINDS[best.1]);
    }
    let mut out = left.clone();
    out.extend(
        KINDS
            .iter()
            .zip(counts)
            .filter(|(_, c)| c % 2 == 1)
            .map(|(k, _)| *k),
    );
    out.extend(left.iter().rev());
    out
}

/// The placement with at most [`MAX_FIXTURES`] fixtures: over the cap, the biggest counts give up a
/// mirrored pair (or a side tower one per side) until it fits. Validated configs never need this.
pub fn capped(p: &RigPlacement) -> RigPlacement {
    let mut p = *p;
    while p.total() > MAX_FIXTURES {
        let mut slots = [&mut p.top, &mut p.front, &mut p.floor, &mut p.sides];
        let mut best: Option<(usize, usize, u8)> = None;
        for (si, s) in slots.iter().enumerate() {
            for (ki, n) in [s.spotlights, s.lasers, s.blinders, s.washes]
                .into_iter()
                .enumerate()
            {
                let weight = if si == 3 { n * 2 } else { n };
                if n > 0 && best.is_none_or(|b| weight > b.2) {
                    best = Some((si, ki, weight));
                }
            }
        }
        let Some((si, ki, _)) = best else { break };
        let s = &mut slots[si];
        let n = match ki {
            0 => &mut s.spotlights,
            1 => &mut s.lasers,
            2 => &mut s.blinders,
            _ => &mut s.washes,
        };
        let step = if si == 3 { 1 } else { 2 };
        *n = n.saturating_sub(step.min(*n));
    }
    p
}

/// The fixtures of `placement` for an output of this aspect ratio (width / height).
pub fn build(placement: &RigPlacement, aspect: f32) -> Vec<Spec> {
    let aspect = if aspect.is_finite() {
        aspect.clamp(0.25, 8.0)
    } else {
        16.0 / 9.0
    };
    let p = capped(placement);
    // Half the screen width, in metres.
    let w = SCREEN_HEIGHT * 0.5 * aspect;
    let half_w = |z: f32| visible_half_height(z) * aspect;
    let mut out: Vec<Spec> = Vec::new();
    let counts = |s: &osc_core::config::RigSlot| {
        [
            usize::from(s.spotlights),
            usize::from(s.lasers),
            usize::from(s.blinders),
            usize::from(s.washes),
        ]
    };
    for place in [
        Position::Top,
        Position::Front,
        Position::Floor,
        Position::Side,
    ] {
        let slot = match place {
            Position::Top => &p.top,
            Position::Front => &p.front,
            Position::Floor => &p.floor,
            Position::Side => &p.sides,
        };
        let kinds = interleave(counts(slot));
        let n = kinds.len();
        if n == 0 {
            continue;
        }
        if place == Position::Side {
            // A tower each side: a vertical column, mirrored, aimed inward.
            let z = -0.8;
            let x = (w + 0.15).min(0.92 * half_w(z));
            for sgn in [-1.0f32, 1.0] {
                for (i, &kind) in kinds.iter().enumerate() {
                    let y = if n > 1 {
                        0.7 - 1.4 * i as f32 / (n - 1) as f32
                    } else {
                        0.0
                    };
                    let (group, pan, tilt) = match kind {
                        FixtureKind::MovingHead => (Group::SideHeads, -sgn * 0.9, -0.2 - 0.3 * y),
                        FixtureKind::Laser => (Group::TrussLasers, -sgn * 1.0, -0.15 * y),
                        FixtureKind::Wash => (Group::Washes, -sgn * 0.7, -0.6),
                        _ => (Group::Blinders, 0.0, 0.0),
                    };
                    out.push(spec(kind, group, place, [sgn * x, y, z], pan, tilt, sgn));
                }
            }
            continue;
        }
        // (row height, depth, share of the visible half width)
        let (y, z, frac) = match place {
            Position::Top => (0.92, -0.5, 0.82),
            Position::Front => (0.8, -1.3, 0.72),
            // Floor lenses at −0.85 so the whole lens shows above the frame's bottom edge.
            _ => (-0.85, -1.0, 0.85),
        };
        let half_x = frac * half_w(z);
        let mut nth = [0usize; 4];
        for (i, &kind) in kinds.iter().enumerate() {
            let s = if n > 1 {
                i as f32 / (n - 1) as f32 * 2.0 - 1.0
            } else {
                0.0
            };
            let ki = KINDS.iter().position(|k| *k == kind).unwrap_or(0);
            let alt = nth[ki] % 2 == 0;
            nth[ki] += 1;
            // Floor fixtures alternate a little in depth, for parallax.
            let z = if place == Position::Floor && i.min(n - 1 - i) % 2 == 1 {
                z - 0.08
            } else {
                z
            };
            let (group, pan_in, pan_base, tilt) = match (place, kind) {
                (Position::Top, FixtureKind::MovingHead) => (Group::Heads, 0.15, 0.0, -1.0),
                (Position::Front, FixtureKind::MovingHead) => (Group::NearHeads, 0.2, 0.0, -1.15),
                (_, FixtureKind::MovingHead) => (Group::FloorHeads, 0.25, 0.0, 1.0),
                (Position::Top, FixtureKind::Laser) => (Group::TrussLasers, 0.1, 0.0, -0.3),
                (Position::Front, FixtureKind::Laser) => (Group::TrussLasers, 0.12, 0.0, -0.35),
                (_, FixtureKind::Laser) => (Group::FloorLasers, 0.35, 0.0, 0.42),
                (Position::Floor, FixtureKind::Wash) => (Group::Uplights, 0.35, PI, 0.55),
                (_, FixtureKind::Wash) => (Group::Washes, 0.1, 0.0, -1.2),
                _ => (Group::Blinders, 0.0, 0.0, 0.0),
            };
            let flip = if pan_base.cos() < 0.0 { -1.0 } else { 1.0 };
            // Heads alternate between the floor in front and further out (floor heads: steeper and
            // shallower up-angles).
            let tilt = if kind == FixtureKind::MovingHead {
                tilt + match (group, alt) {
                    (Group::FloorHeads, true) => 0.15,
                    (Group::FloorHeads, false) => -0.15,
                    (_, true) => 0.28,
                    (_, false) => -0.25,
                }
            } else {
                tilt
            };
            out.push(spec(
                kind,
                group,
                place,
                [s * half_x, y, z],
                pan_base - s * pan_in * flip,
                tilt,
                s,
            ));
        }
    }
    // Blinders face the camera, with a small per-lamp spread (a few degrees outward).
    let cam = Camera::default().position;
    for (i, sp) in out.iter_mut().enumerate() {
        if sp.kind == FixtureKind::Blinder {
            let (p, t) = crate::util::aim_at(sp.position, cam);
            let spread = 0.06 * sp.side + if i % 2 == 0 { 0.015 } else { -0.015 };
            sp.home_pan = p + spread;
            sp.home_tilt = t;
        }
    }
    out.truncate(MAX_FIXTURES);
    // Group indices, left to right (then top to bottom, front to back).
    let groups: Vec<Group> = out.iter().map(|s| s.group).collect();
    for g in groups.iter().copied() {
        let mut idx: Vec<usize> = (0..out.len()).filter(|&i| out[i].group == g).collect();
        idx.sort_by(|&a, &b| {
            let (pa, pb) = (out[a].position, out[b].position);
            pa[0]
                .total_cmp(&pb[0])
                .then(pb[1].total_cmp(&pa[1]))
                .then(pa[2].total_cmp(&pb[2]))
        });
        let gn = idx.len();
        for (k, i) in idx.into_iter().enumerate() {
            out[i].gi = k;
            out[i].gn = gn;
        }
    }
    // Reserved accents: Shape → the centre pair of the first head group present; Motif → the centre pair
    // of the truss lasers (else the floor lasers, else the blinders).
    reserve(
        &mut out,
        &[
            Group::Heads,
            Group::NearHeads,
            Group::FloorHeads,
            Group::SideHeads,
        ],
        Reserve::Shape,
    );
    reserve(
        &mut out,
        &[Group::TrussLasers, Group::FloorLasers, Group::Blinders],
        Reserve::Motif,
    );
    out
}

fn reserve(out: &mut [Spec], prefer: &[Group], r: Reserve) {
    for g in prefer {
        let gn = out.iter().filter(|s| s.group == *g).count();
        if gn == 0 {
            continue;
        }
        let (a, b) = ((gn - 1) / 2, gn / 2);
        for s in out.iter_mut() {
            if s.group == *g && (s.gi == a || s.gi == b) && s.reserve == Reserve::None {
                s.reserve = r;
            }
        }
        return;
    }
}

fn spec(
    kind: FixtureKind,
    group: Group,
    place: Position,
    position: Vec3,
    home_pan: f32,
    home_tilt: f32,
    side: f32,
) -> Spec {
    Spec {
        kind,
        group,
        place,
        position,
        home_pan,
        home_tilt,
        side,
        gi: 0,
        gn: 1,
        reserve: Reserve::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::config::{RigLayout, RigSlot};

    fn in_frame(s: &Spec, aspect: f32) -> bool {
        let p = s.position;
        let h = visible_half_height(p[2]);
        p[1].abs() <= h && p[0].abs() <= h * aspect
    }

    #[test]
    fn interleave_is_symmetric() {
        use FixtureKind::{Laser as L, MovingHead as S};
        assert_eq!(interleave([4, 2, 0, 0]), vec![S, L, S, S, L, S]);
        for counts in [
            [6, 2, 0, 2],
            [4, 2, 0, 2],
            [2, 0, 2, 0],
            [8, 4, 4, 2],
            [3, 0, 0, 0],
        ] {
            let v = interleave(counts);
            assert_eq!(v.len(), counts.iter().sum::<usize>());
            let n = v.len();
            for i in 0..n / 2 {
                assert_eq!(v[i], v[n - 1 - i], "{counts:?}: {v:?}");
            }
            for (k, c) in KINDS.iter().zip(counts) {
                assert_eq!(v.iter().filter(|x| *x == k).count(), c);
            }
        }
    }

    #[test]
    fn layouts_from_placement_fit_and_have_their_fixtures() {
        for l in [RigLayout::Minimal, RigLayout::Club, RigLayout::Arena] {
            let p = RigPlacement::preset(l);
            for aspect in [16.0 / 9.0, 4.0 / 3.0, 21.0 / 9.0, 1.0] {
                let r = build(&p, aspect);
                assert_eq!(r.len(), capped(&p).total().min(MAX_FIXTURES), "{l:?}");
                assert!(r.len() <= MAX_FIXTURES);
                for s in &r {
                    assert!(
                        in_frame(s, aspect),
                        "{l:?} {aspect}: {s:?} outside the frame"
                    );
                }
            }
        }
        // The default (Club) rig: counts per group.
        let r = build(&RigPlacement::default(), 16.0 / 9.0);
        let n = |g: Group| r.iter().filter(|s| s.group == g).count();
        assert_eq!(r.len(), 22);
        assert_eq!(n(Group::Heads), 6);
        assert_eq!(n(Group::FloorHeads), 4);
        assert_eq!(n(Group::Blinders), 4);
        assert_eq!(n(Group::TrussLasers), 2);
        assert_eq!(n(Group::FloorLasers), 2);
        assert_eq!(n(Group::Washes), 2);
        assert_eq!(n(Group::Uplights), 2);
        assert!(r.iter().any(|s| s.reserve == Reserve::Shape));
        assert!(r.iter().any(|s| s.reserve == Reserve::Motif));
        // Floor heads shoot up; blinders face the camera.
        for s in &r {
            if s.group == Group::FloorHeads {
                assert!(s.home_tilt > 0.6 && s.position[1] < -0.8, "{s:?}");
            }
            if s.kind == FixtureKind::Blinder {
                let d = crate::util::dir_from(s.home_pan, s.home_tilt);
                let c = Camera::default().position;
                let to = [
                    c[0] - s.position[0],
                    c[1] - s.position[1],
                    c[2] - s.position[2],
                ];
                let l = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
                let cos = (d[0] * to[0] + d[1] * to[1] + d[2] * to[2]) / l;
                assert!(cos > 0.99, "blinder aims at the camera: {cos}");
            }
        }
    }

    #[test]
    fn layouts_are_mirror_symmetric() {
        let p = RigPlacement {
            top: RigSlot {
                spotlights: 4,
                lasers: 2,
                blinders: 0,
                washes: 2,
            },
            front: RigSlot {
                spotlights: 2,
                lasers: 0,
                blinders: 4,
                washes: 0,
            },
            floor: RigSlot {
                spotlights: 4,
                lasers: 2,
                blinders: 0,
                washes: 0,
            },
            sides: RigSlot {
                spotlights: 1,
                lasers: 0,
                blinders: 1,
                washes: 0,
            },
        };
        let r = build(&p, 16.0 / 9.0);
        assert_eq!(r.len(), 24);
        for s in &r {
            let m = r.iter().find(|o| {
                o.kind == s.kind
                    && (o.position[0] + s.position[0]).abs() < 1e-4
                    && (o.position[1] - s.position[1]).abs() < 1e-4
                    && (o.position[2] - s.position[2]).abs() < 1e-4
            });
            assert!(m.is_some(), "{s:?} has no mirror twin");
        }
        let n = |g: Group| r.iter().filter(|s| s.group == g).count();
        assert_eq!(n(Group::SideHeads), 2);
        assert_eq!(n(Group::NearHeads), 2);
        // Group indices run 0..gn left to right.
        for g in [Group::Heads, Group::FloorHeads, Group::Blinders] {
            let mut v: Vec<&Spec> = r.iter().filter(|s| s.group == g).collect();
            v.sort_by_key(|s| s.gi);
            assert!(v.windows(2).all(|w| w[0].position[0] <= w[1].position[0]));
            assert!(
                v.iter()
                    .enumerate()
                    .all(|(k, s)| s.gi == k && s.gn == v.len())
            );
        }
    }

    #[test]
    fn the_total_cap_holds() {
        let big = RigSlot {
            spotlights: 12,
            lasers: 12,
            blinders: 12,
            washes: 12,
        };
        let p = RigPlacement {
            top: big,
            front: big,
            floor: big,
            sides: big,
        };
        let c = capped(&p);
        assert!(c.total() <= MAX_FIXTURES && c.total() >= MAX_FIXTURES - 2);
        let r = build(&p, 16.0 / 9.0);
        assert!(r.len() <= MAX_FIXTURES);
        assert!(
            build(
                &RigPlacement {
                    top: RigSlot::default(),
                    ..RigPlacement::default()
                },
                1.7
            )
            .iter()
            .all(|s| s.place != Position::Top)
        );
        assert!(
            build(
                &RigPlacement {
                    top: RigSlot::default(),
                    front: RigSlot::default(),
                    floor: RigSlot::default(),
                    sides: RigSlot::default()
                },
                1.7
            )
            .is_empty()
        );
    }
}
