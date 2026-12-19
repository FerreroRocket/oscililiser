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
    /// Stream time of the hop that reported each event (same order as `events`). Seconds.
    pub reported: Vec<f64>,
    /// Input length. Seconds.
    pub duration: f64,
    /// Unnormalised features per hop (same rows as `rows`), for raw.csv.
    pub raw: Vec<osc_analysis::RawFeatures>,
}

/// Feed the audio to a fresh analyser one hop at a time.
pub fn run(audio: &wav::Audio, config: &Config) -> Run {
    let mut analyzer = Analyzer::new(audio.sample_rate, config);
    let block = analyzer.hop_size() * 2;
    let mut rows = Vec::with_capacity(audio.samples.len() / block + 1);
    let mut events = Vec::new();
    let mut reported = Vec::new();
    let mut last_frame = 0;
    let mut raw = Vec::with_capacity(rows.capacity());
    for chunk in audio.samples.chunks(block) {
        let (state, ev) = analyzer.process(chunk);
        reported.extend(std::iter::repeat_n(state.time, ev.len()));
        events.extend(ev);
        if state.frame != last_frame {
            last_frame = state.frame;
            let mut row = Vec::with_capacity(rows.first().map_or(0, Vec::len));
            state.write_row(&mut row);
            rows.push(row);
            raw.push(*analyzer.raw());
        }
    }
    Run {
        columns: MusicState::column_names(),
        rows,
        events,
        reported,
        duration: audio.duration(),
        raw,
    }
}

/// raw.csv: the analyser's unnormalised internals per hop (onset detection functions, thresholds,
/// new-power shares, band levels in dB, pitch), for tuning against real music.
fn write_raw(path: &Path, run: &Run) -> Result<()> {
    use std::fmt::Write as _;
    let t = run.columns.iter().position(|c| c == "time").unwrap_or(0);
    let streams = ["kick", "snare", "hat", "broadband"];
    let mut out = String::from("time");
    for p in ["odf", "thr", "share"] {
        for st in streams {
            write!(out, ",{p}_{st}")?;
        }
    }
    for b in osc_core::Band::ALL {
        write!(out, ",db_{}", b.name())?;
    }
    out.push_str(
        ",onset_envelope,onset_gain_db,lufs,width,centroid_hz,rolloff_hz,flatness,sub_pitch_hz,sub_pitch_conf\n",
    );
    for (row, r) in run.rows.iter().zip(&run.raw) {
        write!(out, "{:.4}", row[t])?;
        for v in r
            .onset_odf
            .iter()
            .chain(&r.onset_threshold)
            .chain(&r.onset_share)
        {
            write!(out, ",{v:.4}")?;
        }
        for v in r.spectral.band_db {
            write!(out, ",{v:.2}")?;
        }
        writeln!(
            out,
            ",{:.4},{:.2},{:.2},{:.4},{:.1},{:.1},{:.4},{:.2},{:.3}",
            r.onset_envelope,
            r.onset_gain_db,
            r.loudness_lufs,
            r.width,
            r.spectral.centroid_hz,
            r.spectral.rolloff_hz,
            r.spectral.flatness,
            r.sub_pitch_hz,
            r.sub_pitch_conf
        )?;
    }
    std::fs::write(path, out).with_context(|| format!("writing {}", path.display()))
}

/// The `analyze` command.
pub fn analyze(
    input: &Path,
    out: &Path,
    config: &Config,
    annotation: Option<PathBuf>,
    range: Option<std::ops::Range<f64>>,
) -> Result<()> {
    let audio = wav::read(input)?;
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;

    let t0 = Instant::now();
    let run = run(&audio, config);
    let elapsed = t0.elapsed().as_secs_f64();

    write_features(&out.join("features.csv"), &run)?;
    write_events(&out.join("events.csv"), &run.events)?;
    write_raw(&out.join("raw.csv"), &run)?;

    let ann_path = annotation.or_else(|| Annotation::find_for(input));
    let ann = ann_path.as_deref().map(Annotation::load).transpose()?;
    let title = input
        .file_name()
        .map_or_else(|| "?".into(), |n| n.to_string_lossy().into_owned());
    plot::plot(&out.join("plots.png"), &title, &run, ann.as_ref(), range)?;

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
        "  wrote {}/{{features.csv, events.csv, raw.csv, plots.png}}",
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
