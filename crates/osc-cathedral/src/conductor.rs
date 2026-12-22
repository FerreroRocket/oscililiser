//! `MusicState` + events → [`CathedralState`]: the show.

use osc_core::cathedral::{CathedralState, World};
use osc_core::{Config, Event, MusicState, VoiceFrame};

/// One frame's input.
pub struct Input<'a> {
    /// Frame time (stream seconds). Never goes backwards while playing live.
    pub time: f64,
    /// Seconds since the last frame, 0..0.25.
    pub dt: f32,
    /// The latest analysis.
    pub state: &'a MusicState,
    /// Events that arrived since the last frame. In sync-out mode they arrive early: act at `Event::time`.
    pub events: &'a [Event],
    /// The latest voices (`valid` may be false: fall back to bands and onsets).
    pub voices: &'a VoiceFrame,
    /// Eye position (epicentres and formations avoid it).
    pub eye: [f32; 3],
}

/// What the user can force with keys. `None` = the music decides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Controls {
    /// Runtime strobe switch (ANDed with `flash.strobe_enabled`).
    pub strobe_enabled: bool,
    /// Hold this world.
    pub world: Option<World>,
    /// Hold the building whole (true) or broken open (false).
    pub whole: Option<bool>,
    /// Hold the neon skeleton on or off.
    pub skeleton: Option<bool>,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            strobe_enabled: true,
            world: None,
            whole: None,
            skeleton: None,
        }
    }
}

/// The show's brain. Pure and deterministic.
pub struct Conductor {
    state: CathedralState,
    controls: Controls,
}

impl Conductor {
    /// A new show.
    pub fn new(_config: &Config) -> Conductor {
        Conductor {
            state: CathedralState::default(),
            controls: Controls::default(),
        }
    }

    /// Apply changed settings without restarting the show.
    pub fn set_config(&mut self, _config: &Config) {}

    /// Current overrides.
    pub fn controls(&self) -> Controls {
        self.controls
    }

    /// Change the overrides.
    pub fn set_controls(&mut self, controls: Controls) {
        self.controls = controls;
    }

    /// Advance one frame. The returned `camera` holds only the show's *offsets* (shake in `pos`, `yaw`,
    /// `pitch`, `roll`, and a `fov_deg` offset): the app adds the walker's eye with [`crate::Walker::camera`].
    pub fn update(&mut self, input: &Input) -> CathedralState {
        self.state.time = input.time as f32;
        self.state
    }
}
