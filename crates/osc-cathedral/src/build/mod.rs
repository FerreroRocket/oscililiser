//! Builds the [`Model`]: a procedural high-Gothic church (after Vienna's Votivkirche).
//!
//! `math`, `profile`, `mesh` and `gothic` are the tools, `church` collects stones and bakes occlusion and
//! lamps; the other files draw one part of the building each. Walls are drawn in a **bay frame**: +X out of
//! the vessel (0 = its axis), +Y up, Z along it (0 = middle of the bay).

mod aisle;
mod altar;
mod apse;
mod church;
mod ends;
mod floor;
mod furniture;
mod gothic;
mod math;
mod mesh;
mod piers;
mod profile;
#[cfg(test)]
mod tests;
mod vault;
mod wall;

use crate::model::Model;
use crate::plan;
use church::{Church, Id};
use math::{Frame, V, v};
use osc_core::cathedral::Zone;
use std::f32::consts::{FRAC_PI_2, PI};

/// Inner face of the high walls (distance from the vessel's axis).
const FACE: f32 = 5.95;
/// Inner face of the aisles' outer wall.
const OUTER: f32 = 12.95;
/// Springing of the arcade arches.
const ARCADE_SPRING: f32 = 6.65;
/// Flow gained along a high rib.
const RIB_FLOW: f32 = plan::FLOW_CROWN - plan::SPRING;
/// Middle of the crossing.
const CROSS: f32 = (plan::CROSSING_Z0 + plan::CROSSING_Z1) / 2.0;

/// One bay of a vessel: where it is and how much shorter than 7 m it is.
#[derive(Clone, Copy)]
struct Bay {
    f: Frame,
    /// Scale along the vessel.
    st: f32,
    zone: Zone,
}

impl Bay {
    /// Place a part drawn in the bay frame, moved by `d`.
    fn put(&self, c: &mut Church, id: Id, d: V) {
        self.put_flow(c, id, d, 0.0);
    }
    fn put_flow(&self, c: &mut Church, id: Id, d: V, flow: f32) {
        let s = v(1.0, 1.0, self.st);
        c.put_scaled(
            id,
            self.f.of(Frame::at(d.mul(s))),
            s,
            (flow, 1.0),
            self.zone,
        );
    }
    /// Place it turned round by half a turn about the upright through (`x`, 0).
    fn put_turned(&self, c: &mut Church, id: Id, x: f32) {
        let s = v(1.0, 1.0, self.st);
        c.put_scaled(
            id,
            self.f.of(Frame::yaw(PI, v(2.0 * x, 0.0, 0.0))),
            s,
            (0.0, 1.0),
            self.zone,
        );
    }
}

/// Bays with a high wall.
struct Walls {
    nave: Vec<Bay>,
    choir: Vec<Bay>,
    /// Transept bays that open into an aisle below.
    transept_open: Vec<Bay>,
    /// Transept bays with a blind lower wall.
    transept_blind: Vec<Bay>,
}

fn walls() -> Walls {
    let mut w = Walls {
        nave: vec![],
        choir: vec![],
        transept_open: vec![],
        transept_blind: vec![],
    };
    for (side, turn) in [(Zone::NaveWallR, 0.0), (Zone::NaveWallL, PI)] {
        for b in 0..plan::NAVE_BAYS + plan::CHOIR_BAYS {
            let nave = b < plan::NAVE_BAYS;
            let z = if nave {
                -(b as f32 + 0.5) * plan::BAY
            } else {
                plan::CROSSING_Z1 - ((b - plan::NAVE_BAYS) as f32 + 0.5) * plan::BAY
            };
            let bay = Bay {
                f: Frame::yaw(turn, v(0.0, 0.0, z)),
                st: 1.0,
                zone: if nave { side } else { Zone::Apse },
            };
            if nave { &mut w.nave } else { &mut w.choir }.push(bay);
        }
    }
    let half = plan::NAVE_HALF;
    let len = (plan::TRANSEPT_END - half) / 2.0;
    for arm in [-1.0, 1.0] {
        for k in 0..2 {
            let x = arm * (half + len * (k as f32 + 0.5));
            for (turn, west) in [(-FRAC_PI_2, true), (FRAC_PI_2, false)] {
                let bay = Bay {
                    f: Frame::yaw(turn, v(x, 0.0, CROSS)),
                    st: len / plan::BAY,
                    zone: Zone::Crossing,
                };
                if west && k == 0 {
                    w.transept_open.push(bay);
                } else {
                    w.transept_blind.push(bay);
                }
            }
        }
    }
    w
}

/// Build the church. Deterministic.
pub fn build() -> Model {
    let mut c = Church::default();
    let w = walls();
    piers::build(&mut c, &w);
    wall::build(&mut c, &w);
    vault::build(&mut c, &w);
    aisle::build(&mut c, &w);
    apse::build(&mut c);
    ends::build(&mut c);
    altar::build(&mut c);
    furniture::build(&mut c);
    floor::build(&mut c);
    c.finish()
}
