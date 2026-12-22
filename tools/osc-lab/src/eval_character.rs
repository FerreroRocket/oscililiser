//! `osc-lab eval-character`: score Phase 4 (character, sections, drops) against the annotations.
//!
//! For every annotation with audio in `--tracks`:
//! - **drops**: detected `DropStart` vs annotated drops, hit within ±1.5 s → precision / recall;
//! - **sections**: share of time the detected section equals the annotated kind, and share where the
//!   coarse energy class agrees (drop/groove = "full", the rest = "low");
//! - **character**: mean `jitter.slow` / `flow.slow` / `harshness.slow` per rated section, correlated
//!   (Spearman, across all tracks) with the 1–5 ratings.

use crate::analyze;
use crate::annotation::Annotation;
use crate::wav;
use anyhow::{Context, Result};
use osc_core::{Config, EventKind, MusicState, Section};
use std::path::Path;

fn full(s: Section) -> bool {
    matches!(s, Section::Drop | Section::Groove)
}

fn ranks(v: &[f32]) -> Vec<f32> {
    let mut idx: Vec<usize> = (0..v.len()).collect();
    idx.sort_by(|&a, &b| v[a].total_cmp(&v[b]));
    let mut r = vec![0.0; v.len()];
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j + 1 < idx.len() && v[idx[j + 1]] == v[idx[i]] {
            j += 1;
        }
        let avg = (i + j) as f32 / 2.0;
        for k in i..=j {
            r[idx[k]] = avg;
        }
        i = j + 1;
    }
    r
}

/// Spearman rank correlation.
pub fn spearman(x: &[f32], y: &[f32]) -> f32 {
    let (rx, ry) = (ranks(x), ranks(y));
    let n = rx.len() as f32;
    if n < 3.0 {
        return f32::NAN;
    }
    let (mx, my) = (rx.iter().sum::<f32>() / n, ry.iter().sum::<f32>() / n);
    let (mut c, mut vx, mut vy) = (0.0, 0.0, 0.0);
    for (a, b) in rx.iter().zip(&ry) {
        c += (a - mx) * (b - my);
        vx += (a - mx).powi(2);
        vy += (b - my).powi(2);
    }
    c / (vx * vy).sqrt().max(1e-9)
}

pub fn eval_character(
    config: &Config,
    annotations: &Path,
    tracks: &Path,
    only: Option<&str>,
) -> Result<()> {
    let mut paths: Vec<_> = std::fs::read_dir(annotations)
        .with_context(|| format!("reading {}", annotations.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    let (mut tp, mut fp, mut fn_) = (0usize, 0usize, 0usize);
    let (mut same_t, mut class_t, mut total_t) = (0.0f64, 0.0f64, 0.0f64);
    // (detected mean, rating) per feature
    let mut pairs: [Vec<(f32, f32)>; 3] = Default::default();
    println!(
        "{:<26} {:>6} {:>6} {:>6} {:>8} {:>8}  drops detected (annotated)",
        "track", "tp", "fp", "fn", "section", "class"
    );
    for p in paths {
        let a = Annotation::load(&p)?;
        let audio_path = tracks.join(&a.file);
        if a.genre == "synthetic" || !audio_path.exists() {
            continue;
        }
        if only.is_some_and(|x| !a.file.contains(x)) {
            continue;
        }
        let audio = wav::read(&audio_path)?;
        let run = analyze::run(&audio, config);
        let states: Vec<MusicState> = run
            .rows
            .iter()
            .filter_map(|r| MusicState::from_row(r))
            .collect();
        let drops: Vec<f64> = run
            .events
            .iter()
            .filter(|e| e.kind == EventKind::DropStart)
            .map(|e| e.time)
            .collect();
        let (mut t_tp, mut t_fp) = (0, 0);
        for d in &drops {
            if a.drops.iter().any(|x| (x - d).abs() <= 1.5) {
                t_tp += 1;
            } else {
                t_fp += 1;
            }
        }
        let t_fn = a
            .drops
            .iter()
            .filter(|x| !drops.iter().any(|d| (*x - d).abs() <= 1.5))
            .count();
        tp += t_tp;
        fp += t_fp;
        fn_ += t_fn;

        let (mut same, mut class, mut tot) = (0.0, 0.0, 0.0);
        for sec in &a.sections {
            let inside: Vec<&MusicState> = states
                .iter()
                .filter(|s| s.time >= sec.start_s && s.time < sec.end_s)
                .collect();
            if inside.is_empty() {
                continue;
            }
            let n = inside.len() as f64;
            same += inside.iter().filter(|s| s.section == sec.kind).count() as f64;
            class += inside
                .iter()
                .filter(|s| full(s.section) == full(sec.kind))
                .count() as f64;
            tot += n;
            let mean =
                |f: fn(&MusicState) -> f32| inside.iter().map(|s| f(s)).sum::<f32>() / n as f32;
            for (k, (r, f)) in [
                (
                    sec.jitter,
                    (|s: &MusicState| s.jitter.slow) as fn(&MusicState) -> f32,
                ),
                (sec.flow, |s: &MusicState| s.flow.slow),
                (sec.harshness, |s: &MusicState| s.harshness.slow),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(r) = r {
                    pairs[k].push((mean(f), r as f32));
                }
            }
        }
        same_t += same;
        class_t += class;
        total_t += tot;
        let fmt = |v: &[f64]| {
            v.iter()
                .map(|x| format!("{x:.1}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        println!(
            "{:<26} {:>6} {:>6} {:>6} {:>7.0}% {:>7.0}%  {} ({})",
            p.file_stem().unwrap_or_default().to_string_lossy(),
            t_tp,
            t_fp,
            t_fn,
            100.0 * same / tot.max(1.0),
            100.0 * class / tot.max(1.0),
            fmt(&drops),
            fmt(&a.drops)
        );
    }
    let prec = tp as f32 / (tp + fp).max(1) as f32;
    let rec = tp as f32 / (tp + fn_).max(1) as f32;
    println!(
        "\ndrops: precision {:.0}%  recall {:.0}%   sections: exact {:.0}%  full/low class {:.0}%",
        100.0 * prec,
        100.0 * rec,
        100.0 * same_t / total_t.max(1.0),
        100.0 * class_t / total_t.max(1.0)
    );
    for (k, name) in ["jitter", "flow", "harshness"].iter().enumerate() {
        let (x, y): (Vec<f32>, Vec<f32>) = pairs[k].iter().copied().unzip();
        println!(
            "{name:<10} vs your ratings: Spearman {:+.2} over {} sections",
            spearman(&x, &y),
            x.len()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn spearman_basics() {
        let x = [1.0, 2.0, 3.0, 4.0];
        assert!((super::spearman(&x, &[10.0, 20.0, 30.0, 40.0]) - 1.0).abs() < 1e-6);
        assert!((super::spearman(&x, &[4.0, 3.0, 2.0, 1.0]) + 1.0).abs() < 1e-6);
    }
}
