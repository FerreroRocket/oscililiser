//! **PROVISIONAL (Phase 5 only).** A scripted fake player that stands in for the Director
//! (`osc-director`, Phase 6), so the renderer can be built and judged without it.
//!
//! - [`FakePlayer::scene`] maps a `MusicState` to `SceneParams` with a few obvious rules. Base values
//!   come from `config/default.toml` (`render.*`, `palettes.*`), its own knobs from `config/fake_player.toml`.
//!   It **never** emits strobes or spawns: those belong to the Director and its FlashLimiter.
//! - [`synth_waveform`] invents a plausible raw waveform from features when replaying a features.csv
//!   with no audio: a sine at `sub_pitch_hz` (or a fallback) with harmonics and noise scaled by the bands.
//! - [`read_features_csv`] loads a features.csv written by `osc-lab analyze`.
//!
//! Delete this module (and `config/fake_player.toml`) when the Director lands.

use osc_core::scene::{
    BassBody, Beam, BeatClock, Echo, Harsh, Lasers, Lissajous, MoodWeights, Phosphor, Scope,
    Strobe, Zigzag,
};
use osc_core::{Band, Config, MusicState, SceneParams, WAVEFORM_LEN, Waveform};
use serde::Deserialize;

/// The embedded `config/fake_player.toml`.
pub const FAKE_PLAYER_TOML: &str = include_str!("../../../config/fake_player.toml");

/// Knobs of the fake player (`config/fake_player.toml`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FakePlayerConfig {
    /// Use `director.palette`.
    pub palette_from_director: bool,
    /// Scope brightness, 0..1.
    pub scope_intensity: f32,
    /// Scope vertical gain.
    pub scope_gain: f32,
    /// Extra scope width multiplier at full sub.
    pub scope_thickness_from_sub: f32,
    /// Trigger periods across the screen.
    pub scope_periods: f32,
    /// Scope intensity boost from loudness.
    pub scope_level_boost: f32,
    /// XY brightness, 0..1.
    pub lissajous_intensity: f32,
    /// XY size.
    pub lissajous_scale: f32,
    /// XY rotation, radians.
    pub lissajous_rotation: f32,
    /// Glass bulge at full sub.
    pub bulge_from_sub: f32,
    /// Scale pulse at full bass.
    pub scale_pulse_from_bass: f32,
    /// Chromatic-aberration kick at full kick onset, px at 1080p.
    pub chroma_from_kick: f32,
    /// Synth fundamental when `sub_pitch_hz` is 0. Hz.
    pub synth_fallback_hz: f32,
    /// Synth peak amplitude.
    pub synth_amplitude: f32,
}

impl FakePlayerConfig {
    /// Parse the embedded default.
    pub fn embedded() -> FakePlayerConfig {
        toml::from_str(FAKE_PLAYER_TOML).expect("config/fake_player.toml parses")
    }
}

/// The stand-in Director.
pub struct FakePlayer {
    config: Config,
    knobs: FakePlayerConfig,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

impl FakePlayer {
    /// Create from the main config and the player's knobs.
    pub fn new(config: Config, knobs: FakePlayerConfig) -> FakePlayer {
        FakePlayer { config, knobs }
    }

    /// Scene for one frame showing `state`, `dt` seconds after the previous frame.
    pub fn scene(&self, state: &MusicState, dt: f32) -> SceneParams {
        let r = &self.config.render;
        let k = &self.knobs;
        let palette = if k.palette_from_director {
            self.config.director.palette
        } else {
            osc_core::Palette::default()
        };
        let colors = *self.config.palettes.get(palette);
        let sub = state.band(Band::Sub).fast;
        let bass = state.band(Band::Bass).fast;
        let loud = state.loudness.fast;
        let beat_period = if state.tempo_bpm > 0.0 {
            60.0 / state.tempo_bpm
        } else {
            0.5
        };
        SceneParams {
            scape: Default::default(),
            time: state.time,
            dt,
            master: 1.0,
            moods: MoodWeights {
                flow_scope: 1.0,
                ..Default::default()
            },
            palette,
            colors,
            scene_colors: osc_core::SceneColors::from_palette(&colors),
            rig: osc_core::RigState::default(),
            beat: BeatClock {
                beat_phase: state.beat_phase,
                bar_phase: state.bar_phase,
                beat_period,
                next_beat_at: state.next_beat_at,
                lock: state.tempo_conf,
            },
            phosphor: Phosphor {
                tau_fast: r.phosphor_tau_fast,
                tau_slow: lerp(
                    r.phosphor_tau_slow_min,
                    r.phosphor_tau_slow_max,
                    state.flow.slow,
                ),
                slow_mix: r.phosphor_slow_mix,
            },
            beam: Beam {
                width_px: r.beam_width_px,
                k: r.beam_k,
                min_seg_len: r.beam_min_seg_len,
                jitter: 0.0,
            },
            scope: Scope {
                intensity: (k.scope_intensity * (1.0 + k.scope_level_boost * loud)).min(1.0),
                gain: k.scope_gain,
                thickness: 1.0 + k.scope_thickness_from_sub * sub,
                trigger_hz: if state.sub_pitch_conf > 0.0 {
                    state.sub_pitch_hz
                } else {
                    0.0
                },
                periods: k.scope_periods,
            },
            lissajous: Lissajous {
                intensity: k.lissajous_intensity,
                scale: k.lissajous_scale,
                rotation: k.lissajous_rotation,
            },
            zigzag: Zigzag::default(),
            lasers: Lasers::default(),
            strobe: Strobe::default(), // never: strobes only come from the Director's FlashLimiter
            bass_body: BassBody {
                scale_pulse: k.scale_pulse_from_bass * bass,
                shake: 0.0,
                bulge: k.bulge_from_sub * sub,
                chroma_kick: k.chroma_from_kick * state.onsets.kick,
            },
            harsh: Harsh::default(),
            echo: Echo::default(),
            post: r.post,
            sweeps: Default::default(),
            spotlights: Default::default(),
            spawns: Vec::new(),
        }
    }
}

/// Invent a raw waveform for `state` (features.csv replay has no audio). Deterministic in `state.time`.
///
/// Left = right = a sine at `sub_pitch_hz` (or `synth_fallback_hz`) with amplitude from the sub/loudness,
/// plus a 2nd harmonic from `bass`, a 5th harmonic from `mid`, and hash noise from `presence`.
/// The right channel is phase-shifted by up to 90° with `stereo_width`, which opens up the XY figure.
pub fn synth_waveform(state: &MusicState, knobs: &FakePlayerConfig, sample_rate: f32) -> Waveform {
    let f = if state.sub_pitch_hz > 0.0 {
        state.sub_pitch_hz
    } else {
        knobs.synth_fallback_hz
    };
    let level = state.band(Band::Sub).fast.max(state.loudness.fast);
    let amp = knobs.synth_amplitude * (0.25 + 0.75 * level);
    let h2 = 0.35 * state.band(Band::Bass).fast;
    let h5 = 0.15 * state.band(Band::Mid).fast;
    let noise = 0.08 * state.band(Band::Presence).fast;
    let shift = std::f64::consts::FRAC_PI_2 * f64::from(state.stereo_width.value.clamp(0.0, 1.0));
    let mut w = Waveform {
        sample_rate,
        time: state.time,
        ..Default::default()
    };
    let n0 = (state.time * f64::from(sample_rate)).round() as i64 - WAVEFORM_LEN as i64;
    for i in 0..WAVEFORM_LEN {
        let n = n0 + i as i64;
        let ph = std::f64::consts::TAU * f64::from(f) * n as f64 / f64::from(sample_rate);
        let hn = {
            let mut h = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            h ^= h >> 29;
            (h as f64 / u64::MAX as f64) * 2.0 - 1.0
        };
        let voice =
            |p: f64| p.sin() + f64::from(h2) * (2.0 * p).sin() + f64::from(h5) * (5.0 * p).sin();
        let common = f64::from(noise) * hn;
        w.left[i] = (f64::from(amp) * (voice(ph) + common)) as f32;
        w.right[i] = (f64::from(amp) * (voice(ph + shift) + common)) as f32;
    }
    w
}

/// A features.csv loaded into memory.
pub struct FeatureTrack {
    /// One state per hop, time-sorted.
    pub states: Vec<MusicState>,
}

impl FeatureTrack {
    /// The latest state at or before `time` (the first one if `time` is earlier).
    pub fn at(&self, time: f64) -> MusicState {
        let i = self.states.partition_point(|s| s.time <= time);
        self.states[i.saturating_sub(1)]
    }

    /// Time of the last state. Seconds.
    pub fn duration(&self) -> f64 {
        self.states.last().map_or(0.0, |s| s.time)
    }
}

/// Parse a features.csv written by `osc-lab analyze`. The header must match
/// `MusicState::column_names()` exactly (the frozen column order).
pub fn read_features_csv(text: &str) -> Result<FeatureTrack, String> {
    let mut lines = text.lines();
    let header = lines.next().ok_or("empty features.csv")?;
    let expected = MusicState::column_names().join(",");
    if header.trim() != expected {
        return Err("features.csv header doesn't match MusicState::column_names()".into());
    }
    let mut states = Vec::new();
    let mut row = Vec::new();
    for (n, line) in lines.enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        row.clear();
        for field in line.split(',') {
            row.push(
                field
                    .trim()
                    .parse::<f64>()
                    .map_err(|e| format!("line {}: {e}", n + 2))?,
            );
        }
        states.push(MusicState::from_row(&row).ok_or(format!("line {}: bad row", n + 2))?);
    }
    if states.is_empty() {
        return Err("features.csv has no rows".into());
    }
    Ok(FeatureTrack { states })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        toml::from_str(osc_core::config::DEFAULT_TOML).unwrap()
    }

    #[test]
    fn player_uses_config_bases_and_never_strobes() {
        let cfg = config();
        let p = FakePlayer::new(cfg.clone(), FakePlayerConfig::embedded());
        let mut s = MusicState {
            time: 3.0,
            ..Default::default()
        };
        s.flow.slow = 1.0;
        s.bands[Band::Sub as usize].fast = 1.0;
        let sc = p.scene(&s, 1.0 / 60.0);
        assert_eq!(sc.phosphor.tau_slow, cfg.render.phosphor_tau_slow_max);
        assert_eq!(sc.beam.width_px, cfg.render.beam_width_px);
        assert_eq!(sc.post, cfg.render.post);
        assert_eq!(sc.colors, cfg.palettes.phosphor_green);
        assert!(sc.scope.thickness > 1.0);
        assert!(sc.bass_body.bulge > 0.0);
        assert_eq!(sc.strobe.level, 0.0);
        assert!(sc.spawns.is_empty());
        // No sub pitch → free-running scope.
        assert_eq!(sc.scope.trigger_hz, 0.0);
    }

    #[test]
    fn synth_waveform_is_deterministic_and_follows_pitch() {
        let k = FakePlayerConfig::embedded();
        let s = MusicState {
            time: 2.0,
            sub_pitch_hz: 48.0,
            ..Default::default()
        };
        let a = synth_waveform(&s, &k, 48_000.0);
        let b = synth_waveform(&s, &k, 48_000.0);
        assert_eq!(a, b);
        // Zero crossings of a pure 48 Hz sine: 2 per 1000 samples.
        let rising = a
            .left
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        assert!((2..=3).contains(&rising), "{rising}");
        assert_eq!(a.left, a.right); // stereo_width 0 → mono
    }

    #[test]
    fn features_csv_round_trips() {
        let mut text = MusicState::column_names().join(",");
        text.push('\n');
        for i in 0..5 {
            let s = MusicState {
                time: f64::from(i) * 0.5,
                frame: i as u64,
                ..Default::default()
            };
            let mut row = Vec::new();
            s.write_row(&mut row);
            let strs: Vec<String> = row.iter().map(|x| x.to_string()).collect();
            text.push_str(&strs.join(","));
            text.push('\n');
        }
        let t = read_features_csv(&text).unwrap();
        assert_eq!(t.states.len(), 5);
        assert_eq!(t.at(1.2).frame, 2);
        assert_eq!(t.at(-1.0).frame, 0);
        assert_eq!(t.at(99.0).frame, 4);
        assert!(read_features_csv("nope\n1,2").is_err());
    }
}
