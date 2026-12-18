//! PURE analysis: sample blocks in, `MusicState` out.
//!
//! Deterministic, no IO, no clocks (CLAUDE.md rule 2). The [`Analyzer`] takes a sample rate and
//! stereo-interleaved `f32` blocks of any length; it buffers internally into hops of
//! `config.analysis.hop_size` frames, so the result never depends on how the input was chunked.
//!
//! [`fixtures`] generates the synthetic test signals of PLAN §2.5 together with their exact expected outputs.

mod envelope;
pub mod fixtures;

pub use envelope::EnvelopeFollower;

use osc_core::{Config, Event, EventKind, MusicState, WAVEFORM_LEN, Waveform};

/// Turns audio into a [`MusicState`] per hop plus discrete [`Event`]s.
///
/// **Phase 1 stub.** It computes only the time base, a rough loudness, stereo width and silence detection
/// (with `Silence`/`Resume` events). Every other `MusicState` field stays at its default until Phases 2–4.
pub struct Analyzer {
    sample_rate: u32,
    hop: usize,
    /// Pending stereo-interleaved samples of the current, incomplete hop. Capacity `2 * hop`.
    pending: Vec<f32>,
    state: MusicState,
    events: Vec<Event>,
    waveform: Box<Waveform>,
    loudness_env: EnvelopeFollower,
    width_env: EnvelopeFollower,
    silence_threshold_db: f32,
    silence_hold_s: f64,
    /// Stream time at which the input last went below the silence threshold, while it stays below.
    quiet_since: Option<f64>,
}

/// Floor for `loudness_lufs`. dB.
const LUFS_FLOOR: f32 = -70.0;

impl Analyzer {
    /// Create an analyser for `sample_rate` Hz input. `config` should already have passed
    /// [`Config::validate`]; this constructor does not re-check it.
    pub fn new(sample_rate: u32, config: &Config) -> Analyzer {
        assert!(sample_rate > 0, "sample rate must be positive");
        let a = &config.analysis;
        let hop = a.hop_size.max(1);
        let hop_dt = hop as f32 / sample_rate as f32;
        Analyzer {
            sample_rate,
            hop,
            pending: Vec::with_capacity(2 * hop),
            state: MusicState::default(),
            events: Vec::new(),
            waveform: Box::new(Waveform {
                sample_rate: sample_rate as f32,
                ..Waveform::default()
            }),
            loudness_env: EnvelopeFollower::new(&a.envelope, hop_dt),
            width_env: EnvelopeFollower::new(&a.envelope, hop_dt),
            silence_threshold_db: config.audio.silence_threshold_db,
            silence_hold_s: f64::from(config.audio.silence_hold_s),
            quiet_since: None,
        }
    }

    /// Input sample rate. Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Hop size. Frames per `MusicState`.
    pub fn hop_size(&self) -> usize {
        self.hop
    }

    /// The latest raw waveform (updated once per completed hop).
    pub fn waveform(&self) -> &Waveform {
        &self.waveform
    }

    /// Feed stereo-interleaved samples (`[l0, r0, l1, r1, …]`; an odd trailing sample is ignored).
    ///
    /// Returns the state after the **last completed hop** (unchanged if this block completed none)
    /// and every event detected while processing this block, in time order.
    pub fn process(&mut self, samples: &[f32]) -> (MusicState, Vec<Event>) {
        for frame in samples.chunks_exact(2) {
            self.pending.extend_from_slice(frame);
            if self.pending.len() == 2 * self.hop {
                self.run_hop();
                self.pending.clear();
            }
        }
        (self.state, std::mem::take(&mut self.events))
    }

    fn run_hop(&mut self) {
        let hop = self.hop;
        let start_time = self.state.frame as f64 * hop as f64 / f64::from(self.sample_rate);
        let frame = self.state.frame + 1;
        let time = frame as f64 * hop as f64 / f64::from(self.sample_rate);

        // Mid/side mean squares.
        let (mut mid, mut side) = (0.0f64, 0.0f64);
        for lr in self.pending.chunks_exact(2) {
            let (l, r) = (f64::from(lr[0]), f64::from(lr[1]));
            mid += (0.5 * (l + r)).powi(2);
            side += (0.5 * (l - r)).powi(2);
        }
        mid /= hop as f64;
        side /= hop as f64;
        let total = mid + side;

        // Stub loudness: unweighted mean-square level of the mid signal, mapped linearly from
        // −70..0 dB to 0..1. Phase 2 replaces this with K-weighting and adaptive normalisation.
        let lufs = if mid > 0.0 {
            ((10.0 * mid.log10()) as f32 - 0.691).clamp(LUFS_FLOOR, 0.0)
        } else {
            LUFS_FLOOR
        };
        let loud01 = (lufs - LUFS_FLOOR) / -LUFS_FLOOR;
        let width01 = if total > 1e-12 {
            (side / total) as f32
        } else {
            0.0
        };

        // Silence detection on the RMS of both channels.
        let level_db = if total > 0.0 {
            (10.0 * (2.0 * total).log10()) as f32
        } else {
            f32::NEG_INFINITY
        };
        let quiet = level_db < self.silence_threshold_db;
        let mut silent = self.state.silent;
        if quiet {
            let since = *self.quiet_since.get_or_insert(start_time);
            if !silent && time - since >= self.silence_hold_s {
                silent = true;
                self.events.push(Event {
                    kind: EventKind::Silence,
                    strength: 1.0,
                    time: since,
                });
            }
        } else {
            self.quiet_since = None;
            if silent {
                silent = false;
                self.events.push(Event {
                    kind: EventKind::Resume,
                    strength: 1.0,
                    time: start_time,
                });
            }
        }

        self.update_waveform(time);

        let s = &mut self.state;
        s.time = time;
        s.frame = frame;
        s.silent = silent;
        s.loudness_lufs = lufs;
        s.loudness = self.loudness_env.update(loud01);
        s.stereo_width = self.width_env.update(width01);
        s.section_time = time as f32;
    }

    fn update_waveform(&mut self, time: f64) {
        let w = &mut *self.waveform;
        let n = self.hop.min(WAVEFORM_LEN);
        w.left.copy_within(n.., 0);
        w.right.copy_within(n.., 0);
        let newest = &self.pending[2 * (self.hop - n)..];
        for (i, lr) in newest.chunks_exact(2).enumerate() {
            w.left[WAVEFORM_LEN - n + i] = lr[0];
            w.right[WAVEFORM_LEN - n + i] = lr[1];
        }
        w.time = time;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn config() -> Config {
        toml::from_str(osc_core::config::DEFAULT_TOML).unwrap()
    }

    fn run(samples: &[f32], block_frames: usize) -> (Vec<MusicState>, Vec<Event>) {
        let mut a = Analyzer::new(48_000, &config());
        let (mut states, mut events) = (Vec::new(), Vec::new());
        for block in samples.chunks(block_frames * 2) {
            let (s, e) = a.process(block);
            if states
                .last()
                .is_none_or(|l: &MusicState| l.frame != s.frame)
            {
                states.push(s);
            }
            events.extend(e);
        }
        (states, events)
    }

    #[test]
    fn time_base_counts_hops() {
        let mut a = Analyzer::new(48_000, &config());
        let (s, _) = a.process(&vec![0.0; 2 * 1000]);
        assert_eq!(s.frame, 3); // 1000 frames = 3 full hops of 256
        assert_eq!(s.time, 768.0 / 48_000.0);
        let (s2, _) = a.process(&[0.0; 2 * 24]); // 1024 frames total
        assert_eq!(s2.frame, 4);
    }

    #[test]
    fn output_does_not_depend_on_chunking() {
        let fx = fixtures::silence_drop(48_000);
        let (a_states, a_events) = run(&fx.samples, 256);
        let (b_states, b_events) = run(&fx.samples, 1000);
        // Same final state and same events, whatever the block size.
        assert_eq!(a_states.last(), b_states.last());
        assert_eq!(a_events, b_events);
        // Every hop's state must match too (compare where both reported the same frame).
        let by_frame: std::collections::HashMap<u64, MusicState> =
            a_states.iter().map(|s| (s.frame, *s)).collect();
        for s in &b_states {
            assert_eq!(by_frame[&s.frame], *s);
        }
    }

    #[test]
    fn silence_and_resume_fire_at_the_right_times() {
        let fx = fixtures::silence_drop(48_000);
        let (_, events) = run(&fx.samples, 512);
        let kinds: Vec<_> = events.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EventKind::Silence, EventKind::Resume]);
        let truth_silence = fx.truth.event_time(EventKind::Silence).unwrap();
        let truth_resume = fx.truth.event_time(EventKind::Resume).unwrap();
        let hop_s = 256.0 / 48_000.0;
        assert!(
            (events[0].time - truth_silence).abs() <= hop_s,
            "silence at {} vs truth {truth_silence}",
            events[0].time
        );
        assert!(
            (events[1].time - truth_resume).abs() <= hop_s,
            "resume at {} vs truth {truth_resume}",
            events[1].time
        );
    }

    #[test]
    fn waveform_holds_latest_samples() {
        let mut a = Analyzer::new(48_000, &config());
        let samples: Vec<f32> = (0..2 * 4096).map(|i| (i / 2) as f32).collect();
        a.process(&samples);
        let w = a.waveform();
        assert_eq!(w.left[WAVEFORM_LEN - 1], 4095.0);
        assert_eq!(w.right[0], (4096 - WAVEFORM_LEN) as f32);
    }

    #[test]
    fn mono_has_zero_width_and_anti_phase_has_full_width() {
        let mut a = Analyzer::new(48_000, &config());
        let mono: Vec<f32> = (0..2 * 2560)
            .map(|i| ((i / 2) as f32 * 0.05).sin())
            .collect();
        let (s, _) = a.process(&mono);
        assert_eq!(s.stereo_width.value, 0.0);
        let anti: Vec<f32> = mono.chunks(2).flat_map(|lr| [lr[0], -lr[1]]).collect();
        let (s, _) = a.process(&anti);
        assert!((s.stereo_width.value - 1.0).abs() < 1e-6);
    }
}
