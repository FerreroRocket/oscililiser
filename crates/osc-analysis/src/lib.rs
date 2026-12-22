//! PURE analysis: sample blocks in, `MusicState` out.
//!
//! Deterministic, no IO, no clocks (CLAUDE.md rule 2). The [`Analyzer`] takes a sample rate and
//! stereo-interleaved `f32` blocks of any length; it buffers internally into hops of
//! `config.analysis.hop_size` frames, so the result never depends on how the input was chunked.
//!
//! Phase 2 front end (PLAN §2.2–2.3): a 2048-point Hann FFT of the mid signal every hop
//! ([`spectrum`]), the seven bands, centroid/rolloff/flatness, BS.1770 loudness ([`loudness`]),
//! stereo width, sub pitch from an 8192-point FFT every few hops ([`pitch`]), the four onset streams
//! ([`onset`]), and adaptive running-percentile normalisation ([`norm`]) with fast/slow/delta envelopes.
//!
//! [`fixtures`] generates the synthetic test signals of PLAN §2.5 together with their exact expected outputs.

mod character;
mod drops;
mod envelope;
pub mod fixtures;
mod impact;
mod loudness;
mod motif;
mod norm;
mod onset;
mod pattern;
mod pitch;
mod rhythm;
mod ring;
mod shape;
mod spectrum;
mod sweep;
mod voices;

pub use envelope::EnvelopeFollower;
pub use shape::ShapeLog;
pub use spectrum::SpectralFrame;

use norm::{Normaliser, Scale};
use osc_core::{Config, Envelope, Event, EventKind, MusicState, NUM_BANDS, WAVEFORM_LEN, Waveform};
use ring::Ring;

/// Raw (unnormalised) front-end features of the latest hop, in physical units.
/// Useful for tests and the lab; the normalised versions are in [`MusicState`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RawFeatures {
    /// Band levels, centroid, rolloff, flatness of the main spectrum.
    pub spectral: SpectralFrame,
    /// K-weighted short-term loudness. LUFS.
    pub loudness_lufs: f32,
    /// Side energy / (mid + side energy) over the main FFT window. 0..1 (0 = mono, 0.5 = uncorrelated).
    pub width: f32,
    /// Sub pitch of the window centre. Hz; 0 when unpitched.
    pub sub_pitch_hz: f32,
    /// Confidence of `sub_pitch_hz`. 0..1.
    pub sub_pitch_conf: f32,
    /// Onset detection function per stream (kick, snare, hat, broadband). Mean log-magnitude rise.
    pub onset_odf: [f32; 4],
    /// Onset envelope fed to the tempo estimator (weighted, peak-normalised ODFs). ≥ 0.
    pub onset_envelope: f32,
    /// Adaptive threshold per stream, same units as `onset_odf` (∞ during the first hops).
    pub onset_threshold: [f32; 4],
    /// Share of the frame's new power in each stream's bands (kick, snare, hat, other). 0..1.
    pub onset_share: [f32; 4],
    /// Gain applied before the onset log compression (gain normalisation). dB.
    pub onset_gain_db: f32,
}

/// One normalised continuous feature: normaliser + envelope follower.
struct Feature {
    norm: Normaliser,
    env: EnvelopeFollower,
}

impl Feature {
    fn update(&mut self, raw: f32, learn: bool) -> Envelope {
        let v = self.norm.process(raw, learn);
        self.env.update(v)
    }
}

/// Turns audio into a [`MusicState`] per hop plus discrete [`Event`]s.
///
/// Computes the Phase 2 front end (energy, tone, sub pitch, onsets) plus silence detection.
/// Rhythm (tempo, phase) and character fields stay at their defaults until Phases 3–4.
pub struct Analyzer {
    sample_rate: u32,
    hop: usize,
    hop_s: f64,
    /// Pending stereo-interleaved samples of the current, incomplete hop. Capacity `2 * hop`.
    pending: Vec<f32>,
    state: MusicState,
    raw: RawFeatures,
    events: Vec<Event>,
    onsets: Vec<onset::Onset>,
    waveform: Box<Waveform>,

    mid: Ring,
    loudness: loudness::Loudness,
    spectrum: spectrum::Spectrum,
    pitch: pitch::SubPitch,
    pitch_every: usize,
    onset: onset::OnsetDetector,
    /// How far each stream's flux peak lags the musical onset (kick, snare, hat, other). Seconds.
    onset_delay_s: [f64; 4],
    rhythm: rhythm::RhythmTracker,
    character: character::CharacterTracker,
    pattern: pattern::PatternMemory,
    motif: motif::MotifTracker,
    sweep: sweep::SweepTracker,
    shape: shape::ShapeTracker,
    /// Phase 15: voices for the Oscilliscape (off unless enabled).
    voices: voices::Voices,
    /// Scratch for this hop's PatternHit/Motif events (appended after the structural ones).
    phase8_events: Vec<Event>,
    /// Envelopes for jitter, flow, harshness, repetition, novelty, tension.
    character_env: [EnvelopeFollower; 6],
    onset_reference_lufs: f32,
    /// `normalisation.span_db`: bands this far below the loudest band read as empty. dB.
    span_db: f32,
    onset_max_gain_db: f32,
    /// Per-hop mid and side energy over the main FFT window, for stereo width.
    ms_energy: Vec<(f64, f64)>,

    bands: [Feature; NUM_BANDS],
    loud: Feature,
    centroid: Feature,
    rolloff: Feature,
    flatness: Feature,
    width: Feature,

    silence_threshold_db: f32,
    silence_hold_s: f64,
    /// Phase 10E: impacts (`SubReturn`) on relative low-end contrast.
    impact: impact::ImpactDetector,
    /// Phase 15A: drops and hits from the raw low end.
    drops: drops::DropDetector,
    /// Phase 10E: a `Resume` after at least this much silence restarts the adaptive state. Seconds.
    song_change_silence_s: f64,
    /// When the current silence began (stream time), while silent.
    silent_from: Option<f64>,
    /// Until this stream time the onset gain stays where it was before a song change. Seconds.
    gain_hold_until: f64,
    character_cfg: osc_core::config::CharacterConfig,
    sections_cfg: osc_core::config::SectionConfig,
    /// Stream time at which the input last went below the silence threshold, while it stays below.
    quiet_since: Option<f64>,
}

impl Analyzer {
    /// Create an analyser for `sample_rate` Hz input. `config` should already have passed
    /// [`Config::validate`]; this constructor does not re-check it.
    pub fn new(sample_rate: u32, config: &Config) -> Analyzer {
        assert!(sample_rate > 0, "sample rate must be positive");
        let a = &config.analysis;
        let n = &a.normalisation;
        // Sizes in config are for 48 kHz. Scale them by the power of two nearest sr/48 kHz, so the
        // window and frame rate stay roughly constant in time (at 96 kHz a 2048 window would be
        // one sub-bass period long and the bass level would ripple with the waveform's phase).
        let scale = size_scale(sample_rate);
        let sized = |n: usize| ((n as f64 * scale).round() as usize).max(1);
        let (fft_size, bass_fft_size) = (sized(a.fft_size), sized(a.bass_fft_size));
        let hop = sized(a.hop_size);
        let hop_s = hop as f64 / f64::from(sample_rate);
        let hops_per_s = (1.0 / hop_s) as f32;
        let window_hops = (n.window_s * hops_per_s).round() as usize;
        let feature = |min_range: f32, scale: Scale| Feature {
            norm: Normaliser::new(
                window_hops,
                n.low_percentile,
                n.high_percentile,
                min_range,
                scale,
                n.update_every_hops,
            ),
            env: EnvelopeFollower::new(&a.envelope, hop_s as f32),
        };
        let level = || {
            feature(
                n.min_range_db,
                Scale::Top {
                    floor: n.floor_db,
                    span: n.span_db,
                },
            )
        };
        // Frequencies are normalised in octaves (log2 Hz); 0 Hz (silence) falls below the floor.
        let freq = || {
            feature(
                n.min_range_octaves,
                Scale::Top {
                    floor: 0.0,
                    span: f32::INFINITY,
                },
            )
        };
        let ratio = || feature(n.min_range_ratio, Scale::Zero);

        let mut planner = realfft::RealFftPlanner::new();
        let spectrum = spectrum::Spectrum::new(
            &mut planner,
            fft_size,
            sample_rate,
            &a.band_edges_hz,
            a.onset.compression,
        );
        let pitch = pitch::SubPitch::new(
            &mut planner,
            bass_fft_size,
            sample_rate,
            &a.sub_pitch,
            n.floor_db,
        );
        let fft_hops = (fft_size / hop).max(1);
        Analyzer {
            sample_rate,
            hop,
            hop_s,
            pending: Vec::with_capacity(2 * hop),
            state: MusicState::default(),
            raw: RawFeatures::default(),
            events: Vec::new(),
            onsets: Vec::new(),
            waveform: Box::new(Waveform {
                sample_rate: sample_rate as f32,
                ..Waveform::default()
            }),
            mid: Ring::new(
                fft_size
                    .max(bass_fft_size)
                    .max(sized(a.sweeps.bass_fft_size)),
            ),
            loudness: loudness::Loudness::new(sample_rate, hop, a.loudness_window_s),
            onset: onset::OnsetDetector::new(&spectrum, hop_s, &a.onset, n),
            onset_reference_lufs: a.onset.reference_lufs,
            span_db: n.span_db,
            onset_max_gain_db: a.onset.max_gain_db,
            rhythm: rhythm::RhythmTracker::new(&a.tempo, &a.pll, hop_s),
            character: character::CharacterTracker::new(&a.character, &a.sections),
            character_env: std::array::from_fn(|_| {
                EnvelopeFollower::new(&a.envelope, hop_s as f32)
            }),
            onset_delay_s: ONSET_DELAY_FRACTION
                .map(|f| f * fft_size as f64 / f64::from(sample_rate)),
            pattern: pattern::PatternMemory::new(
                &a.patterns,
                hop_s,
                ONSET_DELAY_FRACTION.map(|f| f * fft_size as f64 / f64::from(sample_rate)),
            ),
            motif: motif::MotifTracker::new(
                &a.patterns.motif,
                spectrum.bin_hz(),
                spectrum.power.len(),
            ),
            sweep: sweep::SweepTracker::new(
                &a.sweeps,
                hop_s,
                fft_size,
                sized(a.sweeps.bass_fft_size),
                sample_rate,
                spectrum.power.len(),
            ),
            shape: shape::ShapeTracker::new(
                &a.shapes,
                hop_s,
                fft_size,
                sample_rate,
                spectrum.power.len(),
            ),
            phase8_events: Vec::with_capacity(32),
            voices: voices::Voices::new(sample_rate, &a.voices, n),
            spectrum,
            pitch,
            pitch_every: a.bass_fft_every.max(1),
            ms_energy: vec![(0.0, 0.0); fft_hops],
            bands: std::array::from_fn(|_| level()),
            loud: feature(
                n.min_range_db,
                Scale::Top {
                    floor: loudness::LUFS_FLOOR + 0.5,
                    span: n.span_db,
                },
            ),
            centroid: freq(),
            rolloff: freq(),
            flatness: ratio(),
            width: ratio(),
            silence_threshold_db: config.audio.silence_threshold_db,
            silence_hold_s: f64::from(config.audio.silence_hold_s),
            quiet_since: None,
            impact: impact::ImpactDetector::new(
                &a.impact,
                hop_s,
                fft_size as f64 / f64::from(sample_rate),
            ),
            drops: drops::DropDetector::new(
                &a.impact.drops,
                hop_s,
                fft_size as f64 / f64::from(sample_rate),
            ),
            song_change_silence_s: f64::from(a.impact.song_change_silence_s.max(0.0)),
            silent_from: None,
            gain_hold_until: f64::NEG_INFINITY,
            character_cfg: a.character.clone(),
            sections_cfg: a.sections.clone(),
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

    /// Phase 15: split the music into voices from now on (costs CPU; only the Oscilliscape needs it).
    pub fn set_voices_enabled(&mut self, on: bool) {
        self.voices.set_enabled(on);
    }

    /// Phase 15: the latest voices (all zero, `valid = false`, unless enabled).
    pub fn voices(&self) -> &osc_core::VoiceFrame {
        self.voices.frame()
    }

    /// Phase 15: each voice's share of the latest voice frame's power (lab diagnostics).
    pub fn voice_energy(&self) -> [f32; osc_core::NUM_VOICES] {
        self.voices.energy()
    }

    /// Raw front-end features of the latest hop.
    pub fn raw(&self) -> &RawFeatures {
        &self.raw
    }

    /// Record a [`ShapeLog`] for every sound segment the shape recogniser finishes (Phase 10 diagnostics
    /// for the lab; allocates as it grows, so not for the live path).
    pub fn enable_shape_log(&mut self) {
        self.shape.enable_log();
    }

    /// The shape recogniser's per-segment diagnostics (empty unless enabled).
    pub fn shape_log(&self) -> &[ShapeLog] {
        self.shape.log()
    }

    /// How far the sub-pitch estimate lags `MusicState::time`. Seconds.
    pub fn sub_pitch_latency_s(&self) -> f64 {
        self.pitch.latency_s()
    }

    /// Feed stereo-interleaved samples (`[l0, r0, l1, r1, …]`; an odd trailing sample is ignored).
    ///
    /// Returns the state after the **last completed hop** (unchanged if this block completed none)
    /// and every event detected while processing this block, in time order.
    pub fn process(&mut self, samples: &[f32]) -> (MusicState, Vec<Event>) {
        for frame in samples.chunks_exact(2) {
            let (l, r) = (frame[0], frame[1]);
            self.pending.extend_from_slice(frame);
            self.mid.push(0.5 * (l + r));
            self.loudness.push(l, r);
            if self.pending.len() == 2 * self.hop {
                self.run_hop();
                self.voices.update(&self.pending, &self.state);
                self.pending.clear();
            }
        }
        (self.state, std::mem::take(&mut self.events))
    }

    fn run_hop(&mut self) {
        let hop = self.hop;
        let frame = self.state.frame + 1;
        let start_time = self.state.frame as f64 * self.hop_s;
        let time = frame as f64 * self.hop_s;

        // ---- hop energies: silence detection and stereo width
        let (mut mid, mut side) = (0.0f64, 0.0f64);
        for lr in self.pending.chunks_exact(2) {
            let (l, r) = (f64::from(lr[0]), f64::from(lr[1]));
            mid += (0.5 * (l + r)).powi(2);
            side += (0.5 * (l - r)).powi(2);
        }
        let total = (mid + side) / hop as f64;
        let slot = frame as usize % self.ms_energy.len();
        self.ms_energy[slot] = (mid, side);
        let (silent, new_song) = self.detect_silence(total, start_time, time);
        let learn = !silent;
        if let Some(from) = new_song {
            self.new_song(start_time, from);
        }

        // ---- main spectrum
        let size = self.spectrum.size();
        self.mid.latest(&mut self.spectrum.input_mut()[..size]);
        let gain_db = if time < self.gain_hold_until {
            // Just after a song change the loudness normaliser is re-learning: keep the onset front
            // end's gain steady meanwhile (a jump would cost the first kicks of a silence-then-drop).
            self.raw.onset_gain_db
        } else if self.loud.norm.learned() {
            (self.onset_reference_lufs - self.loud.norm.hi())
                .clamp(-self.onset_max_gain_db, self.onset_max_gain_db)
        } else {
            0.0
        };
        self.spectrum.set_gain(10f32.powf(gain_db / 20.0));
        let spec = self.spectrum.analyse();
        let lufs = self.loudness.end_hop();
        let (wm, ws) = self
            .ms_energy
            .iter()
            .fold((0.0, 0.0), |(a, b), &(m, s)| (a + m, b + s));
        let width = if wm + ws > 1e-12 {
            (ws / (wm + ws)) as f32
        } else {
            0.0
        };

        // ---- sub pitch, every few hops
        if frame as usize % self.pitch_every == 0 {
            let n = self.pitch.size();
            self.mid.latest(&mut self.pitch.input_mut()[..n]);
            let p = self.pitch.analyse();
            self.raw.sub_pitch_hz = p.hz;
            self.raw.sub_pitch_conf = p.conf;
        }

        // ---- onsets
        let strengths =
            self.onset
                .process(&self.spectrum, time, self.hop_s, learn, &mut self.onsets);
        let first_new = self.events.len();
        for o in self.onsets.drain(..) {
            self.events.push(Event {
                kind: o.kind,
                strength: o.strength,
                time: (o.frame_time - self.onset_delay_s[onset::stream_index(o.kind)]).max(0.0),
            });
        }

        // ---- rhythm
        let env = self.onset.envelope(&self.rhythm.weights);
        let r = self.rhythm.update(time, env, &self.events[first_new..]);

        // ---- pattern memory and recurring sounds (Phase 8)
        self.phase8_events.clear();
        self.pattern.update(
            &pattern::PatternInput {
                time,
                silent,
                tempo_bpm: r.tempo_bpm,
                tempo_conf: r.tempo_conf,
                bar_phase: r.bar_phase,
                odf: self.onset.last_odf,
                thr: self.onset.last_thr,
                events: &self.events[first_new..],
                section: self.state.section,
            },
            &mut self.phase8_events,
        );
        let bar_s = (r.tempo_bpm > 0.0).then(|| 240.0 / f64::from(r.tempo_bpm));
        self.impact
            .update(time, &spec.band_db, silent, bar_s, &mut self.phase8_events);
        let slam = self
            .drops
            .update(time, &spec.band_db, spec.centroid_hz, silent, bar_s);
        if !silent {
            self.motif.update(
                time,
                &self.spectrum.power,
                &self.events[first_new..],
                bar_s,
                &mut self.phase8_events,
            );
        }
        if self.sweep.wants_bass() {
            self.mid.latest(self.sweep.bass_input_mut());
        }
        self.sweep
            .update(time, &self.spectrum.power, silent, &mut self.phase8_events);
        self.shape.update(
            time,
            &self.spectrum.power,
            &self.events[first_new..],
            silent,
            &mut self.phase8_events,
        );

        self.raw.onset_odf = self.onset.last_odf;
        self.raw.onset_envelope = env;
        self.raw.onset_threshold = self.onset.last_thr;
        self.raw.onset_share = self.onset.last_share;
        self.raw.spectral = spec;
        self.raw.loudness_lufs = lufs;
        self.raw.onset_gain_db = gain_db;
        self.raw.width = width;
        let octaves = |hz: f32| {
            if hz > 0.0 {
                hz.log2()
            } else {
                f32::NEG_INFINITY
            }
        };

        let s = &mut self.state;
        // A band more than `span_db` below the loudest band's usual level is empty (window leakage,
        // noise floor), however loud the music is mastered.
        let top = self
            .bands
            .iter()
            .filter(|f| f.norm.learned())
            .map(|f| f.norm.hi())
            .fold(f32::NEG_INFINITY, f32::max);
        for (i, f) in self.bands.iter_mut().enumerate() {
            f.norm.set_floor_extra(top - self.span_db);
            s.bands[i] = f.update(spec.band_db[i], learn);
        }
        s.loudness = self.loud.update(lufs, learn);
        s.loudness_lufs = lufs;
        s.centroid = self.centroid.update(octaves(spec.centroid_hz), learn);
        s.rolloff = self.rolloff.update(octaves(spec.rolloff_hz), learn);
        s.flatness = self.flatness.update(spec.flatness, learn);
        s.stereo_width = self.width.update(width, learn);
        s.sub_pitch_hz = self.raw.sub_pitch_hz;
        s.sub_pitch_conf = self.raw.sub_pitch_conf;
        s.onsets = strengths;
        s.tempo_bpm = r.tempo_bpm;
        s.tempo_conf = r.tempo_conf;
        s.half_time = r.half_time;
        s.beat_phase = r.beat_phase;
        s.bar_phase = r.bar_phase;
        s.downbeat_conf = r.downbeat_conf;
        s.next_beat_at = r.next_beat_at;
        s.time = time;
        s.frame = frame;
        s.silent = silent;

        // ---- character and sections (Phase 4)
        let mut structural = Vec::new();
        if self.drops.enabled() {
            self.character.set_low_out(self.drops.low_out());
        }
        if let Some(x) = slam {
            self.character
                .slam(x.time, x.drop, x.strength, &mut structural);
        }
        let c = self.character.update(
            &character::HopInput {
                time,
                silent,
                bands: &s.bands,
                loudness: s.loudness,
                centroid: s.centroid,
                spec: &spec,
                onsets: strengths,
                events: &self.events[first_new..],
                tempo_bpm: r.tempo_bpm,
                tempo_conf: r.tempo_conf,
                beat_phase: r.beat_phase,
                bar_phase: r.bar_phase,
                lufs,
                sub_pitch_conf: self.raw.sub_pitch_conf,
            },
            self.hop_s,
            &mut structural,
        );
        let [ej, ef, eh, er, en, et] = &mut self.character_env;
        s.jitter = ej.update(c.jitter);
        s.flow = ef.update(c.flow);
        s.harshness = eh.update(c.harshness);
        s.repetition = er.update(c.repetition);
        s.novelty = en.update(c.novelty);
        s.tension = et.update(c.tension);
        s.section = c.section;
        s.section_time = c.section_time;
        self.events.extend(structural);
        self.events.extend_from_slice(&self.phase8_events);

        self.update_waveform(time);
    }

    /// Phase 10E: the music resumed after a long silence; treat it as a new song. The adaptive
    /// normalisers forget the previous song (they re-learn as from a cold start, rather than stretching
    /// the new song to the old one's range), and the section state, sub presence and impact history
    /// restart. Tempo, onset thresholds and pattern memory already adapt within a few bars.
    fn new_song(&mut self, t: f64, silence_from: f64) {
        for f in self.bands.iter_mut().chain([
            &mut self.loud,
            &mut self.centroid,
            &mut self.rolloff,
            &mut self.flatness,
            &mut self.width,
        ]) {
            f.norm.reset();
        }
        self.character
            .restart(&self.character_cfg, &self.sections_cfg, t, silence_from);
        self.impact.reset();
        self.voices.new_song();
        self.drops.reset();
        self.gain_hold_until = t + GAIN_HOLD_S;
    }

    /// Silence detection on the RMS of both channels; pushes `Silence`/`Resume` events. Returns
    /// (silent, `Some(silence start)` when this hop resumes after at least `song_change_silence_s` of
    /// silence: a new song).
    fn detect_silence(
        &mut self,
        mean_square: f64,
        start_time: f64,
        time: f64,
    ) -> (bool, Option<f64>) {
        let level_db = if mean_square > 0.0 {
            (10.0 * (2.0 * mean_square).log10()) as f32
        } else {
            f32::NEG_INFINITY
        };
        let mut silent = self.state.silent;
        let mut new_song = None;
        if level_db < self.silence_threshold_db {
            let since = *self.quiet_since.get_or_insert(start_time);
            if !silent && time - since >= self.silence_hold_s {
                silent = true;
                self.silent_from = Some(since);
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
                let from = self.silent_from.take().unwrap_or(start_time);
                if self.song_change_silence_s > 0.0
                    && start_time - from >= self.song_change_silence_s
                {
                    new_song = Some(from);
                }
                self.events.push(Event {
                    kind: EventKind::Resume,
                    strength: 1.0,
                    time: start_time,
                });
            }
        }
        (silent, new_song)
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

/// Factor applied to the configured FFT and hop sizes (which are for 48 kHz): the power of two
/// nearest `sample_rate / 48 000` in log terms, so 44.1/48 kHz → 1, 88.2/96 kHz → 2, 192 kHz → 4.
fn size_scale(sample_rate: u32) -> f64 {
    2f64.powi((f64::from(sample_rate) / 48_000.0).log2().round() as i32)
}

/// Each stream's flux peaks when the attack has travelled this fraction of the FFT window into it
/// (kick, snare, hat, other). Measured as the mean detection offset on the synthetic fixtures (2048-point
/// window at 48 kHz: 10.8, 15.7, 17.9 and 11.7 ms) and checked by `tests/fixtures.rs`. Event times
/// subtract it, so they mark the musical onset. This is a calibration of the detector, not a feel knob.
/// After a song change the onset gain is held this long while the loudness normaliser re-learns. Seconds.
const GAIN_HOLD_S: f64 = 4.0;

const ONSET_DELAY_FRACTION: [f64; 4] = [0.143, 0.368, 0.419, 0.274];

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

    /// States after `skip` seconds of `prefix` (time-shifted to start at 0) and all events after it.
    fn run_after(cfg: &Config, prefix: &[f32], track: &[f32]) -> (Vec<MusicState>, Vec<Event>) {
        let mut a = Analyzer::new(48_000, cfg);
        let off = prefix.len() as f64 / 2.0 / 48_000.0;
        a.process(prefix);
        let (mut states, mut events) = (Vec::new(), Vec::new());
        for block in track.chunks(512) {
            let (mut s, e) = a.process(block);
            s.time -= off;
            if states
                .last()
                .is_none_or(|l: &MusicState| l.frame != s.frame)
            {
                states.push(s);
            }
            events.extend(e.into_iter().map(|e| Event {
                time: e.time - off,
                ..e
            }));
        }
        (states, events)
    }

    /// Phase 10E: a quiet track played after a loud one and a 3 s gap reads (roughly) as it does fresh.
    #[test]
    fn playlist_matches_fresh_after_a_song_change() {
        let loud = fixtures::jungle_170(48_000).samples;
        let quiet: Vec<f32> = fixtures::halftime_174(48_000)
            .samples
            .iter()
            .map(|x| 0.12 * x)
            .collect();
        let mut prefix = loud.clone();
        prefix.extend(std::iter::repeat_n(0.0, 2 * 3 * 48_000));
        let diff = |cfg: &Config| {
            let (fresh, _) = run_after(cfg, &[], &quiet);
            let (after, _) = run_after(cfg, &prefix, &quiet);
            let (mut d, mut n, mut sect) = (0.0f32, 0usize, 0usize);
            for (x, y) in fresh.iter().zip(&after).filter(|(x, _)| x.time > 3.0) {
                d += (x.loudness.value - y.loudness.value).abs()
                    + (x.bands[0].value - y.bands[0].value).abs()
                    + (x.bands[1].value - y.bands[1].value).abs();
                sect += usize::from(x.section != y.section);
                n += 1;
            }
            (d / (3 * n) as f32, sect as f32 / n as f32)
        };
        let (d, sect) = diff(&config());
        // Roughly: a section switch may land a little apart (the tempo was learned on the old song).
        assert!(
            d < 0.05 && sect < 0.1,
            "mean |Δ| {d}, sections differ {sect}"
        );
        // Without the song-change handling the quiet track is read against the loud one's range.
        let mut off = config();
        off.analysis.impact.song_change_silence_s = 0.0;
        let (d_off, _) = diff(&off);
        assert!(d_off > 2.0 * d, "with {d} vs without {d_off}");
    }

    /// The playlist run is deterministic, events included.
    #[test]
    fn playlist_run_is_deterministic() {
        let mut prefix = fixtures::jungle_170(48_000).samples;
        prefix.extend(std::iter::repeat_n(0.0, 2 * 2 * 48_000));
        let track = fixtures::silence_drop(48_000).samples;
        let a = run_after(&config(), &prefix, &track);
        let b = run_after(&config(), &prefix, &track);
        assert_eq!(a, b);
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
    fn silence_drop_has_a_drop() {
        let fx = fixtures::silence_drop(48_000);
        let (states, events) = run(&fx.samples, 512);
        let drop_truth = fx.truth.event_time(EventKind::DropStart).unwrap();
        for kind in [EventKind::DropStart, EventKind::SubReturn] {
            let e = events.iter().find(|e| e.kind == kind).expect("event fired");
            assert!(
                (e.time - drop_truth).abs() < 0.15,
                "{kind:?} at {} vs truth {drop_truth}",
                e.time
            );
        }
        // sections: groove before the silence, breakdown in it, drop after
        let at = |t: f64| states.iter().find(|s| s.time >= t).unwrap().section;
        for ts in &fx.truth.sections {
            let mid = 0.5 * (ts.start + ts.end);
            if ts.end - ts.start > 2.0 && mid > 4.0 {
                assert_eq!(at(mid), ts.section, "section at {mid:.1} s");
            }
        }
    }

    #[test]
    fn silence_and_resume_fire_at_the_right_times() {
        let fx = fixtures::silence_drop(48_000);
        let (_, mut events) = run(&fx.samples, 512);
        // Drum onsets are tested in tests/fixtures.rs and sections/drops in `silence_drop_has_a_drop`;
        // here only silence and resume.
        events.retain(|e| matches!(e.kind, EventKind::Silence | EventKind::Resume));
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

    #[test]
    fn recurring_zap_becomes_one_motif_and_drums_do_not() {
        let fx = fixtures::drums_with_zap(48_000);
        let zaps: Vec<f64> = fx.truth.onsets.iter().map(|o| o.time).collect();
        let (_, events) = run(&fx.samples, 512);
        let motifs: Vec<(f64, u8)> = events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Motif { id } => Some((e.time, id)),
                _ => None,
            })
            .collect();
        let on_zap = |t: f64| zaps.iter().any(|z| (z - t).abs() < 0.03);
        let zap_ids: Vec<u8> = motifs
            .iter()
            .filter(|(t, _)| on_zap(*t))
            .map(|m| m.1)
            .collect();
        // From the 3rd zap on (minus slack for the cluster to settle) every zap is the same motif.
        assert!(
            zap_ids.len() + 4 >= zaps.len(),
            "{} of {} zaps recognised: {motifs:?}",
            zap_ids.len(),
            zaps.len()
        );
        assert!(zap_ids.iter().all(|&id| id == zap_ids[0]), "{zap_ids:?}");
        // The drum loop never becomes a motif.
        let off: Vec<_> = motifs.iter().filter(|(t, _)| !on_zap(*t)).collect();
        assert!(off.len() <= 2, "motifs on drums: {off:?}");
        // Motif times are the hit, so the report time can't precede them; each is within the zap's slot.
        for (t, _) in &motifs {
            assert!(*t >= 0.0);
        }
    }
}
