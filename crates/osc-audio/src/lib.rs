//! Audio capture (WASAPI loopback via cpal) and WAV file source. Feeds the `rtrb` ring buffer.
//!
//! The live capture streams are opened in osc-app. This crate holds the portable, unit-tested audio
//! plumbing they use:
//! - [`sync_out`] (Phase 10B): the delay line that plays the captured audio on to the speakers `D` ms
//!   late, with clock-drift correction, rate/channel conversion and click-free under/overrun handling.
//!
//! Hard rule: the audio callback never allocates, locks, logs or blocks.

pub mod devices;
pub mod sync_out;
