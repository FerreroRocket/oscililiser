//! `osc-lab eval-sweeps`: Phase 9 sweep detection (`SweepStart`/`SweepEnd`) per reference track.
//!
//! The user's original labels (see [`crate::eval_patterns::original_labels`]) that describe sweeping sounds
//! are checked for a `SweepStart` within ±`LABEL_TOL_S`, and the direction where the label implies one.
//! Also prints sweeps per minute, durations, report latency, and (with `--list`) every detection.

use crate::annotation::Annotation;
use crate::eval_patterns::original_labels;
use crate::wav;
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::{Config, EventKind};
use std::path::Path;

/// A label matches a sweep start this close. Seconds.
const LABEL_TOL_S: f64 = 0.3;
/// The user's labels are often placed on the phrase rather than the sound (±1 s off), so a looser
/// match is reported too. Seconds.
const WIDE_TOL_S: f64 = 1.0;

/// Label words that describe a sweeping sound, and the direction they imply (None = either / up-down).
const SWEEP_WORDS: [(&str, Option<bool>); 11] = [
    ("peow", Some(false)),
    ("decreasing", Some(false)),
    ("power down", Some(false)),
    ("increasing pitch", Some(true)),
    ("whip", None),
    ("scratch", None),
    ("wop", None),
    ("boing", None),
    ("impending", None),
    ("screech", None),
    ("zigzag", None),
];

/// The sweep word in a label and its implied direction (`Some(true)` = rising).
pub fn sweep_word(label: &str) -> Option<(&'static str, Option<bool>)> {
    let l = label.to_lowercase();
    SWEEP_WORDS.iter().copied().find(|(w, _)| l.contains(w))
}

struct Sweep {
    start: f64,
    end: f64,
    rising: bool,
    strength: f32,
    /// Hop time at which `SweepStart` was emitted minus its `time`. Seconds.
    latency: f64,
}

fn detect(audio: &wav::Audio, config: &Config) -> Vec<Sweep> {
    let mut analyzer = Analyzer::new(audio.sample_rate, config);
    let block = analyzer.hop_size() * 2;
    let mut out: Vec<Sweep> = Vec::new();
    for chunk in audio.samples.chunks(block) {
        let (state, ev) = analyzer.process(chunk);
        for e in ev {
            match e.kind {
                EventKind::SweepStart { rising } => out.push(Sweep {
                    start: e.time,
                    end: f64::NAN,
                    rising,
                    strength: e.strength,
                    latency: state.time - e.time,
                }),
                EventKind::SweepEnd => {
                    if let Some(s) = out.last_mut() {
                        s.end = e.time;
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

pub fn eval_sweeps(
    config: &Config,
    annotations: &Path,
    tracks: &Path,
    only: Option<&str>,
    list: bool,
) -> Result<()> {
    let mut paths: Vec<_> = std::fs::read_dir(annotations)
        .with_context(|| format!("reading {}", annotations.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    let (mut total, mut hit, mut dir_total, mut dir_ok) = (0usize, 0usize, 0usize, 0usize);
    let mut wide_hit = 0usize;
    let (mut all_sweeps, mut all_minutes) = (0usize, 0.0f64);
    let (mut durs, mut lats) = (Vec::new(), Vec::new());
    println!(
        "sweep labels: a SweepStart within ±{LABEL_TOL_S} s counts; direction checked where implied"
    );
    for p in paths {
        let a = Annotation::load(&p)?;
        let audio_path = tracks.join(&a.file);
        if a.genre == "synthetic" || !audio_path.exists() {
            continue;
        }
        if only.is_some_and(|o| !a.file.contains(o)) {
            continue;
        }
        let audio = wav::read(&audio_path)?;
        let sweeps = detect(&audio, config);
        let minutes = audio.duration() / 60.0;
        all_sweeps += sweeps.len();
        all_minutes += minutes;
        let up = sweeps.iter().filter(|s| s.rising).count();
        let d: Vec<f64> = sweeps.iter().map(|s| s.end - s.start).collect();
        let l: Vec<f64> = sweeps.iter().map(|s| s.latency).collect();
        println!(
            "\n== {} ({:.0} s): {} sweeps ({:.1}/min, {} up / {} down), median duration {:.2} s, median latency {:.0} ms",
            a.file,
            audio.duration(),
            sweeps.len(),
            sweeps.len() as f64 / minutes,
            up,
            sweeps.len() - up,
            median(d.clone()),
            1000.0 * median(l.clone()),
        );
        durs.extend(d);
        lats.extend(l);
        let text = std::fs::read_to_string(&p)?;
        let (mut th, mut tt, mut tw) = (0, 0, 0);
        for (t, label) in original_labels(&text) {
            let Some((word, dir)) = sweep_word(&label) else {
                continue;
            };
            total += 1;
            tt += 1;
            let near = sweeps
                .iter()
                .filter(|s| (s.start - t).abs() <= WIDE_TOL_S)
                .min_by(|a, b| (a.start - t).abs().total_cmp(&(b.start - t).abs()));
            let shown = match near {
                Some(s) => {
                    let close = (s.start - t).abs() <= LABEL_TOL_S;
                    wide_hit += 1;
                    tw += 1;
                    if close {
                        hit += 1;
                        th += 1;
                    }
                    let dir_note = match dir {
                        Some(want) => {
                            dir_total += 1;
                            if want == s.rising {
                                dir_ok += 1;
                                "dir ok"
                            } else {
                                "dir WRONG"
                            }
                        }
                        None => "",
                    };
                    format!(
                        "{} {:+.2} s {} {:.2} s str {:.2} {dir_note}",
                        if close { "HIT " } else { "near" },
                        s.start - t,
                        if s.rising { "up" } else { "down" },
                        s.end - s.start,
                        s.strength
                    )
                }
                None => {
                    let nearest = sweeps
                        .iter()
                        .map(|s| s.start - t)
                        .min_by(|a, b| a.abs().total_cmp(&b.abs()));
                    match nearest {
                        Some(d) => format!("miss (nearest {d:+.2} s)"),
                        None => "miss".into(),
                    }
                }
            };
            println!(
                "    {t:>7.2} [{word:<10}] {:<36} {shown}",
                label.chars().take(36).collect::<String>()
            );
        }
        if tt > 0 {
            let chance = |tol: f64| {
                100.0 * (1.0 - (-(sweeps.len() as f64) / audio.duration() * 2.0 * tol).exp())
            };
            println!(
                "  recall {th}/{tt} within ±{LABEL_TOL_S} s (chance {:.0}%), {tw}/{tt} within ±{WIDE_TOL_S} s (chance {:.0}%)",
                chance(LABEL_TOL_S),
                chance(WIDE_TOL_S)
            );
        }
        if list {
            for s in &sweeps {
                println!(
                    "    sweep {:>7.2}–{:<7.2} {:<4} str {:.2} lat {:.0} ms",
                    s.start,
                    s.end,
                    if s.rising { "up" } else { "down" },
                    s.strength,
                    1000.0 * s.latency
                );
            }
        }
    }
    let edges = [0.0, 0.15, 0.3, 0.6, 1.2, f64::INFINITY];
    let hist: Vec<String> = edges
        .windows(2)
        .map(|w| {
            let n = durs.iter().filter(|&&d| d >= w[0] && d < w[1]).count();
            format!("{:.2}–{:.2} s: {n}", w[0], w[1])
        })
        .collect();
    println!("\nsweep durations: {}", hist.join(", "));
    println!(
        "sweep labels hit: {hit}/{total} within ±{LABEL_TOL_S} s, {wide_hit}/{total} within ±{WIDE_TOL_S} s; direction right {dir_ok}/{dir_total}; {all_sweeps} sweeps, {:.1}/min overall; median duration {:.2} s, median latency {:.0} ms",
        all_sweeps as f64 / all_minutes.max(1e-9),
        median(durs),
        1000.0 * median(lats)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_words_and_directions() {
        assert_eq!(sweep_word("Peow peow sound"), Some(("peow", Some(false))));
        assert_eq!(
            sweep_word("decreasing bass tone again"),
            Some(("decreasing", Some(false)))
        );
        assert_eq!(sweep_word("dj disk scratch"), Some(("scratch", None)));
        assert_eq!(sweep_word("breakdown"), None);
    }
}
