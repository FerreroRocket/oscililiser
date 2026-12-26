//! Phase 11: the control panel. A Windows 98 window frame with a black-and-green CRT inside.
//!
//! **Simple tab** (the everyday settings, one click away):
//! - photosensitivity / strobe filter (can only be made safer here)
//! - display mode (fullscreen / edge / window), edge thickness and cap, monitor, palette
//! - capture device, sync-out (enable, device, delay), latency nudge
//! - friendly "feel" sliders mapped onto advanced keys ([`model::Feel`])
//! - start / stop / restart the visualiser
//!
//! **Show tab** (Phase 14E): the light show's style (Stage / Hybrid / Scope / Classic /
//! Oscilliscape), rig layout with a top-down schematic, look sliders (movement, energy, fog, edge-mode
//! intensity; `[show.scape]` for Oscilliscape) and stage quality ([`show`]).
//!
//! **Cathedral tab** (Phase 16): start / stop the walk-in church, its `[cathedral]` settings, and a floor
//! plan to colour each alcove lamp ([`cathedral`]).
//!
//! **Colours tab** (Phase 13): custom colour presets: per-element colours, an oscilloscope gradient,
//! colour cycling and sound-colour rules ([`presets`] holds the logic, [`colours`] the UI).
//!
//! **Advanced tab:** every key from [`osc_settings::schema`], grouped by section, with help text, search,
//! a per-key reset and a "changed" marker. Long sections (`[show.desk]`) are split into named sub-groups
//! ([`model::key_group`]), which the search also matches.
//!
//! Edits are validated by [`osc_settings::Store::set`], saved (debounced), and picked up live by the
//! visualiser. Restart-only keys offer a restart through [`osc_settings::Host`].
//!
//! The UI talks to a [`backend::Settings`] trait, implemented for the real `Store` and for
//! [`mock::MockStore`] (tests, screenshots: `cargo run --release -p osc-panel --example screenshots`).

#![forbid(unsafe_code)]

mod about;
mod advanced;
pub mod app;
pub mod backend;
pub mod cathedral;
pub mod colours;
pub mod dmx;
mod gpu;
#[doc(hidden)]
pub mod mock;
pub mod model;
#[doc(hidden)]
pub mod offscreen;
pub mod presets;
pub mod rig;
pub mod show;
mod simple;
pub mod theme;
mod window;

#[cfg(test)]
mod tests;

use osc_settings::{Host, Store};

pub use app::{Panel, Tab};

/// Open the panel window and run until it is closed. Owns its own winit event loop.
pub fn run(store: Store, host: Box<dyn Host>) -> anyhow::Result<()> {
    run_with(Box::new(store), host)
}

/// [`run`] over any settings backend (e.g. [`mock::MockStore`]).
pub fn run_with(settings: Box<dyn backend::Settings>, host: Box<dyn Host>) -> anyhow::Result<()> {
    window::run(Panel::new(settings, host))
}
