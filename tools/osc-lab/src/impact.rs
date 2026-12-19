//! `osc-lab impact` (Phase 10E): full-screen flashes at the labelled impact moments, fully live.
//!
//! Unlike `direct --audio` (which takes sections and drops from the annotation), this runs the real
//! chain only: one [`Analyzer`] → one [`Director`], events delivered at their report time (moved
//! `sync_ms` earlier in sync-out mode, where the frame clock runs `D` behind the analysis), states held
//! back to the frame clock. Each track is run **fresh** and in a **playlist**: the last
//! `prefix_s` of another track, `gap_s` of silence, then the track, through the same Analyzer and
//! Director, as a DJ set or a music player would feed it.
//!
//! Impact moments: the annotation's `drops` plus every original label naming an impact, a bass drop,
//! a beat drop or the beat / bass resuming. A moment is hit when a *shown* flash (a new rise of the
//! FlashLimiter's output) starts within ±`tol_ms` of it. A shown flash more than 2 s from every
//! labelled moment (section starts, drops, impact labels) is counted as false.

use crate::annotation::Annotation;
use crate::eval_patterns::original_labels;
use crate::wav;
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::{Config, Event, EventKind, MusicState};
use osc_director::{Director, FlashSource};
use std::fmt::Write as _;
use std::path::Path;

/// Words in an original label that make it an impact moment.
const IMPACT_WORDS: [&str; 6] = [
    "impact",
    "bass drop",
    "beat drop",
    "beat resumes",
    "bass resumes",
    "bass starts again",
];
/// A shown flash further than this from every labelled moment is false. Seconds.
const FALSE_S: f64 = 2.0;

/// Which track precedes which in the playlist runs (same sample rate where possible).
fn previous_of(file: &str) -> &'static str {
    match file {
        f if f.contains("Liqour") => "C&S-Disconnect.flac",
        f if f.contains("Disconnect") => "C&S-Liqour&Cigarettes.flac",
        f if f.contains("Breathe") => "Prodigy-Thunder.flac",
        f if f.contains("Thunder") => "Prodigy-Breathe.flac",
        f if f.contains("Omen") => "Prodigy-OutofSpace.wav",
        f if f.contains("OutofSpace") => "Prodigy-Omen.wav",
        _ => "Prodigy-Thunder.flac",
    }
}

/// Options.
pub struct Opts<'a> {
    pub annotations: &'a Path,
    pub tracks: &'a Path,
    pub only: Option<&'a str>,
    pub fps: f64,
    pub sync_ms: f64,
    pub tol_ms: f64,
    pub prefix_s: f64,
    pub gap_s: f64,
    /// Print every moment with its diagnosis and every shown flash.
    pub detail: bool,
}

/// One run's result.
#[derive(Default, Clone)]
struct Outcome {
    moments: usize,
    hit: usize,
    flashes: usize,
    false_flashes: usize,
    minutes: f64,
}

pub fn run(config: &Config, o: &Opts<'_>) -> Result<()> {
    let mut paths: Vec<_> = std::fs::read_dir(o.annotations)
        .with_context(|| format!("reading {}", o.annotations.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    let mut table = String::from(
        "| Track | moments | hit fresh | hit playlist | flashes/min fresh | playlist | false fresh | playlist |\n|---|---|---|---|---|---|---|---|\n",
    );
    let (mut tf, mut tp) = (Outcome::default(), Outcome::default());
    for p in paths {
        let a = Annotation::load(&p)?;
        let audio_path = o.tracks.join(&a.file);
        if a.genre == "synthetic" || !audio_path.exists() {
            continue;
        }
        if o.only.is_some_and(|x| !a.file.contains(x)) {
            continue;
        }
        let text = std::fs::read_to_string(&p)?;
        let mut moments: Vec<(f64, String)> = a.drops.iter().map(|&t| (t, "drop".into())).collect();
        for (t, l) in original_labels(&text) {
            let low = l.to_lowercase();
            // "buildup to beat drop" announces a drop; it isn't one.
            if IMPACT_WORDS.iter().any(|w| low.contains(w)) && !low.contains("buildup") {
                moments.push((t, l));
            }
        }
        moments.sort_by(|x, y| x.0.total_cmp(&y.0));
        moments.dedup_by(|x, y| (x.0 - y.0).abs() < 0.3);
        // Every labelled moment (for false flashes): moments, section starts, breakdowns, all labels.
        let mut labelled: Vec<f64> = moments.iter().map(|m| m.0).collect();
        labelled.extend(a.sections.iter().map(|s| s.start_s));
        labelled.extend(a.breakdowns.iter().map(|s| s.start_s));
        labelled.extend(original_labels(&text).iter().map(|l| l.0));

        let audio = wav::read(&audio_path)?;
        let prev_path = o.tracks.join(previous_of(&a.file));
        let prev = if prev_path.exists() && prev_path != audio_path {
            Some(wav::read(&prev_path)?)
        } else {
            None
        };
        println!("\n== {} ({} impact moments)", a.file, moments.len());
        let fresh = simulate(config, &audio, None, o);
        let fo = report(&fresh, &moments, &labelled, o, "fresh");
        let po = if let Some(prev) = &prev {
            let mut pre = resample(prev, audio.sample_rate);
            let keep = (o.prefix_s * f64::from(audio.sample_rate)) as usize * 2;
            if pre.len() > keep {
                pre.drain(..pre.len() - keep);
            }
            pre.extend(std::iter::repeat_n(
                0.0,
                (o.gap_s * f64::from(audio.sample_rate)) as usize * 2,
            ));
            println!(
                "   playlist: last {:.0} s of {} + {:.1} s silence",
                o.prefix_s,
                previous_of(&a.file),
                o.gap_s
            );
            let run = simulate(config, &audio, Some(&pre), o);
            divergence(&fresh, &run);
            report(&run, &moments, &labelled, o, "playlist")
        } else {
            Outcome::default()
        };
        let _ = writeln!(
            table,
            "| {} | {} | {}/{} | {}/{} | {:.1} | {:.1} | {} | {} |",
            a.file.trim_end_matches(".flac").trim_end_matches(".wav"),
            fo.moments,
            fo.hit,
            fo.moments,
            po.hit,
            po.moments,
            fo.flashes as f64 / fo.minutes.max(1e-3),
            po.flashes as f64 / po.minutes.max(1e-3),
            fo.false_flashes,
            po.false_flashes
        );
        for (t, x) in [(&mut tf, &fo), (&mut tp, &po)] {
            t.moments += x.moments;
            t.hit += x.hit;
            t.flashes += x.flashes;
            t.false_flashes += x.false_flashes;
            t.minutes += x.minutes;
        }
    }
    let pct = |o: &Outcome| 100.0 * o.hit as f64 / o.moments.max(1) as f64;
    let _ = writeln!(
        table,
        "| **all** | {} | {}/{} ({:.0} %) | {}/{} ({:.0} %) | {:.1} | {:.1} | {} | {} |",
        tf.moments,
        tf.hit,
        tf.moments,
        pct(&tf),
        tp.hit,
        tp.moments,
        pct(&tp),
        tf.flashes as f64 / tf.minutes.max(1e-3),
        tp.flashes as f64 / tp.minutes.max(1e-3),
        tf.false_flashes,
        tp.false_flashes
    );
    println!(
        "\nImpact flashes (shown within ±{:.0} ms; sync-out D = {:.0} ms, {:.0} fps)\n\n{table}",
        o.tol_ms, o.sync_ms, o.fps
    );
    Ok(())
}

/// Linear resample of stereo-interleaved audio (only used when playlist neighbours differ in rate).
fn resample(a: &wav::Audio, to: u32) -> Vec<f32> {
    if a.sample_rate == to {
        return a.samples.clone();
    }
    let n_in = a.samples.len() / 2;
    let ratio = f64::from(a.sample_rate) / f64::from(to);
    let n_out = (n_in as f64 / ratio) as usize;
    let mut out = Vec::with_capacity(2 * n_out);
    for k in 0..n_out {
        let x = k as f64 * ratio;
        let i = (x as usize).min(n_in.saturating_sub(2));
        let f = (x - i as f64) as f32;
        for ch in 0..2 {
            let (p, q) = (a.samples[2 * i + ch], a.samples[2 * (i + 1) + ch]);
            out.push(p + f * (q - p));
        }
    }
    out
}

/// What one simulated run produced, on the *track's* time axis (prefix removed).
struct Sim {
    /// (frame time, source, requested `at`, level) of every flash request.
    requests: Vec<(f64, FlashSource, f64, f32)>,
    /// Start of every shown flash.
    shown: Vec<f64>,
    /// Analysed structural events (time, kind name, strength).
    structural: Vec<(f64, String, f32)>,
    /// States (time-shifted) every ~50 ms, for the diagnosis.
    states: Vec<MusicState>,
    /// Raw sub / bass band dB at the same times.
    raw_db: Vec<(f32, f32)>,
    duration: f64,
}

fn simulate(config: &Config, audio: &wav::Audio, prefix: Option<&[f32]>, o: &Opts<'_>) -> Sim {
    let mut analyzer = Analyzer::new(audio.sample_rate, config);
    let block = analyzer.hop_size() * 2;
    let offset = prefix.map_or(0.0, |p| p.len() as f64 / 2.0 / f64::from(audio.sample_rate));
    let all: Vec<f32> = match prefix {
        Some(p) => p.iter().chain(&audio.samples).copied().collect(),
        None => audio.samples.clone(),
    };
    let mut states = Vec::new();
    let mut raw_db = Vec::new();
    let mut deliveries: Vec<(f64, Event)> = Vec::new();
    let mut last_frame = 0;
    for chunk in all.chunks(block) {
        let (state, ev) = analyzer.process(chunk);
        for e in ev {
            deliveries.push((state.time - o.sync_ms / 1000.0, e));
        }
        if state.frame != last_frame {
            last_frame = state.frame;
            states.push(state);
            let r = analyzer.raw();
            raw_db.push((r.spectral.band_db[0], r.spectral.band_db[1]));
        }
    }
    deliveries.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut d = Director::new(config);
    let dt = 1.0 / o.fps;
    let dur = all.len() as f64 / 2.0 / f64::from(audio.sample_rate);
    let n = (dur * o.fps) as usize;
    let (mut si, mut ei) = (0usize, 0usize);
    let mut pending = Vec::new();
    let mut requests = Vec::new();
    let mut shown = Vec::new();
    let (mut prev, mut rising) = (0.0f32, false);
    for k in 0..n {
        let t = k as f64 * dt;
        while si + 1 < states.len() && states[si + 1].time <= t {
            si += 1;
        }
        pending.clear();
        while ei < deliveries.len() && deliveries[ei].0 <= t {
            pending.push(deliveries[ei].1);
            ei += 1;
        }
        let p = d.direct(&states[si], &pending, t, dt as f32);
        for (r, src) in d.flash_requests() {
            requests.push((t - offset, *src, r.at - offset, r.level));
        }
        let up = p.strobe.level > prev + 1e-3;
        if up && !rising && t >= offset {
            shown.push(t - offset);
        }
        rising = up;
        prev = p.strobe.level;
    }
    let structural = deliveries
        .iter()
        .map(|(_, e)| e)
        .filter(|e| {
            matches!(
                e.kind,
                EventKind::DropStart
                    | EventKind::SubReturn
                    | EventKind::SectionChange { .. }
                    | EventKind::Silence
                    | EventKind::Resume
            )
        })
        .map(|e| {
            let name = match e.kind {
                EventKind::SectionChange { to, .. } => format!("→{to:?}"),
                k => k.name().to_string(),
            };
            (e.time - offset, name, e.strength)
        })
        .filter(|e| e.0 >= -1.0)
        .collect();
    let mut st = Vec::new();
    let mut rd = Vec::new();
    let mut next = 0.0;
    for (s, r) in states.iter().zip(&raw_db) {
        if s.time >= next {
            next = s.time + 0.05;
            let mut s = *s;
            s.time -= offset;
            st.push(s);
            rd.push(*r);
        }
    }
    Sim {
        requests,
        shown,
        structural,
        states: st,
        raw_db: rd,
        duration: dur - offset,
    }
}

fn report(
    s: &Sim,
    moments: &[(f64, String)],
    labelled: &[f64],
    o: &Opts<'_>,
    tag: &str,
) -> Outcome {
    let tol = o.tol_ms / 1000.0;
    let mut out = Outcome {
        moments: moments.len(),
        flashes: s.shown.len(),
        minutes: s.duration / 60.0,
        ..Outcome::default()
    };
    out.false_flashes = s
        .shown
        .iter()
        .filter(|&&f| labelled.iter().all(|&l| (f - l).abs() > FALSE_S))
        .count();
    let mut lines = String::new();
    // Source of each false flash: the latest request due at or just before it.
    let mut by_src: Vec<(&str, usize)> = Vec::new();
    for &f in &s.shown {
        if labelled.iter().any(|&l| (f - l).abs() <= FALSE_S) {
            continue;
        }
        let src = s
            .requests
            .iter()
            .filter(|r| r.2.max(r.0 - 0.05) <= f + 0.02)
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .map_or("?", |r| r.1.name());
        match by_src.iter_mut().find(|x| x.0 == src) {
            Some(x) => x.1 += 1,
            None => by_src.push((src, 1)),
        }
    }
    for (t, label) in moments {
        let near = s
            .shown
            .iter()
            .copied()
            .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()));
        let hit = near.is_some_and(|f| (f - t).abs() <= tol);
        out.hit += usize::from(hit);
        if !o.detail {
            continue;
        }
        let reqs: Vec<String> = s
            .requests
            .iter()
            .filter(|r| (r.2 - t).abs() <= 0.5)
            .map(|r| format!("{}@{:+.0}ms/{:.2}", r.1.name(), 1000.0 * (r.2 - t), r.3))
            .collect();
        let ev: Vec<String> = s
            .structural
            .iter()
            .filter(|e| e.0 >= t - 1.0 && e.0 <= t + 1.5)
            .map(|e| format!("{}@{:+.0}ms", e.1, 1000.0 * (e.0 - t)))
            .collect();
        let at = |dt: f64| {
            let i = s
                .states
                .iter()
                .position(|x| x.time >= t + dt)
                .unwrap_or(s.states.len().saturating_sub(1));
            (s.states[i], s.raw_db[i])
        };
        let (b, bdb) = at(-0.5);
        let (a, adb) = at(0.2);
        let _ = writeln!(
            lines,
            "   {} {:7.2} {:<38} nearest shown {:>7}  reqs [{}]  events [{}]\n        before: {:?} sub {:.2}/{:.0} dB bass {:.2}/{:.0} dB loud {:.2} conf {:.2} | after: {:?} sub {:.2}/{:.0} dB bass {:.2}/{:.0} dB loud {:.2}",
            if hit { "HIT " } else { "miss" },
            t,
            label.chars().take(38).collect::<String>(),
            near.map_or("-".into(), |f| format!("{:+.0}ms", 1000.0 * (f - t))),
            reqs.join(" "),
            ev.join(" "),
            b.section,
            b.bands[0].fast,
            bdb.0,
            b.bands[1].slow,
            bdb.1,
            b.loudness.slow,
            b.tempo_conf,
            a.section,
            a.bands[0].fast,
            adb.0,
            a.bands[1].slow,
            adb.1,
            a.loudness.slow,
        );
    }
    println!(
        "   [{tag}] hit {}/{}  shown flashes {} ({:.1}/min), false {} {:?}",
        out.hit,
        out.moments,
        out.flashes,
        out.flashes as f64 / out.minutes.max(1e-3),
        out.false_flashes,
        by_src
    );
    if o.detail {
        print!("{lines}");
        let fl: Vec<String> = s.shown.iter().map(|f| format!("{f:.2}")).collect();
        println!("   shown: {}", fl.join(" "));
    }
    out
}

/// How far the playlist run's states are from the fresh run's, per 15 s of the track.
fn divergence(a: &Sim, b: &Sim) {
    let mut line = String::from(
        "   playlist vs fresh, mean |Δ| per 15 s (loud.slow / sub.fast / bass.slow / tempo_conf / section≠ %):",
    );
    let mut w0 = 0.0;
    while w0 < a.duration.min(b.duration) {
        let (mut n, mut d) = (0usize, [0.0f32; 5]);
        for x in a
            .states
            .iter()
            .filter(|s| s.time >= w0 && s.time < w0 + 15.0)
        {
            let Some(y) = b.states.iter().find(|s| s.time >= x.time) else {
                break;
            };
            n += 1;
            d[0] += (x.loudness.slow - y.loudness.slow).abs();
            d[1] += (x.bands[0].fast - y.bands[0].fast).abs();
            d[2] += (x.bands[1].slow - y.bands[1].slow).abs();
            d[3] += (x.tempo_conf - y.tempo_conf).abs();
            d[4] += f32::from(u8::from(x.section != y.section));
        }
        let n = n.max(1) as f32;
        let _ = write!(
            line,
            "\n      {:3.0}s {:.2} {:.2} {:.2} {:.2} {:3.0}",
            w0,
            d[0] / n,
            d[1] / n,
            d[2] / n,
            d[3] / n,
            100.0 * d[4] / n
        );
        w0 += 15.0;
    }
    println!("{line}");
}
