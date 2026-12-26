//! Shared types for oscililiser: `MusicState`, `Event`, `SceneParams` and the config schema.
//!
//! # ⚠ FROZEN CONTRACT (since Phase 1) ⚠
//!
//! The types in this crate are the contract between the parallel tracks of the build
//! (Track A: analysis, Track B: renderer, then the director and app). **They are frozen.**
//!
//! - **Do not rename, remove, retype or change the meaning, units or range of any field** in
//!   [`MusicState`], [`Event`]/[`EventKind`], [`Section`], [`SceneParams`] or [`Waveform`].
//!   Do not reorder the CSV columns produced by [`MusicState::column_names`].
//! - If a change is truly unavoidable: say so prominently in the PR description, update the contract
//!   section of `docs/PLAN.md` in the same PR, and rebase every in-flight track onto it.
//! - The **config schema** ([`Config`]) is *additive*: new tunables may be added (every new field also goes
//!   into `config/default.toml`), but existing keys keep their name, units and meaning.
//!
//! The authoritative description of every feature is `docs/PLAN.md` §2.3 (analysis) and §3.2 (visuals).
//!
//! This crate depends only on `serde`. Parse config with `toml` in the consuming crate
//! (`toml::from_str::<Config>(osc_core::config::DEFAULT_TOML)`).

pub mod cathedral;
pub mod color;
pub mod config;
pub mod dmx;
pub mod event;
pub mod music;
pub mod rig;
pub mod scape;
pub mod scene;
pub mod stereo;
pub mod voice;
pub mod waveform;

pub use cathedral::CathedralState;
pub use color::{Color, ColorConfig, ColorPreset, ElementSlot};
pub use config::Config;
pub use event::{Contour, Event, EventKind};
pub use music::{Band, Envelope, MusicState, NUM_BANDS, OnsetStrengths, Section};
pub use rig::{RigState, ShowStyle};
pub use scape::ScapeState;
pub use scene::{Palette, PaletteColors, SceneColors, SceneParams};
pub use voice::{NUM_VOICES, VOICE_WAVE_LEN, Voice, VoiceFrame, VoiceKind};
pub use waveform::{WAVEFORM_LEN, Waveform};

/// Crate version, so binaries can report which contract they were built against.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert!(!super::VERSION.is_empty());
    }
}
