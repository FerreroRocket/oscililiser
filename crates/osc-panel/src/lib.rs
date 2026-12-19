//! Phase 11: the control panel. A Windows 98 window frame with a black-and-green CRT inside.
//!
//! **Simple tab** (the everyday settings, one click away):
//! - photosensitivity / strobe filter
//! - display mode (fullscreen / edge / window)
//! - palette
//! - sync-out (enable, devices, delay)
//! - latency nudge
//! - overall intensity
//! - a few friendly "sensitivity" sliders mapped onto advanced keys
//!
//! **Advanced tab:** every key from [`osc_settings::schema`], grouped by section, with help text, search,
//! a per-key reset and a "changed" marker.
//!
//! Edits are validated by [`osc_settings::Store::set`], saved, and picked up live by the visualiser.
//! Restart-only keys offer a restart through [`osc_settings::Host`].

#![forbid(unsafe_code)]

use osc_settings::{Host, Store};

/// Open the panel window and run until it is closed. Owns its own winit event loop.
pub fn run(store: Store, host: Box<dyn Host>) -> anyhow::Result<()> {
    let _ = (store, host);
    todo!("Phase 11 panel agent")
}
