//! Phase 15: splits the music into voices for the Oscilliscape (see [`osc_core::voice`]).

use osc_core::{MusicState, VoiceFrame};

/// The voice separator. Does nothing until enabled.
pub(crate) struct Voices {
    enabled: bool,
    frame: Box<VoiceFrame>,
}

impl Voices {
    pub fn new(_sample_rate: u32) -> Voices {
        Voices {
            enabled: false,
            frame: Box::default(),
        }
    }

    pub fn set_enabled(&mut self, on: bool) {
        if on != self.enabled {
            self.enabled = on;
            *self.frame = VoiceFrame::default();
        }
    }

    pub fn frame(&self) -> &VoiceFrame {
        &self.frame
    }

    /// One hop: `hop` is its stereo-interleaved samples, `state` the hop's finished MusicState.
    pub fn update(&mut self, _hop: &[f32], _state: &MusicState) {}
}
