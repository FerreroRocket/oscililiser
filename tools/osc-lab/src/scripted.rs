//! Scripted `MusicState`: a plausible analyser output built from a hand annotation (Phase 6a).
//!
//! Until the real analyser computes rhythm and character (Phases 3–4), the Director is driven by
//! this: a beat grid from `bpm`, drums and sub that follow the annotated sections, `jitter` / `flow` /
//! `harshness` from the 1–5 ratings, tension ramps in build-ups, `DropStart` / `SubReturn` at the drops.
//! It is deterministic (seeded from the file name) and is **not** an analyser: it only exercises the
//! Director against the structure of real tracks.

use crate::annotation::Annotation;
use osc_core::{Band, Envelope, Event, EventKind, MusicState, Section};

/// Analyser hop rate the script runs at: 48 kHz / 256. Hz.
pub const HOP_RATE: f64 = 187.5;

/// One scripted run: a state per hop and every event, in time order.
pub struct Script {
    /// One state per hop.
    pub states: Vec<MusicState>,
    /// Events, sorted by time.
    pub events: Vec<Event>,
    /// Length. Seconds.
    pub duration: f64,
}

/// Envelope follower matching the analyser's (fast attack/release, slow one-pole).
#[derive(Default, Clone, Copy)]
struct Follow {
    fast: f32,
    slow: f32,
}

impl Follow {
    fn step(&mut self, value: f32, dt: f32) -> Envelope {
        let k = |tau: f32| 1.0 - (-dt / tau).exp();
        let fk = if value > self.fast { k(0.005) } else { k(0.06) };
        self.fast += (value - self.fast) * fk;
        self.slow += (value - self.slow) * k(1.0);
        Envelope {
            value,
            fast: self.fast,
            slow: self.slow,
            delta: self.fast - self.slow,
        }
    }
}

struct Rng(u64);
impl Rng {
    fn new(name: &str) -> Rng {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in name.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
        Rng(h | 1)
    }
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Section, its start, its end and its 0..1 ratings at time `t`.
struct At {
    kind: Section,
    start: f64,
    end: f64,
    jitter: f32,
    flow: f32,
    harsh: f32,
}

fn rating(r: Option<u8>, default: f32) -> f32 {
    r.map(|r| (r.clamp(1, 5) as f32 - 1.0) / 4.0)
        .unwrap_or(default)
}

fn section_at(a: &Annotation, t: f64, duration: f64) -> At {
    for s in &a.sections {
        if t >= s.start_s && t < s.end_s {
            return At {
                kind: s.kind,
                start: s.start_s,
                end: s.end_s,
                jitter: rating(s.jitter, 0.4),
                flow: rating(s.flow, 0.5),
                harsh: rating(s.harshness, 0.3),
            };
        }
    }
    At {
        kind: Section::Groove,
        start: 0.0,
        end: duration,
        jitter: 0.4,
        flow: 0.5,
        harsh: 0.3,
    }
}

/// Length of an annotated track: end of the last section, else past the last drop.
pub fn duration_of(a: &Annotation) -> f64 {
    let sections = a.sections.iter().map(|s| s.end_s).fold(0.0, f64::max);
    let drops = a.drops.iter().copied().fold(0.0, f64::max);
    let breakdowns = a.breakdowns.iter().map(|b| b.end_s).fold(0.0, f64::max);
    let d = sections.max(drops + 20.0).max(breakdowns);
    if d > 1.0 { d } else { 180.0 }
}

/// Build the script for an annotation. `name` seeds the randomness (ghost notes, velocities).
pub fn build(a: &Annotation, name: &str) -> Script {
    let duration = duration_of(a);
    let mut rng = Rng::new(name);
    let bpm = a.bpm.filter(|b| *b > 1.0).unwrap_or(0.0) as f64;
    let period = if bpm > 0.0 { 60.0 / bpm } else { 0.5 };
    let origin = a.first_downbeat_s.unwrap_or(0.0);
    let dnb = bpm >= 150.0;

    // ---------------------------------------------------------------- events on a 16th grid
    let mut events: Vec<Event> = Vec::new();
    let sixteenth = period / 4.0;
    let mut step = ((0.0 - origin) / sixteenth).ceil() as i64;
    if bpm > 0.0 {
        loop {
            let t = origin + step as f64 * sixteenth;
            if t >= duration {
                break;
            }
            let at = section_at(a, t, duration);
            let pos = step.rem_euclid(16); // position in the bar, in 16ths
            let (kicks, snares, hats) = match at.kind {
                Section::Groove | Section::Drop => (1.0, 1.0, 1.0),
                Section::BuildUp => (0.6, 1.0, 1.0),
                Section::Intro => (0.0, 0.0, 0.7),
                Section::Breakdown => (0.0, 0.0, 0.25),
                Section::Outro => (0.3, 0.3, 0.5),
            };
            let vel = |r: &mut Rng| 0.65 + 0.35 * r.f();
            // Kicks: two-step for DnB (1 and the "and" of 3), four-on-the-floor otherwise.
            let kick_here = if dnb {
                pos == 0 || pos == 10
            } else {
                pos % 4 == 0
            };
            if kick_here && rng.f() < kicks {
                events.push(ev(EventKind::Kick, vel(&mut rng), t));
            }
            // Snares on 2 and 4, ghost notes with jitter, a roll in the last bars of a build-up.
            let progress = ((t - at.start) / (at.end - at.start).max(1e-6)) as f32;
            let roll = at.kind == Section::BuildUp && progress > 0.6;
            let snare_here = pos == 4 || pos == 12;
            let ghost = !snare_here && pos % 2 == 1 && rng.f() < 0.45 * at.jitter;
            let roll_hit = roll && pos % (if progress > 0.85 { 1 } else { 2 }) == 0;
            if (snare_here || ghost || roll_hit) && rng.f() < snares {
                let s = if ghost {
                    0.35 + 0.3 * rng.f()
                } else {
                    vel(&mut rng)
                };
                events.push(ev(EventKind::Snare, s, t));
            }
            // Hats: 8ths, 16ths when jittery.
            let hat_grid = if at.jitter > 0.6 { 1 } else { 2 };
            if pos % hat_grid == 0 && rng.f() < hats {
                events.push(ev(EventKind::Hat, 0.3 + 0.5 * rng.f(), t));
            }
            step += 1;
        }
    }

    // ---------------------------------------------------------------- structural events
    for &d in &a.drops {
        events.push(ev(EventKind::DropStart, 1.0, d));
        events.push(ev(EventKind::SubReturn, 0.9, d));
    }
    for w in a.sections.windows(2) {
        let (from, to) = (w[0].kind, w[1].kind);
        let t = w[1].start_s;
        if from != to {
            events.push(ev(EventKind::SectionChange { from, to }, 1.0, t));
        }
        match to {
            Section::Breakdown => events.push(ev(EventKind::BreakdownStart, 1.0, t)),
            Section::BuildUp => events.push(ev(EventKind::BuildUpStart, 1.0, t)),
            _ => {}
        }
    }
    events.sort_by(|x, y| x.time.total_cmp(&y.time));

    // ---------------------------------------------------------------- states per hop
    let dt = (1.0 / HOP_RATE) as f32;
    let n = (duration * HOP_RATE) as usize;
    let mut states = Vec::with_capacity(n);
    let mut f_bands = [Follow::default(); 7];
    let [mut f_loud, mut f_cent, mut f_roll, mut f_flat, mut f_width] = [Follow::default(); 5];
    let [
        mut f_jit,
        mut f_flow,
        mut f_harsh,
        mut f_rep,
        mut f_nov,
        mut f_ten,
    ] = [Follow::default(); 6];
    let mut ei = 0;
    let (mut kick, mut snare, mut hat) = (0.0f32, 0.0f32, 0.0f32);
    let (mut on_kick, mut on_snare, mut on_hat) = (0.0f32, 0.0f32, 0.0f32);
    let mut novelty_spike = 0.0f32;
    let mut sub_absent_for = 0.0f64;
    for i in 0..n {
        let t = (i + 1) as f64 / HOP_RATE;
        let decay = |x: f32, tau: f32| x * (-dt / tau).exp();
        kick = decay(kick, 0.09);
        snare = decay(snare, 0.07);
        hat = decay(hat, 0.03);
        on_kick = decay(on_kick, 0.015);
        on_snare = decay(on_snare, 0.015);
        on_hat = decay(on_hat, 0.012);
        novelty_spike = decay(novelty_spike, 0.8);
        while ei < events.len() && events[ei].time <= t {
            let e = events[ei];
            match e.kind {
                EventKind::Kick => {
                    kick = kick.max(e.strength);
                    on_kick = on_kick.max(e.strength);
                }
                EventKind::Snare => {
                    snare = snare.max(e.strength);
                    on_snare = on_snare.max(e.strength);
                }
                EventKind::Hat => {
                    hat = hat.max(e.strength);
                    on_hat = on_hat.max(e.strength);
                }
                EventKind::SectionChange { .. } => novelty_spike = 1.0,
                _ => {}
            }
            ei += 1;
        }

        let at = section_at(a, t, duration);
        let progress = ((t - at.start) / (at.end - at.start).max(1e-6)).clamp(0.0, 1.0) as f32;
        let sub_on = matches!(at.kind, Section::Groove | Section::Drop)
            || (at.kind == Section::Outro && progress < 0.5);
        if sub_on {
            sub_absent_for = 0.0;
        } else {
            sub_absent_for += dt as f64;
        }
        let loud = match at.kind {
            Section::Intro => 0.4,
            Section::Groove => 0.7,
            Section::BuildUp => 0.5 + 0.25 * progress,
            Section::Breakdown => 0.35,
            Section::Drop => 0.9,
            Section::Outro => 0.4 - 0.2 * progress,
        };
        let tension = match at.kind {
            Section::BuildUp => 0.2 + 0.8 * progress,
            Section::Breakdown => 0.2 + 0.2 * progress,
            Section::Drop => 0.3,
            _ => 0.1,
        };
        let bars_in = ((t - at.start) / (period * 4.0)) as f32;
        let repetition = (0.2 + 0.6 * (bars_in / 8.0).min(1.0)) * (1.0 - novelty_spike);

        let sub = if sub_on { 0.55 + 0.45 * kick } else { 0.05 };
        let band_values = [
            sub,
            0.15 + 0.85 * kick,
            0.2 + 0.6 * snare,
            0.3 + 0.4 * loud,
            0.1 + 0.5 * at.harsh + 0.3 * snare,
            0.1 + 0.8 * hat,
            0.05 + 0.6 * hat,
        ];
        let mut bands = [Envelope::default(); 7];
        for (k, b) in Band::ALL.into_iter().enumerate() {
            bands[b as usize] = f_bands[k].step(band_values[k], dt);
        }

        let (beat_phase, bar_phase, next_beat_at, tempo_conf) = if bpm > 0.0 {
            let beats = (t - origin) / period;
            let conf = match at.kind {
                Section::Breakdown => 0.9 - 0.4 * (sub_absent_for as f32 / 16.0).min(1.0),
                Section::Intro if at.jitter < 0.1 => 0.5,
                _ => 0.9,
            };
            (
                beats.rem_euclid(1.0) as f32,
                (beats / 4.0).rem_euclid(1.0) as f32,
                origin + (beats.floor() + 1.0) * period,
                conf,
            )
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };

        let width = 0.4 + 0.3 * at.flow;
        states.push(MusicState {
            time: t,
            frame: (i + 1) as u64,
            silent: false,
            bands,
            loudness: f_loud.step(loud + 0.1 * kick, dt),
            loudness_lufs: -30.0 + 22.0 * loud,
            sub_pitch_hz: if sub_on {
                45.0 + 10.0 * at.flow * ((t / (period * 8.0)) * std::f64::consts::TAU).sin() as f32
            } else {
                0.0
            },
            sub_pitch_conf: if sub_on { 0.8 } else { 0.0 },
            centroid: f_cent.step(0.3 + 0.3 * at.harsh + 0.2 * hat, dt),
            rolloff: f_roll.step(0.35 + 0.3 * at.harsh + 0.2 * hat, dt),
            flatness: f_flat.step(0.2 + 0.6 * at.harsh, dt),
            stereo_width: f_width.step(width, dt),
            onsets: osc_core::OnsetStrengths {
                kick: on_kick,
                snare: on_snare,
                hat: on_hat,
                broadband: on_kick.max(on_snare).max(on_hat),
            },
            tempo_bpm: bpm as f32,
            tempo_conf,
            half_time: a.half_time,
            beat_phase,
            bar_phase,
            downbeat_conf: tempo_conf,
            next_beat_at,
            jitter: f_jit.step(at.jitter, dt),
            flow: f_flow.step(at.flow, dt),
            harshness: f_harsh.step(at.harsh, dt),
            repetition: f_rep.step(repetition, dt),
            novelty: f_nov.step(novelty_spike, dt),
            tension: f_ten.step(tension, dt),
            section: at.kind,
            section_time: (t - at.start).max(0.0) as f32,
        });
    }

    Script {
        states,
        events,
        duration,
    }
}

/// Hybrid script (6c bridge): **real** analyser output for everything Phases 2–3 compute (bands,
/// loudness, tone, onsets, tempo, beat clock, percussive events), with the fields Phase 4 will compute
/// (`jitter`, `flow`, `harshness`, `repetition`, `novelty`, `tension`, `section`, `section_time`) and the
/// structural events (drops, sub returns, section changes) taken from the annotation's script.
pub fn hybrid(script: &Script, analysed: Vec<MusicState>, analysed_events: Vec<Event>) -> Script {
    let mut states = analysed;
    let mut j = 0;
    for s in states.iter_mut() {
        while j + 1 < script.states.len() && script.states[j + 1].time <= s.time {
            j += 1;
        }
        let Some(x) = script.states.get(j) else { break };
        s.jitter = x.jitter;
        s.flow = x.flow;
        s.harshness = x.harshness;
        s.repetition = x.repetition;
        s.novelty = x.novelty;
        s.tension = x.tension;
        s.section = x.section;
        s.section_time = x.section_time;
    }
    let mut events: Vec<Event> = analysed_events
        .into_iter()
        .filter(|e| hybrid_keeps(e.kind))
        .collect();
    events.extend(
        script
            .events
            .iter()
            .filter(|e| !e.kind.is_percussive())
            .copied(),
    );
    events.sort_by(|x, y| x.time.total_cmp(&y.time));
    let duration = states.last().map_or(script.duration, |s| s.time);
    Script {
        states,
        events,
        duration,
    }
}

/// Analysed event kinds a hybrid run keeps (the rest come from the annotation).
pub fn hybrid_keeps(kind: EventKind) -> bool {
    kind.is_percussive()
        || matches!(
            kind,
            EventKind::Silence
                | EventKind::Resume
                | EventKind::PatternHit { .. }
                | EventKind::Motif { .. }
                | EventKind::SweepStart { .. }
                | EventKind::SweepEnd
        )
}

/// Overlay the annotation-derived fields (what Phase 4 will compute) onto a real state at time `t`.
pub fn overlay(script: &Script, s: &mut MusicState, t: f64) {
    if script.states.is_empty() {
        return;
    }
    let i = ((t * HOP_RATE) as usize)
        .saturating_sub(1)
        .min(script.states.len() - 1);
    let x = &script.states[i];
    s.jitter = x.jitter;
    s.flow = x.flow;
    s.harshness = x.harshness;
    s.repetition = x.repetition;
    s.novelty = x.novelty;
    s.tension = x.tension;
    s.section = x.section;
    s.section_time = x.section_time;
}

/// The script's structural (non-percussive) events with `t0 < time ≤ t1`.
pub fn structural_events(script: &Script, t0: f64, t1: f64) -> Vec<Event> {
    script
        .events
        .iter()
        .filter(|e| !e.kind.is_percussive() && e.time > t0 && e.time <= t1)
        .copied()
        .collect()
}

fn ev(kind: EventKind, strength: f32, time: f64) -> Event {
    Event {
        kind,
        strength,
        time,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn example() -> Annotation {
        Annotation::load(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testdata/annotations/example.toml"
        )))
        .unwrap()
    }

    #[test]
    fn script_follows_the_annotation() {
        let a = example();
        let s = build(&a, "example");
        assert!((s.duration - 187.0).abs() < 1e-9);
        assert_eq!(s.states.len(), (187.0 * HOP_RATE) as usize);
        // Drops are in the events, and sections in the states.
        for &d in &a.drops {
            assert!(
                s.events
                    .iter()
                    .any(|e| e.kind == EventKind::DropStart && e.time == d)
            );
        }
        let at = |t: f64| &s.states[(t * HOP_RATE) as usize];
        assert_eq!(at(100.0).section, Section::Breakdown);
        assert_eq!(at(60.0).section, Section::Drop);
        // No kicks in a breakdown, kicks in a drop.
        let kicks_in = |a: f64, b: f64| {
            s.events
                .iter()
                .filter(|e| e.kind == EventKind::Kick && e.time >= a && e.time < b)
                .count()
        };
        assert_eq!(kicks_in(90.0, 120.0), 0);
        assert!(kicks_in(50.0, 80.0) > 35); // two-step: 2 kicks per bar, ~22 bars
        // Beat grid at 174 BPM.
        assert!((at(60.0).tempo_bpm - 174.0).abs() < 1e-6);
        assert!(
            at(60.0).next_beat_at > 60.0 && at(60.0).next_beat_at <= 60.0 + 60.0 / 174.0 + 1e-6
        );
    }

    #[test]
    fn deterministic() {
        let a = example();
        let x = build(&a, "example");
        let y = build(&a, "example");
        assert_eq!(x.states, y.states);
        assert_eq!(x.events, y.events);
    }
}
