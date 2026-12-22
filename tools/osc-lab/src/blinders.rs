//! `osc-lab blinders` (Phase 15B): what the blinders do over the reference tracks (live analysis →
//! Director at a fixed frame rate), and whether the flash limits held.
//!
//! Everything is measured on the drawn result (fixture intensity × colour, and the strobe), not on what
//! the desk or the FlashLimiter say they did.

use crate::annotation::{Annotation, BlinderAnnotation, BlinderCueKind};
use crate::wav;
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::rig::{FixtureKind, ShowStyle};
use osc_core::{Config, Event, EventKind, MusicState};
use osc_director::Director;
use std::path::{Path, PathBuf};

/// A lamp counts as lit from here.
const LIT: f32 = 0.05;
/// A rise by more than this share is a flash (of a lamp, or of the total).
const RISE: f32 = 1.1;
/// Steps further apart than this don't belong to one run. Seconds.
const RUN_GAP: f64 = 0.35;

/// A frame in which at least one lamp came up.
struct Step {
    t: f64,
    /// Which lamps came up.
    lamps: Vec<usize>,
    /// The total light rose too (a flash onset, not a hand-over).
    flash: bool,
    /// Every lamp (90 %) is lit now, and they weren't all lit before.
    all: bool,
    /// Within 25 ms of a hit or an 8th / 16th grid point.
    on_time: bool,
}

struct Track {
    name: String,
    secs: f64,
    lamps: usize,
    /// Per frame: time and lit lamps.
    lit: Vec<(f64, usize)>,
    steps: Vec<Step>,
    /// Flash onsets: total blinder light, and the strobe.
    onsets: Vec<f64>,
    max_lamp_1s: usize,
    events: Vec<f64>,
    bar_s: f64,
    wanted: Vec<BlinderAnnotation>,
}

/// Rises above `RISE` × the lowest value since the last rise.
#[derive(Default, Clone)]
struct Riser(f32);

impl Riser {
    fn up(&mut self, x: f32) -> bool {
        let up = x > self.0 * RISE + 0.01;
        self.0 = if up { x } else { self.0.min(x) };
        up
    }
}

fn max_per_second(times: &[f64]) -> usize {
    (0..times.len())
        .map(|i| times[i..].partition_point(|t| *t < times[i] + 1.0 - 1e-9))
        .max()
        .unwrap_or(0)
}

fn run_track(config: &Config, path: &Path, fps: f64) -> Result<Track> {
    let audio = wav::read(path)?;
    let mut cfg = config.clone();
    if !matches!(cfg.show.style, ShowStyle::Stage | ShowStyle::Hybrid) {
        cfg.show.style = ShowStyle::Stage;
    }
    let mut analyzer = Analyzer::new(audio.sample_rate, &cfg);
    let mut blocks = audio.samples.chunks(2 * analyzer.hop_size());
    let mut director = Director::new(&cfg);
    director.set_view(16.0 / 9.0, false);
    let ann = Annotation::find_for(path).and_then(|a| Annotation::load(&a).ok());
    let mut tr = Track {
        name: path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        secs: audio.duration(),
        lamps: 0,
        lit: Vec::new(),
        steps: Vec::new(),
        onsets: Vec::new(),
        max_lamp_1s: 0,
        events: Vec::new(),
        bar_s: 240.0 / f64::from(ann.as_ref().and_then(|a| a.bpm).unwrap_or(120.0)),
        wanted: ann.map(|a| a.blinders).unwrap_or_default(),
    };
    let mut state = MusicState::default();
    let (mut pending, mut hits): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    let mut total = Riser::default();
    let mut each: Vec<Riser> = Vec::new();
    let mut lamp_times: Vec<Vec<f64>> = Vec::new();
    let (mut strobe, mut rising) = (0.0f32, false);
    let mut fresh: Vec<Event> = Vec::new();
    for i in 0..(tr.secs * fps) as u64 {
        let t = i as f64 / fps;
        fresh.clear();
        while state.time < t {
            let Some(b) = blocks.next() else { break };
            let (s, ev) = analyzer.process(b);
            state = s;
            fresh.extend(ev);
        }
        for e in &fresh {
            match e.kind {
                EventKind::DropStart | EventKind::SubReturn => tr.events.push(e.time),
                EventKind::Kick
                | EventKind::Snare
                | EventKind::Hat
                | EventKind::Onset
                | EventKind::PatternHit { .. } => pending.push(e.time),
                _ => {}
            }
        }
        // A hit is on time from when it sounded to the frame that first knew of it.
        pending.retain(|&h| {
            let due = h <= t;
            if due {
                hits.push(t);
            }
            !due
        });
        let scene = director.direct(&state, &fresh, t, (1.0 / fps) as f32);
        let lamps: Vec<(f32, f32)> = scene
            .rig
            .fixtures
            .iter()
            .take(usize::from(scene.rig.count))
            .filter(|f| f.kind == FixtureKind::Blinder)
            .map(|f| {
                let c = f.color;
                (f.intensity, 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2])
            })
            .collect();
        tr.lamps = lamps.len();
        each.resize(lamps.len(), Riser::default());
        lamp_times.resize(lamps.len(), Vec::new());
        let flash = total.up(lamps.iter().map(|(i, l)| i * l).sum());
        let up: Vec<usize> = (0..lamps.len())
            .filter(|&k| each[k].up(lamps[k].0))
            .collect();
        up.iter().for_each(|&k| lamp_times[k].push(t));
        let s = scene.strobe.level;
        let strobe_up = s > strobe + 1e-3;
        if flash {
            tr.onsets.push(t);
        }
        if strobe_up && !rising {
            tr.onsets.push(t);
        }
        (strobe, rising) = (s, strobe_up);
        let n_lit = lamps.iter().filter(|l| l.0 >= LIT).count();
        if !up.is_empty() {
            let st = director.desk_status();
            let sixteenth = st.bar_pos * 16.0;
            let off = (sixteenth - sixteenth.round()).abs() * tr.bar_s / 16.0;
            tr.steps.push(Step {
                t,
                lamps: up,
                flash,
                all: n_lit * 10 >= lamps.len() * 9
                    && tr.lit.last().is_none_or(|l| l.1 * 10 < lamps.len() * 9),
                on_time: hits.last().is_some_and(|h| t - h <= 0.025) || (st.locked && off <= 0.025),
            });
        }
        tr.lit.push((t, n_lit));
    }
    tr.max_lamp_1s = lamp_times
        .iter()
        .map(|t| max_per_second(t))
        .max()
        .unwrap_or(0);
    Ok(tr)
}

impl Track {
    fn is_all(&self, s: &Step) -> bool {
        self.lamps > 0 && s.all
    }

    /// Runs: at least 4 steps, none more than `RUN_GAP` apart, at 4 a second or more: (steps, seconds).
    fn runs(&self) -> Vec<(usize, f64)> {
        let mut out = Vec::new();
        let mut from = 0;
        for i in 1..=self.steps.len() {
            if i == self.steps.len() || self.steps[i].t - self.steps[i - 1].t > RUN_GAP {
                let (n, d) = (i - from, self.steps[i - 1].t - self.steps[from].t);
                if n >= 4 && (n - 1) as f64 / d >= 4.0 {
                    out.push((n, d));
                }
                from = i;
            }
        }
        out
    }

    /// Drops and sub returns the analyser reported (one per 0.5 s), and how many got an all-lamp hit
    /// within 0.2 s.
    fn answered(&self) -> (usize, usize) {
        let mut ev = self.events.clone();
        ev.sort_by(f64::total_cmp);
        ev.dedup_by(|b, a| *b - *a < 0.5);
        let hit = |e: &&f64| {
            let mut all = self.steps.iter().filter(|s| self.is_all(s));
            all.any(|s| (-0.02..=0.2).contains(&(s.t - **e)))
        };
        (ev.iter().filter(hit).count(), ev.len())
    }

    fn row(&self) -> String {
        let (hit, events) = self.answered();
        let mins = (self.secs / 60.0).max(1e-3);
        let flashes: usize = self.steps.iter().map(|s| s.lamps.len()).sum();
        let runs = self.runs();
        let (n, d) = runs
            .iter()
            .fold((0, 0.0), |a, r| (a.0 + r.0 - 1, a.1 + r.1));
        let on = self.steps.iter().filter(|s| s.on_time).count();
        let lit = self.lit.iter().filter(|l| l.1 > 0).count();
        let mut on_total = self.onsets.clone();
        on_total.sort_by(f64::total_cmp);
        format!(
            "| {} | {:.0} | {:.1} | {:.1} | {:.0} % | {:.1} | {hit}/{events} | {:.0} % | {} | {} |",
            self.name,
            flashes as f64 / mins,
            runs.len() as f64 / mins,
            if d > 0.0 { n as f64 / d } else { 0.0 },
            100.0 * on as f64 / self.steps.len().max(1) as f64,
            self.steps.iter().filter(|s| self.is_all(s)).count() as f64 / mins,
            100.0 * lit as f64 / self.lit.len().max(1) as f64,
            max_per_second(&on_total),
            self.max_lamp_1s,
        )
    }

    fn moment(&self, a: &BlinderAnnotation) -> String {
        let end = a.end_s.unwrap_or(a.start_s);
        let within: Vec<&Step> = self
            .steps
            .iter()
            .filter(|s| s.t >= a.start_s - 0.05 && s.t < end)
            .collect();
        let (ok, what) = match a.kind {
            BlinderCueKind::All => {
                let most = self
                    .lit
                    .iter()
                    .filter(|l| (l.0 - a.start_s).abs() <= 0.15)
                    .map(|l| l.1)
                    .max()
                    .unwrap_or(0);
                let event = self.events.iter().any(|e| (e - a.start_s).abs() <= 0.25);
                (
                    self.lamps > 0 && most * 10 >= self.lamps * 9,
                    format!(
                        "{most} of {} lamps{}",
                        self.lamps,
                        if event {
                            ""
                        } else {
                            " (no DropStart / SubReturn event)"
                        }
                    ),
                )
            }
            BlinderCueKind::Run => {
                // Per whole second of the span: at least 4 steps?
                let n = (end - a.start_s).floor().max(1.0) as usize;
                let secs = (0..n)
                    .filter(|&k| {
                        let t0 = a.start_s - 0.05 + k as f64;
                        within
                            .iter()
                            .filter(|s| s.t >= t0 && s.t < t0 + 1.0)
                            .count()
                            >= 4
                    })
                    .count();
                let mut seen: Vec<usize> = within.iter().flat_map(|s| s.lamps.clone()).collect();
                seen.sort_unstable();
                seen.dedup();
                (
                    secs * 2 > n && seen.len() >= self.lamps.min(3),
                    format!(
                        "{secs} of {n} s with 4+ steps, {:.1} steps/s, {} lamps",
                        within.len() as f64 / (end - a.start_s).max(0.1),
                        seen.len()
                    ),
                )
            }
            BlinderCueKind::Beat => {
                let n = ((end - a.start_s) / self.bar_s).floor().max(1.0) as usize;
                let bars = (0..n)
                    .filter(|&k| {
                        let t0 = a.start_s - 0.05 + k as f64 * self.bar_s;
                        within.iter().any(|s| s.t >= t0 && s.t < t0 + self.bar_s)
                    })
                    .count();
                (
                    bars == n,
                    format!(
                        "{bars} of {n} bars, {:.1} steps/bar",
                        within.len() as f64 / n as f64
                    ),
                )
            }
        };
        format!(
            "| {} | {:.2} | {:?} | {} | {what} |",
            self.name,
            a.start_s,
            a.kind,
            if ok { "yes" } else { "NO" }
        )
    }
}

pub fn run(config: &Config, audio: &Path, fps: f64, only: Option<&str>, steps: bool) -> Result<()> {
    let only = only.map(str::to_lowercase);
    let mut files: Vec<PathBuf> = std::fs::read_dir(audio)
        .with_context(|| format!("reading {}", audio.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("wav") || x.eq_ignore_ascii_case("flac"))
        })
        .filter(|p| {
            let name = p.to_string_lossy().to_lowercase();
            only.as_ref().is_none_or(|o| name.contains(o))
        })
        .collect();
    files.sort();
    let mut tracks = Vec::new();
    // Two at a time.
    for pair in files.chunks(2) {
        let done: Vec<Result<Track>> = std::thread::scope(|s| {
            let hs: Vec<_> = pair
                .iter()
                .map(|f| s.spawn(move || run_track(config, f, fps)))
                .collect();
            hs.into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("a track's thread panicked")))
                })
                .collect()
        });
        for t in done {
            tracks.push(t?);
        }
    }
    println!(
        "| track | lamp flashes/min | runs/min | run steps/s | steps on time | all-hits/min | drop events with an all-hit | any lit | flash onsets max/s (total light + strobe) | per lamp max/s |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|");
    tracks.iter().for_each(|t| println!("{}", t.row()));
    if tracks.iter().any(|t| !t.wanted.is_empty()) {
        println!("\n| track | at s | wanted | happened | detail |\n|---|---|---|---|---|");
    }
    for t in &tracks {
        t.wanted.iter().for_each(|a| println!("{}", t.moment(a)));
    }
    if steps {
        for t in &tracks {
            println!("\n{}: drop events {:.2?}", t.name, t.events);
            println!("flash onsets (blinders, strobe) {:.2?}", t.onsets);
            println!(
                "\n{}: time, lamps up, F = flash onset, * = off the hits and grid",
                t.name
            );
            for s in &t.steps {
                println!(
                    "{:.3} {:?}{}{}",
                    s.t,
                    s.lamps,
                    if s.flash { " F" } else { "" },
                    if s.on_time { "" } else { " *" }
                );
            }
        }
    }
    Ok(())
}
