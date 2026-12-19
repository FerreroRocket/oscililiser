//! `osc-lab direct`: drive the Director with scripted MusicState from annotations (Phase 6a).
//!
//! For each annotation: builds a [`crate::scripted::Script`], runs `osc_director::Director` at a fixed
//! frame rate exactly as the app will (latest state ≤ frame time, events since the previous frame),
//! and writes `<out>/<name>/scene.csv`, `<out>/<name>/director.png` and a summary. A combined
//! `<out>/summary.md` covers every track.

use crate::annotation::Annotation;
use crate::scripted::{self, Script};
use anyhow::{Context, Result};
use osc_core::scene::{SceneParams, SpawnKind};
use osc_core::{Config, Event, MusicState, Section};
use osc_director::Director;
use osc_render::elements::Elements;
use plotters::prelude::*;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// One frame's record (the subset of SceneParams worth plotting).
struct Frame {
    time: f64,
    cols: Vec<f32>,
}

const COLUMNS: [&str; 30] = [
    "master",
    "mood_flow",
    "mood_jitter",
    "mood_harsh",
    "mood_calm",
    "mood_drop",
    "strobe",
    "lock",
    "tau_slow",
    "scope_intensity",
    "lissajous_intensity",
    "zigzag_intensity",
    "zigzag_amplitude",
    "laser_intensity",
    "laser_count",
    "bass_scale_pulse",
    "harsh_amount",
    "echo_intensity",
    "echo_shatter",
    "bloom",
    "exposure",
    "beam_jitter",
    "spawn_zigzag",
    "spawn_laser",
    "spawn_flare",
    "spawn_shatter",
    "sweeps_intensity",
    "spotlight_intensity",
    "spawn_spotlight",
    "spawn_split_laser",
];

/// Section kind, mean master, mean moods, seconds, [spotlights/s, split lasers/s].
type SectionRow = (Section, f32, [f32; 5], f32, [f32; 2]);

/// Tolerance for "on the grid". Seconds.
const GRID_TOL_S: f64 = 0.030;

/// An accent counts as on screen (for "simultaneous") while its envelope is at least this.
const ACTIVE_ENV: f32 = 0.3;

/// Phase 10D accent metrics of one run.
#[derive(Debug, Clone, Default)]
pub struct AccentStats {
    /// Per minute: flare, spot, beam, split, sweep, strobe.
    per_min: [f32; 6],
    /// Spawned accents (flare, spot, beam, split) that had a locked analyser grid at their time.
    gridded: usize,
    /// … of which within ±30 ms of a 16th slot / an 8th / a beat.
    on16: usize,
    on8: usize,
    on_beat: usize,
    /// Most accents on screen at once, and the 95th percentile over frames with any accent.
    max_sim: usize,
    p95_sim: usize,
    /// Mean gate density (Director::accent_density) and scatter over the track.
    density: f32,
    scatter: f32,
}

impl AccentStats {
    fn total(&self) -> f32 {
        self.per_min.iter().sum()
    }
    fn share(&self, n: usize) -> f32 {
        if self.gridded == 0 {
            0.0
        } else {
            100.0 * n as f32 / self.gridded as f32
        }
    }
}

/// What `drive` records about accents (raw; see [`accent_stats`]).
#[derive(Default)]
struct AccentLog {
    /// Spawned accents: kind index (see `AccentStats::per_min`), `Spawn::at`.
    spawns: Vec<(usize, f64)>,
    /// Sweep and strobe starts: kind index, frame time.
    starts: Vec<(usize, f64)>,
    /// Accents on screen per frame.
    active: Vec<usize>,
    /// Sum of the gate density and scatter over frames.
    density_sum: f64,
    scatter_sum: f64,
}

fn accent_index(k: SpawnKind) -> Option<usize> {
    match k {
        SpawnKind::Flare => Some(0),
        SpawnKind::Spotlight => Some(1),
        SpawnKind::SpotBeam => Some(2),
        SpawnKind::SplitLaser => Some(3),
        _ => None,
    }
}

/// Per-track results for the summary.
pub struct TrackSummary {
    title: String,
    mode: String,
    /// Phase 10D: events delivered at their report time (as live) / at their own time (zero lag).
    accents: Option<(AccentStats, AccentStats)>,
    flashes: usize,
    max_flashes_per_s: usize,
    drop_flash_delay_ms: Vec<Option<f64>>,
    // section, mean master, mean moods, seconds, spotlights/s, split lasers/s
    by_section: Vec<SectionRow>,
}

/// Run every annotation in `paths` (files, or directories of `*.toml`).
///
/// With `audio`, each annotation's `file` is looked up in that folder; when found, the run is
/// **hybrid**: real analysis (Phases 2–3) plus the annotation for what Phase 4 will compute.
pub fn run_all(
    paths: &[PathBuf],
    out: &Path,
    config: &Config,
    fps: f64,
    audio: Option<&Path>,
) -> Result<()> {
    let mut files = Vec::new();
    for p in paths {
        if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(p)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "toml"))
                .collect();
            v.sort();
            files.extend(v);
        } else {
            files.push(p.clone());
        }
    }
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let mut summaries = Vec::new();
    for f in &files {
        let a = Annotation::load(f)?;
        if a.genre == "synthetic" {
            continue;
        }
        let name = f
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let audio_path = audio.map(|d| d.join(&a.file)).filter(|p| p.exists());
        let s = run_one(
            &a,
            &name,
            &out.join(safe(&name)),
            config,
            fps,
            audio_path.as_deref(),
        )?;
        print_summary(&s);
        summaries.push(s);
    }
    let md = summary_md(&summaries, fps);
    let accents = accents_md(&summaries);
    if !accents.is_empty() {
        println!("\n{accents}");
    }
    std::fs::write(out.join("summary.md"), md + &accents)?;
    println!("wrote {}", out.join("summary.md").display());
    Ok(())
}

/// File-system-safe version of a track name (annotation names contain `&`).
fn safe(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn run_one(
    a: &Annotation,
    name: &str,
    dir: &Path,
    config: &Config,
    fps: f64,
    audio: Option<&Path>,
) -> Result<TrackSummary> {
    std::fs::create_dir_all(dir)?;
    let mut script = scripted::build(a, name);
    let mut mode = "scripted".to_string();
    // (delivery time, event): analysed events arrive when the analyser reports them, as live.
    let mut deliveries: Vec<(f64, Event)> = Vec::new();
    let hybrid = audio.is_some();
    if let Some(path) = audio {
        let audio = crate::wav::read(path)?;
        let run = crate::analyze::run(&audio, config);
        let states: Vec<osc_core::MusicState> = run
            .rows
            .iter()
            .filter_map(|r| osc_core::MusicState::from_row(r))
            .collect();
        let tempo = median_tempo(&states);
        deliveries.extend(
            run.events
                .iter()
                .zip(&run.reported)
                .filter(|(e, _)| scripted::hybrid_keeps(e.kind))
                .map(|(e, &r)| (r, *e)),
        );
        deliveries.extend(
            script
                .events
                .iter()
                .filter(|e| !e.kind.is_percussive())
                .map(|e| (e.time, *e)),
        );
        script = scripted::hybrid(&script, states, run.events);
        mode = format!("hybrid, analysed tempo {tempo:.1}");
    } else {
        deliveries.extend(script.events.iter().map(|e| (e.time, *e)));
    }
    deliveries.sort_by(|x, y| x.0.total_cmp(&y.0));
    if hybrid {
        // Hit rates per kind (the input the accent gate has to work with).
        let mins = script.duration / 60.0;
        let mut line = String::new();
        for k in ["kick", "snare", "hat", "onset", "pattern_hit"] {
            let n = deliveries
                .iter()
                .filter(|(_, e)| e.kind.name() == k)
                .count();
            let _ = write!(line, " {k} {:.0}", n as f64 / mins.max(1e-3));
        }
        let ahead = deliveries
            .iter()
            .filter(|(r, e)| {
                matches!(e.kind, osc_core::EventKind::PatternHit { .. }) && *r < e.time
            })
            .count();
        let _ = write!(
            line,
            " (predicted ahead {:.0})",
            ahead as f64 / mins.max(1e-3)
        );
        println!("{name:>28}: events/min{line}");
    }
    let (frames, log) = drive(&script, &deliveries, config, fps);
    let accents = hybrid.then(|| {
        // The same run with every event delivered at its own time (zero analysis lag): how well the
        // Director *chooses* its accents, apart from how late they arrive.
        let ideal: Vec<(f64, Event)> = script.events.iter().map(|e| (e.time, *e)).collect();
        let (_, ideal_log) = drive(&script, &ideal, config, fps);
        (
            accent_stats(&log, &script.states, config, script.duration),
            accent_stats(&ideal_log, &script.states, config, script.duration),
        )
    });

    // scene.csv
    let mut csv = String::from("time");
    for c in COLUMNS {
        csv.push(',');
        csv.push_str(c);
    }
    csv.push('\n');
    for f in &frames {
        let _ = write!(csv, "{:.4}", f.time);
        for x in &f.cols {
            let _ = write!(csv, ",{x:.4}");
        }
        csv.push('\n');
    }
    std::fs::write(dir.join("scene.csv"), csv)?;

    let mut summary = summarise(a, name, &frames, &script);
    summary.mode = mode;
    summary.accents = accents;
    plot(a, &summary, &frames, &script, &dir.join("director.png"))?;
    println!("{:>28}: {}", name, dir.join("director.png").display());
    Ok(summary)
}

/// Drive the Director exactly as the app will: each frame gets the latest state and the events
/// whose delivery time (`deliveries`, sorted) it has reached.
fn drive(
    script: &Script,
    deliveries: &[(f64, Event)],
    config: &Config,
    fps: f64,
) -> (Vec<Frame>, AccentLog) {
    let mut d = Director::new(config);
    let dt = 1.0 / fps;
    let n = (script.duration * fps) as usize;
    let mut si = 0;
    let mut ei = 0;
    let mut out = Vec::with_capacity(n);
    let mut pending: Vec<Event> = Vec::new();
    let mut log = AccentLog::default();
    // Accents still on screen: (kind, at, strength).
    let mut live: Vec<(SpawnKind, f64, f32)> = Vec::new();
    let (mut sweep_on, mut strobe_prev, mut strobe_rising) = (false, 0.0f32, false);
    for k in 0..n {
        let t = k as f64 * dt;
        while si + 1 < script.states.len() && script.states[si + 1].time <= t {
            si += 1;
        }
        pending.clear();
        while ei < deliveries.len() && deliveries[ei].0 <= t {
            pending.push(deliveries[ei].1);
            ei += 1;
        }
        let p = d.direct(&script.states[si], &pending, t, dt as f32);
        log.density_sum += f64::from(d.accent_density());
        log.scatter_sum += f64::from(d.accent_scatter());
        log_accents(
            &p,
            t,
            &mut log,
            &mut live,
            (&mut sweep_on, &mut strobe_prev, &mut strobe_rising),
        );
        let count = |k: SpawnKind| p.spawns.iter().filter(|s| s.kind == k).count() as f32;
        out.push(Frame {
            time: t,
            cols: vec![
                p.master,
                p.moods.flow_scope,
                p.moods.jitter_zigzag,
                p.moods.harsh_acid,
                p.moods.calm,
                p.moods.drop,
                p.strobe.level,
                p.beat.lock,
                p.phosphor.tau_slow,
                p.scope.intensity,
                p.lissajous.intensity,
                p.zigzag.intensity,
                p.zigzag.amplitude,
                p.lasers.intensity,
                p.lasers.count,
                p.bass_body.scale_pulse,
                p.harsh.amount,
                p.echo.intensity,
                p.echo.shatter,
                p.post.bloom,
                p.post.exposure,
                p.beam.jitter,
                count(SpawnKind::Zigzag),
                count(SpawnKind::Laser),
                count(SpawnKind::Flare),
                count(SpawnKind::ShatterGhosts),
                p.sweeps.intensity,
                p.spotlights.intensity,
                count(SpawnKind::Spotlight),
                count(SpawnKind::SplitLaser),
            ],
        });
    }
    (out, log)
}

/// Record this frame's accents: spawns, sweep / strobe starts, and how many are on screen.
fn log_accents(
    p: &SceneParams,
    t: f64,
    log: &mut AccentLog,
    live: &mut Vec<(SpawnKind, f64, f32)>,
    (sweep_on, strobe_prev, strobe_rising): (&mut bool, &mut f32, &mut bool),
) {
    for sp in &p.spawns {
        if let Some(i) = accent_index(sp.kind) {
            log.spawns.push((i, sp.at));
            live.push((sp.kind, sp.at, sp.strength));
        }
    }
    let on = p.sweeps.intensity > 0.05;
    if on && !*sweep_on {
        log.starts.push((4, t));
    }
    *sweep_on = on;
    let r = p.strobe.level > *strobe_prev + 1e-3;
    if r && !*strobe_rising {
        log.starts.push((5, t));
    }
    *strobe_rising = r;
    *strobe_prev = p.strobe.level;
    live.retain(|&(kind, at, strength)| {
        let age = (t - at) as f32;
        age < 0.0 || age < 0.05 || Elements::envelope(kind, age, p, strength) >= ACTIVE_ENV
    });
    let shown = live.iter().filter(|&&(_, at, _)| at <= t).count();
    log.active
        .push(shown + usize::from(on) + usize::from(p.strobe.level > 0.1));
}

/// Distance (seconds) from `t` to the nearest beat, 8th and 16th of the analyser's beat grid, from the
/// first analysed state at or after `t`; `None` when its beat clock isn't locked.
fn grid_offsets(states: &[MusicState], t: f64, config: &Config) -> Option<[f64; 3]> {
    let i = states
        .partition_point(|s| s.time < t)
        .min(states.len().checked_sub(1)?);
    let s = &states[i];
    let bpb = config.analysis.pll.beats_per_bar.max(1);
    let clock = osc_director::beat::clock(s, t, config.director.beat_lock_min_conf, bpb);
    if clock.lock < 0.5 || clock.next_beat_at <= 0.0 {
        return None;
    }
    let p = f64::from(clock.beat_period);
    let ph = ((t - clock.next_beat_at) / p).rem_euclid(1.0);
    let dist = |div: f64| {
        let x = (ph * div).rem_euclid(1.0);
        x.min(1.0 - x) * p / div
    };
    Some([dist(1.0), dist(2.0), dist(4.0)])
}

fn accent_stats(log: &AccentLog, states: &[MusicState], config: &Config, dur: f64) -> AccentStats {
    let mut st = AccentStats::default();
    let mins = (dur / 60.0).max(1e-3) as f32;
    for &(i, _) in log.spawns.iter().chain(&log.starts) {
        st.per_min[i] += 1.0 / mins;
    }
    for &(_, at) in &log.spawns {
        if let Some([b, e, s]) = grid_offsets(states, at, config) {
            st.gridded += 1;
            st.on_beat += usize::from(b <= GRID_TOL_S);
            st.on8 += usize::from(e <= GRID_TOL_S);
            st.on16 += usize::from(s <= GRID_TOL_S);
        }
    }
    st.density = (log.density_sum / log.active.len().max(1) as f64) as f32;
    st.scatter = (log.scatter_sum / log.active.len().max(1) as f64) as f32;
    let mut busy: Vec<usize> = log.active.iter().copied().filter(|&n| n > 0).collect();
    busy.sort_unstable();
    st.max_sim = busy.last().copied().unwrap_or(0);
    st.p95_sim = busy
        .get(((busy.len() as f64 - 1.0) * 0.95).round().max(0.0) as usize)
        .copied()
        .unwrap_or(0);
    st
}

/// The Phase 10D accent table (hybrid runs only).
fn accents_md(all: &[TrackSummary]) -> String {
    let rows: Vec<_> = all
        .iter()
        .filter_map(|s| s.accents.as_ref().map(|a| (s, a)))
        .collect();
    if rows.is_empty() {
        return String::new();
    }
    let mut md = String::new();
    let _ = writeln!(
        md,
        "\n## Accents (Phase 10D)\n\n\
         Accents per minute by kind; on-grid = share of spawned accents (flare, spot, beam, split) within \
         ±{:.0} ms of the analyser's beat grid (16th slot / 8th / beat), live delivery (events arrive at their \
         report time; spawns at `max(time, frame − late_grace)`) and, in brackets, zero-lag delivery (the \
         Director's choice alone). Chance level at 170 BPM: 16th ≈ 68 %, 8th ≈ 34 %, beat ≈ 17 %. \
         Sim = accents on screen at once (envelope ≥ {ACTIVE_ENV}), max / p95 of frames with any.\n",
        GRID_TOL_S * 1000.0
    );
    let _ = writeln!(
        md,
        "| Track | flare | spot | beam | split | sweep | strobe | total/min | 16th % | 8th % | beat % | sim max/p95 | scatter | density |"
    );
    let _ = writeln!(
        md,
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    );
    for (s, (live, ideal)) in rows {
        let _ = write!(md, "| {} ", s.title);
        for x in live.per_min {
            let _ = write!(md, "| {x:.1} ");
        }
        let _ = writeln!(
            md,
            "| {:.0} | {:.0} ({:.0}) | {:.0} ({:.0}) | {:.0} ({:.0}) | {}/{} | {:.2} | {:.2} |",
            live.total(),
            live.share(live.on16),
            ideal.share(ideal.on16),
            live.share(live.on8),
            ideal.share(ideal.on8),
            live.share(live.on_beat),
            ideal.share(ideal.on_beat),
            live.max_sim,
            live.p95_sim,
            live.scatter,
            live.density
        );
    }
    md
}

fn col(name: &str) -> usize {
    COLUMNS
        .iter()
        .position(|c| *c == name)
        .expect("known column")
}

/// Start times of each flash (a new rise of the strobe level).
fn flash_onsets(frames: &[Frame]) -> Vec<f64> {
    let s = col("strobe");
    let mut out = Vec::new();
    let mut prev = 0.0;
    let mut rising = false;
    for f in frames {
        let r = f.cols[s] > prev + 1e-3;
        if r && !rising {
            out.push(f.time);
        }
        rising = r;
        prev = f.cols[s];
    }
    out
}

fn summarise(a: &Annotation, name: &str, frames: &[Frame], _script: &Script) -> TrackSummary {
    let onsets = flash_onsets(frames);
    let max_per_s = onsets
        .iter()
        .map(|&t| onsets.iter().filter(|&&u| u >= t && u < t + 1.0).count())
        .max()
        .unwrap_or(0);
    let drop_delay = a
        .drops
        .iter()
        .map(|&d| {
            onsets
                .iter()
                .find(|&&t| t >= d - 0.05 && t < d + 0.5)
                .map(|&t| (t - d) * 1000.0)
        })
        .collect();
    let mut by_section = Vec::new();
    for kind in Section::ALL {
        let spans: Vec<(f64, f64)> = a
            .sections
            .iter()
            .filter(|s| s.kind == kind)
            .map(|s| (s.start_s, s.end_s))
            .collect();
        if spans.is_empty() {
            continue;
        }
        let inside: Vec<&Frame> = frames
            .iter()
            .filter(|f| spans.iter().any(|&(a, b)| f.time >= a && f.time < b))
            .collect();
        if inside.is_empty() {
            continue;
        }
        let n = inside.len() as f32;
        let mean = |c: usize| inside.iter().map(|f| f.cols[c]).sum::<f32>() / n;
        let moods = [
            mean(col("mood_flow")),
            mean(col("mood_jitter")),
            mean(col("mood_harsh")),
            mean(col("mood_calm")),
            mean(col("mood_drop")),
        ];
        let secs = spans.iter().map(|(a, b)| b - a).sum::<f64>() as f32;
        let rate = |c: usize| inside.iter().map(|f| f.cols[c]).sum::<f32>() / secs.max(1e-3);
        let rates = [rate(col("spawn_spotlight")), rate(col("spawn_split_laser"))];
        by_section.push((kind, mean(col("master")), moods, secs, rates));
    }
    TrackSummary {
        title: if a.title.is_empty() {
            name.to_string()
        } else {
            a.title.clone()
        },
        mode: String::new(),
        accents: None,
        flashes: onsets.len(),
        max_flashes_per_s: max_per_s,
        drop_flash_delay_ms: drop_delay,
        by_section,
    }
}

fn print_summary(s: &TrackSummary) {
    let delays: Vec<String> = s
        .drop_flash_delay_ms
        .iter()
        .map(|d| d.map_or("none".into(), |d| format!("{d:+.0} ms")))
        .collect();
    println!(
        "{:>28}  {}  flashes {:4}  max/s {}  drop flash: [{}]",
        "",
        s.mode,
        s.flashes,
        s.max_flashes_per_s,
        delays.join(", ")
    );
}

fn summary_md(all: &[TrackSummary], fps: f64) -> String {
    let mut md = String::new();
    let _ = writeln!(
        md,
        "# Director on scripted MusicState ({fps:.0} fps)\n\n\
         Scripted from `testdata/annotations/*.toml` by `osc-lab direct`: not real analysis.\n\
         Flash timing is relative to the annotated drop; `max/s` must never exceed `flash.max_per_second`.\n"
    );
    let _ = writeln!(
        md,
        "| Track | Mode | Flashes | Max/s | Drop flashes (delay) |"
    );
    let _ = writeln!(md, "|---|---|---|---|---|");
    for s in all {
        let delays: Vec<String> = s
            .drop_flash_delay_ms
            .iter()
            .map(|d| d.map_or("**none**".into(), |d| format!("{d:+.0} ms")))
            .collect();
        let _ = writeln!(
            md,
            "| {} | {} | {} | {} | {} |",
            s.title,
            s.mode,
            s.flashes,
            s.max_flashes_per_s,
            if delays.is_empty() {
                "no drops".into()
            } else {
                delays.join(", ")
            }
        );
    }
    let _ = writeln!(
        md,
        "\n## Mean master brightness and mood mix per section kind\n\n\
         | Track | Section | Seconds | Master | Flow | Jitter | Harsh | Calm | Drop | Spots/s | Split/s |\n|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for s in all {
        for (kind, master, m, secs, r) in &s.by_section {
            let _ = writeln!(
                md,
                "| {} | {} | {:.0} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.1} | {:.1} |",
                s.title,
                kind.name(),
                secs,
                master,
                m[0],
                m[1],
                m[2],
                m[3],
                m[4],
                r[0],
                r[1]
            );
        }
    }
    md
}

// ---------------------------------------------------------------------------------------- plot

const W: u32 = 2400;
const LEFT: i32 = 170;
const BG: RGBColor = RGBColor(12, 14, 17);
const GRID: RGBColor = RGBColor(38, 44, 50);
const TEXT: RGBColor = RGBColor(190, 200, 205);
const MOOD_COLORS: [RGBColor; 5] = [
    RGBColor(90, 255, 120), // flow
    RGBColor(255, 220, 80), // jitter
    RGBColor(255, 70, 70),  // harsh
    RGBColor(90, 110, 220), // calm
    RGBColor(255, 40, 200), // drop
];
const SECTION_COLORS: [RGBColor; 6] = [
    RGBColor(90, 90, 110),
    RGBColor(60, 140, 90),
    RGBColor(70, 90, 200),
    RGBColor(170, 90, 220),
    RGBColor(230, 50, 120),
    RGBColor(110, 90, 70),
];

/// A plot panel: title, (column, colour) series, y max.
type PanelSpec = (&'static str, Vec<(&'static str, RGBColor)>, f32);

fn panels() -> Vec<PanelSpec> {
    let c = |r, g, b| RGBColor(r, g, b);
    vec![
        (
            "master / exposure",
            vec![("master", c(230, 230, 230)), ("exposure", c(255, 170, 60))],
            1.05,
        ),
        (
            "strobe (after FlashLimiter)",
            vec![("strobe", c(255, 255, 255))],
            1.0,
        ),
        ("beat lock", vec![("lock", c(80, 220, 255))], 1.05),
        (
            "scope / lissajous",
            vec![
                ("scope_intensity", c(90, 255, 120)),
                ("lissajous_intensity", c(80, 220, 255)),
            ],
            1.05,
        ),
        (
            "zigzag",
            vec![
                ("zigzag_intensity", c(255, 220, 80)),
                ("beam_jitter", c(230, 80, 200)),
            ],
            1.05,
        ),
        ("lasers", vec![("laser_intensity", c(80, 220, 255))], 1.05),
        (
            "sweeps / spotlights",
            vec![
                ("sweeps_intensity", c(255, 120, 220)),
                ("spotlight_intensity", c(255, 240, 160)),
            ],
            1.05,
        ),
        (
            "bass pulse",
            vec![("bass_scale_pulse", c(255, 80, 80))],
            0.1,
        ),
        (
            "harsh / echo",
            vec![
                ("harsh_amount", c(255, 70, 70)),
                ("echo_intensity", c(170, 170, 255)),
                ("echo_shatter", c(255, 255, 255)),
            ],
            1.05,
        ),
        (
            "phosphor τ slow (s)",
            vec![("tau_slow", c(90, 255, 120))],
            1.3,
        ),
        ("bloom", vec![("bloom", c(255, 170, 60))], 1.3),
    ]
}

fn plot(
    a: &Annotation,
    s: &TrackSummary,
    frames: &[Frame],
    script: &Script,
    path: &Path,
) -> Result<()> {
    let header = 40;
    let lane = 22;
    let moods_h = 120;
    let panel_h = 70;
    let ps = panels();
    let h = header + lane * 2 + moods_h + panel_h * ps.len() as i32 + 30;
    let root = BitMapBackend::new(path, (W, h as u32)).into_drawing_area();
    root.fill(&BG).map_err(|e| anyhow::anyhow!("{e}"))?;
    let dur = script.duration;
    let plot_w = W as i32 - LEFT - 20;
    let x = |t: f64| LEFT + ((t / dur) * plot_w as f64) as i32;
    let font = ("sans-serif", 15).into_font().color(&TEXT);
    let small = ("sans-serif", 12).into_font().color(&TEXT);
    let e = |r: Result<(), DrawingAreaErrorKind<_>>| r.map_err(|e| anyhow::anyhow!("{e:?}"));

    e(root.draw(&Text::new(
        format!(
            "{} — Director ({}) — {} flashes, max {}/s",
            s.title, s.mode, s.flashes, s.max_flashes_per_s
        ),
        (LEFT, 12),
        ("sans-serif", 20).into_font().color(&TEXT),
    )))?;

    // Sections lane
    let mut y = header;
    e(root.draw(&Text::new("sections", (10, y + 4), font.clone())))?;
    for sec in &a.sections {
        let col = SECTION_COLORS[sec.kind.index()];
        e(root.draw(&Rectangle::new(
            [(x(sec.start_s), y + 2), (x(sec.end_s), y + lane - 2)],
            col.mix(0.8).filled(),
        )))?;
        if x(sec.end_s) - x(sec.start_s) > 60 {
            e(root.draw(&Text::new(
                sec.kind.name(),
                (x(sec.start_s) + 3, y + 5),
                small.clone(),
            )))?;
        }
    }
    y += lane;
    // Drops + flashes lane
    e(root.draw(&Text::new("drops ▲ / flashes", (10, y + 4), font.clone())))?;
    for &d in &a.drops {
        e(root.draw(&Rectangle::new(
            [(x(d) - 2, y + 1), (x(d) + 2, y + lane - 1)],
            RGBColor(255, 40, 160).filled(),
        )))?;
    }
    for t in flash_onsets(frames) {
        e(root.draw(&PathElement::new(
            vec![(x(t), y + 6), (x(t), y + lane - 6)],
            WHITE,
        )))?;
    }
    y += lane;

    // Moods (stacked)
    e(root.draw(&Text::new("moods", (10, y + 4), font.clone())))?;
    let mc = [
        col("mood_flow"),
        col("mood_jitter"),
        col("mood_harsh"),
        col("mood_calm"),
        col("mood_drop"),
    ];
    for px in LEFT..(LEFT + plot_w) {
        let t = (px - LEFT) as f64 / plot_w as f64 * dur;
        let i = ((t / dur) * frames.len() as f64) as usize;
        let Some(f) = frames.get(i) else { continue };
        let mut acc = 0.0;
        for (m, &c) in mc.iter().enumerate() {
            let v = f.cols[c];
            let y0 = y + moods_h - (acc * moods_h as f32) as i32;
            acc += v;
            let y1 = y + moods_h - (acc * moods_h as f32) as i32;
            e(root.draw(&PathElement::new(vec![(px, y0), (px, y1)], MOOD_COLORS[m])))?;
        }
    }
    for (m, name) in ["flow", "jitter", "harsh", "calm", "drop"]
        .iter()
        .enumerate()
    {
        e(root.draw(&Text::new(
            *name,
            (10 + (m as i32 % 3) * 50, y + 30 + (m as i32 / 3) * 16),
            ("sans-serif", 12).into_font().color(&MOOD_COLORS[m]),
        )))?;
    }
    y += moods_h;

    // Panels
    for (title, series, ymax) in ps {
        e(root.draw(&Rectangle::new(
            [(LEFT, y + 2), (LEFT + plot_w, y + panel_h - 2)],
            GRID,
        )))?;
        e(root.draw(&Text::new(title, (10, y + 6), font.clone())))?;
        for sec in &a.sections {
            if matches!(sec.kind, Section::Drop | Section::Breakdown) {
                let c = SECTION_COLORS[sec.kind.index()];
                e(root.draw(&Rectangle::new(
                    [(x(sec.start_s), y + 2), (x(sec.end_s), y + panel_h - 2)],
                    c.mix(0.12).filled(),
                )))?;
            }
        }
        for (name, colr) in series {
            let c = col(name);
            // min/max per pixel column so fast flashes stay visible
            let mut pts = Vec::with_capacity(plot_w as usize * 2);
            let per_px = frames.len() as f64 / plot_w as f64;
            for px in 0..plot_w {
                let i0 = (px as f64 * per_px) as usize;
                let i1 = (((px + 1) as f64 * per_px) as usize)
                    .max(i0 + 1)
                    .min(frames.len());
                if i0 >= frames.len() {
                    break;
                }
                let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                for f in &frames[i0..i1] {
                    lo = lo.min(f.cols[c]);
                    hi = hi.max(f.cols[c]);
                }
                let yy = |v: f32| {
                    y + panel_h - 4 - ((v / ymax).clamp(0.0, 1.0) * (panel_h - 8) as f32) as i32
                };
                pts.push((LEFT + px, yy(hi)));
                if hi - lo > ymax * 0.05 {
                    e(root.draw(&PathElement::new(
                        vec![(LEFT + px, yy(lo)), (LEFT + px, yy(hi))],
                        colr.mix(0.6),
                    )))?;
                }
            }
            e(root.draw(&PathElement::new(pts, colr)))?;
        }
        y += panel_h;
    }
    // Time axis
    let step = if dur > 200.0 { 30.0 } else { 15.0 };
    let mut t = 0.0;
    while t <= dur {
        e(root.draw(&Text::new(
            format!("{t:.0}s"),
            (x(t) - 8, y + 6),
            small.clone(),
        )))?;
        t += step;
    }
    root.present().map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

/// Median of the analyser's non-zero tempo estimates. BPM.
fn median_tempo(states: &[osc_core::MusicState]) -> f32 {
    let mut v: Vec<f32> = states
        .iter()
        .map(|s| s.tempo_bpm)
        .filter(|t| *t > 0.0)
        .collect();
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}
