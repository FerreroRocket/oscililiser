//! The floor's part: it sinks into Aurora's meadow and lifts out again, or turns into a neon grid whose
//! slabs dance, so that it never just lies there when everything round it has gone.

use super::anim::{Ease, Tween, hash};
use super::ear::Ear;
use super::tune::*;
use osc_core::cathedral::{FloorShow, World, WorldState};

#[derive(Debug, Clone)]
pub struct Ground {
    sink: Tween,
    neon: Tween,
    dance: Tween,
}

impl Default for Ground {
    fn default() -> Self {
        Ground {
            sink: Tween::at(0.0),
            neon: Tween::at(0.0),
            dance: Tween::at(0.0),
        }
    }
}

/// What the building is doing, as far as the floor cares.
pub struct Above {
    /// Burst open since.
    pub open: Option<f64>,
    pub gentle: bool,
    /// Bursts so far: each has its own floor.
    pub bursts: u32,
    pub skeleton: f32,
}

impl Ground {
    pub fn update(&mut self, ear: &Ear, above: &Above, world: &WorldState) {
        let t = ear.t;
        // It waits until the dust of the burst has cleared.
        let open = above.open.is_some_and(|at| t - at > ear.beats_s(6.0)) && !ear.silent;
        let meadow = world.kind == World::Aurora && world.next == World::Aurora;
        let r = hash(above.bursts, 91);
        let sink = open && meadow;
        let bare = open && !meadow;
        let neon = if bare && r < 0.75 || above.skeleton > 0.5 {
            1.0
        } else if above.gentle && !meadow {
            0.45
        } else {
            0.0
        };
        let dance = f32::from(u8::from(bare && r > 0.25));
        let go = |tw: &mut Tween, to: f32, up: f64, down: f64| {
            if tw.to != to {
                let dur = if to > tw.to { up } else { down };
                tw.go(to, t, dur.max(0.8), Ease::Smooth);
            }
        };
        let bars = |n: f64| ear.beats_s(BAR * n);
        go(
            &mut self.sink,
            f32::from(u8::from(sink)),
            bars(SINK_BARS),
            ear.beats_s(LIFT_BEATS),
        );
        go(&mut self.neon, neon, bars(1.0), bars(1.0));
        go(&mut self.dance, dance, bars(1.0), ear.beats_s(2.0));
    }

    pub fn rebase(&mut self, then: f64, now: f64) {
        for tw in [&mut self.sink, &mut self.neon, &mut self.dance] {
            tw.rebase(then, now);
        }
    }

    pub fn state(&self, ear: &Ear) -> FloorShow {
        let v = |tw: &Tween| tw.value(ear.t).clamp(0.0, 1.0);
        FloorShow {
            sink: v(&self.sink),
            neon: v(&self.neon),
            dance: v(&self.dance) * (0.55 + 0.45 * ear.bass.clamp(0.0, 1.0)),
            beat: ear.beat_pos.rem_euclid(64.0) as f32,
        }
    }
}
