//! What the Conductor hears: clean numbers, a beat grid and the events that are due.

use super::Input;
use super::anim::{approach, clean};
use super::tune::*;
use osc_core::{Band, Event, EventKind, MusicState, Section, VoiceKind};

/// A new beat on the Conductor's grid.
#[derive(Debug, Clone, Copy)]
pub struct Beat {
    /// When it fell (stream time).
    pub at: f64,
    /// 0 = downbeat.
    pub in_bar: u32,
}

/// Running picture of the music.
#[derive(Debug, Clone)]
pub struct Ear {
    pub t: f64,
    pub dt: f32,
    /// Seconds per beat (always finite, > 0).
    pub period: f32,
    pub locked: bool,
    /// Continuous beat count; never goes back.
    pub beat_pos: f64,
    /// `beat_pos` of a downbeat (mod 4).
    bar_off: f64,
    last_beat: i64,
    off_votes: u32,
    started: bool,
    pub section: Section,
    pub silent: bool,
    /// Slow loudness, bass, mids, treble, harshness, jitter, flow, repetition, tension. All 0..1.
    pub energy: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub harsh: f32,
    pub jitter: f32,
    pub flow: f32,
    pub repetition: f32,
    pub tension: f32,
    /// Voices present (0 without voices).
    pub vocal: f32,
    pub lead: f32,
    pub harmony: f32,
    pub voices_valid: bool,
    pub melody_hit: f32,
    pub bass_hit: f32,
    melody_prev: f32,
    bass_prev: f32,
    pending: Vec<Event>,
    /// Events due this frame, in time order.
    pub due: Vec<Event>,
    /// When the last drop really hit (its event in `due` may start later).
    pub drop_hit: f64,
    /// Beats that fell this frame.
    pub beats: Vec<Beat>,
    /// The clock jumped: (old time, new time).
    pub seek: Option<(f64, f64)>,
}

impl Default for Ear {
    fn default() -> Self {
        Ear {
            t: 0.0,
            dt: 0.0,
            period: 0.5,
            locked: false,
            beat_pos: 0.0,
            bar_off: 0.0,
            last_beat: 0,
            off_votes: 0,
            started: false,
            section: Section::Intro,
            silent: true,
            energy: 0.0,
            bass: 0.0,
            mid: 0.0,
            treble: 0.0,
            harsh: 0.0,
            jitter: 0.0,
            flow: 0.0,
            repetition: 0.0,
            tension: 0.0,
            vocal: 0.0,
            lead: 0.0,
            harmony: 0.0,
            voices_valid: false,
            melody_hit: 0.0,
            bass_hit: 0.0,
            melody_prev: 0.0,
            bass_prev: 0.0,
            pending: Vec::new(),
            due: Vec::new(),
            drop_hit: f64::NEG_INFINITY,
            beats: Vec::new(),
            seek: None,
        }
    }
}

/// Events that change the show's course rather than flash it.
fn structural(k: EventKind) -> bool {
    matches!(
        k,
        EventKind::DropStart
            | EventKind::SubReturn
            | EventKind::SectionChange { .. }
            | EventKind::BreakdownStart
            | EventKind::BuildUpStart
            | EventKind::Silence
            | EventKind::Resume
    )
}

impl Ear {
    /// Position in the bar, 0..1.
    pub fn bar_phase(&self) -> f32 {
        ((self.beat_pos - self.bar_off) / BAR).rem_euclid(1.0) as f32
    }

    /// Seconds from now until the downbeat at least `min_beats` away.
    pub fn to_downbeat(&self, min_beats: f64) -> f64 {
        let mut beats = BAR - (self.beat_pos - self.bar_off).rem_euclid(BAR);
        while beats < min_beats {
            beats += BAR;
        }
        beats * f64::from(self.period)
    }

    /// Seconds in `n` beats.
    pub fn beats_s(&self, n: f64) -> f64 {
        n * f64::from(self.period)
    }

    /// Is a drop known to land within the next `s` seconds (sync-out mode)?
    pub fn drop_within(&self, s: f64) -> bool {
        self.pending
            .iter()
            .any(|e| e.kind == EventKind::DropStart && e.time <= self.t + s)
    }

    /// Make the beat at time `at` a downbeat.
    pub fn align_downbeat(&mut self, at: f64) {
        let pos = self.beat_pos - (self.t - at) / f64::from(self.period);
        self.bar_off = pos.round().rem_euclid(BAR);
        self.last_beat = (self.beat_pos - self.bar_off).floor() as i64;
    }

    pub fn hear(&mut self, input: &Input) {
        let s: &MusicState = input.state;
        let dt = clean(input.dt, 0.0, 0.25);
        let t = if input.time.is_finite() {
            input.time
        } else {
            self.t + f64::from(dt)
        };
        self.seek = None;
        if self.started && (t < self.t - 0.5 || t > self.t + 2.0) {
            self.seek = Some((self.t, t));
            self.pending.clear();
        }
        let t = if self.seek.is_none() {
            t.max(self.t)
        } else {
            t
        };
        self.t = t;
        self.dt = dt;

        // ------------------------------------------------------------ continuous features
        let c = |x: f32| clean(x, 0.0, 1.0);
        self.section = s.section;
        self.silent = s.silent;
        let loud = if s.silent { 0.0 } else { c(s.loudness.slow) };
        approach(&mut self.energy, loud, 0.8, dt);
        let band = |b: Band| c(s.bands[b as usize].fast);
        let low = band(Band::Sub).max(band(Band::Bass));
        approach(&mut self.bass, if s.silent { 0.0 } else { low }, 0.08, dt);
        approach(&mut self.mid, band(Band::Mid), 0.1, dt);
        let high = band(Band::Presence).max(band(Band::Air));
        approach(&mut self.treble, high, 0.06, dt);
        approach(&mut self.harsh, c(s.harshness.slow), 0.5, dt);
        approach(&mut self.jitter, c(s.jitter.slow), 0.5, dt);
        approach(&mut self.flow, c(s.flow.slow), 0.5, dt);
        approach(&mut self.repetition, c(s.repetition.slow), 0.5, dt);
        approach(&mut self.tension, c(s.tension.fast), 0.3, dt);

        // ------------------------------------------------------------ voices
        let v = input.voices;
        self.voices_valid = v.valid;
        let get = |k: VoiceKind| {
            let x = v.get(k);
            if v.valid {
                (c(x.presence), c(x.onset))
            } else {
                (0.0, 0.0)
            }
        };
        let (vocal, vocal_on) = get(VoiceKind::Vocal);
        let (lead, lead_on) = get(VoiceKind::Lead);
        let (_, bass_on) = get(VoiceKind::Bass);
        approach(&mut self.vocal, vocal, 0.5, dt);
        approach(&mut self.lead, lead, 0.5, dt);
        let harmony = if v.valid { c(v.harmony) } else { 0.0 };
        approach(&mut self.harmony, harmony, 0.5, dt);
        let melody = (vocal_on * vocal).max(lead_on * lead);
        let rise = |now: f32, prev: f32| {
            if now > 0.3 && now > prev + 0.2 {
                now
            } else {
                0.0
            }
        };
        self.melody_hit = rise(melody, self.melody_prev);
        self.melody_prev = melody;
        // Without voices a bass note is the low end jumping.
        let low = c(s.bands[Band::Sub as usize].delta).max(c(s.bands[Band::Bass as usize].delta));
        let note = if v.valid { bass_on } else { low * 2.0 };
        let note = note.min(1.0);
        self.bass_hit = rise(note, self.bass_prev);
        self.bass_prev = note;

        self.clock(s);
        self.events(input.events);
        self.started = true;
    }

    fn clock(&mut self, s: &MusicState) {
        let finite = s.time.is_finite() && s.next_beat_at.is_finite();
        let bpm = clean(s.tempo_bpm, 0.0, 400.0);
        let conf = clean(s.tempo_conf, 0.0, 1.0);
        self.locked = finite && !s.silent && bpm > 40.0 && conf >= MIN_TEMPO_CONF;
        if bpm > 40.0 && conf >= MIN_TEMPO_CONF * 0.5 {
            self.period = 60.0 / bpm;
        }
        let period = f64::from(self.period);
        let before = self.beat_pos;
        self.beat_pos += f64::from(self.dt) / period;
        if self.locked {
            let phase = if s.next_beat_at > 0.0 {
                (self.t - s.next_beat_at) / period
            } else {
                f64::from(clean(s.beat_phase, 0.0, 1.0)) + (self.t - s.time) / period
            }
            .rem_euclid(1.0);
            let err = (phase - self.beat_pos + 0.5).rem_euclid(1.0) - 0.5;
            if self.started && self.seek.is_none() {
                self.beat_pos += err * (1.0 - (-f64::from(self.dt) * 10.0).exp());
                self.beat_pos = self.beat_pos.max(before);
            } else {
                self.beat_pos += err;
            }
        }
        if !self.beat_pos.is_finite() {
            self.beat_pos = 0.0;
            self.last_beat = 0;
        }

        self.beats.clear();
        let index = (self.beat_pos - self.bar_off).floor() as i64;
        if !self.started || self.seek.is_some() {
            self.last_beat = index;
            if self.locked {
                let theirs = f64::from(clean(s.bar_phase, 0.0, 1.0)) * BAR;
                self.bar_off = (self.beat_pos - theirs).round().rem_euclid(BAR);
                self.last_beat = (self.beat_pos - self.bar_off).floor() as i64;
            }
            return;
        }
        if index > self.last_beat {
            let frac = (self.beat_pos - self.bar_off).rem_euclid(1.0);
            self.beats.push(Beat {
                at: self.t - frac * period,
                in_bar: index.rem_euclid(BAR as i64) as u32,
            });
            self.last_beat = index;
            // Follow the analyser's downbeat once it has disagreed for two bars.
            if self.locked && clean(s.downbeat_conf, 0.0, 1.0) > 0.5 {
                let theirs = f64::from(clean(s.bar_phase, 0.0, 1.0)) * BAR
                    + (self.t - if finite { s.time } else { self.t }) / period;
                let mine = self.beat_pos - self.bar_off;
                let diff = (theirs - mine).round().rem_euclid(BAR);
                if diff != 0.0 {
                    self.off_votes += 1;
                } else {
                    self.off_votes = 0;
                }
                if self.off_votes >= 8 {
                    self.off_votes = 0;
                    self.bar_off = (self.bar_off - diff).rem_euclid(BAR);
                    self.last_beat = (self.beat_pos - self.bar_off).floor() as i64;
                }
            }
        }
    }

    fn events(&mut self, new: &[Event]) {
        for e in new {
            if e.time.is_finite() && e.time < self.t + EARLY_S && self.pending.len() < MAX_PENDING {
                let mut e = *e;
                e.strength = clean(e.strength, 0.0, 1.0);
                self.pending.push(e);
            }
        }
        self.due.clear();
        let t = self.t;
        let due = &mut self.due;
        let drop_hit = &mut self.drop_hit;
        self.pending.retain(|e| {
            if e.time > t {
                return true;
            }
            let limit = if structural(e.kind) {
                LATE_STRUCT_S
            } else {
                LATE_HIT_S
            };
            if t - e.time <= limit {
                let mut e = *e;
                if e.kind == EventKind::DropStart {
                    *drop_hit = e.time.max(t - DROP_CATCH_UP_S);
                }
                // A late one starts now, so its attack isn't skipped.
                e.time = e.time.max(t - 0.012);
                due.push(e);
            }
            false
        });
        due.sort_by(|a, b| a.time.total_cmp(&b.time));
    }
}
