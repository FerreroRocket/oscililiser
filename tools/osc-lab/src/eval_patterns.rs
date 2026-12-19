//! `osc-lab eval-patterns`: Phase 8 pattern memory and motif statistics per reference track.
//!
//! For each annotated track with audio: detected onsets per stream, `PatternHit`s added per stream, the
//! motifs and their occurrence counts. The user's original labels (the `# ---- Original labels` comment
//! block of the annotation) that mention a repeated sound effect are checked for a `Motif` within
//! ±`LABEL_TOL_S`, and whether the same id recurs across those labels.

use crate::analyze;
use crate::annotation::Annotation;
use crate::wav;
use anyhow::{Context, Result};
use osc_core::{Config, EventKind};
use std::collections::BTreeMap;
use std::path::Path;

/// A label matches a motif this close. Seconds.
const LABEL_TOL_S: f64 = 0.2;

/// Words in a label that mark a repeated, recognisable sound effect.
const SOUND_WORDS: [&str; 9] = [
    "peow",
    "wop",
    "whip",
    "scratch",
    "boing",
    "hickup",
    "zigzag",
    "decreasing bass tone",
    "sound effect",
];

/// `(time, text)` of the original labels in an annotation file's trailing comment block.
pub fn original_labels(text: &str) -> Vec<(f64, String)> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with("# ---- Original labels") {
            inside = true;
            continue;
        }
        if !inside {
            continue;
        }
        let Some(rest) = line.strip_prefix('#') else {
            continue;
        };
        if let Some((t, label)) = rest.split_once('|')
            && let Ok(t) = t.trim().parse::<f64>()
        {
            let item = (t, label.trim().to_string());
            // Some files repeat the block; keep each label once.
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out
}

/// The sound word a label mentions, if any.
pub fn sound_word(label: &str) -> Option<&'static str> {
    let l = label.to_lowercase();
    SOUND_WORDS.iter().copied().find(|w| l.contains(w))
}

pub fn eval_patterns(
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
    let names = ["kick", "snare", "hat", "other"];
    let (mut lab_total, mut lab_hit) = (0usize, 0usize);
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
        let run = analyze::run(&audio, config);
        let minutes = run.duration / 60.0;
        let mut onsets = [0usize; 4];
        let mut pattern = [0usize; 4];
        let mut pattern_strength = [0.0f64; 4];
        let mut motifs: BTreeMap<u8, Vec<f64>> = BTreeMap::new();
        for e in &run.events {
            match e.kind {
                EventKind::Kick => onsets[0] += 1,
                EventKind::Snare => onsets[1] += 1,
                EventKind::Hat => onsets[2] += 1,
                EventKind::Onset | EventKind::Crash => onsets[3] += 1,
                EventKind::PatternHit { stream } => {
                    pattern[stream as usize] += 1;
                    pattern_strength[stream as usize] += f64::from(e.strength);
                }
                EventKind::Motif { id } => motifs.entry(id).or_default().push(e.time),
                _ => {}
            }
        }
        println!("\n== {} ({:.0} s)", a.file, run.duration);
        for s in 0..4 {
            println!(
                "  {:<6} onsets {:>5} ({:>4.0}/min)   pattern hits +{:>5} ({:>4.0}/min, +{:>3.0}%, mean strength {:.2})",
                names[s],
                onsets[s],
                onsets[s] as f64 / minutes,
                pattern[s],
                pattern[s] as f64 / minutes,
                100.0 * pattern[s] as f64 / onsets[s].max(1) as f64,
                pattern_strength[s] / pattern[s].max(1) as f64,
            );
        }
        let total: usize = motifs.values().map(Vec::len).sum();
        println!(
            "  motifs: {} ids, {} events ({:.0}/min)",
            motifs.len(),
            total,
            total as f64 / minutes
        );
        for (id, times) in &motifs {
            let first: Vec<String> = times.iter().take(6).map(|t| format!("{t:.2}")).collect();
            println!(
                "    id {id:>2}: {:>4}×  first at {}",
                times.len(),
                first.join(", ")
            );
        }
        let text = std::fs::read_to_string(&p)?;
        let labels: Vec<(f64, String, &str)> = original_labels(&text)
            .into_iter()
            .filter_map(|(t, l)| sound_word(&l).map(|w| (t, l, w)))
            .collect();
        if labels.is_empty() {
            continue;
        }
        println!("  sound-effect labels (motif within ±{LABEL_TOL_S} s):");
        let mut ids_by_word: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
        for (t, label, word) in &labels {
            let near: Vec<(u8, f64)> = motifs
                .iter()
                .flat_map(|(&id, ts)| ts.iter().map(move |&x| (id, x - t)))
                .filter(|(_, d)| d.abs() <= LABEL_TOL_S)
                .collect();
            let nearest = motifs
                .iter()
                .flat_map(|(&id, ts)| ts.iter().map(move |&x| (id, x - t)))
                .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
            lab_total += 1;
            if !near.is_empty() {
                lab_hit += 1;
            }
            ids_by_word
                .entry(word)
                .or_default()
                .extend(near.iter().map(|n| n.0));
            let shown = if near.is_empty() {
                match nearest {
                    Some((id, d)) => format!("none (nearest id {id} at {d:+.2} s)"),
                    None => "none".into(),
                }
            } else {
                near.iter()
                    .map(|(id, d)| format!("id {id} {d:+.2}s"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            println!(
                "    {t:>7.2} {:<40} {shown}",
                label.chars().take(40).collect::<String>()
            );
        }
        for (word, ids) in ids_by_word {
            let mut counts: BTreeMap<u8, usize> = BTreeMap::new();
            for id in ids {
                *counts.entry(id).or_default() += 1;
            }
            let recurring: Vec<String> = counts
                .iter()
                .filter(|(_, n)| **n >= 2)
                .map(|(id, n)| format!("id {id} ×{n}"))
                .collect();
            println!(
                "    '{word}': same id recurs: {}",
                if recurring.is_empty() {
                    "no".to_string()
                } else {
                    recurring.join(", ")
                }
            );
        }
    }
    println!("\nsound-effect labels with a motif within ±{LABEL_TOL_S} s: {lab_hit}/{lab_total}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_original_labels_once() {
        let text = "x = 1\n# ---- Original labels (time s | your note) ----\n#    75.42 | A peow peow sound\n#   105.40 | breakdown\n#    75.42 | A peow peow sound\n";
        let l = original_labels(text);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0], (75.42, "A peow peow sound".to_string()));
        assert_eq!(sound_word(&l[0].1), Some("peow"));
        assert_eq!(sound_word(&l[1].1), None);
    }
}
