//! How the building crumbles: which spots go first, and which stones have let go.
//!
//! The panels between the ribs (webs, walls, glass) open from their middles with ragged edges, and the
//! stone skeleton stays standing until [`ZoneBreak::bones`] takes it down from the top. One field over the
//! whole church says when each spot goes, so holes run on across the joints of the stones.
//! `crumble_at` in the renderer's geometry.wgsl is the same field with fine grain added.

use crate::plan::{BAY, CROSSING_Z1, NAVE_HALF};
use osc_core::cathedral::{Zone, ZoneBreak};

/// What a part does when its zone breaks up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum Role {
    /// Furniture, floor: moves as whole stones, never crumbles.
    #[default]
    Loose = 0,
    /// Infill between the ribs.
    Panel,
    /// Ribs, shafts, arches, tracery, piers.
    Bone,
}

/// The stone lets go this long before its middle is due.
const EARLY: f32 = 0.08;

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 1 in the middle of a panel, 0 at its ribs.
fn panel(p: [f32; 3], zone: u32) -> f32 {
    let from = if zone == Zone::Apse as u32 {
        CROSSING_Z1
    } else {
        0.0
    };
    // 0 in the middle of the bay, 1 at the arch between two.
    let v = (2.0 * ((from - p[2]) / BAY).rem_euclid(1.0) - 1.0).abs();
    let u = (p[0].abs() / NAVE_HALF).min(1.0);
    if zone == Zone::NaveVault as u32 || zone == Zone::Apse as u32 && p[1] > 20.0 && p[2] > -69.0 {
        ((u - v).abs().min(1.0 - u.max(v)) * 2.5).min(1.0)
    } else if zone == Zone::NaveWallL as u32 || zone == Zone::NaveWallR as u32 {
        ((1.0 - v) * 1.3).min(1.0)
    } else {
        0.5
    }
}

/// When a spot of the resting church goes, 0 first .. 1 last.
pub fn field(p: [f32; 3], zone: u32, role: Role) -> f32 {
    let [x, y, z] = p;
    let n = 0.5
        + 0.25 * (x * 0.61 + 1.7 * (z * 0.23 + 0.5).sin()).sin()
        + 0.25 * (z * 0.53 + y * 0.41 + 1.3 * (x * 0.37).sin()).sin();
    match role {
        Role::Bone => 0.08 + 0.84 * (0.35 * n + 0.65 * (1.0 - (y / 26.0).clamp(0.0, 1.0))),
        _ => 0.10 + 0.80 * (0.5 * n + 0.5 * (1.0 - panel(p, zone))),
    }
}

/// How far the crumbling has got in a zone: everything with a smaller [`field`] is gone. Below 0 = whole.
pub fn front(z: &ZoneBreak, role: Role) -> f32 {
    let gone = match role {
        Role::Loose => 0.0,
        Role::Panel => (1.9 * z.out)
            .max(2.2 * z.fall)
            .max(0.5 * z.float)
            .max(2.0 * z.gather),
        Role::Bone => z.bones,
    };
    gone.clamp(0.0, 1.0) * 1.2 - 0.05
}

/// How far a stone has let go (0 = stands, 1 = moves freely) and how much of it has crumbled: flying
/// stones keep the ragged edge they broke off with. `front` as from [`front`], `at` = its rest place.
pub fn let_go(at: [f32; 3], zone: u32, role: Role, front: f32) -> (f32, f32) {
    if role == Role::Loose {
        return (1.0, -1.0);
    }
    let f = field(at, zone, role);
    (
        smooth(f - EARLY, f + 0.22, front),
        front.min(f - 0.5 * EARLY),
    )
}

/// Is there still something to bump into at this spot of the floor plan?
pub fn stands(z: &ZoneBreak, zone: Zone, role: Role, x: f32, z_at: f32) -> bool {
    match role {
        Role::Loose => z.out.max(z.fall).max(z.gather) < 0.06 && z.float < 0.3,
        _ => front(z, role) < field([x, 1.3, z_at], zone as u32, role) - EARLY,
    }
}

/// The part a mesh plays, by its name.
pub fn role(name: &str, zone: Zone) -> Role {
    const PANELS: [&str; 17] = [
        "web",
        "wall",
        "blind arcade",
        "blind lancets",
        "tympanum",
        "door",
        "glass",
        "spandrel",
        "chapel back",
        "chapel side",
        "chapel vault",
        "gallery back",
        "niche back",
        "niche side",
        "niche vault",
        "shrine roof",
        "shrine side",
    ];
    if matches!(zone, Zone::Floor | Zone::Furniture | Zone::Altar) {
        Role::Loose
    } else if PANELS.iter().any(|p| name.ends_with(p)) {
        Role::Panel
    } else {
        Role::Bone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spots() -> impl Iterator<Item = [f32; 3]> {
        (0..4000).map(|i| {
            let k = i as f32;
            [
                (k * 0.618).fract() * 40.0 - 20.0,
                (k * 0.414).fract() * 28.0,
                -(k * 0.732).fract() * 78.0,
            ]
        })
    }

    #[test]
    fn whole_at_nought_and_gone_at_one() {
        let all = ZoneBreak {
            out: 1.0,
            bones: 1.0,
            ..ZoneBreak::default()
        };
        for role in [Role::Panel, Role::Bone] {
            for p in spots() {
                for zone in Zone::ALL {
                    let f = field(p, zone as u32, role);
                    assert!((0.0..=1.0).contains(&f));
                    let home = front(&ZoneBreak::default(), role);
                    let (t, worn) = let_go(p, zone as u32, role, home);
                    assert!(t == 0.0 && worn < 0.0, "{f}");
                    assert_eq!(let_go(p, zone as u32, role, front(&all, role)).0, 1.0);
                }
            }
        }
    }

    #[test]
    fn a_gentle_opening_leaves_the_ribs() {
        let z = ZoneBreak {
            out: 0.45,
            float: 0.5,
            ..ZoneBreak::default()
        };
        assert!(front(&z, Role::Bone) < 0.0);
        let (mut gone, mut n) = (0, 0);
        for p in spots().filter(|p| p[2] > -42.0 && p[0].abs() < 6.5) {
            n += 1;
            gone += u32::from(field(p, 0, Role::Panel) < front(&z, Role::Panel));
        }
        assert!(gone * 10 > n * 6, "{gone} of {n}");
    }
}
