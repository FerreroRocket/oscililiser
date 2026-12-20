//! Phase 14: the lighting desk. It is pure and deterministic, like osc-director (CLAUDE.md rule 2): it
//! never reads the clock, and the same inputs always give the same `RigState`.
//!
//! The desk runs a persistent rig (see [`osc_core::rig`]):
//! - **Physics:** fixtures move with inertia.
//! - **Modulators:** audio features drive fixture parameters every frame.
//! - **Choreography:** events *push* fixtures, and section looks, chases, symmetry and an anti-repetition
//!   memory choreograph the rig.
//!
//! The Director owns one `Desk` and puts its output in `SceneParams::rig`.

#![forbid(unsafe_code)]

use osc_core::{Config, Event, MusicState, RigState, SceneColors};

/// The lighting desk.
#[derive(Debug, Clone)]
pub struct Desk {
    _private: (),
}

impl Desk {
    /// A desk for this config. `aspect` is the output width / height (it sets the screen width in world space).
    pub fn new(config: &Config, aspect: f32) -> Desk {
        let _ = (config, aspect);
        todo!("Phase 14B")
    }

    /// Apply a changed config live (layout changes rebuild the rig; everything else glides).
    pub fn set_config(&mut self, config: &Config) {
        let _ = config;
        todo!("Phase 14B")
    }

    /// Advance to frame time `time` (stream seconds, monotonic) and return the rig to draw.
    /// - `state`: the latest MusicState.
    /// - `events`: the events due this frame (already scheduled by the Director).
    /// - `colors`: this frame's resolved colours (fixture colours come from these slots).
    /// - `edge_mode`: scale the show by `show.edge_intensity`.
    pub fn update(
        &mut self,
        time: f64,
        state: &MusicState,
        events: &[Event],
        colors: &SceneColors,
        edge_mode: bool,
    ) -> RigState {
        let _ = (time, state, events, colors, edge_mode);
        todo!("Phase 14B")
    }
}
