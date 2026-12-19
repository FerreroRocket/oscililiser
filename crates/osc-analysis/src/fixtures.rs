//! Synthetic test signals with exact ground truth (PLAN §2.5).
//!
//! Pure and deterministic: the same sample rate always gives bit-identical audio (fixed-seed PRNG).
//! Audio is never committed (CLAUDE.md rule 7); tests generate it here, and `osc-lab gen-fixtures`
//! writes WAVs plus annotation TOMLs for manual inspection.
//!
//! All fixtures are stereo-interleaved `f32`, peak below 1.0.

use osc_core::{EventKind, Section};
use std::f64::consts::TAU;

/// A generated test signal and what an ideal analyser should report for it.
#[derive(Debug, Clone)]
pub struct Fixture {
    /// Short identifier, used as the file stem (`click_174`).
    pub name: &'static str,
    /// One-line description.
    pub description: &'static str,
    /// Sample rate. Hz.
    pub sample_rate: u32,
    /// Stereo-interleaved samples.
    pub samples: Vec<f32>,
    /// Exact expected outputs.
    pub truth: Truth,
}

impl Fixture {
    /// Length. Seconds.
    pub fn duration(&self) -> f64 {
        self.samples.len() as f64 / 2.0 / f64::from(self.sample_rate)
    }
}

/// A ground-truth onset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruthOnset {
    /// Onset time (start of the hit). Seconds.
    pub time: f64,
    /// `Kick`, `Snare`, `Hat` or `Onset` (anything else, e.g. clicks).
    pub kind: EventKind,
}

/// A ground-truth structural event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruthEvent {
    /// When. Seconds. For `Silence` this is when the signal stops, not when the hold time elapses.
    pub time: f64,
    /// Which event.
    pub kind: EventKind,
}

/// A ground-truth section span.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruthSection {
    /// Start. Seconds.
    pub start: f64,
    /// End. Seconds.
    pub end: f64,
    /// Which section.
    pub section: Section,
}

/// Exact expected analysis results for a fixture. Empty / `None` means "not applicable".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Truth {
    /// Tempo. BPM.
    pub bpm: Option<f32>,
    /// Time of the first downbeat (tempo is constant, so this fixes every beat). Seconds.
    pub first_downbeat: Option<f64>,
    /// Every percussive onset, time-sorted.
    pub onsets: Vec<TruthOnset>,
    /// Structural events, time-sorted.
    pub events: Vec<TruthEvent>,
    /// Sub fundamental as `(time s, Hz)` keypoints; linear interpolation between them is accurate
    /// to < 0.1 Hz. Empty when there is no pitched bass.
    pub sub_pitch: Vec<(f64, f32)>,
    /// Section spans, time-sorted.
    pub sections: Vec<TruthSection>,
}

impl Truth {
    /// Time of the first structural event of `kind`.
    pub fn event_time(&self, kind: EventKind) -> Option<f64> {
        self.events.iter().find(|e| e.kind == kind).map(|e| e.time)
    }

    /// Onset times of one kind.
    pub fn onset_times(&self, kind: EventKind) -> Vec<f64> {
        self.onsets
            .iter()
            .filter(|o| o.kind == kind)
            .map(|o| o.time)
            .collect()
    }

    /// Inter-onset intervals over all onsets. Seconds.
    pub fn iois(&self) -> Vec<f64> {
        self.onsets
            .windows(2)
            .map(|w| w[1].time - w[0].time)
            .collect()
    }
}

/// Every fixture, in a stable order.
pub fn all(sample_rate: u32) -> Vec<Fixture> {
    vec![
        click_174(sample_rate),
        jungle_170(sample_rate),
        halftime_174(sample_rate),
        amen_chopped(sample_rate),
        sub_glide(sample_rate),
        noise_riser(sample_rate),
        silence_drop(sample_rate),
    ]
}

// ------------------------------------------------------------------------------------------ building blocks

/// xorshift32: tiny, deterministic, good enough for noise.
struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Rng {
        Rng(seed.max(1))
    }
    /// Uniform in −1..1.
    fn noise(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32
    }
}

/// Mono buffer being composed; turned into stereo at the end.
struct Track {
    sr: f64,
    l: Vec<f32>,
    r: Vec<f32>,
}

impl Track {
    fn new(sr: u32, seconds: f64) -> Track {
        let n = (seconds * f64::from(sr)).round() as usize;
        Track {
            sr: f64::from(sr),
            l: vec![0.0; n],
            r: vec![0.0; n],
        }
    }

    fn index(&self, t: f64) -> usize {
        (t * self.sr).round() as usize
    }

    /// Add a centred (mono) one-shot starting at time `t`. The shot's last quarter fades out linearly,
    /// so truncating a decaying tail never adds a click of its own.
    fn add(&mut self, t: f64, shot: &[f32], gain: f32) {
        let start = self.index(t);
        let end = (start + shot.len()).min(self.l.len());
        let fade_start = shot.len() * 3 / 4;
        let fade_len = (shot.len() - fade_start).max(1) as f32;
        for (i, (j, &x)) in (start..end).zip(shot).enumerate() {
            let g = if i < fade_start {
                gain
            } else {
                gain * (1.0 - (i - fade_start) as f32 / fade_len)
            };
            self.l[j] += x * g;
            self.r[j] += x * g;
        }
    }

    fn into_fixture(self, name: &'static str, description: &'static str, truth: Truth) -> Fixture {
        let peak = self
            .l
            .iter()
            .chain(&self.r)
            .fold(0.0f32, |m, x| m.max(x.abs()));
        let scale = if peak > 0.95 { 0.95 / peak } else { 1.0 };
        let samples = self
            .l
            .iter()
            .zip(&self.r)
            .flat_map(|(l, r)| [l * scale, r * scale])
            .collect();
        Fixture {
            name,
            description,
            sample_rate: self.sr as u32,
            samples,
            truth,
        }
    }
}

/// Kick: sine sweeping 150 → 45 Hz with an exponential decay, plus a 2 ms click.
fn kick(sr: f64) -> Vec<f32> {
    let n = (0.45 * sr) as usize;
    let mut phase = 0.0f64;
    (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            let f = 45.0 + 105.0 * (-t / 0.03).exp();
            phase += TAU * f / sr;
            let body = phase.sin() * (-t / 0.09).exp();
            let click = if t < 0.002 {
                0.3 * (1.0 - t / 0.002)
            } else {
                0.0
            };
            (body + click) as f32
        })
        .collect()
}

/// Snare: 190 Hz body plus high-passed noise.
fn snare(sr: f64, rng: &mut Rng) -> Vec<f32> {
    let n = (0.35 * sr) as usize;
    let mut prev = 0.0f32;
    (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            let body = 0.5 * (TAU * 190.0 * t).sin() * (-t / 0.04).exp();
            let w = rng.noise();
            let hp = w - prev; // first difference: crude high-pass, brightens the noise
            prev = w;
            (body + 0.45 * f64::from(hp) * (-t / 0.07).exp()) as f32
        })
        .collect()
}

/// Closed hat: doubly differentiated noise, 15 ms decay.
fn hat(sr: f64, rng: &mut Rng) -> Vec<f32> {
    let n = (0.10 * sr) as usize;
    let (mut p1, mut p2) = (0.0f32, 0.0f32);
    (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            let w = rng.noise();
            let d1 = w - p1;
            let d2 = d1 - p2;
            p1 = w;
            p2 = d1;
            (0.25 * f64::from(d2) * (-t / 0.015).exp()) as f32
        })
        .collect()
}

/// Metronome click: 1.5 kHz sine, 5 ms decay.
fn click(sr: f64) -> Vec<f32> {
    let n = (0.05 * sr) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            ((TAU * 1500.0 * t).sin() * (-t / 0.005).exp()) as f32
        })
        .collect()
}

/// Phase-continuous sine following `freq(t)`, with gain `amp(t)`, written into `[t0, t1)`.
fn add_sine(tr: &mut Track, t0: f64, t1: f64, freq: impl Fn(f64) -> f64, amp: impl Fn(f64) -> f64) {
    let (a, b) = (tr.index(t0), tr.index(t1).min(tr.l.len()));
    let mut phase = 0.0f64;
    for j in a..b {
        let t = j as f64 / tr.sr;
        phase += TAU * freq(t) / tr.sr;
        let x = (phase.sin() * amp(t)) as f32;
        tr.l[j] += x;
        tr.r[j] += x;
    }
}

/// Linear fade-in/out envelope of `fade` seconds inside `[t0, t1]`.
fn fade(t: f64, t0: f64, t1: f64, fade: f64) -> f64 {
    ((t - t0) / fade).min((t1 - t) / fade).clamp(0.0, 1.0)
}

fn beat_s(bpm: f64) -> f64 {
    60.0 / bpm
}

/// Place a drum pattern. `hits` are `(position in 16ths within the bar, kind, gain)`.
fn place_bars(
    tr: &mut Track,
    rng: &mut Rng,
    t0: f64,
    bpm: f64,
    bars: usize,
    pattern: impl Fn(usize) -> Vec<(f64, EventKind, f32)>,
    onsets: &mut Vec<TruthOnset>,
) {
    let sixteenth = beat_s(bpm) / 4.0;
    let kick_shot = kick(tr.sr);
    for bar in 0..bars {
        let bar_t = t0 + bar as f64 * 16.0 * sixteenth;
        for (pos, kind, gain) in pattern(bar) {
            let t = bar_t + pos * sixteenth;
            let shot = match kind {
                EventKind::Kick => kick_shot.clone(),
                EventKind::Snare => snare(tr.sr, rng),
                EventKind::Hat => hat(tr.sr, rng),
                _ => click(tr.sr),
            };
            tr.add(t, &shot, gain);
            onsets.push(TruthOnset { time: t, kind });
        }
    }
    onsets.sort_by(|a, b| a.time.total_cmp(&b.time));
}

// ------------------------------------------------------------------------------------------ fixtures

/// 174 BPM metronome clicks, 20 s, first click at 0.25 s.
pub fn click_174(sample_rate: u32) -> Fixture {
    const BPM: f64 = 174.0;
    let t0 = 0.25;
    let mut tr = Track::new(sample_rate, 20.0);
    let shot = click(tr.sr);
    let mut onsets = Vec::new();
    let mut t = t0;
    while t + 0.03 < 20.0 {
        tr.add(t, &shot, 0.8);
        onsets.push(TruthOnset {
            time: t,
            kind: EventKind::Onset,
        });
        t += beat_s(BPM);
    }
    tr.into_fixture(
        "click_174",
        "174 BPM click track (1.5 kHz clicks on every beat)",
        Truth {
            bpm: Some(BPM as f32),
            first_downbeat: Some(t0),
            onsets,
            ..Default::default()
        },
    )
}

/// 174 BPM half-time groove, 16 bars: kick on 1, snare on 3, hats on every 8th. The groove is felt
/// at 87 BPM, but the tactus (what the beat clock should report) is 174, with `half_time` set.
pub fn halftime_174(sample_rate: u32) -> Fixture {
    const BPM: f64 = 174.0;
    let t0 = 0.3;
    let bars = 16;
    let len = t0 + bars as f64 * 4.0 * beat_s(BPM);
    let mut tr = Track::new(sample_rate, len);
    let mut rng = Rng::new(0x4a1f_0174);
    let mut onsets = Vec::new();
    place_bars(
        &mut tr,
        &mut rng,
        t0,
        BPM,
        bars,
        |_| {
            let mut v = vec![
                (0.0, EventKind::Kick, 0.9),
                (8.0, EventKind::Snare, 0.9),
                (11.0, EventKind::Kick, 0.6),
            ];
            for i in (2..16).step_by(2) {
                if i != 8 {
                    v.push((i as f64, EventKind::Hat, 0.35));
                }
            }
            v
        },
        &mut onsets,
    );
    tr.into_fixture(
        "halftime_174",
        "174 BPM half-time: kick on 1, snare on 3, 8th hats",
        Truth {
            bpm: Some(BPM as f32),
            first_downbeat: Some(t0),
            onsets,
            ..Default::default()
        },
    )
}

/// 170 BPM two-step kick + snare (kick on 1 and the "and" of 3, snare on 2 and 4), 16 bars.
pub fn jungle_170(sample_rate: u32) -> Fixture {
    const BPM: f64 = 170.0;
    let t0 = 0.25;
    let bars = 16;
    let len = t0 + bars as f64 * 4.0 * beat_s(BPM);
    let mut tr = Track::new(sample_rate, len);
    let mut rng = Rng::new(0x5eed_0170);
    let mut onsets = Vec::new();
    place_bars(
        &mut tr,
        &mut rng,
        t0,
        BPM,
        bars,
        |_| {
            vec![
                (0.0, EventKind::Kick, 0.9),
                (4.0, EventKind::Snare, 0.8),
                (10.0, EventKind::Kick, 0.8),
                (12.0, EventKind::Snare, 0.8),
            ]
        },
        &mut onsets,
    );
    tr.into_fixture(
        "jungle_170",
        "170 BPM two-step: kick on 1 and 3-and, snare on 2 and 4",
        Truth {
            bpm: Some(BPM as f32),
            first_downbeat: Some(t0),
            onsets,
            ..Default::default()
        },
    )
}

/// 172 BPM two-step with 8th hats, 24 bars, plus a distinctive "zap" (a 3.2 → 0.9 kHz chirp with a
/// square-ish timbre, 120 ms) on the 7th 16th of every second bar. Not in [`all`]: used by the Phase 8
/// motif test. Returns the fixture; its `Onset` truth onsets are the zap times.
pub fn drums_with_zap(sample_rate: u32) -> Fixture {
    const BPM: f64 = 172.0;
    let t0 = 0.25;
    let bars = 24;
    let len = t0 + bars as f64 * 4.0 * beat_s(BPM) + 0.5;
    let mut tr = Track::new(sample_rate, len);
    let mut rng = Rng::new(0x5eed_0172);
    let mut onsets = Vec::new();
    place_bars(
        &mut tr,
        &mut rng,
        t0,
        BPM,
        bars,
        |_| {
            let mut v = vec![
                (0.0, EventKind::Kick, 0.9),
                (4.0, EventKind::Snare, 0.8),
                (10.0, EventKind::Kick, 0.8),
                (12.0, EventKind::Snare, 0.8),
            ];
            v.extend((0..8).map(|i| (2.0 * i as f64, EventKind::Hat, 0.5)));
            v
        },
        &mut onsets,
    );
    let sixteenth = beat_s(BPM) / 4.0;
    let mut zaps = Vec::new();
    for bar in (1..bars).step_by(2) {
        let t = t0 + (bar as f64 * 16.0 + 7.0) * sixteenth;
        let (sr, n) = (tr.sr, (0.12 * tr.sr) as usize);
        let mut phase = 0.0f64;
        let shot: Vec<f32> = (0..n)
            .map(|i| {
                let u = i as f64 / sr;
                phase += TAU * (900.0 + 2300.0 * (-u / 0.03).exp()) / sr;
                let sq = phase.sin() + phase.sin().powi(3) * 0.8 + (3.0 * phase).sin() * 0.3;
                (0.5 * sq * (-u / 0.05).exp()) as f32
            })
            .collect();
        tr.add(t, &shot, 0.8);
        zaps.push(TruthOnset {
            time: t,
            kind: EventKind::Onset,
        });
    }
    tr.into_fixture(
        "drums_with_zap",
        "172 BPM two-step with a recurring chirp every second bar",
        Truth {
            bpm: Some(BPM as f32),
            first_downbeat: Some(t0),
            onsets: zaps,
            ..Default::default()
        },
    )
}

/// Amen-like chopped break at 170 BPM, 16 bars: 3 bars of a straight amen-style pattern then a chopped bar
/// with ghost snares, 32nd-note rolls and off-grid flams (known IOIs). Hats on every 8th.
pub fn amen_chopped(sample_rate: u32) -> Fixture {
    const BPM: f64 = 170.0;
    let t0 = 0.25;
    let bars = 16;
    let len = t0 + bars as f64 * 4.0 * beat_s(BPM);
    let mut tr = Track::new(sample_rate, len);
    let mut rng = Rng::new(0xa3e9_0170);
    let mut onsets = Vec::new();
    use EventKind::{Hat, Kick, Snare};
    place_bars(
        &mut tr,
        &mut rng,
        t0,
        BPM,
        bars,
        |bar| {
            let mut hits: Vec<(f64, EventKind, f32)> = if bar % 4 == 3 {
                // Chopped: 32nd rolls (x.5), a flam (+0.25) and ghost notes.
                vec![
                    (0.0, Kick, 0.9),
                    (2.0, Kick, 0.8),
                    (4.0, Snare, 0.8),
                    (6.5, Snare, 0.35),
                    (7.0, Snare, 0.5),
                    (9.0, Snare, 0.8),
                    (10.0, Kick, 0.8),
                    (12.0, Snare, 0.8),
                    (13.5, Snare, 0.4),
                    (14.0, Snare, 0.6),
                    (14.5, Snare, 0.5),
                    (15.0, Snare, 0.7),
                    (15.25, Snare, 0.4),
                ]
            } else {
                vec![
                    (0.0, Kick, 0.9),
                    (2.0, Kick, 0.8),
                    (4.0, Snare, 0.8),
                    (7.0, Snare, 0.45),
                    (9.0, Snare, 0.5),
                    (10.0, Kick, 0.8),
                    (11.0, Kick, 0.7),
                    (12.0, Snare, 0.8),
                    (15.0, Snare, 0.45),
                ]
            };
            // Hats on 8ths where there is no snare.
            for p in (0..16).step_by(2).map(f64::from) {
                if !hits.iter().any(|h| h.0 == p && h.1 == Snare) {
                    hits.push((p, Hat, 0.5));
                }
            }
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            hits
        },
        &mut onsets,
    );
    tr.into_fixture(
        "amen_chopped",
        "170 BPM amen-style break; every 4th bar chopped with 32nd rolls, a flam and ghost notes",
        Truth {
            bpm: Some(BPM as f32),
            first_downbeat: Some(t0),
            onsets,
            ..Default::default()
        },
    )
}

/// Pitch of [`sub_glide`] at time `t`: 40 Hz for 2 s, an exponential glide to 80 Hz over 8 s, then 80 Hz.
pub fn sub_glide_hz(t: f64) -> f64 {
    let u = ((t - 2.0) / 8.0).clamp(0.0, 1.0);
    40.0 * 2f64.powf(u)
}

/// A pure sine sub: 40 Hz → 80 Hz exponential glide (one octave), 12 s.
pub fn sub_glide(sample_rate: u32) -> Fixture {
    let mut tr = Track::new(sample_rate, 12.0);
    add_sine(&mut tr, 0.0, 12.0, sub_glide_hz, |t| {
        0.6 * fade(t, 0.0, 12.0, 0.01)
    });
    let sub_pitch = (0..=120)
        .map(|i| {
            let t = f64::from(i) * 0.1;
            (t, sub_glide_hz(t) as f32)
        })
        .collect();
    tr.into_fixture(
        "sub_glide",
        "Sine sub: 2 s at 40 Hz, exponential glide to 80 Hz over 8 s, 2 s at 80 Hz",
        Truth {
            sub_pitch,
            ..Default::default()
        },
    )
}

/// A white-noise riser: 10 s of noise rising from −40 dB to −6 dB while a one-pole high-pass sweeps
/// 100 Hz → 8 kHz, then 2 s of silence.
pub fn noise_riser(sample_rate: u32) -> Fixture {
    let mut tr = Track::new(sample_rate, 12.0);
    let mut rng = Rng::new(0x0715_e000);
    let end = tr.index(10.0);
    let (mut prev_in, mut prev_out) = (0.0f64, 0.0f64);
    for j in 0..end {
        let t = j as f64 / tr.sr;
        let u = t / 10.0;
        let cutoff = 100.0 * 80f64.powf(u);
        let rc = 1.0 / (TAU * cutoff);
        let alpha = rc / (rc + 1.0 / tr.sr);
        let x = f64::from(rng.noise());
        let y = alpha * (prev_out + x - prev_in);
        prev_in = x;
        prev_out = y;
        let gain_db = -40.0 + 34.0 * u;
        let g = 10f64.powf(gain_db / 20.0) * fade(t, 0.0, 10.0, 0.005);
        // Slight decorrelation between channels so the riser has some width, like real ones.
        let n2 = f64::from(rng.noise()) * 0.15;
        tr.l[j] = ((y + n2 * y.abs()) * g) as f32;
        tr.r[j] = ((y - n2 * y.abs()) * g) as f32;
    }
    tr.into_fixture(
        "noise_riser",
        "White-noise riser: 10 s, −40 → −6 dB, high-pass sweeping 100 Hz → 8 kHz, then 2 s silence",
        Truth {
            events: vec![
                TruthEvent {
                    time: 0.0,
                    kind: EventKind::BuildUpStart,
                },
                TruthEvent {
                    time: 10.0,
                    kind: EventKind::Silence,
                },
            ],
            sections: vec![TruthSection {
                start: 0.0,
                end: 10.0,
                section: Section::BuildUp,
            }],
            ..Default::default()
        },
    )
}

/// 174 BPM: 4 bars of kick + snare + 45 Hz sub, 2 bars of digital silence, then 4 bars of the drop
/// (same groove, sub returns at 55 Hz).
pub fn silence_drop(sample_rate: u32) -> Fixture {
    const BPM: f64 = 174.0;
    let bar = 4.0 * beat_s(BPM);
    let t0 = 0.0;
    let t_silence = t0 + 4.0 * bar;
    let t_drop = t_silence + 2.0 * bar;
    let t_end = t_drop + 4.0 * bar;
    let mut tr = Track::new(sample_rate, t_end);
    let mut rng = Rng::new(0xd209_0174);
    let mut onsets = Vec::new();
    let groove = |_| {
        vec![
            (0.0, EventKind::Kick, 0.8),
            (4.0, EventKind::Snare, 0.7),
            (10.0, EventKind::Kick, 0.7),
            (12.0, EventKind::Snare, 0.7),
        ]
    };
    place_bars(&mut tr, &mut rng, t0, BPM, 4, groove, &mut onsets);
    place_bars(&mut tr, &mut rng, t_drop, BPM, 4, groove, &mut onsets);
    // Drum tails must not leak into the silent bars: hard-cut everything there. The last hit is a
    // snare ¼ bar before the silence, so the cut only trims a tail already ~40 dB down.
    let (a, b) = (tr.index(t_silence), tr.index(t_drop));
    tr.l[a..b].fill(0.0);
    tr.r[a..b].fill(0.0);
    add_sine(
        &mut tr,
        t0,
        t_silence,
        |_| 45.0,
        |t| 0.4 * fade(t, t0, t_silence, 0.005),
    );
    add_sine(
        &mut tr,
        t_drop,
        t_end,
        |_| 55.0,
        |t| 0.5 * fade(t, t_drop, t_end, 0.005),
    );
    let mut sub_pitch = Vec::new();
    sub_pitch.extend([(t0, 45.0), (t_silence, 45.0)]);
    sub_pitch.extend([(t_drop, 55.0), (t_end, 55.0)]);
    let ev = |time, kind| TruthEvent { time, kind };
    tr.into_fixture(
        "silence_drop",
        "174 BPM: 4 bars groove with 45 Hz sub, 2 bars silence, 4 bars drop with 55 Hz sub",
        Truth {
            bpm: Some(BPM as f32),
            first_downbeat: Some(t0),
            onsets,
            events: vec![
                ev(t_silence, EventKind::Silence),
                ev(t_drop, EventKind::Resume),
                ev(t_drop, EventKind::SubReturn),
                ev(t_drop, EventKind::DropStart),
            ],
            sub_pitch,
            sections: vec![
                TruthSection {
                    start: t0,
                    end: t_silence,
                    section: Section::Groove,
                },
                TruthSection {
                    start: t_silence,
                    end: t_drop,
                    section: Section::Breakdown,
                },
                TruthSection {
                    start: t_drop,
                    end: t_end,
                    section: Section::Drop,
                },
            ],
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_are_deterministic_and_in_range() {
        for (a, b) in all(48_000).into_iter().zip(all(48_000)) {
            assert_eq!(a.samples, b.samples, "{} is not deterministic", a.name);
            assert_eq!(a.samples.len() % 2, 0);
            let peak = a.samples.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.1 && peak < 1.0, "{}: peak {peak}", a.name);
            assert!(a.truth.onsets.windows(2).all(|w| w[0].time <= w[1].time));
        }
    }

    #[test]
    fn click_track_iois_are_exact() {
        let fx = click_174(48_000);
        let beat = 60.0 / 174.0;
        assert!(fx.truth.iois().iter().all(|d| (d - beat).abs() < 1e-9));
    }

    #[test]
    fn amen_has_off_grid_iois() {
        let fx = amen_chopped(48_000);
        let sixteenth = 60.0 / 170.0 / 4.0;
        let off_grid = fx
            .truth
            .onsets
            .iter()
            .filter(|o| {
                let p = (o.time - 0.25) / sixteenth;
                (p - p.round()).abs() > 0.1
            })
            .count();
        // 4 chopped bars × 4 off-grid hits (6.5, 13.5, 14.5, 15.25).
        assert_eq!(off_grid, 16);
    }

    #[test]
    fn sub_glide_spans_one_octave() {
        assert_eq!(sub_glide_hz(0.0), 40.0);
        assert_eq!(sub_glide_hz(12.0), 80.0);
        assert!((sub_glide_hz(6.0) - 40.0 * 2f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn silence_is_digital_silence() {
        let fx = silence_drop(48_000);
        let t_s = fx.truth.event_time(EventKind::Silence).unwrap();
        let t_d = fx.truth.event_time(EventKind::Resume).unwrap();
        let sr = 48_000.0;
        let a = (t_s * sr).round() as usize + 1;
        let b = (t_d * sr).round() as usize - 1;
        assert!(fx.samples[2 * a..2 * b].iter().all(|&x| x == 0.0));
    }
}
