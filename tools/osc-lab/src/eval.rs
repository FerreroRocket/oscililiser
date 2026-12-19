//! `osc-lab eval`: tempo and beat-tracking scores per track against the annotations.
//!
//! For every annotation in `testdata/annotations/` that has a `bpm` and a matching audio file in
//! `testdata/tracks/` (plus the synthetic fixtures, whose truth is exact), the analyser runs over the
//! whole file and this prints:
//! - **BPM**: the median `tempo_bpm` after the first 10 s, its error against the annotation, the
//!   share of that time spent within ±1 BPM, and the metrical relation (×2, ÷2, ×3/2, …) when it is
//!   wrong by a whole ratio;
//! - **beat F**: F-measure of the beats the beat clock produced (every wrap of `beat_phase`) against
//!   the reference beats, ±70 ms tolerance, first 5 s skipped (the MIREX convention);
//! - **bar**: for annotations with a downbeat, the share of estimated bar starts within ±70 ms of
//!   a true downbeat.
//!
//! Reference beats are exact when the annotation gives `first_downbeat_s` (fixtures always do). For
//! real tracks without one, the reference is the annotated tempo's grid with its phase (and a ±0.5 %
//! tempo correction for drift) fitted every 20 s to the detected kicks (double weight) and snares. Windows with too few
//! drums to fit are left out of the score. These rows are marked `fit` in the `ref` column: they check
//! that the clock sits on the drums at the right tempo, not which drums are the beat, so an off-beat
//! lock costs score but a lock to the wrong drum pattern may not.

use crate::analyze;
use crate::annotation::Annotation;
use crate::wav;
use anyhow::{Context, Result};
use osc_core::{Config, EventKind};
use std::path::{Path, PathBuf};

/// Beat-matching tolerance. Seconds.
const TOL_S: f64 = 0.07;
/// Beats before this are not scored. Seconds.
const SKIP_BEATS_S: f64 = 5.0;
/// Tempo is not scored before this. Seconds.
const SKIP_TEMPO_S: f64 = 10.0;
/// Reference-grid fitting window. Seconds.
const FIT_WINDOW_S: f64 = 20.0;
/// A fitting window needs this much weight (kick 2, snare 1) on the grid to count.
const FIT_MIN_HITS: usize = 18;

struct Case {
    name: String,
    genre: String,
    bpm: f32,
    first_downbeat: Option<f64>,
    audio: Source,
}

enum Source {
    File(PathBuf),
    Fixture(osc_analysis::fixtures::Fixture),
}

struct Score {
    name: String,
    genre: String,
    truth_bpm: f32,
    est_bpm: f32,
    within_1: f32,
    relation: &'static str,
    beat_f: Option<f32>,
    fitted: bool,
    bar_acc: Option<f32>,
    half_time_share: f32,
    /// Beat F per 20 s window: (start s, F and F against the reference shifted half a beat, or None
    /// when the window has no reference).
    windows: Vec<(f64, Option<(f32, f32)>)>,
}

pub fn eval(
    config: &Config,
    annotations: &Path,
    tracks: &Path,
    fixtures: bool,
    only: Option<&str>,
    detail: bool,
) -> Result<()> {
    let mut cases = Vec::new();
    if fixtures {
        for fx in osc_analysis::fixtures::all(48_000) {
            if let Some(bpm) = fx.truth.bpm {
                cases.push(Case {
                    name: fx.name.to_string(),
                    genre: "synthetic".into(),
                    bpm,
                    first_downbeat: fx.truth.first_downbeat,
                    audio: Source::Fixture(fx),
                });
            }
        }
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(annotations)
        .with_context(|| format!("reading {}", annotations.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    for p in paths {
        let stem = p
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let Some(audio) = ["flac", "wav"]
            .iter()
            .map(|e| tracks.join(format!("{stem}.{e}")))
            .find(|a| a.is_file())
        else {
            continue;
        };
        let a = Annotation::load(&p)?;
        let Some(bpm) = a.bpm else { continue };
        cases.push(Case {
            name: stem,
            genre: a.genre,
            bpm,
            first_downbeat: a.first_downbeat_s,
            audio: Source::File(audio),
        });
    }
    if let Some(o) = only {
        let o = o.to_lowercase();
        cases.retain(|c| c.name.to_lowercase().contains(&o));
    }
    anyhow::ensure!(!cases.is_empty(), "nothing to evaluate");

    let scores: Vec<Result<Score>> = std::thread::scope(|s| {
        let handles: Vec<_> = cases
            .iter()
            .map(|c| s.spawn(move || score(c, config)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("eval thread panicked"))
            .collect()
    });

    println!(
        "{:<28} {:<9} {:>6} {:>7} {:>6} {:>6} {:>5} {:>6} {:>4} {:>5} {:>5}",
        "track", "genre", "truth", "est", "err", "±1%t", "rel", "beatF", "ref", "bar", "half"
    );
    let mut real = (0, 0);
    let mut octave_dnb = 0;
    let mut f_sum = (0.0, 0);
    for r in scores {
        let s = r?;
        let err = s.est_bpm - s.truth_bpm;
        println!(
            "{:<28} {:<9} {:>6.1} {:>7.2} {:>+6.2} {:>5.0}% {:>5} {:>6} {:>4} {:>5} {:>4.0}%",
            truncate(&s.name, 28),
            s.genre,
            s.truth_bpm,
            s.est_bpm,
            err,
            100.0 * s.within_1,
            s.relation,
            s.beat_f.map_or("—".into(), |f| format!("{f:.3}")),
            if s.fitted { "fit" } else { "true" },
            s.bar_acc
                .map_or("—".into(), |b| format!("{:.0}%", 100.0 * b)),
            100.0 * s.half_time_share,
        );
        if detail {
            let cells: Vec<String> = s
                .windows
                .iter()
                .map(|(t, f)| {
                    let cell = f.map_or("—".into(), |(f, h)| {
                        // Flag windows where the half-beat-shifted reference fits clearly better.
                        if h > f + 0.3 {
                            format!("{f:.2}(½:{h:.2})")
                        } else {
                            format!("{f:.2}")
                        }
                    });
                    format!("{t:.0}:{cell}")
                })
                .collect();
            println!(
                "    F per 20 s (½: against the reference shifted half a beat): {}",
                cells.join(" ")
            );
        }
        if s.genre != "synthetic" {
            real.1 += 1;
            if err.abs() <= 1.0 {
                real.0 += 1;
            }
            if let Some(f) = s.beat_f {
                f_sum.0 += f;
                f_sum.1 += 1;
            }
            if matches!(s.genre.as_str(), "dnb" | "jungle") && s.relation != "1" {
                octave_dnb += 1;
            }
        }
    }
    if real.1 > 0 {
        println!(
            "\nreference tracks: BPM within ±1 on {}/{} ({:.0} %); mean beat F {:.3}; octave errors on dnb/jungle: {}",
            real.0,
            real.1,
            100.0 * real.0 as f32 / real.1 as f32,
            if f_sum.1 > 0 {
                f_sum.0 / f_sum.1 as f32
            } else {
                0.0
            },
            octave_dnb
        );
    }
    Ok(())
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn score(c: &Case, config: &Config) -> Result<Score> {
    let audio = match &c.audio {
        Source::File(p) => wav::read(p)?,
        Source::Fixture(fx) => wav::Audio {
            sample_rate: fx.sample_rate,
            samples: fx.samples.clone(),
        },
    };
    let run = analyze::run(&audio, config);
    let col = |name: &str| {
        run.columns
            .iter()
            .position(|c| c == name)
            .unwrap_or_else(|| panic!("no column {name}"))
    };
    let (ti, bi, pi, ri, hi) = (
        col("time"),
        col("tempo_bpm"),
        col("beat_phase"),
        col("bar_phase"),
        col("half_time"),
    );

    // Tempo.
    let tempi: Vec<f32> = run
        .rows
        .iter()
        .filter(|r| r[ti] >= SKIP_TEMPO_S.min(0.5 * run.duration))
        .map(|r| r[bi] as f32)
        .collect();
    let mut sorted: Vec<f32> = tempi.iter().copied().filter(|&b| b > 0.0).collect();
    sorted.sort_by(f32::total_cmp);
    let est = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
    let within_1 = if tempi.is_empty() {
        0.0
    } else {
        tempi.iter().filter(|&&b| (b - c.bpm).abs() <= 1.0).count() as f32 / tempi.len() as f32
    };
    let half_time_share =
        run.rows.iter().filter(|r| r[hi] > 0.5).count() as f32 / run.rows.len().max(1) as f32;

    // Estimated beats and bar starts: wraps of beat_phase / bar_phase.
    let mut beats = Vec::new();
    let mut bars = Vec::new();
    for w in run.rows.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if b[bi] <= 0.0 {
            continue;
        }
        let period = 60.0 / b[bi];
        if b[pi] < a[pi] - 0.5 {
            let t = b[ti] - b[pi] * period;
            beats.push(t);
            if b[ri] < a[ri] - 0.5 {
                bars.push(t);
            }
        }
    }
    let period = 60.0 / f64::from(c.bpm);
    let (reference, scored_spans) = match c.first_downbeat {
        Some(t0) => {
            let k0 = ((SKIP_BEATS_S - t0) / period).ceil() as i64;
            let refs: Vec<f64> = (k0..)
                .map(|k| t0 + k as f64 * period)
                .take_while(|&t| t < run.duration)
                .collect();
            (refs, vec![(SKIP_BEATS_S, run.duration)])
        }
        None => fit_reference(&run.events, period, run.duration),
    };
    let in_spans = |t: f64| scored_spans.iter().any(|&(a, b)| t >= a && t < b);
    let est_beats: Vec<f64> = beats.iter().copied().filter(|&t| in_spans(t)).collect();
    let beat_f = (!reference.is_empty()).then(|| f_measure(&est_beats, &reference));
    let mut windows = Vec::new();
    let mut w0 = SKIP_BEATS_S;
    while w0 < run.duration {
        let w1 = w0 + FIT_WINDOW_S;
        let r: Vec<f64> = reference
            .iter()
            .copied()
            .filter(|&t| t >= w0 && t < w1)
            .collect();
        let e: Vec<f64> = est_beats
            .iter()
            .copied()
            .filter(|&t| t >= w0 && t < w1)
            .collect();
        let shifted: Vec<f64> = r.iter().map(|t| t + 0.5 * period).collect();
        windows.push((
            w0,
            (!r.is_empty()).then(|| (f_measure(&e, &r), f_measure(&e, &shifted))),
        ));
        w0 = w1;
    }
    let bar_acc = c.first_downbeat.map(|t0| {
        let bar = 4.0 * period;
        let bars: Vec<f64> = bars
            .iter()
            .copied()
            .filter(|&t| t >= SKIP_BEATS_S)
            .collect();
        if bars.is_empty() {
            return 0.0;
        }
        bars.iter()
            .filter(|&&t| {
                let d = (t - t0).rem_euclid(bar);
                d.min(bar - d) <= TOL_S
            })
            .count() as f32
            / bars.len() as f32
    });

    Ok(Score {
        name: c.name.clone(),
        genre: c.genre.clone(),
        truth_bpm: c.bpm,
        est_bpm: est,
        within_1,
        relation: relation(est, c.bpm),
        beat_f,
        fitted: c.first_downbeat.is_none(),
        bar_acc,
        half_time_share,
        windows,
    })
}

/// Metrical relation of an estimate to the truth.
fn relation(est: f32, truth: f32) -> &'static str {
    if est <= 0.0 {
        return "none";
    }
    let r = est / truth;
    for (ratio, name) in [
        (1.0, "1"),
        (2.0, "×2"),
        (0.5, "÷2"),
        (1.5, "×3/2"),
        (2.0 / 3.0, "×2/3"),
        (3.0, "×3"),
        (1.0 / 3.0, "÷3"),
        (4.0, "×4"),
        (0.25, "÷4"),
    ] {
        if (r / ratio - 1.0).abs() < 0.03 {
            return name;
        }
    }
    "other"
}

/// Reference beats for a track without an annotated downbeat: per window, the grid at the annotated
/// period (±0.5 %) whose phase puts the most kicks (weight 2) and snares (1) within ±35 ms. Returns the beats and
/// the spans that could be fitted.
fn fit_reference(
    events: &[osc_core::Event],
    period: f64,
    duration: f64,
) -> (Vec<f64>, Vec<(f64, f64)>) {
    // Kicks count double: they define the beat in every genre here, while a detected "snare" can be
    // an off-beat clap or stab (Halcyon).
    let drums: Vec<(f64, usize)> = events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Kick => Some((e.time, 2)),
            EventKind::Snare => Some((e.time, 1)),
            _ => None,
        })
        .collect();
    let mut refs = Vec::new();
    let mut spans = Vec::new();
    let mut start = SKIP_BEATS_S;
    while start < duration {
        let end = (start + FIT_WINDOW_S).min(duration);
        let hits: Vec<(f64, usize)> = drums
            .iter()
            .copied()
            .filter(|&(t, _)| t >= start && t < end)
            .collect();
        let mut best = (0usize, 0.0, period);
        for s in -10..=10 {
            let p = period * (1.0 + 0.0005 * f64::from(s));
            let steps = (p / 0.002) as usize;
            for i in 0..steps {
                let phase = i as f64 * 0.002;
                let n: usize = hits
                    .iter()
                    .filter(|&&(t, _)| {
                        let d = (t - start - phase).rem_euclid(p);
                        d.min(p - d) <= 0.035
                    })
                    .map(|&(_, w)| w)
                    .sum();
                if n > best.0 {
                    best = (n, phase, p);
                }
            }
        }
        if best.0 >= FIT_MIN_HITS {
            let (_, phase, p) = best;
            let mut t = start + phase;
            while t < end {
                refs.push(t);
                t += p;
            }
            spans.push((start, end));
        }
        start = end;
    }
    (refs, spans)
}

/// F-measure of `est` against `reference` with ±`TOL_S`, one-to-one matching.
fn f_measure(est: &[f64], reference: &[f64]) -> f32 {
    if est.is_empty() || reference.is_empty() {
        return 0.0;
    }
    let mut used = vec![false; reference.len()];
    let mut hits = 0usize;
    let mut j = 0;
    for &t in est {
        while j < reference.len() && reference[j] < t - TOL_S {
            j += 1;
        }
        let mut k = j;
        while k < reference.len() && reference[k] <= t + TOL_S {
            if !used[k] {
                used[k] = true;
                hits += 1;
                break;
            }
            k += 1;
        }
    }
    let p = hits as f32 / est.len() as f32;
    let r = hits as f32 / reference.len() as f32;
    if p + r > 0.0 {
        2.0 * p * r / (p + r)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_measure_counts_one_to_one_within_tolerance() {
        let r = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(f_measure(&r, &r), 1.0);
        // Two estimates near one reference count once; one estimate is out of tolerance.
        let e = [1.01, 1.02, 2.5, 3.0];
        let f = f_measure(&e, &r);
        assert!((f - 2.0 * 0.5 * 0.5 / 1.0).abs() < 1e-6, "{f}");
    }

    #[test]
    fn relation_names_octave_errors() {
        assert_eq!(relation(87.6, 175.0), "÷2");
        assert_eq!(relation(174.2, 175.0), "1");
        assert_eq!(relation(116.7, 175.0), "×2/3");
        assert_eq!(relation(0.0, 175.0), "none");
    }
}
