//! osc-lab: offline analysis lab.
//!
//! - `analyze <wav> --out <dir>`: features.csv, events.csv and plots.png.
//! - `gen-fixtures [--out <dir>]`: the synthetic fixtures of PLAN §2.5 as WAV + annotation TOML.
//! - `import-labels <labels.txt> --bpm <bpm>`: Audacity label export → annotation TOML.
//! - `direct [<annotation.toml|dir>...] --out <dir>`: drive the Director with scripted MusicState (Phase 6a).
//! - `show [--audio <dir>]`: the Phase 14B lighting desk over the reference tracks (aliveness metrics).
//! - `voices <track> [--range a..b] --out dir`: Phase 15's voice split.
//! - `render <wav|csv> --at <t> --out f.png` / `--clip a..b --out c.mp4`: offline frames and clips.
//! - `cathedral <wav|annotation.toml> --at <t> --out f.png` / `--clip a..b`: the Cathedral, offline.
//! - `cathedral-song --out song.wav`: a synthesised drum & bass demo song.

mod analyze;
mod annotation;
mod blinders;
mod cathedral;
mod cathedral_hits;
mod cathedral_song;
mod direct;
mod dmx;
mod eval;
mod eval_character;
mod eval_patterns;
mod eval_shapes;
mod eval_sweeps;
mod impact;
mod labels;
mod latency;
mod plot;
mod render;
mod scripted;
mod show;
mod voices;
mod wav;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use osc_core::Config;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "osc-lab", version = osc_core::VERSION, about = "oscililiser offline lab")]
struct Cli {
    /// Config file (default: the built-in config/default.toml).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Analyse a WAV file: write features.csv, events.csv and plots.png.
    Analyze {
        /// Input WAV (PCM int or 32-bit float) or FLAC; any sample rate, mono or stereo.
        wav: PathBuf,
        /// Output directory (created if missing), e.g. target/lab/<name>.
        #[arg(long)]
        out: PathBuf,
        /// Annotation TOML to draw as truth (default: <wav stem>.toml beside the WAV, then testdata/annotations/).
        #[arg(long)]
        annotation: Option<PathBuf>,
        /// Plot only this time range, e.g. `60..68` (seconds). The CSVs always cover the whole file.
        #[arg(long, value_parser = parse_range)]
        range: Option<std::ops::Range<f64>>,
    },
    /// Convert an Audacity label export (File → Export → Export Labels) into an annotation TOML.
    ImportLabels {
        /// The label export (.txt).
        labels: PathBuf,
        /// Tempo of the beat a DJ would count. BPM.
        #[arg(long)]
        bpm: f32,
        /// dnb | jungle | rave | hardcore | breakbeat | techno | other.
        #[arg(long, default_value = "other")]
        genre: String,
        /// Free-text title (default: the label file's stem).
        #[arg(long)]
        title: Option<String>,
        /// The audio, for its file name and length (default: testdata/tracks/<stem>.{flac,wav}).
        #[arg(long)]
        audio: Option<PathBuf>,
        /// The groove is felt at half of --bpm.
        #[arg(long)]
        half_time: bool,
        /// Output TOML (default: <stem>.toml beside the label file).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Overwrite an existing annotation (it may hold hand-entered ratings).
        #[arg(long)]
        force: bool,
    },
    /// Score tempo and beat tracking per track against the annotations (and the synthetic fixtures).
    Eval {
        /// Annotation directory.
        #[arg(long, default_value = "testdata/annotations")]
        annotations: PathBuf,
        /// Audio directory: `<annotation stem>.{flac,wav}`.
        #[arg(long, default_value = "testdata/tracks")]
        tracks: PathBuf,
        /// Leave out the synthetic fixtures.
        #[arg(long)]
        no_fixtures: bool,
        /// Only tracks whose name contains this (case-insensitive).
        #[arg(long)]
        only: Option<String>,
        /// Also print beat F per 20 s window.
        #[arg(long)]
        detail: bool,
    },
    /// Write the synthetic fixtures (WAV + annotation TOML each).
    GenFixtures {
        /// Output directory. Audio is never committed, so this defaults to target/.
        #[arg(long, default_value = "target/lab/fixtures")]
        out: PathBuf,
        /// Sample rate. Hz.
        #[arg(long, default_value_t = 48_000)]
        sample_rate: u32,
    },
    /// Drive the Director with scripted MusicState built from annotations: scene.csv, director.png, summary.md.
    Direct {
        /// Annotation TOML files or directories of them.
        #[arg(default_value = "testdata/annotations")]
        paths: Vec<PathBuf>,
        /// Output directory.
        #[arg(long, default_value = "target/lab/direct")]
        out: PathBuf,
        /// Render frame rate to simulate. Hz.
        #[arg(long, default_value_t = 60.0)]
        fps: f64,
        /// Folder with the annotated audio (e.g. testdata/tracks). When a track is found, run hybrid:
        /// real analysis for energy/onsets/tempo/beats, the annotation for what Phase 4 will compute.
        #[arg(long)]
        audio: Option<PathBuf>,
    },
    /// Render a frame (--at t) or a clip (--clip a..b) through the renderer.
    Render(render::RenderArgs),
    /// Does the Cathedral burst on the drop? How far its stones have moved after each one, nothing drawn.
    CathedralHits {
        /// A .wav / .flac, or an annotation .toml
        input: PathBuf,
        /// Frames per second
        #[arg(long, default_value_t = 90.0)]
        fps: f64,
    },
    /// Phase 16: render a frame (--at t) or a clip (--clip a..b) of the Cathedral.
    Cathedral(cathedral::CathedralArgs),
    /// Write a synthesised ~90 s 174 BPM drum & bass demo song (intro, build, drop, breakdown, drop).
    CathedralSong {
        /// Output WAV.
        #[arg(long)]
        out: PathBuf,
    },
    /// Phase 8: onsets vs added PatternHits per stream, motifs, and motif matches at the user's
    /// sound-effect labels, per reference track.
    EvalPatterns {
        #[arg(long, default_value = "testdata/annotations")]
        annotations: PathBuf,
        #[arg(long, default_value = "testdata/tracks")]
        tracks: PathBuf,
        /// Only tracks whose file name contains this.
        #[arg(long)]
        only: Option<String>,
    },
    /// Phase 9 sweeps: recall on the sweep-like original labels, sweeps per minute, durations, latency.
    EvalSweeps {
        #[arg(long, default_value = "testdata/annotations")]
        annotations: PathBuf,
        #[arg(long, default_value = "testdata/tracks")]
        tracks: PathBuf,
        /// Only tracks whose file name contains this.
        #[arg(long)]
        only: Option<String>,
        /// Print every detected sweep.
        #[arg(long)]
        list: bool,
    },
    /// Phase 10E: shown full-screen flashes at the labelled impact moments, fully live (no annotation
    /// input), each track fresh and after another track plus silence (playlist).
    Impact {
        #[arg(long, default_value = "testdata/annotations")]
        annotations: PathBuf,
        #[arg(long, default_value = "testdata/tracks")]
        tracks: PathBuf,
        /// Only tracks whose file name contains this.
        #[arg(long)]
        only: Option<String>,
        #[arg(long, default_value_t = 60.0)]
        fps: f64,
        /// Sync-out delay D (events arrive this much ahead of the frame clock); 0 = plain live mode. ms.
        #[arg(long, default_value_t = 120.0)]
        sync_ms: f64,
        /// A flash within this of a moment is a hit. ms.
        #[arg(long, default_value_t = 80.0)]
        tol_ms: f64,
        /// Seconds of the previous track played before the gap.
        #[arg(long, default_value_t = 60.0)]
        prefix_s: f64,
        /// Silence between the tracks. Seconds.
        #[arg(long, default_value_t = 3.0)]
        gap_s: f64,
        /// Print each moment's diagnosis and every shown flash.
        #[arg(long)]
        detail: bool,
    },
    /// Phase 10A: analysis report lag per event kind, and the Director's attack lag (hit → visual peak).
    Latency {
        /// Folder with reference tracks (*.wav, *.flac). Without it only the synthetic fixtures are used.
        #[arg(long)]
        audio: Option<PathBuf>,
        /// Analyse at most this many seconds of each track.
        #[arg(long)]
        seconds: Option<f64>,
        /// Frame rate of the simulated render loop. Hz.
        #[arg(long, default_value_t = 60.0)]
        fps: f64,
    },
    /// Phase 10 shapes: ids, events/min, contours, report lag; same-id agreement and purity on the
    /// user's repeat-sound labels, compared with Motif. `--strips <dir>` writes spectrogram strips per id.
    EvalShapes {
        #[arg(long, default_value = "testdata/annotations")]
        annotations: PathBuf,
        #[arg(long, default_value = "testdata/tracks")]
        tracks: PathBuf,
        /// Only tracks whose file name contains this.
        #[arg(long)]
        only: Option<String>,
        /// Write spectrogram strips of the most frequent ids' members (and of the labelled sounds) here.
        #[arg(long)]
        strips: Option<PathBuf>,
        /// Print every label's match.
        #[arg(long)]
        verbose: bool,
    },
    /// Phase 14B: run Analyzer → Director events → lighting desk over the reference tracks and measure
    /// how alive the show is (variance, correlations, repetition, static frames, looks); drop schematics.
    Show {
        /// Folder with the reference tracks.
        #[arg(long, default_value = "testdata/tracks")]
        audio: PathBuf,
        /// Output directory.
        #[arg(long, default_value = "target/lab/show")]
        out: PathBuf,
        /// Simulated frame rate. Hz.
        #[arg(long, default_value_t = 60.0)]
        fps: f64,
        /// Only tracks whose file name contains this.
        #[arg(long)]
        only: Option<String>,
    },
    /// How well real moving heads can follow the show: aim errors and long swings while lit.
    Dmx {
        /// Folder with the reference tracks.
        #[arg(long, default_value = "testdata/tracks")]
        audio: PathBuf,
        /// Frames per second sent to the lights. Hz.
        #[arg(long, default_value_t = 40.0)]
        fps: f64,
        /// Only tracks whose file name contains this.
        #[arg(long)]
        only: Option<String>,
    },
    /// Phase 15B: what the blinders do (runs, all-lamp hits, timing), the annotated blinder moments, and
    /// the most flash onsets in any second.
    Blinders {
        /// Folder with the reference tracks.
        #[arg(long, default_value = "testdata/tracks")]
        audio: PathBuf,
        /// Simulated frame rate. Hz.
        #[arg(long, default_value_t = 60.0)]
        fps: f64,
        /// Only tracks whose file name contains this.
        #[arg(long)]
        only: Option<String>,
        /// List every step.
        #[arg(long)]
        steps: bool,
    },
    /// Phase 15: split a track into voices: voices.csv, one WAV per voice, shares, presence and CPU.
    Voices {
        /// Input WAV or FLAC.
        track: PathBuf,
        /// Report and write this time range, e.g. `50..80` (the analyser still runs from the start).
        #[arg(long, value_parser = parse_range)]
        range: Option<std::ops::Range<f64>>,
        /// Output directory.
        #[arg(long)]
        out: PathBuf,
    },
    /// Score Phase 4 (sections, drops, jitter/flow/harshness) against the annotations.
    EvalCharacter {
        /// Annotation folder.
        #[arg(long, default_value = "testdata/annotations")]
        annotations: PathBuf,
        /// Audio folder.
        #[arg(long, default_value = "testdata/tracks")]
        tracks: PathBuf,
        /// Only tracks whose file name contains this.
        #[arg(long)]
        only: Option<String>,
    },
}

fn load_config(path: Option<&Path>) -> Result<Config> {
    let (text, name) = match path {
        Some(p) => (
            std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?,
            p.display().to_string(),
        ),
        None => (
            osc_core::config::DEFAULT_TOML.to_string(),
            "built-in default.toml".into(),
        ),
    };
    let config: Config = toml::from_str(&text).with_context(|| format!("parsing {name}"))?;
    config
        .validate()
        .map_err(|e| anyhow::anyhow!("invalid config {name}:\n{e}"))?;
    Ok(config)
}

fn gen_fixtures(out: &Path, sample_rate: u32) -> Result<()> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    for fx in osc_analysis::fixtures::all(sample_rate) {
        let wav_path = out.join(format!("{}.wav", fx.name));
        wav::write(&wav_path, fx.sample_rate, &fx.samples)?;
        let ann = annotation::Annotation::from_fixture(&fx);
        let header = format!(
            "# Generated by `osc-lab gen-fixtures`: exact ground truth for a synthetic fixture.\n# {}\n\n",
            fx.description
        );
        std::fs::write(
            wav_path.with_extension("toml"),
            header + &toml::to_string(&ann)?,
        )?;
        println!(
            "{:>14}: {:5.1} s  {}",
            fx.name,
            fx.duration(),
            wav_path.display()
        );
    }
    Ok(())
}

/// `a..b` in seconds, a < b.
fn parse_range(s: &str) -> Result<std::ops::Range<f64>, String> {
    let (a, b) = s.split_once("..").ok_or("expected a..b (seconds)")?;
    let (a, b): (f64, f64) = (
        a.trim().parse().map_err(|e| format!("{a}: {e}"))?,
        b.trim().parse().map_err(|e| format!("{b}: {e}"))?,
    );
    if a < b && a >= 0.0 {
        Ok(a..b)
    } else {
        Err(format!("need 0 ≤ a < b, got {s}"))
    }
}

#[allow(clippy::too_many_arguments)]
fn import_labels(
    labels_path: &Path,
    bpm: f32,
    genre: &str,
    title: Option<String>,
    audio: Option<PathBuf>,
    half_time: bool,
    out: Option<PathBuf>,
    force: bool,
) -> Result<()> {
    if !(bpm > 0.0 && bpm < 400.0) {
        anyhow::bail!("--bpm must be in 0..400, got {bpm}");
    }
    let stem = labels_path
        .file_stem()
        .context("label file has no name")?
        .to_string_lossy()
        .into_owned();
    let audio = match audio {
        Some(a) => a,
        None => ["flac", "wav"]
            .iter()
            .map(|ext| Path::new("testdata/tracks").join(format!("{stem}.{ext}")))
            .find(|p| p.exists())
            .with_context(|| format!("no testdata/tracks/{stem}.flac or .wav; pass --audio"))?,
    };
    let duration = wav::duration(&audio)?;
    let text = std::fs::read_to_string(labels_path)
        .with_context(|| format!("reading {}", labels_path.display()))?;
    let labels = labels::parse(&text)?;
    let file = audio
        .file_name()
        .context("audio has no file name")?
        .to_string_lossy()
        .into_owned();
    let title = title.unwrap_or_else(|| stem.clone());
    let meta = labels::Meta {
        file: &file,
        title: &title,
        genre,
        bpm,
        half_time,
        duration,
    };
    let ann = labels::to_annotation(&labels, &meta);
    let out = out.unwrap_or_else(|| labels_path.with_extension("toml"));
    if out.exists() && !force {
        anyhow::bail!(
            "{} exists and may hold hand-entered ratings; pass --out elsewhere or --force",
            out.display()
        );
    }
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&out, labels::render(&ann, &labels, labels_path)?)
        .with_context(|| format!("writing {}", out.display()))?;
    let summary: Vec<String> = ann
        .sections
        .iter()
        .map(|s| format!("{:.0}s {}", s.start_s, s.kind.name()))
        .collect();
    println!(
        "{}: {} labels -> {} sections [{}]",
        out.display(),
        labels.len(),
        ann.sections.len(),
        summary.join(", ")
    );
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Voices { track, range, out } => {
            voices::run(&track, &load_config(cli.config.as_deref())?, range, &out)
        }
        Cmd::EvalPatterns {
            annotations,
            tracks,
            only,
        } => {
            let config = load_config(cli.config.as_deref())?;
            eval_patterns::eval_patterns(&config, &annotations, &tracks, only.as_deref())
        }
        Cmd::EvalSweeps {
            annotations,
            tracks,
            only,
            list,
        } => {
            let config = load_config(cli.config.as_deref())?;
            eval_sweeps::eval_sweeps(&config, &annotations, &tracks, only.as_deref(), list)
        }
        Cmd::EvalShapes {
            annotations,
            tracks,
            only,
            strips,
            verbose,
        } => {
            let config = load_config(cli.config.as_deref())?;
            eval_shapes::eval_shapes(
                &config,
                &annotations,
                &tracks,
                only.as_deref(),
                strips.as_deref(),
                verbose,
            )
        }
        Cmd::EvalCharacter {
            annotations,
            tracks,
            only,
        } => {
            let config = load_config(cli.config.as_deref())?;
            eval_character::eval_character(&config, &annotations, &tracks, only.as_deref())
        }
        Cmd::Analyze {
            wav,
            out,
            annotation,
            range,
        } => {
            let config = load_config(cli.config.as_deref())?;
            analyze::analyze(&wav, &out, &config, annotation, range)
        }
        Cmd::GenFixtures { out, sample_rate } => gen_fixtures(&out, sample_rate),
        Cmd::Eval {
            annotations,
            tracks,
            no_fixtures,
            only,
            detail,
        } => {
            let config = load_config(cli.config.as_deref())?;
            eval::eval(
                &config,
                &annotations,
                &tracks,
                !no_fixtures,
                only.as_deref(),
                detail,
            )
        }
        Cmd::ImportLabels {
            labels,
            bpm,
            genre,
            title,
            audio,
            half_time,
            out,
            force,
        } => import_labels(&labels, bpm, &genre, title, audio, half_time, out, force),
        Cmd::Direct {
            paths,
            out,
            fps,
            audio,
        } => {
            let config = load_config(cli.config.as_deref())?;
            direct::run_all(&paths, &out, &config, fps, audio.as_deref())
        }
        Cmd::Latency {
            audio,
            seconds,
            fps,
        } => {
            let config = load_config(cli.config.as_deref())?;
            latency::run(&config, audio.as_deref(), seconds, fps)
        }
        Cmd::Impact {
            annotations,
            tracks,
            only,
            fps,
            sync_ms,
            tol_ms,
            prefix_s,
            gap_s,
            detail,
        } => {
            let config = load_config(cli.config.as_deref())?;
            impact::run(
                &config,
                &impact::Opts {
                    annotations: &annotations,
                    tracks: &tracks,
                    only: only.as_deref(),
                    fps,
                    sync_ms,
                    tol_ms,
                    prefix_s,
                    gap_s,
                    detail,
                },
            )
        }
        Cmd::Show {
            audio,
            out,
            fps,
            only,
        } => {
            let config = load_config(cli.config.as_deref())?;
            show::run(&config, &audio, &out, fps, only.as_deref())
        }
        Cmd::Dmx { audio, fps, only } => {
            let config = load_config(cli.config.as_deref())?;
            dmx::run(&config, &audio, fps, only.as_deref())
        }
        Cmd::Blinders {
            audio,
            fps,
            only,
            steps,
        } => {
            let config = load_config(cli.config.as_deref())?;
            blinders::run(&config, &audio, fps, only.as_deref(), steps)
        }
        Cmd::Render(args) => render::render(args, load_config(cli.config.as_deref())?),
        Cmd::Cathedral(args) => cathedral::run(args, load_config(cli.config.as_deref())?),
        Cmd::CathedralHits { input, fps } => {
            cathedral_hits::run(&input, &load_config(cli.config.as_deref())?, fps)
        }
        Cmd::CathedralSong { out } => cathedral_song::run(&out),
    }
}
