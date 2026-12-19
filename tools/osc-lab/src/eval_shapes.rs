//! `osc-lab eval-shapes`: Phase 10 shape recognition (`Shape { id, contour }`) per reference track, compared
//! with Phase 8 `Motif`.
//!
//! Per track: ids, events per minute, the contour histogram and the report lag (hop time of the report −
//! the event's `time`). The user's original labels that name a repeated sound effect (see
//! [`crate::eval_patterns::sound_word`]) are matched to the nearest event within ±`LABEL_TOL_S`:
//! - **recall**: labels with an event;
//! - **same-id agreement**: over pairs of matched labels with the same sound word in a track, the share
//!   whose events have the same id, against the chance agreement Σ p(id)² of that track's id frequencies;
//! - **purity**: for each labelled sound's majority id, the share of that id's events within ±`WIDE_TOL_S`
//!   of a label of that sound (a lower bound: the user did not label every occurrence).
//!
//! With `--strips <dir>`, writes one PNG per (track, id) for the most frequent ids: log-frequency
//! spectrogram strips of up to `STRIP_MEMBERS` members side by side (each from 50 ms before the event to
//! 550 ms after), for checking by eye whether a cluster's members look alike.

use crate::annotation::Annotation;
use crate::eval_patterns::{original_labels, sound_word};
use crate::wav;
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::{Config, Contour, EventKind};
use std::collections::BTreeMap;
use std::path::Path;

/// A label matches an event this close. Seconds (the user's labels are often a few hundred ms off).
const LABEL_TOL_S: f64 = 0.5;
/// Purity counts events this close to a label. Seconds.
const WIDE_TOL_S: f64 = 1.0;
/// Members drawn per strip image.
const STRIP_MEMBERS: usize = 12;
/// Ids drawn per track.
const STRIP_IDS: usize = 6;

#[derive(Clone, Copy)]
struct Ev {
    time: f64,
    id: u8,
    contour: Option<Contour>,
    lag: f64,
}

struct Detected {
    shapes: Vec<Ev>,
    motifs: Vec<Ev>,
    log: Vec<osc_analysis::ShapeLog>,
}

fn detect(audio: &wav::Audio, config: &Config) -> Detected {
    let mut analyzer = Analyzer::new(audio.sample_rate, config);
    analyzer.enable_shape_log();
    let block = analyzer.hop_size() * 2;
    let (mut shapes, mut motifs) = (Vec::new(), Vec::new());
    for chunk in audio.samples.chunks(block) {
        let (state, ev) = analyzer.process(chunk);
        for e in ev {
            match e.kind {
                EventKind::Shape { id, contour } => shapes.push(Ev {
                    time: e.time,
                    id,
                    contour: Some(contour),
                    lag: state.time - e.time,
                }),
                EventKind::Motif { id } => motifs.push(Ev {
                    time: e.time,
                    id,
                    contour: None,
                    lag: state.time - e.time,
                }),
                _ => {}
            }
        }
    }
    Detected {
        shapes,
        motifs,
        log: analyzer.shape_log().to_vec(),
    }
}

fn quantile(mut v: Vec<f64>, q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// Label-based scores of one detector, accumulated over tracks.
#[derive(Default)]
struct Score {
    labels: usize,
    hits: usize,
    pairs: usize,
    same: usize,
    chance: f64,
    purity_num: usize,
    purity_den: usize,
    /// Expected recall of events at random times with the same rate.
    chance_hits: f64,
}

impl Score {
    fn line(&self, name: &str) -> String {
        format!(
            "{name:<6} recall {}/{} ({:.0}%, chance {:.0}%), same-id agreement {}/{} pairs ({:.0}%, chance {:.0}%), purity {}/{} ({:.0}%)",
            self.hits,
            self.labels,
            pct(self.hits, self.labels),
            100.0 * self.chance_hits / self.labels.max(1) as f64,
            self.same,
            self.pairs,
            pct(self.same, self.pairs),
            100.0 * self.chance / self.pairs.max(1) as f64,
            self.purity_num,
            self.purity_den,
            pct(self.purity_num, self.purity_den),
        )
    }
}

fn pct(a: usize, b: usize) -> f64 {
    100.0 * a as f64 / b.max(1) as f64
}

/// Score one track's events against its sound-effect labels; prints per-label lines when `verbose`.
fn score(
    evs: &[Ev],
    duration: f64,
    labels: &[(f64, String, &'static str)],
    s: &mut Score,
    verbose: bool,
) {
    s.chance_hits +=
        labels.len() as f64 * (1.0 - (-(evs.len() as f64) / duration * 2.0 * LABEL_TOL_S).exp());
    let mut freq: BTreeMap<u8, usize> = BTreeMap::new();
    for e in evs {
        *freq.entry(e.id).or_default() += 1;
    }
    let chance_pair: f64 = freq
        .values()
        .map(|&n| (n as f64 / evs.len().max(1) as f64).powi(2))
        .sum();
    let mut by_word: BTreeMap<&str, Vec<(f64, Option<u8>)>> = BTreeMap::new();
    for (t, label, word) in labels {
        let near = evs
            .iter()
            .filter(|e| (e.time - t).abs() <= LABEL_TOL_S)
            .min_by(|a, b| (a.time - t).abs().total_cmp(&(b.time - t).abs()));
        s.labels += 1;
        if near.is_some() {
            s.hits += 1;
        }
        by_word
            .entry(word)
            .or_default()
            .push((*t, near.map(|e| e.id)));
        if verbose {
            let shown = match near {
                Some(e) => format!(
                    "id {:>2} {:+.2} s {}",
                    e.id,
                    e.time - t,
                    e.contour.map_or("", |c| c.name())
                ),
                None => "-".into(),
            };
            println!(
                "      {t:>7.2} {:<38} {shown}",
                label.chars().take(38).collect::<String>()
            );
        }
    }
    for (_, occ) in by_word {
        let ids: Vec<u8> = occ.iter().filter_map(|o| o.1).collect();
        for i in 0..ids.len() {
            for j in i + 1..ids.len() {
                s.pairs += 1;
                s.chance += chance_pair;
                if ids[i] == ids[j] {
                    s.same += 1;
                }
            }
        }
        // Majority id of this sound, and how many of its events are near one of the sound's labels.
        let mut counts: BTreeMap<u8, usize> = BTreeMap::new();
        for &id in &ids {
            *counts.entry(id).or_default() += 1;
        }
        if let Some((&maj, &n)) = counts.iter().max_by_key(|(_, n)| **n)
            && n >= 2
        {
            let members: Vec<&Ev> = evs.iter().filter(|e| e.id == maj).collect();
            s.purity_den += members.len();
            s.purity_num += members
                .iter()
                .filter(|e| occ.iter().any(|o| (o.0 - e.time).abs() <= WIDE_TOL_S))
                .count();
        }
    }
}

pub fn eval_shapes(
    config: &Config,
    annotations: &Path,
    tracks: &Path,
    only: Option<&str>,
    strips: Option<&Path>,
    verbose: bool,
) -> Result<()> {
    // Shapes are off by default in the product; the eval always measures them.
    let mut config = config.clone();
    config.analysis.shapes.enabled = true;
    let config = &config;
    let mut paths: Vec<_> = std::fs::read_dir(annotations)
        .with_context(|| format!("reading {}", annotations.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    let (mut shape_score, mut motif_score) = (Score::default(), Score::default());
    let (mut all_lags, mut all_shapes, mut all_motifs, mut all_min) =
        (Vec::new(), 0usize, 0usize, 0.0f64);
    let mut all_hist = [0usize; 6];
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
        let det = detect(&audio, config);
        let minutes = audio.duration() / 60.0;
        all_min += minutes;
        all_shapes += det.shapes.len();
        all_motifs += det.motifs.len();
        let mut ids: BTreeMap<u8, (usize, Contour)> = BTreeMap::new();
        let mut hist = [0usize; 6];
        for e in &det.shapes {
            let c = e.contour.expect("shape");
            ids.entry(e.id).or_insert((0, c)).0 += 1;
            hist[c as usize] += 1;
            all_hist[c as usize] += 1;
        }
        let lags: Vec<f64> = det.shapes.iter().map(|e| e.lag).collect();
        all_lags.extend(lags.iter().copied());
        let motif_ids = det
            .motifs
            .iter()
            .map(|e| e.id)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        println!(
            "\n== {} ({:.0} s): shapes {} ids, {} events ({:.1}/min); lag median {:.0} ms, p90 {:.0} ms, max {:.0} ms | motifs {} ids, {} events ({:.1}/min)",
            a.file,
            audio.duration(),
            ids.len(),
            det.shapes.len(),
            det.shapes.len() as f64 / minutes,
            1000.0 * quantile(lags.clone(), 0.5),
            1000.0 * quantile(lags.clone(), 0.9),
            1000.0 * quantile(lags, 1.0),
            motif_ids,
            det.motifs.len(),
            det.motifs.len() as f64 / minutes,
        );
        let h: Vec<String> = Contour::NAMES
            .iter()
            .zip(hist)
            .map(|(n, c)| format!("{n} {c}"))
            .collect();
        println!("  contours: {}", h.join(", "));
        let top: Vec<String> = {
            let mut v: Vec<_> = ids.iter().collect();
            v.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(b.0)));
            v.iter()
                .take(12)
                .map(|(id, (n, c))| format!("{id}:{}×{n}", c.name()))
                .collect()
        };
        println!("  ids: {}", top.join(" "));
        let text = std::fs::read_to_string(&p)?;
        let labels: Vec<(f64, String, &str)> = original_labels(&text)
            .into_iter()
            .filter_map(|(t, l)| sound_word(&l).map(|w| (t, l, w)))
            .collect();
        if !labels.is_empty() {
            if verbose {
                println!("    shape:");
            }
            let mut ts = Score::default();
            score(&det.shapes, audio.duration(), &labels, &mut ts, verbose);
            if verbose {
                println!("    motif:");
            }
            let mut tm = Score::default();
            score(&det.motifs, audio.duration(), &labels, &mut tm, verbose);
            println!("  {}", ts.line("shape"));
            println!("  {}", tm.line("motif"));
            for (dst, src) in [(&mut shape_score, ts), (&mut motif_score, tm)] {
                dst.labels += src.labels;
                dst.hits += src.hits;
                dst.pairs += src.pairs;
                dst.same += src.same;
                dst.chance += src.chance;
                dst.purity_num += src.purity_num;
                dst.purity_den += src.purity_den;
                dst.chance_hits += src.chance_hits;
            }
        }
        if let Some(dir) = strips {
            std::fs::create_dir_all(dir)?;
            let mut csv = String::from(
                "t0,dur,drum,skipped,tonal,start_hz,salience_db,cluster,dist,contour,id,early,looped\n",
            );
            for l in &det.log {
                csv += &format!(
                    "{:.3},{:.3},{},{},{},{:.0},{:.1},{},{:.2},{},{},{},{}\n",
                    l.t0,
                    l.dur,
                    u8::from(l.drum),
                    l.skipped.unwrap_or(""),
                    u8::from(l.tonal),
                    l.start_hz,
                    l.salience_db,
                    if l.cluster == usize::MAX {
                        -1
                    } else {
                        l.cluster as i64
                    },
                    l.dist,
                    l.contour.name(),
                    l.id.map_or(-1, i32::from),
                    l.early.map_or(-1, i32::from),
                    u8::from(l.looped)
                );
            }
            let stem0 = Path::new(&a.file)
                .file_stem()
                .map_or("track".into(), |s| s.to_string_lossy().into_owned());
            std::fs::write(dir.join(format!("{stem0}_segments.csv")), csv)?;
            let stem = Path::new(&a.file)
                .file_stem()
                .map_or("track".into(), |s| s.to_string_lossy().into_owned());
            write_strips(dir, &stem, &audio, &det.shapes, &ids, &labels)?;
        }
    }
    let early = all_lags.iter().filter(|&&l| l <= 0.15).count();
    println!(
        "\nall tracks: {all_shapes} shapes ({:.1}/min) vs {all_motifs} motifs ({:.1}/min); shape report lag median {:.0} ms, p90 {:.0} ms, max {:.0} ms, {:.0}% within 150 ms",
        all_shapes as f64 / all_min.max(1e-9),
        all_motifs as f64 / all_min.max(1e-9),
        1000.0 * quantile(all_lags.clone(), 0.5),
        1000.0 * quantile(all_lags.clone(), 0.9),
        1000.0 * quantile(all_lags.clone(), 1.0),
        pct(early, all_lags.len()),
    );
    let h: Vec<String> = Contour::NAMES
        .iter()
        .zip(all_hist)
        .map(|(n, c)| format!("{n} {c}"))
        .collect();
    println!("contours: {}", h.join(", "));
    println!("sound-effect labels (event within ±{LABEL_TOL_S} s; purity within ±{WIDE_TOL_S} s):");
    println!("  {}", shape_score.line("shape"));
    println!("  {}", motif_score.line("motif"));
    Ok(())
}

// ------------------------------------------------------------------------------------------ strips

const STRIP_BEFORE_S: f64 = 0.05;
const STRIP_AFTER_S: f64 = 0.55;
const STRIP_FFT: usize = 2048;
const STRIP_ROWS: usize = 96;
const STRIP_MIN_HZ: f64 = 60.0;
const STRIP_MAX_HZ: f64 = 12_000.0;

/// Log-frequency dB spectrogram of `mono` from `t0` to `t1` (columns × `STRIP_ROWS`, low row = low freq).
fn spectrogram(mono: &[f32], sr: u32, t0: f64, t1: f64) -> Vec<[f32; STRIP_ROWS]> {
    use realfft::RealFftPlanner;
    let hop = (STRIP_FFT / 8) * sr as usize / 48_000;
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(STRIP_FFT);
    let mut input = fft.make_input_vec();
    let mut out = fft.make_output_vec();
    let window: Vec<f32> = (0..STRIP_FFT)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / STRIP_FFT as f32).cos())
        .collect();
    let bin_hz = f64::from(sr) / STRIP_FFT as f64;
    let mut cols = Vec::new();
    let mut c = (t0 * f64::from(sr)) as isize - (STRIP_FFT / 2) as isize;
    let end = (t1 * f64::from(sr)) as isize - (STRIP_FFT / 2) as isize;
    while c < end {
        for (i, x) in input.iter_mut().enumerate() {
            let j = c + i as isize;
            *x = if j >= 0 && (j as usize) < mono.len() {
                mono[j as usize] * window[i]
            } else {
                0.0
            };
        }
        fft.process(&mut input, &mut out).ok();
        let mut col = [0.0f32; STRIP_ROWS];
        for (r, v) in col.iter_mut().enumerate() {
            let f =
                |k: f64| STRIP_MIN_HZ * (STRIP_MAX_HZ / STRIP_MIN_HZ).powf(k / STRIP_ROWS as f64);
            let lo = (f(r as f64) / bin_hz).floor() as usize;
            let hi = ((f(r as f64 + 1.0) / bin_hz).ceil() as usize).max(lo + 1);
            let p: f32 = out[lo..hi.min(out.len())]
                .iter()
                .map(|z| z.norm_sqr())
                .fold(0.0, f32::max);
            *v = 10.0 * (p + 1e-12).log10();
        }
        cols.push(col);
        c += hop as isize;
    }
    cols
}

fn write_strips(
    dir: &Path,
    stem: &str,
    audio: &wav::Audio,
    shapes: &[Ev],
    ids: &BTreeMap<u8, (usize, Contour)>,
    labels: &[(f64, String, &str)],
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mono: Vec<f32> = audio
        .samples
        .chunks_exact(2)
        .map(|lr| 0.5 * (lr[0] + lr[1]))
        .collect();
    let mut order: Vec<_> = ids.iter().collect();
    order.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(b.0)));
    let mut jobs: Vec<(String, Vec<f64>)> = order
        .iter()
        .take(STRIP_IDS)
        .map(|(id, (_, c))| {
            let times: Vec<f64> = shapes
                .iter()
                .filter(|e| e.id == **id)
                .map(|e| e.time)
                .collect();
            // Spread the members over the track.
            let step = (times.len() as f64 / STRIP_MEMBERS as f64).max(1.0);
            let picked = (0..STRIP_MEMBERS.min(times.len()))
                .map(|k| times[(k as f64 * step) as usize])
                .collect();
            (format!("{stem}_id{id:02}_{}", c.name()), picked)
        })
        .collect();
    // The labelled sounds themselves, for reference.
    let mut by_word: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for (t, _, w) in labels {
        by_word.entry(w).or_default().push(*t);
    }
    for (w, ts) in by_word {
        // Labels are approximate: start the strip 0.3 s before the label.
        let ts = ts.iter().map(|t| t - 0.3 + STRIP_BEFORE_S).collect();
        jobs.push((format!("{stem}_label_{}", w.replace(' ', "_")), ts));
    }
    for (name, times) in jobs {
        let strips: Vec<Vec<[f32; STRIP_ROWS]>> = times
            .iter()
            .map(|&t| {
                spectrogram(
                    &mono,
                    audio.sample_rate,
                    t - STRIP_BEFORE_S,
                    t + STRIP_AFTER_S + if name.contains("_label_") { 0.3 } else { 0.0 },
                )
            })
            .collect();
        if strips.is_empty() {
            continue;
        }
        let gap = 3;
        let width: usize = strips.iter().map(|s| s.len() + gap).sum();
        let height = STRIP_ROWS * 2;
        let mut img = vec![255u8; width * height];
        let mut x0 = 0;
        for s in &strips {
            // Foreground: each row relative to its median over the strip, 0..30 dB.
            let med: Vec<f32> = (0..STRIP_ROWS)
                .map(|r| {
                    let mut v: Vec<f32> = s.iter().map(|c| c[r]).collect();
                    v.sort_by(f32::total_cmp);
                    v[v.len() / 2]
                })
                .collect();
            for (x, col) in s.iter().enumerate() {
                for (r, &v) in col.iter().enumerate() {
                    let g = (((v - med[r]) / 30.0).clamp(0.0, 1.0) * 255.0) as u8;
                    for dy in 0..2 {
                        let y = height - 1 - (2 * r + dy);
                        img[y * width + x0 + x] = 255 - g;
                    }
                }
            }
            x0 += s.len() + gap;
        }
        let path = dir.join(format!("{name}.png"));
        let file = std::fs::File::create(&path)?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width as u32, height as u32);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&img)?;
    }
    Ok(())
}
