//! `osc-lab latency` (Phase 10A): how late do the visuals react?
//!
//! 1. **Analysis report lag** per event kind: the stream time of the hop that emits an event (the
//!    `MusicState::time` it comes back with) minus `event.time`. On the reference tracks, and on the
//!    synthetic fixtures, where the true hit time is known too (so the total lag from the real hit is
//!    reported as well, and the error of `event.time` itself).
//! 2. **Director attack lag**: a scripted hit is delivered to the Director the way the live app does it
//!    (in the first frame whose stream time has reached the hit's report time, using the median report
//!    lag measured in 1), and we find the frame where its visual response peaks. Spawned elements are
//!    weighted by the renderer's own envelope (`Elements::envelope`), so a spawn stamped in the past
//!    shows how much of its attack is skipped.
//!
//! The capture / ring / triple-buffer / present stages can't be measured offline; see docs/history/PHASE10A.md.

use crate::wav;
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::scene::SpawnKind;
use osc_core::{Config, Envelope, Event, EventKind, MusicState, SceneParams, Section};
use osc_director::Director;
use osc_render::elements::Elements;
use std::path::Path;

/// Lags (seconds) per event lane.
type Lags = Vec<Vec<f64>>;

fn new_lags() -> Lags {
    vec![Vec::new(); EventKind::NAMES.len()]
}

/// Run the analyser over stereo-interleaved `samples` one hop at a time. Returns every event with the
/// stream time of the hop that reported it.
fn analyse(config: &Config, sample_rate: u32, samples: &[f32]) -> Vec<(Event, f64)> {
    let mut a = Analyzer::new(sample_rate, config);
    let hop = a.hop_size();
    let mut out = Vec::new();
    for block in samples.chunks(2 * hop) {
        let (state, events) = a.process(block);
        out.extend(events.into_iter().map(|e| (e, state.time)));
    }
    out
}

fn stats(v: &[f64]) -> Option<(f64, f64, f64)> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let q = |p: f64| s[((s.len() - 1) as f64 * p).round() as usize];
    Some((q(0.5), q(0.9), s[s.len() - 1]))
}

fn print_lags(title: &str, lags: &Lags) {
    println!("\n### {title}\n");
    println!("| kind | n | median ms | p90 ms | max ms |");
    println!("|---|---:|---:|---:|---:|");
    for (lane, v) in lags.iter().enumerate() {
        if let Some((m, p, x)) = stats(v) {
            println!(
                "| {} | {} | {:.1} | {:.1} | {:.1} |",
                EventKind::NAMES[lane],
                v.len(),
                1e3 * m,
                1e3 * p,
                1e3 * x
            );
        }
    }
}

/// Measure everything. `audio`: folder of reference tracks (`*.wav`, `*.flac`); `seconds`: analyse at most
/// this much of each track.
pub fn run(config: &Config, audio: Option<&Path>, seconds: Option<f64>, fps: f64) -> Result<()> {
    println!("# osc-lab latency\n");
    println!(
        "Report lag = MusicState::time of the emitting hop − event.time. hop = {} samples @48 kHz.",
        config.analysis.hop_size
    );

    // ---- synthetic fixtures: report lag, plus error against the true hit times
    let mut fx_lags = new_lags();
    let mut true_lags = new_lags();
    let mut time_err = new_lags();
    for fx in osc_analysis::fixtures::all(48_000)
        .into_iter()
        .filter(|f| matches!(f.name, "click_174" | "jungle_170" | "amen_chopped"))
    {
        let evs = analyse(config, fx.sample_rate, &fx.samples);
        for (e, at) in &evs {
            fx_lags[e.kind.lane()].push(at - e.time);
        }
        // Each true onset ↔ the nearest detected event of its kind within 50 ms.
        for o in &fx.truth.onsets {
            let best = evs
                .iter()
                .filter(|(e, _)| e.kind == o.kind && (e.time - o.time).abs() < 0.05)
                .min_by(|a, b| {
                    (a.0.time - o.time)
                        .abs()
                        .total_cmp(&(b.0.time - o.time).abs())
                });
            if let Some((e, at)) = best {
                true_lags[o.kind.lane()].push(at - o.time);
                time_err[o.kind.lane()].push(e.time - o.time);
            }
        }
        println!("fixture {}: {} events", fx.name, evs.len());
    }
    print_lags(
        "Report lag, synthetic fixtures (click_174, jungle_170, amen_chopped)",
        &fx_lags,
    );
    print_lags(
        "Total analysis lag from the TRUE hit (fixtures): report time − true onset",
        &true_lags,
    );
    print_lags(
        "event.time error (fixtures): event.time − true onset (≈0 = well calibrated)",
        &time_err,
    );

    // ---- reference tracks
    let mut track_lags = new_lags();
    if let Some(dir) = audio {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .with_context(|| format!("reading {}", dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("wav") || x.eq_ignore_ascii_case("flac")
                })
            })
            .collect();
        files.sort();
        for f in files {
            let mut a = wav::read(&f)?;
            if let Some(s) = seconds {
                let n = (s * f64::from(a.sample_rate)) as usize * 2;
                a.samples.truncate(n);
            }
            let evs = analyse(config, a.sample_rate, &a.samples);
            let mut mine = new_lags();
            for (e, at) in &evs {
                mine[e.kind.lane()].push(at - e.time);
                track_lags[e.kind.lane()].push(at - e.time);
            }
            let name = f.file_stem().unwrap_or_default().to_string_lossy();
            let show = |k: EventKind| {
                stats(&mine[k.lane()])
                    .map(|(m, _, _)| format!("{:.0}", 1e3 * m))
                    .unwrap_or_else(|| "-".into())
            };
            println!(
                "track {name}: {} events; median ms kick {} snare {} hat {} onset {} pattern {} motif {} sweep {}",
                evs.len(),
                show(EventKind::Kick),
                show(EventKind::Snare),
                show(EventKind::Hat),
                show(EventKind::Onset),
                show(EventKind::PatternHit { stream: 0 }),
                show(EventKind::Motif { id: 0 }),
                show(EventKind::SweepStart { rising: true }),
            );
        }
        print_lags("Report lag, reference tracks (all pooled)", &track_lags);
    }

    // ---- director attack lag
    let lag_of = |k: EventKind| {
        let src = if track_lags[k.lane()].is_empty() {
            &fx_lags
        } else {
            &track_lags
        };
        stats(&src[k.lane()]).map_or(0.0, |s| s.0)
    };
    println!("\n### Director + renderer attack lag ({fps:.0} fps)\n");
    println!(
        "A hit at stream time t is delivered in the first frame ≥ t + median report lag (live: the frame clock \
         runs at the latest analysed time). Peak = frame where the response is largest. \
         first-frame = share of the response's full peak shown in the delivery frame.\n"
    );
    println!(
        "| response | report lag ms | hit → peak ms | delivery → peak frames | first-frame % of full |"
    );
    println!("|---|---:|---:|---:|---:|");
    for r in RESPONSES {
        let lag = lag_of(r.kind);
        let m = attack(config, r, lag, fps);
        println!(
            "| {} | {:.1} | {:.1} | {:.1} | {:.0} |",
            r.name,
            1e3 * lag,
            1e3 * m.hit_to_peak,
            m.frames_to_peak,
            100.0 * m.first_frac
        );
        // Same with the event on time (no report lag): what the director and renderer add by themselves.
    }
    println!("\nWith zero report lag (director + renderer only):\n");
    println!("| response | hit → peak ms | first-frame % of full |");
    println!("|---|---:|---:|");
    for r in RESPONSES {
        let m = attack(config, r, 0.0, fps);
        println!(
            "| {} | {:.1} | {:.0} |",
            r.name,
            1e3 * m.hit_to_peak,
            100.0 * m.first_frac
        );
    }
    Ok(())
}

/// What to watch after a scripted hit.
#[derive(Clone, Copy)]
enum Watch {
    ScalePulse,
    ChromaKick,
    Strobe,
    Spawn(SpawnKind),
}

#[derive(Clone, Copy)]
struct Response {
    name: &'static str,
    kind: EventKind,
    strength: f32,
    section: Section,
    locked: bool,
    watch: Watch,
}

const RESPONSES: [Response; 8] = [
    Response {
        name: "kick → bass_body.scale_pulse (drop)",
        kind: EventKind::Kick,
        strength: 0.95,
        section: Section::Drop,
        locked: false,
        watch: Watch::ScalePulse,
    },
    Response {
        name: "kick → bass_body.chroma_kick (drop)",
        kind: EventKind::Kick,
        strength: 0.95,
        section: Section::Drop,
        locked: false,
        watch: Watch::ChromaKick,
    },
    Response {
        name: "kick → flare (drop)",
        kind: EventKind::Kick,
        strength: 0.95,
        section: Section::Drop,
        locked: false,
        watch: Watch::Spawn(SpawnKind::Flare),
    },
    Response {
        name: "kick → strobe (drop, unlocked clock)",
        kind: EventKind::Kick,
        strength: 0.95,
        section: Section::Drop,
        locked: false,
        watch: Watch::Strobe,
    },
    Response {
        name: "ghost snare → spotlight",
        kind: EventKind::Snare,
        strength: 0.3,
        section: Section::Groove,
        locked: true,
        watch: Watch::Spawn(SpawnKind::Spotlight),
    },
    Response {
        name: "snare → zigzag",
        kind: EventKind::Snare,
        strength: 0.9,
        section: Section::Groove,
        locked: true,
        watch: Watch::Spawn(SpawnKind::Zigzag),
    },
    Response {
        name: "strong snare → spot beam",
        kind: EventKind::Snare,
        strength: 0.9,
        section: Section::Groove,
        locked: true,
        watch: Watch::Spawn(SpawnKind::SpotBeam),
    },
    Response {
        name: "hat → laser",
        kind: EventKind::Hat,
        strength: 0.6,
        section: Section::Groove,
        locked: true,
        watch: Watch::Spawn(SpawnKind::Laser),
    },
];

struct Attack {
    hit_to_peak: f64,
    frames_to_peak: f64,
    first_frac: f64,
}

fn env(x: f32) -> Envelope {
    Envelope {
        value: x,
        fast: x,
        slow: x,
        delta: 0.0,
    }
}

/// A steady 174 BPM state at `t` (beat clock locked or not).
fn state(t: f64, section: Section, locked: bool) -> MusicState {
    let period = 60.0 / 174.0;
    let beats = t / period;
    MusicState {
        time: t,
        frame: (t * 187.5) as u64,
        tempo_bpm: 174.0,
        tempo_conf: if locked { 0.95 } else { 0.0 },
        beat_phase: beats.fract() as f32,
        bar_phase: (beats / 4.0).fract() as f32,
        next_beat_at: ((t / period).floor() + 1.0) * period,
        section,
        loudness: env(0.7),
        loudness_lufs: -10.0,
        flow: env(0.5),
        jitter: env(0.5),
        harshness: env(0.3),
        ..Default::default()
    }
}

/// Full peak of a spawn's envelope (max over its life).
fn full_envelope(kind: SpawnKind, scene: &SceneParams, strength: f32) -> f64 {
    (0..2000)
        .map(|i| Elements::envelope(kind, i as f32 * 0.0005, scene, strength))
        .fold(0.0f32, f32::max) as f64
}

fn attack(config: &Config, r: Response, report_lag: f64, fps: f64) -> Attack {
    let mut d = Director::new(config);
    let dt = 1.0 / fps;
    // Hit between frames (not aligned to the frame clock), after 3 s of warm-up.
    let hit = 3.0 + 0.37 * dt;
    let report = hit + report_lag;
    let mut delivered: Option<f64> = None;
    let mut spawn: Option<(f64, f32)> = None;
    let mut baseline = 0.0f64;
    let mut series: Vec<(f64, f64, SceneParams)> = Vec::new();
    let n = ((hit + 0.6) * fps) as usize;
    for i in 0..n {
        let t = i as f64 * dt;
        let mut events = Vec::new();
        if delivered.is_none() && t >= report {
            delivered = Some(t);
            events.push(Event {
                kind: r.kind,
                strength: r.strength,
                time: hit,
            });
        }
        let p = d.direct(&state(t, r.section, r.locked), &events, t, dt as f32);
        if let Watch::Spawn(k) = r.watch
            && let Some(s) = p.spawns.iter().find(|s| s.kind == k)
            && spawn.is_none()
        {
            spawn = Some((s.at, s.strength));
        }
        let v = match r.watch {
            Watch::ScalePulse => p.bass_body.scale_pulse as f64,
            Watch::ChromaKick => p.bass_body.chroma_kick as f64,
            Watch::Strobe => p.strobe.level as f64,
            Watch::Spawn(k) => spawn.map_or(0.0, |(at, st)| {
                Elements::envelope(k, (t - at) as f32, &p, st) as f64
            }),
        };
        if delivered.is_none() {
            baseline = v;
        }
        series.push((t, v, p));
    }
    let Some(t0) = delivered else {
        return Attack {
            hit_to_peak: f64::NAN,
            frames_to_peak: f64::NAN,
            first_frac: 0.0,
        };
    };
    let after: Vec<_> = series.iter().filter(|(t, _, _)| *t >= t0).collect();
    let (tp, vp, _) = after
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| (x.0, x.1, ()))
        .unwrap_or((t0, 0.0, ()));
    let first = after.first().map_or(0.0, |x| x.1);
    let full = match r.watch {
        Watch::Spawn(k) => spawn.map_or(1.0, |(_, st)| full_envelope(k, &after[0].2, st)),
        _ => vp,
    };
    let first_frac = if full - baseline > 1e-9 {
        ((first - baseline) / (full - baseline)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if matches!(r.watch, Watch::Spawn(_)) && spawn.is_none() {
        return Attack {
            hit_to_peak: f64::NAN,
            frames_to_peak: f64::NAN,
            first_frac: 0.0,
        };
    }
    Attack {
        hit_to_peak: tp - hit,
        frames_to_peak: (tp - t0) * fps,
        first_frac,
    }
}
