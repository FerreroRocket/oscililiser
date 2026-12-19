//! `osc-lab render`: offline frames (PNG) and clips (mp4 via ffmpeg) through the real renderer.
//!
//! Input is a WAV (analysed on the fly; real waveform for the scope/XY traces) or a features.csv
//! from `osc-lab analyze` (waveform synthesised from the features). Scenes come from the
//! **provisional** `osc_render::player::FakePlayer` until the Director lands in Phase 6.
//! Phosphor history is real: rendering starts `--history` seconds before the requested time.

use crate::wav;
use anyhow::{Context, Result, anyhow, bail};
use clap::Args;
use osc_analysis::Analyzer;
use osc_core::{Config, MusicState, Waveform};
use osc_render::Offscreen;
use osc_render::player::{self, FakePlayer, FakePlayerConfig, FeatureTrack};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

/// Arguments of `osc-lab render`.
#[derive(Args)]
pub struct RenderArgs {
    /// Input: a .wav file, or a features.csv written by `osc-lab analyze`.
    input: PathBuf,
    /// Render one frame at this time (seconds) to a PNG.
    #[arg(long, conflicts_with = "clip")]
    at: Option<f64>,
    /// Render a clip `a..b` (seconds) to an mp4 (needs ffmpeg on PATH). WAV input also muxes the audio.
    #[arg(long)]
    clip: Option<String>,
    /// Output file (.png for --at, .mp4 for --clip).
    #[arg(long)]
    out: PathBuf,
    /// Width. px.
    #[arg(long, default_value_t = 1280)]
    width: u32,
    /// Height. px.
    #[arg(long, default_value_t = 720)]
    height: u32,
    /// Frame rate. Frames per second.
    #[arg(long, default_value_t = 60.0)]
    fps: f64,
    /// Seconds rendered before the first output frame, so phosphor trails have history.
    #[arg(long, default_value_t = 3.0)]
    history: f64,
    /// Fake-player knobs (default: the built-in config/fake_player.toml).
    #[arg(long)]
    player: Option<PathBuf>,
}

/// Where per-frame `MusicState` + `Waveform` come from.
enum Source {
    Wav {
        audio: wav::Audio,
        analyzer: Box<Analyzer>,
        fed_frames: usize,
        state: Box<MusicState>,
    },
    Csv {
        track: FeatureTrack,
        knobs: FakePlayerConfig,
    },
}

impl Source {
    fn open(path: &Path, config: &Config, knobs: &FakePlayerConfig) -> Result<Source> {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        match ext.as_deref() {
            Some("wav") => {
                let audio = wav::read(path)?;
                let analyzer = Box::new(Analyzer::new(audio.sample_rate, config));
                Ok(Source::Wav {
                    audio,
                    analyzer,
                    fed_frames: 0,
                    state: Box::default(),
                })
            }
            Some("csv") => {
                let text = std::fs::read_to_string(path)
                    .with_context(|| format!("reading {}", path.display()))?;
                let track = player::read_features_csv(&text).map_err(|e| anyhow!("{e}"))?;
                Ok(Source::Csv {
                    track,
                    knobs: knobs.clone(),
                })
            }
            _ => bail!("{}: expected a .wav or a features .csv", path.display()),
        }
    }

    fn duration(&self) -> f64 {
        match self {
            Source::Wav { audio, .. } => audio.duration(),
            Source::Csv { track, .. } => track.duration(),
        }
    }

    /// State and waveform at stream time `t`. WAV input only moves forward.
    fn at(&mut self, t: f64) -> (MusicState, Waveform) {
        match self {
            Source::Wav {
                audio,
                analyzer,
                fed_frames,
                state,
            } => {
                let total = audio.samples.len() / 2;
                let target = ((t * f64::from(audio.sample_rate)) as usize).min(total);
                if target > *fed_frames {
                    let (s, _) = analyzer.process(&audio.samples[*fed_frames * 2..target * 2]);
                    **state = s;
                    *fed_frames = target;
                }
                (**state, analyzer.waveform().clone())
            }
            Source::Csv { track, knobs } => {
                let s = track.at(t);
                // Phase the synthetic waveform by the frame time, not the hop time, so it moves smoothly.
                let s_now = MusicState { time: t, ..s };
                (s, player::synth_waveform(&s_now, knobs, 48_000.0))
            }
        }
    }
}

fn parse_range(s: &str) -> Result<(f64, f64)> {
    let (a, b) = s
        .split_once("..")
        .ok_or_else(|| anyhow!("--clip wants a..b, got `{s}`"))?;
    let (a, b): (f64, f64) = (a.trim().parse()?, b.trim().parse()?);
    if b <= a {
        bail!("--clip {s}: end must be after start");
    }
    Ok((a, b))
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let file =
        std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut w = enc.write_header()?;
    w.write_image_data(rgba)?;
    w.finish()?;
    Ok(())
}

fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The `render` command.
pub fn render(args: RenderArgs, config: Config) -> Result<()> {
    let knobs: FakePlayerConfig = match &args.player {
        Some(p) => toml::from_str(&std::fs::read_to_string(p)?)
            .with_context(|| format!("parsing {}", p.display()))?,
        None => FakePlayerConfig::embedded(),
    };
    let mut source = Source::open(&args.input, &config, &knobs)?;
    let (start, end, clip) = match (args.at, &args.clip) {
        (Some(t), None) => (t, t, false),
        (None, Some(r)) => {
            let (a, b) = parse_range(r)?;
            (a, b, true)
        }
        _ => bail!("give exactly one of --at <t> or --clip a..b"),
    };
    if start > source.duration() + 1e-6 {
        bail!(
            "time {start} s is past the end of the input ({:.2} s)",
            source.duration()
        );
    }
    if clip && !ffmpeg_available() {
        bail!(
            "--clip needs ffmpeg on PATH, and it wasn't found. Install it (e.g. `scoop install ffmpeg` \
             or `winget install ffmpeg`), or render single frames with --at."
        );
    }

    let player = FakePlayer::new(config.clone(), knobs);
    let mut off = Offscreen::new(args.width, args.height, &config.render)
        .map_err(|e| anyhow!("can't start the renderer: {e}"))?;
    let dt = 1.0 / args.fps;
    let frame_at = |n: i64| start + n as f64 * dt;
    let warmup = (args.history / dt).round() as i64;
    let last = ((end - start) / dt).round() as i64;
    println!(
        "rendering {}x{} @ {} fps on {}{}",
        args.width,
        args.height,
        args.fps,
        off.adapter(),
        if off.renderer.hot_reload() {
            " (shaders hot-reloaded from disk)"
        } else {
            ""
        }
    );

    // Warm-up: build real phosphor history before the first output frame.
    let t0 = Instant::now();
    let mut warm_frames = 0u32;
    for n in -warmup..0 {
        let t = frame_at(n);
        if t < 0.0 {
            continue;
        }
        let (state, wave) = source.at(t);
        off.step(&player.scene(&state, dt as f32), &wave);
        warm_frames += 1;
    }
    off.wait();
    if warm_frames > 0 {
        println!(
            "history: {warm_frames} frames, {:.2} ms/frame (analysis + geometry + GPU, no read-back)",
            t0.elapsed().as_secs_f64() * 1000.0 / f64::from(warm_frames)
        );
    }

    if !clip {
        let (state, wave) = source.at(start);
        let rgba = off.frame(&player.scene(&state, dt as f32), &wave);
        write_png(&args.out, args.width, args.height, &rgba)?;
        println!("wrote {}", args.out.display());
        return Ok(());
    }

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
    ])
    .args(["-s", &format!("{}x{}", args.width, args.height)])
    .args(["-r", &args.fps.to_string(), "-i", "-"]);
    let wav_input = matches!(source, Source::Wav { .. });
    if wav_input {
        cmd.args([
            "-ss",
            &start.to_string(),
            "-t",
            &(end - start).to_string(),
            "-i",
        ])
        .arg(&args.input);
    }
    cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18"]);
    if wav_input {
        cmd.args(["-c:a", "aac", "-shortest"]);
    }
    cmd.arg(&args.out).stdin(Stdio::piped());
    let mut child = cmd.spawn().context("starting ffmpeg")?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let t0 = Instant::now();
    for n in 0..=last {
        let (state, wave) = source.at(frame_at(n));
        let rgba = off.frame(&player.scene(&state, dt as f32), &wave);
        stdin.write_all(&rgba).context("writing frames to ffmpeg")?;
    }
    drop(stdin);
    let status = child.wait()?;
    if !status.success() {
        bail!("ffmpeg failed ({status})");
    }
    let secs = t0.elapsed().as_secs_f64();
    println!(
        "wrote {} ({} frames, {:.1} ms/frame incl. read-back)",
        args.out.display(),
        last + 1,
        secs * 1000.0 / (last + 1) as f64
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_range_parses() {
        assert_eq!(parse_range("60..68").unwrap(), (60.0, 68.0));
        assert_eq!(parse_range("1.5 .. 2").unwrap(), (1.5, 2.0));
        assert!(parse_range("8..2").is_err());
        assert!(parse_range("8").is_err());
    }
}
