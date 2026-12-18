//! Raw-waveform snapshot for the scope trace and Lissajous/XY elements (PLAN §3.2). FROZEN.
//!
//! `MusicState` stays small and `Copy`; the latest raw samples travel separately in this
//! fixed-size buffer (it fits in a triple buffer without allocating).

/// Samples per channel in a [`Waveform`]. 2048 frames ≈ 43 ms at 48 kHz: at least one full period of a 25 Hz sub.
pub const WAVEFORM_LEN: usize = 2048;

/// The most recent `WAVEFORM_LEN` input frames, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Waveform {
    /// Input sample rate. Hz.
    pub sample_rate: f32,
    /// Stream time of the frame just *after* the last sample (= `MusicState::time` of the matching hop). Seconds.
    pub time: f64,
    /// Left channel, oldest first. Raw amplitude, nominally −1..1 (not normalised).
    pub left: [f32; WAVEFORM_LEN],
    /// Right channel, oldest first. Raw amplitude, nominally −1..1 (not normalised).
    pub right: [f32; WAVEFORM_LEN],
}

impl Default for Waveform {
    fn default() -> Self {
        Waveform {
            sample_rate: 48_000.0,
            time: 0.0,
            left: [0.0; WAVEFORM_LEN],
            right: [0.0; WAVEFORM_LEN],
        }
    }
}
