//! Phase 15: the **Oscilliscape** (pure, deterministic): a landscape of small XY-oscilloscope orbs, one
//! per part of the music, that dance and link up. See `docs/history/PHASE15.md` for the design.
//!
//! The Director owns one [`Scape`]. Each frame it calls [`Scape::update`], asks its FlashLimiter for the
//! strike in [`Scape::strike_request`] (rule 6), then calls [`Scape::resolve`].

use osc_core::config::ScapeConfig;
use osc_core::scape::{ScapeGate, ScapeState};
use osc_core::{Event, MusicState, SceneColors, VoiceFrame};

/// One frame's input.
pub struct ScapeInput<'a> {
    /// Frame time (stream seconds) and time since the last frame (seconds, clamped by the Director).
    pub time: f64,
    /// See `time`.
    pub dt: f32,
    /// The latest MusicState (sanitised: every number is finite).
    pub state: &'a MusicState,
    /// Events due this frame, already scheduled by the Director.
    pub events: &'a [Event],
    /// The latest voices. `valid` is false in old recordings and just after a switch: fall back to
    /// `state`'s bands and onsets.
    pub voices: &'a VoiceFrame,
    /// This frame's resolved colours.
    pub colors: &'a SceneColors,
    /// The Director's overall brightness (dynamics budgeting). 0..1.
    pub master: f32,
}

/// The Oscilliscape's memory between frames.
#[derive(Debug, Clone)]
pub struct Scape {
    #[allow(dead_code)] // used from Phase 15C on
    cfg: ScapeConfig,
    aspect: f32,
}

impl Scape {
    /// A fresh scape for an output `aspect` (width / height).
    pub fn new(cfg: &ScapeConfig, aspect: f32) -> Scape {
        Scape {
            cfg: cfg.clone(),
            aspect,
        }
    }

    /// New tunables, applied live (glide, don't jump).
    pub fn set_config(&mut self, cfg: &ScapeConfig) {
        self.cfg = cfg.clone();
    }

    /// The output's shape changed.
    pub fn set_aspect(&mut self, aspect: f32) {
        self.aspect = aspect;
    }

    /// Back to the start (seek, new song).
    pub fn reset(&mut self) {
        *self = Scape::new(&self.cfg, self.aspect);
    }

    /// Advance to this frame. Lightning in the result is at crawling level until [`Scape::resolve`].
    pub fn update(&mut self, input: &ScapeInput) -> ScapeState {
        ScapeState {
            active: true,
            master: input.master,
            ..ScapeState::default()
        }
    }

    /// The strike (a flash onset) wanted this frame, as a level 0..1.
    pub fn strike_request(&self) -> Option<f32> {
        None
    }

    /// Finish the frame returned by the last [`Scape::update`] with the FlashLimiter's decision.
    pub fn resolve(&mut self, _state: &mut ScapeState, _gate: ScapeGate) {}
}
