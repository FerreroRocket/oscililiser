//! Rig layouts: where the fixtures hang, in world metres (see `osc_core::rig` for the conventions).

use osc_core::config::RigLayout;
use osc_core::rig::{FixtureKind, MAX_FIXTURES, SCREEN_HEIGHT, Vec3};
use std::f32::consts::PI;

/// What a fixture does in the show. Each group follows its own band and behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// Moving heads on the main truss (follow the mids / snare).
    Heads,
    /// Moving heads on a second truss nearer the viewer (Arena; counter-moving, for parallax).
    NearHeads,
    /// Lasers on the floor (follow the kick / bass).
    FloorLasers,
    /// Lasers on the truss (follow the hats / top end).
    TrussLasers,
    /// Washes on the truss, down onto the floor (follow the pads / sustain).
    Washes,
    /// Floor uplights washing the screen (follow the pads / sustain).
    Uplights,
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

/// One fixture of a layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    /// Kind.
    pub kind: FixtureKind,
    /// Group.
    pub group: Group,
    /// Lens position, world metres.
    pub position: Vec3,
    /// Rest pan (0 = towards the viewer), radians.
    pub home_pan: f32,
    /// Rest tilt (elevation, + = up), radians.
    pub home_tilt: f32,
    /// Where it is across the stage, -1 (−x) .. 1 (+x).
    pub side: f32,
    /// Index within its group, and the group's size.
    pub gi: usize,
    /// Size of its group.
    pub gn: usize,
    /// Reserved accents.
    pub reserve: Reserve,
}

fn line(n: usize, half: f32) -> impl Iterator<Item = (usize, f32)> {
    (0..n).map(move |i| {
        let s = if n > 1 {
            i as f32 / (n - 1) as f32 * 2.0 - 1.0
        } else {
            0.0
        };
        (i, s * half)
    })
}

struct B {
    out: Vec<Spec>,
    w: f32,
}

impl B {
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        kind: FixtureKind,
        group: Group,
        n: usize,
        half_x: f32,
        y: f32,
        z: f32,
        tilt: f32,
        pan_in: f32,
        pan_base: f32,
    ) {
        for (i, x) in line(n, half_x) {
            let side = if half_x > 0.0 { x / half_x } else { 0.0 };
            // `pan_in` turns outer fixtures towards the centre (in the pan convention +pan → +x).
            let flip = if pan_base.cos() < 0.0 { -1.0 } else { 1.0 };
            self.out.push(Spec {
                kind,
                group,
                position: [x * self.w, y, z],
                home_pan: pan_base - side * pan_in * flip,
                // Heads alternate between the floor in front and further out towards the viewer.
                home_tilt: if kind == FixtureKind::MovingHead {
                    tilt + if i % 2 == 0 { 0.28 } else { -0.25 }
                } else {
                    tilt
                },
                side,
                gi: i,
                gn: n,
                reserve: Reserve::None,
            });
        }
    }
}

/// The fixtures of `layout` for an output of this aspect ratio (width / height).
pub fn build(layout: RigLayout, aspect: f32) -> Vec<Spec> {
    let aspect = if aspect.is_finite() {
        aspect.clamp(0.25, 8.0)
    } else {
        16.0 / 9.0
    };
    // Half the screen width, in metres.
    let w = SCREEN_HEIGHT * 0.5 * aspect;
    let mut b = B { out: Vec::new(), w };
    use FixtureKind::{Laser, MovingHead, Wash};
    use Group::*;
    // Lenses are placed inside the default camera's frame (visible half-height at depth z ≈
    // 1.2 · (z + 4.5) / 4.5, half-width × aspect), with some fixtures further forward for parallax.
    match layout {
        RigLayout::Minimal => {
            b.row(MovingHead, Heads, 2, 0.45, 0.92, -0.5, -1.0, 0.1, 0.0);
            b.row(Laser, FloorLasers, 2, 0.68, -0.9, -1.0, 0.42, 0.35, 0.0);
            b.out[0].reserve = Reserve::Shape;
            b.out[2].reserve = Reserve::Motif;
        }
        RigLayout::Club => {
            b.row(MovingHead, Heads, 6, 0.8, 0.92, -0.5, -1.0, 0.15, 0.0);
            b.row(Laser, FloorLasers, 2, 0.68, -0.9, -1.2, 0.42, 0.35, 0.0);
            b.row(Laser, TrussLasers, 2, 0.3, 0.8, -1.1, -0.3, 0.1, 0.0);
            b.row(Wash, Washes, 2, 0.5, 0.95, -0.8, -1.2, 0.1, 0.0);
            b.row(Wash, Uplights, 2, 0.9, -0.92, -0.1, 0.55, 0.35, PI);
            b.out[2].reserve = Reserve::Shape;
            b.out[3].reserve = Reserve::Shape;
            b.out[8].reserve = Reserve::Motif;
            b.out[9].reserve = Reserve::Motif;
        }
        RigLayout::Arena => {
            b.row(MovingHead, Heads, 8, 0.85, 0.92, -0.4, -1.0, 0.15, 0.0);
            b.row(MovingHead, NearHeads, 6, 0.65, 0.8, -1.4, -1.15, 0.2, 0.0);
            b.row(Laser, FloorLasers, 4, 0.7, -0.9, -1.0, 0.42, 0.35, 0.0);
            b.row(Laser, TrussLasers, 2, 0.3, 0.8, -1.3, -0.35, 0.12, 0.0);
            b.row(Wash, Washes, 2, 0.55, 0.95, -0.8, -1.2, 0.1, 0.0);
            b.row(Wash, Uplights, 2, 0.95, -0.92, -0.1, 0.55, 0.35, PI);
            b.out[3].reserve = Reserve::Shape;
            b.out[4].reserve = Reserve::Shape;
            b.out[18].reserve = Reserve::Motif;
            b.out[19].reserve = Reserve::Motif;
        }
    }
    b.out.truncate(MAX_FIXTURES);
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_fit_and_have_their_fixtures() {
        for (l, lo, hi) in [
            (RigLayout::Minimal, 3, 6),
            (RigLayout::Club, 10, 16),
            (RigLayout::Arena, 18, MAX_FIXTURES),
        ] {
            let r = build(l, 16.0 / 9.0);
            assert!((lo..=hi).contains(&r.len()), "{l:?}: {}", r.len());
            assert!(r.iter().any(|s| s.kind == FixtureKind::Laser));
            assert!(r.iter().any(|s| s.kind == FixtureKind::MovingHead));
            assert!(r.iter().any(|s| s.reserve == Reserve::Shape));
            assert!(r.iter().any(|s| s.reserve == Reserve::Motif));
        }
        let club = build(RigLayout::Club, 16.0 / 9.0);
        let heads = club.iter().filter(|s| s.group == Group::Heads).count();
        assert_eq!(heads, 6);
    }
}
