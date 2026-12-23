//! A synthetic song: MusicState at 190 Hz with events, driven into the Conductor frame by frame.
#![allow(dead_code)]

use osc_cathedral::{Conductor, Controls, Input};
use osc_core::cathedral::CathedralState;
use osc_core::config::CathedralLook;
use osc_core::{Config, Event, EventKind, MusicState, Section, VoiceFrame};

pub const HOP: f64 = 1.0 / 190.0;

pub fn config() -> Config {
    toml::from_str(include_str!("../../../../config/default.toml")).unwrap()
}

/// The same show in either look; the classic one moves as in release 0.5.0.
pub fn config_in(look: CathedralLook) -> Config {
    let mut c = config();
    c.cathedral.look = look;
    c
}

/// Sections and their length in bars.
pub const ARRANGEMENT: [(Section, u32); 7] = [
    (Section::Intro, 16),
    (Section::BuildUp, 8),
    (Section::Drop, 32),
    (Section::Breakdown, 16),
    (Section::BuildUp, 8),
    (Section::Drop, 32),
    (Section::Outro, 16),
];

pub struct Song {
    pub bpm: f32,
    pub states: Vec<MusicState>,
    pub events: Vec<Event>,
    pub drops: Vec<f64>,
    pub length: f64,
    /// Drops are reported this long after they hit. s.
    pub drop_lag: f64,
}

impl Song {
    pub fn bar(&self) -> f64 {
        4.0 * 60.0 / f64::from(self.bpm)
    }

    pub fn section_at(&self, arrangement: &[(Section, u32)], t: f64) -> (Section, f64, f64) {
        let mut start = 0.0;
        for &(s, bars) in arrangement {
            let end = start + f64::from(bars) * self.bar();
            if t < end {
                return (s, start, end);
            }
            start = end;
        }
        (Section::Outro, start, start + 1.0)
    }
}

pub fn song(bpm: f32, arrangement: &[(Section, u32)]) -> Song {
    let mut s = Song {
        bpm,
        states: Vec::new(),
        events: Vec::new(),
        drops: Vec::new(),
        length: 0.0,
        drop_lag: 0.0,
    };
    let period = 60.0 / f64::from(bpm);
    s.length = arrangement.iter().map(|x| f64::from(x.1)).sum::<f64>() * s.bar();
    let mut ev = |kind, strength, time| {
        s.events.push(Event {
            kind,
            strength,
            time,
        })
    };
    let mut start = 0.0;
    let mut from = Section::Intro;
    let dnb = bpm > 150.0;
    for &(sec, bars) in arrangement {
        if sec != from {
            ev(EventKind::SectionChange { from, to: sec }, 1.0, start);
        }
        match sec {
            Section::Drop => {
                ev(EventKind::DropStart, 1.0, start);
                ev(EventKind::SubReturn, 0.9, start);
                s.drops.push(start);
            }
            Section::BuildUp => ev(EventKind::BuildUpStart, 1.0, start),
            Section::Breakdown => ev(EventKind::BreakdownStart, 1.0, start),
            _ => {}
        }
        for step in 0..bars * 16 {
            let t = start + f64::from(step) * period / 4.0;
            let pos = step % 16;
            let drums = matches!(sec, Section::Drop | Section::Groove);
            let kick = if dnb {
                pos == 0 || pos == 10
            } else {
                pos % 4 == 0
            };
            if kick && (drums || sec == Section::BuildUp) {
                ev(EventKind::Kick, 0.9, t);
            }
            let roll = sec == Section::BuildUp && step > bars * 8 && pos % 2 == 0;
            if (pos == 4 || pos == 12) && (drums || sec == Section::BuildUp) || roll {
                ev(EventKind::Snare, 0.8, t);
            }
            if pos % 2 == 0 && sec != Section::Breakdown {
                ev(EventKind::Hat, 0.5, t);
            }
            if sec == Section::Breakdown && pos == 0 {
                ev(EventKind::Onset, 0.6, t);
            }
        }
        start += f64::from(bars) * period * 4.0;
        from = sec;
    }
    s.events.sort_by(|a, b| a.time.total_cmp(&b.time));

    let n = (s.length / HOP) as usize;
    for i in 0..n {
        let t = (i + 1) as f64 * HOP;
        let (sec, a, b) = s.section_at(arrangement, t);
        let progress = ((t - a) / (b - a)) as f32;
        let loud = match sec {
            Section::Intro => 0.35,
            Section::Groove => 0.7,
            Section::BuildUp => 0.45 + 0.3 * progress,
            Section::Breakdown => 0.3,
            Section::Drop => 0.92,
            Section::Outro => 0.3 - 0.15 * progress,
        };
        let beats = t / period;
        let mut m = MusicState {
            time: t,
            frame: i as u64 + 1,
            tempo_bpm: bpm,
            tempo_conf: 0.95,
            beat_phase: beats.fract() as f32,
            bar_phase: (beats / 4.0).fract() as f32,
            downbeat_conf: 0.9,
            next_beat_at: (beats.floor() + 1.0) * period,
            section: sec,
            section_time: (t - a) as f32,
            ..Default::default()
        };
        m.loudness.slow = loud;
        m.loudness.fast = loud;
        for (k, band) in m.bands.iter_mut().enumerate() {
            let pulse = (1.0 - beats.fract() as f32).powi(3);
            band.fast = (loud * (0.5 + 0.5 * pulse) * if k < 2 { 1.0 } else { 0.7 }).min(1.0);
        }
        m.tension.fast = match sec {
            Section::BuildUp => 0.2 + 0.8 * progress,
            _ => 0.15,
        };
        m.flow.slow = if sec == Section::Breakdown { 0.8 } else { 0.4 };
        m.jitter.slow = if sec == Section::Drop { 0.6 } else { 0.3 };
        m.harshness.slow = if sec == Section::Drop { 0.55 } else { 0.2 };
        m.repetition.slow = 0.6;
        s.states.push(m);
    }
    s
}

/// One rendered frame.
pub struct Frame {
    pub t: f64,
    pub state: CathedralState,
    pub look: &'static str,
    pub theme: String,
}

/// Play the song at `fps`. `tweak` may change the controls before each frame.
pub fn play(
    song: &Song,
    conductor: &mut Conductor,
    fps: f64,
    mut tweak: impl FnMut(f64, &mut Controls),
) -> Vec<Frame> {
    let voices = VoiceFrame::default();
    let mut out = Vec::new();
    let (mut ei, mut i) = (0, 1u32);
    let told = |e: &Event| {
        let lag = if e.kind == EventKind::DropStart {
            song.drop_lag
        } else {
            0.0
        };
        e.time + lag
    };
    let mut events = song.events.clone();
    events.sort_by(|a, b| told(a).total_cmp(&told(b)));
    loop {
        let t = f64::from(i) / fps;
        if t >= song.length {
            break;
        }
        let hop = (((t / HOP) as usize).max(1) - 1).min(song.states.len() - 1);
        let from = ei;
        while ei < events.len() && told(&events[ei]) <= t {
            ei += 1;
        }
        let mut c = conductor.controls();
        tweak(t, &mut c);
        conductor.set_controls(c);
        let state = conductor.update(&Input {
            time: t,
            dt: (1.0 / fps) as f32,
            state: &song.states[hop],
            events: &events[from..ei],
            voices: &voices,
            eye: [0.0, 1.7, -8.0],
        });
        let (look, theme) = conductor.playing();
        out.push(Frame {
            t,
            state,
            look,
            theme: format!("{theme:?}"),
        });
        i += 1;
    }
    out
}
