//! `osc-lab analyze`: run the analyser over a WAV and write features.csv, events.csv and plots.png.

use crate::annotation::Annotation;
use crate::{plot, wav};
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::{Config, Event, MusicState};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Everything one analysis run produced, kept in memory for plotting.
pub struct Run {
    /// `MusicState::column_names()`.
    pub columns: Vec<String>,
    /// One row per hop.
    pub rows: Vec<Vec<f64>>,
    /// Every detected event.
    pub events: Vec<Event>,
    /// Input length. Seconds.
    pub duration: f64,
}

/// Feed the audio to a fresh analyser one hop at a time.
pub fn run(audio: &wav::Audio, config: &Config) -> Run {
    let mut analyzer = Analyzer::new(audio.sample_rate, config);
    let block = analyzer.hop_size() * 2;
    let mut rows = Vec::with_capacity(audio.samples.len() / block + 1);
    let mut events = Vec::new();
    let mut last_frame = 0;
    for chunk in audio.samples.chunks(block) {
        let (state, ev) = analyzer.process(chunk);
        events.extend(ev);
        if state.frame != last_frame {
            last_frame = state.frame;
            let mut row = Vec::with_capacity(rows.first().map_or(0, Vec::len));
            state.write_row(&mut row);
            rows.push(row);
        }
    }
    Run {
        columns: MusicState::column_names(),
        rows,
        events,
        duration: audio.duration(),
    }
}

/// The `analyze` command.
pub fn analyze(
    input: &Path,
    out: &Path,
    config: &Config,
    annotation: Option<PathBuf>,
) -> Result<()> {
    let audio = wav::read(input)?;
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;

    let t0 = Instant::now();
    let run = run(&audio, config);
    let elapsed = t0.elapsed().as_secs_f64();

    write_features(&out.join("features.csv"), &run)?;
    write_events(&out.join("events.csv"), &run.events)?;

    let ann_path = annotation.or_else(|| Annotation::find_for(input));
    let ann = ann_path.as_deref().map(Annotation::load).transpose()?;
    let title = input
        .file_name()
        .map_or_else(|| "?".into(), |n| n.to_string_lossy().into_owned());
    plot::plot(&out.join("plots.png"), &title, &run, ann.as_ref())?;

    println!(
        "{}: {:.1} s @ {} Hz -> {} hops, {} events in {:.2} s ({:.0}x realtime)",
        input.display(),
        run.duration,
        audio.sample_rate,
        run.rows.len(),
        run.events.len(),
        elapsed,
        run.duration / elapsed.max(1e-9)
    );
    let mut counts = std::collections::BTreeMap::new();
    for e in &run.events {
        *counts.entry(e.kind.name()).or_insert(0) += 1;
    }
    for (k, n) in counts {
        println!("  {k:>16}: {n}");
    }
    if let Some(p) = ann_path {
        println!("  annotation: {}", p.display());
    }
    println!(
        "  wrote {}/{{features.csv, events.csv, plots.png}}",
        out.display()
    );
    Ok(())
}

fn write_features(path: &Path, run: &Run) -> Result<()> {
    let mut w = BufWriter::new(
        std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?,
    );
    writeln!(w, "{}", run.columns.join(","))?;
    for row in &run.rows {
        for (i, x) in row.iter().enumerate() {
            if i > 0 {
                w.write_all(b",")?;
            }
            // Integers print bare, `time` (an f64) at full precision, everything else at f32 precision.
            if x.fract() == 0.0 || i == 0 {
                write!(w, "{x}")?;
            } else {
                write!(w, "{}", *x as f32)?;
            }
        }
        w.write_all(b"\n")?;
    }
    w.flush()?;
    Ok(())
}

fn write_events(path: &Path, events: &[Event]) -> Result<()> {
    let mut w = BufWriter::new(
        std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?,
    );
    writeln!(w, "time,kind,strength,detail")?;
    for e in events {
        writeln!(
            w,
            "{:.6},{},{},{}",
            e.time,
            e.kind.name(),
            e.strength,
            e.kind.detail()
        )?;
    }
    w.flush()?;
    Ok(())
}
