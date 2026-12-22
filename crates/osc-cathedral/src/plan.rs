//! The ground plan. Metres; +X right, +Y up, the altar towards −Z, the west door at z = 0.
//!
//! ```text
//!  z   0 ─ west wall, rose window
//!      6 nave bays of 7 m, aisles and side chapels on both sides
//!  −42 ─ crossing (13 m) with transept arms out to x = ±20
//!  −55 ─ 2 choir bays
//!  −69 ─ centre of the apse (radius 6.5, five sides)
//! ```

use osc_core::cathedral::{NUM_ALCOVES, Zone};
use std::f32::consts::PI;

/// Pier centre lines at x = ±this.
pub const NAVE_HALF: f32 = 6.5;
/// Length of a bay.
pub const BAY: f32 = 7.0;
/// Bays in the nave.
pub const NAVE_BAYS: usize = 6;
/// z of the nave's east end (start of the crossing).
pub const CROSSING_Z0: f32 = -42.0;
/// z of the crossing's east end.
pub const CROSSING_Z1: f32 = -55.0;
/// Bays in the choir.
pub const CHOIR_BAYS: usize = 2;
/// Centre of the apse.
pub const APSE_Z: f32 = -69.0;
/// Radius of the apse to its pier line.
pub const APSE_R: f32 = 6.5;
/// Outer wall line of the aisles (chapels open through it).
pub const AISLE_WALL: f32 = 13.0;
/// Back wall of the side chapels.
pub const CHAPEL_BACK: f32 = 17.0;
/// End wall of the transept arms.
pub const TRANSEPT_END: f32 = 20.0;
/// Top of the arcade arches.
pub const ARCADE_TOP: f32 = 11.0;
/// Triforium gallery floor and top.
pub const TRIFORIUM: (f32, f32) = (12.0, 15.2);
/// Clerestory windows: sill and apex.
pub const CLERESTORY: (f32, f32) = (16.0, 25.0);
/// Springing of the high vault.
pub const SPRING: f32 = 19.0;
/// Keystones of the high vault.
pub const CROWN: f32 = 28.0;
/// Keystone of the star vault over the crossing.
pub const CROSSING_CROWN: f32 = 31.0;
/// Springing and keystones of the aisle vaults.
pub const AISLE_VAULT: (f32, f32) = (7.0, 11.0);
/// Where the altar's canopy stands (z), on steps 0.9 m high.
pub const ALTAR_Z: f32 = -66.0;
/// Flow distance (m along the structure from the floor) of a high keystone, for reference: up 19 m of
/// shaft, then ~13 m of rib.
pub const FLOW_CROWN: f32 = 32.0;

/// What an alcove is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlcoveKind {
    /// Side chapel off the nave aisles.
    Chapel,
    /// Side chapel off the choir.
    Choir,
    /// Tall niche in the apse.
    Apse,
    /// Transept end wall.
    Transept,
    /// Triforium gallery opening, high on the nave wall.
    Triforium,
    /// Inside the altar canopy.
    Altar,
}

/// One lit alcove.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alcove {
    /// Index into `CathedralState::alcoves`.
    pub index: usize,
    /// See [`AlcoveKind`].
    pub kind: AlcoveKind,
    /// Position of its lamp.
    pub lamp: [f32; 3],
    /// Unit vector out of the alcove, into the church.
    pub facing: [f32; 3],
    /// Reach of the lamp.
    pub radius: f32,
    /// −1 left, 0 centre, 1 right.
    pub side: i8,
    /// 0 at the west door .. 1 at the apse.
    pub along: f32,
    /// The part of the building it belongs to.
    pub zone: Zone,
}

/// Every alcove, by index:
/// 0..6 left nave chapels west to east, 6..12 right; 12..14 left choir, 14..16 right; 16..21 apse left to
/// right; 21 left and 22 right transept; 23..29 left triforium west to east, 29..35 right; 35 the altar.
pub fn alcoves() -> [Alcove; NUM_ALCOVES] {
    let blank = Alcove {
        index: 0,
        kind: AlcoveKind::Altar,
        lamp: [0.0, 4.2, ALTAR_Z],
        facing: [0.0, 0.0, 1.0],
        radius: 11.0,
        side: 0,
        along: 0.0,
        zone: Zone::Altar,
    };
    let mut out = [blank; NUM_ALCOVES];
    for (i, a) in out.iter_mut().enumerate() {
        a.index = i;
        let pair = |i: usize, n: usize| if i < n { (-1i8, i) } else { (1i8, i - n) };
        let bay_z = |b: usize| -(b as f32 + 0.5) * BAY;
        match i {
            0..12 => {
                let (side, b) = pair(i, NAVE_BAYS);
                let s = f32::from(side);
                a.kind = AlcoveKind::Chapel;
                a.lamp = [s * 15.4, 3.4, bay_z(b)];
                a.facing = [-s, 0.0, 0.0];
                a.radius = 11.0;
                a.side = side;
                a.zone = if side < 0 { Zone::AisleL } else { Zone::AisleR };
            }
            12..16 => {
                let (side, b) = pair(i - 12, CHOIR_BAYS);
                let s = f32::from(side);
                a.kind = AlcoveKind::Choir;
                a.lamp = [s * 11.0, 3.4, CROSSING_Z1 + bay_z(b)];
                a.facing = [-s, 0.0, 0.0];
                a.radius = 10.0;
                a.side = side;
                a.zone = Zone::Apse;
            }
            16..21 => {
                let ang = (i as f32 - 18.0) * PI / 5.0;
                let (sin, cos) = ang.sin_cos();
                let r = APSE_R + 0.9;
                a.kind = AlcoveKind::Apse;
                a.lamp = [r * sin, 4.5, APSE_Z - r * cos];
                a.facing = [-sin, 0.0, cos];
                a.radius = 9.0;
                a.side = (i as i8 - 18).signum();
                a.zone = Zone::Apse;
            }
            21 | 22 => {
                let side = if i == 21 { -1i8 } else { 1 };
                let s = f32::from(side);
                a.kind = AlcoveKind::Transept;
                a.lamp = [s * 18.6, 5.0, (CROSSING_Z0 + CROSSING_Z1) / 2.0];
                a.facing = [-s, 0.0, 0.0];
                a.radius = 15.0;
                a.side = side;
                a.zone = Zone::Crossing;
            }
            23..35 => {
                let (side, b) = pair(i - 23, NAVE_BAYS);
                let s = f32::from(side);
                a.kind = AlcoveKind::Triforium;
                a.lamp = [s * 7.7, 13.4, bay_z(b)];
                a.facing = [-s, 0.0, 0.0];
                a.radius = 8.0;
                a.side = side;
                a.zone = if side < 0 {
                    Zone::NaveWallL
                } else {
                    Zone::NaveWallR
                };
            }
            _ => {}
        }
        a.along = (-a.lamp[2] / (APSE_R - APSE_Z)).clamp(0.0, 1.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alcoves_are_apart_and_mirrored() {
        let a = alcoves();
        for x in &a {
            for y in &a[x.index + 1..] {
                let d: f32 = (0..3).map(|k| (x.lamp[k] - y.lamp[k]).powi(2)).sum();
                assert!(d > 4.0, "{} and {} overlap", x.index, y.index);
            }
            let mirrored = |y: &Alcove| {
                (y.lamp[0] + x.lamp[0]).abs() < 1e-3
                    && (y.lamp[1] - x.lamp[1]).abs() < 1e-3
                    && (y.lamp[2] - x.lamp[2]).abs() < 1e-3
            };
            assert!(a.iter().any(mirrored), "{} has no mirror image", x.index);
        }
    }
}
