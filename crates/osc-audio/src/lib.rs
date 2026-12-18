//! Audio capture (WASAPI loopback via cpal) and WAV file source. Feeds the `rtrb` ring buffer.
//!
//! Phase 0 skeleton. The working loopback prototype is `crates/osc-app/examples/loopback.rs`.
//! Hard rule: the audio callback never allocates, locks, logs or blocks.
