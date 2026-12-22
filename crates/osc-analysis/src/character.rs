//! Phase 4 character (PLAN §2.3 Character): jitter, flow, harshness, repetition, novelty, tension,
//! the section state machine and the structural events (`DropStart`, `SubReturn`, `BreakdownStart`,
//! `BuildUpStart`, `SectionChange`).
//!
//! Pure and deterministic like the rest of the analyser: one [`CharacterTracker::update`] per hop with
//! that hop's features. Scores are built to be roughly comparable **across** tracks (absolute spectral
//! measures, onset statistics on the beat grid) rather than re-normalised per track, so a harsh track
//! reads harsher than a smooth one.
//!
//! - **jitter**: onset density per 16th, inter-onset-interval entropy on the 16th grid, off-grid onsets
//!   (chopped breaks, ghost notes), onset-strength variance. Over `analysis.character.window_s`.
//! - **flow**: spectral stability (band vectors 0.1 s apart), sustained energy, few onsets.
//! - **harshness**: high-mid + presence energy over mid (dB), spectral flatness, centroid.
//! - **repetition / novelty**: a beat-synchronous bar vector (onset pattern on 16 slots + band means);
//!   repetition = best similarity to bars N−1, N−2, N−4; novelty = distance between the last 4 bars and
//!   the 4 before (a Foote-style checkerboard with a 4-bar kernel), spiking at section changes.
//! - **tension**: rising loudness and brightness over a phrase, snare density rising, sub absent.
//! - **sections**: sub presence (fast envelope with hysteresis), drums, tension and loudness drive
//!   Intro → Groove ⇄ Breakdown/BuildUp → Drop; a sub returning after ≥ `sub_return_min_bars` is
//!   `SubReturn`, and `DropStart` too when it ends a breakdown or build-up. Since Phase 15A the analyser takes
//!   drops from [`crate::drops`] (raw low end) instead, which can re-enter `Drop` at any time; the sub
//!   return is a drop by itself only after a silence.

use crate::spectrum::SpectralFrame;
use osc_core::config::{CharacterConfig, SectionConfig};
use osc_core::{Band, Envelope, Event, EventKind, NUM_BANDS, OnsetStrengths, Section};
use std::collections::VecDeque;

/// One hop's inputs.
pub(crate) struct HopInput<'a> {
    pub time: f64,
    pub silent: bool,
    pub bands: &'a [Envelope; NUM_BANDS],
    pub loudness: Envelope,
    pub centroid: Envelope,
    pub spec: &'a SpectralFrame,
    pub onsets: OnsetStrengths,
    /// Events detected this hop (percussive ones are used).
    pub events: &'a [Event],
    pub tempo_bpm: f32,
    pub tempo_conf: f32,
    pub beat_phase: f32,
    pub bar_phase: f32,
    /// Short-term loudness before normalisation. LUFS.
    pub lufs: f32,
    /// Sub-pitch confidence. 0..1.
    pub sub_pitch_conf: f32,
}

/// One hop's raw character scores (0..1) and section.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct CharacterOut {
    pub jitter: f32,
    pub flow: f32,
    pub harshness: f32,
    pub repetition: f32,
    pub novelty: f32,
    pub tension: f32,
    pub section: Section,
    pub section_time: f32,
}

/// Per-hop record kept for the rolling window.
#[derive(Clone, Copy)]
struct Hop {
    time: f64,
    broadband: f32,
    hf_db: f32,
    flatness: f32,
    sustain: f32,
    snare: f32,
    lufs: f32,
    pitch_conf: f32,
}

/// Bars kept for novelty (2 × 4) at least.
const NOVELTY_BARS: usize = 4;
/// Length of the bar vector: 16 onset slots + 7 bands.
const BAR_DIM: usize = 16 + NUM_BANDS;

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut ab, mut aa, mut bb) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa <= 1e-9 || bb <= 1e-9 {
        return 0.0;
    }
    (ab / (aa.sqrt() * bb.sqrt())).clamp(-1.0, 1.0)
}

/// The tracker.
pub(crate) struct CharacterTracker {
    window_s: f64,
    repetition_bars: usize,
    phrase_bars: usize,
    sections: SectionConfig,
    hops: VecDeque<Hop>,
    /// Percussive onsets in the window: (time, off-grid?, is_snare, is_kick, is_hat).
    onsets: VecDeque<(f64, bool, bool, bool, bool)>,
    /// Band vectors every ~0.1 s, for stability.
    band_snaps: VecDeque<(f64, [f32; NUM_BANDS])>,
    // bar-synchronous
    bar_acc: [f32; BAR_DIM],
    bar_hops: u32,
    bars: VecDeque<[f32; BAR_DIM]>,
    bar_start: f64,
    last_bar_phase: f32,
    /// (time, loudness.slow, centroid.slow, snares in the bar) per bar.
    phrase: VecDeque<(f64, f32, f32, u32)>,
    bar_snares: u32,
    repetition: f32,
    novelty: f32,
    tension: f32,
    // sections
    section: Section,
    section_since: f64,
    sub_present: bool,
    sub_run_start: Option<f64>,
    sub_absent_since: Option<f64>,
    silent_since: Option<f64>,
    had_groove: bool,
    /// Phase 10E: a song change waiting for its first drum hit (see [`CharacterTracker::restart`]).
    resumed: Option<Resumed>,
    /// Phase 15A: `Some` when [`crate::drops`] finds the drops: is the raw low end out right now?
    low_out: Option<bool>,
    /// The sub went away in a real silence, not just a thin mix.
    after_silence: bool,
}

/// A song change not yet confirmed: when the music resumed, when the silence began, and the section state
/// (section, since, had_groove, tension) from before it.
#[derive(Clone, Copy)]
struct Resumed {
    at: f64,
    silence_from: f64,
    old: (Section, f64, bool, f32),
}

/// The first drum hit after a song-change silence within this many beats of the old grid means the same
/// track resumed.
const RESUME_GRID_TOL: f64 = 0.08;

impl CharacterTracker {
    pub fn new(c: &CharacterConfig, s: &SectionConfig) -> CharacterTracker {
        CharacterTracker {
            window_s: f64::from(c.window_s.max(0.5)),
            repetition_bars: c.repetition_bars.max(2 * NOVELTY_BARS),
            phrase_bars: c.phrase_bars.max(2),
            sections: s.clone(),
            hops: VecDeque::new(),
            onsets: VecDeque::new(),
            band_snaps: VecDeque::new(),
            bar_acc: [0.0; BAR_DIM],
            bar_hops: 0,
            bars: VecDeque::new(),
            bar_start: 0.0,
            last_bar_phase: 0.0,
            phrase: VecDeque::new(),
            bar_snares: 0,
            repetition: 0.0,
            novelty: 0.0,
            tension: 0.0,
            section: Section::Intro,
            section_since: 0.0,
            sub_present: false,
            sub_run_start: None,
            sub_absent_since: Some(0.0),
            silent_since: None,
            had_groove: false,
            resumed: None,
            low_out: None,
            after_silence: false,
        }
    }

    /// Start afresh at stream time `t` (the music resumed after a long silence that began at
    /// `silence_from`: probably a new song): sections, sub presence and the rolling windows as in a new
    /// tracker whose clock starts at `t`. Exception: if the first drum hit after `t` lands on the beat
    /// grid that the (flywheeling) beat clock kept through the silence, it was a silence-then-drop in the
    /// same track: the old section state is restored, so a sub returning then is still a drop.
    pub fn restart(&mut self, c: &CharacterConfig, s: &SectionConfig, t: f64, silence_from: f64) {
        let old = (
            self.section,
            self.section_since,
            self.had_groove,
            self.tension,
        );
        *self = CharacterTracker::new(c, s);
        self.section_since = t;
        self.sub_absent_since = Some(t);
        self.bar_start = t;
        self.resumed = Some(Resumed {
            at: t,
            silence_from,
            old,
        });
    }

    /// Phase 10E: decide a pending song change at the first drum hit after the resume.
    fn check_resume(&mut self, h: &HopInput<'_>, period: f64) {
        let Some(r) = self.resumed else {
            return;
        };
        if h.time - r.at > 2.0 * period * 4.0 {
            self.resumed = None; // no drums for two bars: a new song
            return;
        }
        let Some(e) = h
            .events
            .iter()
            .find(|e| matches!(e.kind, EventKind::Kick | EventKind::Snare))
        else {
            return;
        };
        self.resumed = None;
        let ph = h.beat_phase as f64 - (h.time - e.time) / period;
        let err = (ph - ph.round()).abs();
        if h.tempo_conf > 0.3 && err < RESUME_GRID_TOL {
            // Same track: back to the section state from before the gap (sub absent since it began).
            let (section, since, had_groove, tension) = r.old;
            self.section = section;
            self.section_since = since;
            self.had_groove = had_groove;
            self.tension = tension;
            self.sub_absent_since = Some(r.silence_from.min(r.at));
            self.after_silence = had_groove;
            if had_groove && section != Section::Breakdown && section != Section::Intro {
                self.section = Section::Breakdown;
                self.section_since = r.silence_from;
            }
        }
    }

    /// Phase 15A: from now on [`crate::drops`] finds the drops (call every hop). `out`: the raw low end is
    /// well below its usual level, so the sub counts as gone however full the normalised bands look. A sub
    /// return then starts a groove; only a slam, or the end of a silence, is still a drop.
    pub fn set_low_out(&mut self, out: bool) {
        self.low_out = Some(out);
    }

    /// Phase 15A: the low end slammed back in at `t`. A `drop` (re-)enters `Drop` from any section.
    pub fn slam(&mut self, t: f64, drop: bool, strength: f32, events: &mut Vec<Event>) {
        events.push(Event {
            kind: EventKind::SubReturn,
            strength,
            time: t,
        });
        self.sub_present = true;
        self.sub_run_start = None;
        self.after_silence = false;
        if drop {
            events.push(Event {
                kind: EventKind::DropStart,
                strength,
                time: t,
            });
            self.set_section(Section::Drop, t, events);
            self.section_since = t;
        }
    }

    /// One hop. Structural events are appended to `events_out`.
    pub fn update(
        &mut self,
        h: &HopInput<'_>,
        dt: f64,
        events_out: &mut Vec<Event>,
    ) -> CharacterOut {
        let t = h.time;
        let locked = h.tempo_bpm > 1.0 && h.tempo_conf > 0.3;
        let period = if h.tempo_bpm > 1.0 {
            f64::from(60.0 / h.tempo_bpm)
        } else {
            0.5
        };
        let bar_s = 4.0 * period;

        // ------------------------------------------------------------ rolling window
        let b = |band: Band| h.bands[band as usize];
        let hf_db = 0.5
            * (h.spec.band_db[Band::HighMid as usize] + h.spec.band_db[Band::Presence as usize])
            - h.spec.band_db[Band::Mid as usize];
        let sustain = (b(Band::Sub).value + b(Band::LowMid).value + b(Band::Mid).value) / 3.0;
        if !h.silent {
            self.hops.push_back(Hop {
                time: t,
                broadband: h.onsets.broadband,
                hf_db: if hf_db.is_finite() { hf_db } else { -40.0 },
                flatness: if h.spec.flatness.is_finite() {
                    h.spec.flatness
                } else {
                    0.0
                },
                sustain,
                snare: h.onsets.snare,
                lufs: if h.lufs.is_finite() { h.lufs } else { -70.0 },
                pitch_conf: h.sub_pitch_conf,
            });
        }
        while self
            .hops
            .front()
            .is_some_and(|x| x.time < t - self.window_s)
        {
            self.hops.pop_front();
        }
        for e in h.events {
            if !e.kind.is_percussive() || e.kind == EventKind::Crash {
                continue;
            }
            // Position of the onset on the 16th grid (beat phase at the event time).
            let ph = h.beat_phase as f64 - (t - e.time) / period;
            let f = (ph * 4.0).rem_euclid(1.0);
            let off = locked && f.min(1.0 - f) > 0.25;
            self.onsets.push_back((
                e.time,
                off,
                e.kind == EventKind::Snare,
                e.kind == EventKind::Kick,
                e.kind == EventKind::Hat,
            ));
            if e.kind == EventKind::Snare {
                self.bar_snares += 1;
            }
        }
        while self.onsets.front().is_some_and(|x| x.0 < t - self.window_s) {
            self.onsets.pop_front();
        }
        if self.band_snaps.back().is_none_or(|x| t - x.0 >= 0.1) {
            let v: [f32; NUM_BANDS] = std::array::from_fn(|i| h.bands[i].value.max(0.0));
            self.band_snaps.push_back((t, v));
            while self
                .band_snaps
                .front()
                .is_some_and(|x| x.0 < t - self.window_s)
            {
                self.band_snaps.pop_front();
            }
        }

        // ------------------------------------------------------------ jitter
        let window = self.window_s.min(t.max(1e-3));
        let n_on = self.onsets.len() as f32;
        let sixteenths = (window / (period / 4.0)) as f32;
        let density = (n_on / sixteenths.max(1.0)).clamp(0.0, 1.0);
        let mut hist = [0u32; 8];
        let mut n_ioi = 0u32;
        for w in self.onsets.iter().collect::<Vec<_>>().windows(2) {
            let ioi = w[1].0 - w[0].0;
            if ioi > 0.01 {
                let q = ((ioi / (period / 4.0)).round() as usize).clamp(1, 8);
                hist[q - 1] += 1;
                n_ioi += 1;
            }
        }
        let entropy = if n_ioi > 2 {
            let mut e = 0.0f32;
            for &c in &hist {
                if c > 0 {
                    let p = c as f32 / n_ioi as f32;
                    e -= p * p.ln();
                }
            }
            e / (8f32).ln()
        } else {
            0.0
        };
        let offgrid = if n_on > 0.0 {
            self.onsets.iter().filter(|o| o.1).count() as f32 / n_on
        } else {
            0.0
        };
        let (mut m, mut m2) = (0.0f32, 0.0f32);
        for x in &self.hops {
            m += x.broadband;
            m2 += x.broadband * x.broadband;
        }
        let nh = self.hops.len().max(1) as f32;
        let var = (m2 / nh - (m / nh).powi(2)).max(0.0);
        let fluxvar = smoothstep(0.0, 0.3, var.sqrt());
        // Drum activity: snare hits and kicks per beat, loudness of the snare stream. On the reference
        // tracks, how busy and hard the drums hit is what reads as "jittery" (PHASE4.md).
        let beats = (window / period).max(1.0) as f32;
        let kicks_pb = self.onsets.iter().filter(|o| o.3).count() as f32 / beats;
        let snares_pb = self.onsets.iter().filter(|o| o.2).count() as f32 / beats;
        let snare_mean = self.hops.iter().map(|x| x.snare).sum::<f32>() / nh;
        let drums = (0.4 * smoothstep(0.1, 0.8, kicks_pb)
            + 0.3 * smoothstep(0.1, 1.0, snares_pb)
            + 0.3 * smoothstep(0.02, 0.12, snare_mean))
        .clamp(0.0, 1.0);
        let jitter = (0.45 * drums
            + 0.15 * smoothstep(0.1, 0.8, density)
            + 0.15 * entropy
            + 0.15 * smoothstep(0.05, 0.4, offgrid)
            + 0.10 * fluxvar)
            .clamp(0.0, 1.0);

        // ------------------------------------------------------------ flow
        let mut dist = 0.0f32;
        let mut nd = 0;
        for w in self.band_snaps.iter().collect::<Vec<_>>().windows(2) {
            dist += 1.0 - cosine(&w[0].1, &w[1].1);
            nd += 1;
        }
        let stability = 1.0 - smoothstep(0.0, 0.08, if nd > 0 { dist / nd as f32 } else { 0.0 });
        let sustain_mean = self.hops.iter().map(|x| x.sustain).sum::<f32>() / nh;
        // Rolling hats and a pitched, melodic sub read as "flowing" on the reference tracks.
        let hats_pb = self.onsets.iter().filter(|o| o.4).count() as f32 / beats;
        let pitch_conf = self.hops.iter().map(|x| x.pitch_conf).sum::<f32>() / nh;
        let flow = (0.35 * smoothstep(0.3, 2.0, hats_pb)
            + 0.25 * smoothstep(0.2, 0.7, pitch_conf)
            + 0.25 * stability
            + 0.15 * smoothstep(0.2, 0.7, sustain_mean))
        .clamp(0.0, 1.0);

        // ------------------------------------------------------------ harshness
        let hf = self.hops.iter().map(|x| x.hf_db).sum::<f32>() / nh;
        let flat = self.hops.iter().map(|x| x.flatness).sum::<f32>() / nh;
        // Median-ish loudness: limiting and distortion read as harsh, as do high bands and noise.
        let lufs = self.hops.iter().map(|x| x.lufs).sum::<f32>() / nh;
        let harshness = if self.hops.is_empty() {
            0.0
        } else {
            (0.40 * smoothstep(-26.0, -8.0, hf)
                + 0.35 * smoothstep(0.03, 0.3, flat)
                + 0.25 * smoothstep(-20.0, -7.0, lufs))
            .clamp(0.0, 1.0)
        };

        // ------------------------------------------------------------ bar-synchronous
        if !h.silent {
            let slot = ((h.bar_phase * 16.0) as usize).min(15);
            self.bar_acc[slot] = self.bar_acc[slot].max(h.onsets.broadband);
            for i in 0..NUM_BANDS {
                self.bar_acc[16 + i] += h.bands[i].value.max(0.0);
            }
            self.bar_hops += 1;
        }
        let wrapped = if locked {
            self.last_bar_phase > 0.75 && h.bar_phase < 0.25
        } else {
            t - self.bar_start >= 2.0
        };
        self.last_bar_phase = h.bar_phase;
        if wrapped {
            if self.bar_hops > 0 {
                let mut v = self.bar_acc;
                for x in v[16..].iter_mut() {
                    *x /= self.bar_hops as f32;
                }
                self.close_bar(v, t, h);
            }
            self.bar_acc = [0.0; BAR_DIM];
            self.bar_hops = 0;
            self.bar_start = t;
        }
        self.novelty *= (-(dt as f32) / 1.0).exp();

        // ------------------------------------------------------------ sections
        if !h.silent {
            self.check_resume(h, period);
        }
        self.sections_update(h, t, bar_s, events_out);

        CharacterOut {
            jitter,
            flow,
            harshness,
            repetition: self.repetition,
            novelty: self.novelty,
            tension: self.tension,
            section: self.section,
            section_time: (t - self.section_since).max(0.0) as f32,
        }
    }

    fn close_bar(&mut self, v: [f32; BAR_DIM], t: f64, h: &HopInput<'_>) {
        // repetition: best match with bars N−1, N−2, N−4
        let n = self.bars.len();
        let mut best = 0.0f32;
        for back in [1usize, 2, 4] {
            if n >= back {
                best = best.max(cosine(&v, &self.bars[n - back]));
            }
        }
        self.repetition = smoothstep(0.75, 0.98, best);
        self.bars.push_back(v);
        while self.bars.len() > self.repetition_bars {
            self.bars.pop_front();
        }
        // novelty: last 4 bars vs the 4 before
        let n = self.bars.len();
        if n >= 2 * NOVELTY_BARS {
            let mean = |from: usize| {
                let mut m = [0.0f32; BAR_DIM];
                for b in self.bars.range(from..from + NOVELTY_BARS) {
                    for (a, x) in m.iter_mut().zip(b) {
                        *a += x / NOVELTY_BARS as f32;
                    }
                }
                m
            };
            let d = 1.0 - cosine(&mean(n - NOVELTY_BARS), &mean(n - 2 * NOVELTY_BARS));
            self.novelty = self.novelty.max(smoothstep(0.02, 0.15, d));
        }
        // tension over a phrase
        self.phrase
            .push_back((t, h.loudness.slow, h.centroid.slow, self.bar_snares));
        self.bar_snares = 0;
        while self.phrase.len() > self.phrase_bars {
            self.phrase.pop_front();
        }
        if self.phrase.len() >= 3 {
            let first = self.phrase.front().copied().unwrap_or_default();
            let last = self.phrase.back().copied().unwrap_or_default();
            let rise_l = smoothstep(0.0, 0.35, last.1 - first.1);
            let rise_c = smoothstep(0.0, 0.35, last.2 - first.2);
            let half = self.phrase.len() / 2;
            let early: u32 = self.phrase.iter().take(half).map(|p| p.3).sum();
            let late: u32 = self.phrase.iter().skip(half).map(|p| p.3).sum();
            let snare_rise = smoothstep(0.0, 6.0, late as f32 - early as f32);
            let sub_absent = h.bands[Band::Sub as usize].slow < 0.3;
            let raw = 0.4 * rise_l + 0.3 * rise_c + 0.3 * snare_rise;
            self.tension = (raw * if sub_absent { 1.0 } else { 0.5 }).clamp(0.0, 1.0);
        }
    }

    fn set_section(&mut self, to: Section, t: f64, events: &mut Vec<Event>) {
        if to == self.section {
            return;
        }
        let from = self.section;
        events.push(Event {
            kind: EventKind::SectionChange { from, to },
            strength: 1.0,
            time: t,
        });
        match to {
            Section::Breakdown => events.push(Event {
                kind: EventKind::BreakdownStart,
                strength: 1.0,
                time: t,
            }),
            Section::BuildUp => events.push(Event {
                kind: EventKind::BuildUpStart,
                strength: 1.0,
                time: t,
            }),
            _ => {}
        }
        if matches!(to, Section::Groove | Section::Drop) {
            self.had_groove = true;
        }
        self.section = to;
        self.section_since = t;
    }

    fn sections_update(&mut self, h: &HopInput<'_>, t: f64, bar_s: f64, events: &mut Vec<Event>) {
        let cfg = self.sections.clone();
        let min_s = f64::from(cfg.min_section_s);
        let settled = t - self.section_since >= min_s;

        // Silence: a short gap mid-track is a breakdown; a long one is a new start.
        if h.silent {
            let since = *self.silent_since.get_or_insert(t);
            if self.sub_present {
                self.sub_present = false;
                self.sub_absent_since = Some(t);
            }
            self.after_silence = self.had_groove;
            self.sub_run_start = None;
            if t - since > 8.0 {
                self.set_section(Section::Intro, t, events);
                self.had_groove = false;
            } else if self.had_groove && self.section != Section::Breakdown {
                self.set_section(Section::Breakdown, since, events);
            }
            return;
        }
        self.silent_since = None;

        // Sub presence with hysteresis, on the fast envelope so a return is caught at once.
        let sub = if self.low_out == Some(true) {
            0.0
        } else {
            h.bands[Band::Sub as usize]
                .fast
                .max(0.8 * h.bands[Band::Bass as usize].slow)
        };
        if !self.sub_present {
            if sub > 0.5 {
                let start = *self.sub_run_start.get_or_insert(t);
                if t - start >= 0.06 {
                    // The sub is back.
                    self.sub_present = true;
                    self.sub_run_start = None;
                    let absent = self.sub_absent_since.map_or(0.0, |s| start - s);
                    let min_absent = f64::from(cfg.sub_return_min_bars) * bar_s - 0.25 * bar_s;
                    if absent >= min_absent {
                        events.push(Event {
                            kind: EventKind::SubReturn,
                            strength: sub.clamp(0.0, 1.0),
                            time: start,
                        });
                        let from_low = matches!(
                            self.section,
                            Section::Breakdown | Section::BuildUp | Section::Intro
                        );
                        let ours = self.low_out.is_none() || self.after_silence;
                        if ours && from_low && (self.had_groove || absent >= 2.0 * min_absent) {
                            events.push(Event {
                                kind: EventKind::DropStart,
                                strength: 1.0,
                                time: start,
                            });
                            self.set_section(Section::Drop, start, events);
                        }
                    }
                    self.after_silence = false;
                }
            } else {
                self.sub_run_start = None;
            }
        } else if sub < 0.25 {
            self.sub_present = false;
            self.sub_absent_since = Some(t);
        }

        let drums = self.onsets.iter().filter(|o| o.3 || o.2).count() as f32
            / self.window_s.max(1.0) as f32
            > 0.8;
        let absent_long = self
            .sub_absent_since
            .is_some_and(|s| !self.sub_present && t - s >= bar_s);
        let loud = h.loudness.slow;

        let next = if absent_long {
            if !self.had_groove {
                Section::Intro
            } else if self.tension >= cfg.buildup_tension {
                Section::BuildUp
            } else {
                Section::Breakdown
            }
        } else if self.sub_present {
            match self.section {
                // A drop lasts until the low end leaves (or everything thins right out).
                Section::Drop if drums || loud > 0.4 => Section::Drop,
                // Sub held but the drums gone and quieter: a breakdown over a sustained bass/pad.
                _ if self.had_groove && !drums && loud < 0.5 => Section::Breakdown,
                _ if drums || self.had_groove => Section::Groove,
                _ => Section::Intro,
            }
        } else {
            self.section
        };
        // Drops end promptly; everything else waits for the minimum section length.
        if next != self.section && (settled || next == Section::Drop) {
            self.set_section(next, t, events);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(x: f32) -> Envelope {
        Envelope {
            value: x,
            fast: x,
            slow: x,
            delta: 0.0,
        }
    }

    fn spec(hf: f32) -> SpectralFrame {
        SpectralFrame {
            band_db: [-20.0, -20.0, -25.0, -20.0, -20.0 + hf, -20.0 + hf, -40.0],
            centroid_hz: 1500.0,
            flatness: 0.05,
            ..Default::default()
        }
    }

    /// Drive the tracker through: groove (sub) 20 s → breakdown (no sub) 12 s → sub returns.
    #[test]
    fn breakdown_then_drop_emits_sub_return_and_drop_start() {
        let c = CharacterConfig {
            window_s: 4.0,
            repetition_bars: 32,
            phrase_bars: 8,
        };
        let s = SectionConfig {
            sub_return_min_bars: 2.0,
            buildup_tension: 0.6,
            min_section_s: 4.0,
        };
        let mut tr = CharacterTracker::new(&c, &s);
        let dt = 256.0 / 48_000.0;
        let period = 60.0 / 174.0;
        let mut events = Vec::new();
        let mut sections = Vec::new();
        let mut t = 0.0;
        let mut next_kick = 0.0;
        while t < 40.0 {
            t += dt;
            let sub_on = !(20.0..32.0).contains(&t);
            let sub = if sub_on { 0.8 } else { 0.05 };
            let mut bands = [env(0.5); NUM_BANDS];
            bands[Band::Sub as usize] = env(sub);
            bands[Band::Bass as usize] = env(if sub_on { 0.7 } else { 0.1 });
            let mut evs = Vec::new();
            if sub_on && t >= next_kick {
                evs.push(Event {
                    kind: EventKind::Kick,
                    strength: 0.9,
                    time: t,
                });
                next_kick += period;
            } else if !sub_on {
                next_kick = t;
            }
            let beats = t / period;
            let out = tr.update(
                &HopInput {
                    time: t,
                    silent: false,
                    bands: &bands,
                    loudness: env(if sub_on { 0.8 } else { 0.4 }),
                    centroid: env(0.5),
                    spec: &spec(-15.0),
                    onsets: OnsetStrengths::default(),
                    events: &evs,
                    tempo_bpm: 174.0,
                    tempo_conf: 0.9,
                    beat_phase: beats.fract() as f32,
                    bar_phase: (beats / 4.0).fract() as f32,
                    lufs: -10.0,
                    sub_pitch_conf: 0.5,
                },
                dt,
                &mut events,
            );
            sections.push((t, out.section));
        }
        let at = |x: f64| sections.iter().find(|s| s.0 >= x).unwrap().1;
        assert_eq!(at(15.0), Section::Groove);
        assert_eq!(at(28.0), Section::Breakdown);
        assert_eq!(at(33.0), Section::Drop);
        let drop = events
            .iter()
            .find(|e| e.kind == EventKind::DropStart)
            .expect("a drop");
        assert!((drop.time - 32.0).abs() < 0.1, "drop at {}", drop.time);
        assert!(events.iter().any(|e| e.kind == EventKind::SubReturn));
        assert!(events.iter().any(|e| e.kind == EventKind::BreakdownStart));
    }

    #[test]
    fn harshness_orders_bright_noisy_above_dull() {
        let c = CharacterConfig {
            window_s: 2.0,
            repetition_bars: 32,
            phrase_bars: 8,
        };
        let s = SectionConfig {
            sub_return_min_bars: 2.0,
            buildup_tension: 0.6,
            min_section_s: 4.0,
        };
        let run = |hf: f32, flat: f32, lufs: f32| {
            let mut tr = CharacterTracker::new(&c, &s);
            let sp = SpectralFrame {
                flatness: flat,
                ..spec(hf)
            };
            let bands = [env(0.5); NUM_BANDS];
            let mut out = CharacterOut::default();
            let mut ev = Vec::new();
            for i in 0..500 {
                out = tr.update(
                    &HopInput {
                        time: i as f64 * 0.005,
                        silent: false,
                        bands: &bands,
                        loudness: env(0.5),
                        centroid: env(0.5),
                        spec: &sp,
                        onsets: OnsetStrengths::default(),
                        events: &[],
                        tempo_bpm: 0.0,
                        tempo_conf: 0.0,
                        beat_phase: 0.0,
                        bar_phase: 0.0,
                        lufs,
                        sub_pitch_conf: 0.0,
                    },
                    0.005,
                    &mut ev,
                );
            }
            out.harshness
        };
        let dull = run(-30.0, 0.02, -24.0);
        let harsh = run(-5.0, 0.35, -6.0);
        assert!(dull < 0.15 && harsh > 0.85, "dull {dull}, harsh {harsh}");
    }
}
