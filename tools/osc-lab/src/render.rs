//! `osc-lab render`: offline frames (PNG) and clips (mp4 via ffmpeg) through the real renderer.
//!
//! Input is a WAV (analysed on the fly; real waveform for the scope/XY traces) or a features.csv
//! from `osc-lab analyze` (waveform synthesised from the features). Scenes come from the
//! the Director (Phase 6). For audio input with an annotation (`--annotation`, or `<stem>.toml` beside the
//! audio or in testdata/annotations), sections and character come from the annotation until Phase 4 lands.
//! Phosphor history is real: rendering starts `--history` seconds before the requested time.

use crate::wav;
use anyhow::{Context, Result, anyhow, bail};
use clap::Args;
use osc_analysis::Analyzer;
use osc_core::stereo::Stereo;
use osc_core::{Config, Event, MusicState, SceneParams, Waveform};
use osc_director::Director;
use osc_render::Offscreen;
use osc_render::player::{self, FakePlayerConfig, FeatureTrack};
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
    /// Don't pre-roll the analysis and the Director (no rendering) from 0 s up to the history, so the light
    /// show starts in the state the music put it in (Phase 14G-1b; the pre-roll is on by default).
    #[arg(long)]
    no_preroll: bool,
    /// Synthetic-waveform knobs for features.csv input (default: the built-in config/fake_player.toml).
    #[arg(long)]
    player: Option<PathBuf>,
    /// Annotation whose sections/character/drops stand in for Phase 4 (default: found by file stem).
    #[arg(long)]
    annotation: Option<PathBuf>,
    /// Don't look for an annotation: the Director gets the analyser's output only.
    #[arg(long)]
    no_annotation: bool,
    /// Edge mode: only a frame band around the screen, transparent inside (PNG alpha). For previews.
    #[arg(long)]
    edge: bool,
    /// TESTING ONLY: open the FlashLimiter's limits as far as they go (32 flashes/s, full level, no
    /// luminance caps), to check whether missed flashes come from the limiter or from detection.
    /// Lab renders only: the app has no such switch. Output may be unsafe for photosensitive viewers.
    #[arg(long)]
    no_flash_limit: bool,
    /// Phase 13: a colour preset file to preview, made active. Either a settings fragment with
    /// `[color.presets.<name>]` tables (its `color.preset`, or its only preset, becomes active), or one
    /// preset's body (`base = …`, `scope.mode = …`, `[[sounds]]` …), named after the file.
    #[arg(long)]
    preset: Option<PathBuf>,
    /// Phase 14: how the light show is drawn (default: `show.style` from the config, i.e. stage).
    #[arg(long, value_parser = parse_style)]
    style: Option<osc_core::rig::ShowStyle>,
    /// Phase 14: rig layout, minimal | club | arena (default: `show.layout`).
    #[arg(long, value_parser = parse_layout)]
    layout: Option<osc_core::config::RigLayout>,
    /// Phase 14: stage-light quality, auto | low | medium | high (default: `show.quality`; auto picks Low
    /// on a software renderer).
    #[arg(long, value_parser = parse_quality)]
    quality: Option<osc_core::config::ShowQuality>,
    /// Stereoscopic 3D: off | cross_eye | parallel | side_by_side | top_bottom (default: `render.stereo`).
    #[arg(long, value_parser = parse_stereo)]
    stereo: Option<osc_core::config::StereoMode>,
    /// Its strength, 0.05..5 (default: `render.stereo_strength`).
    #[arg(long)]
    stereo_strength: Option<f32>,
}

pub(crate) fn parse_stereo(s: &str) -> Result<osc_core::config::StereoMode, String> {
    parse_enum(
        s,
        "stereo",
        "off | cross_eye | parallel | side_by_side | top_bottom",
    )
}

pub(crate) fn parse_enum<T: serde::de::DeserializeOwned>(
    s: &str,
    what: &str,
    names: &str,
) -> Result<T, String> {
    toml::Value::String(s.to_ascii_lowercase())
        .try_into()
        .map_err(|_| format!("unknown {what} `{s}` (expected {names})"))
}

fn parse_style(s: &str) -> Result<osc_core::rig::ShowStyle, String> {
    parse_enum(
        s,
        "style",
        "stage | hybrid | scope | classic | oscilliscape",
    )
}

fn parse_layout(s: &str) -> Result<osc_core::config::RigLayout, String> {
    parse_enum(s, "layout", "minimal | club | arena")
}

pub(crate) fn parse_quality(s: &str) -> Result<osc_core::config::ShowQuality, String> {
    parse_enum(s, "quality", "auto | low | medium | high")
}

pub(crate) fn parse_look(s: &str) -> Result<osc_core::config::CathedralLook, String> {
    parse_enum(s, "look", "new | classic")
}

/// Load `--preset` into `config.color` and make it active (see [`RenderArgs::preset`]).
pub fn apply_preset_file(config: &mut Config, path: &Path) -> Result<String> {
    use osc_core::color::{ColorConfig, ColorPreset};
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let value: toml::Value =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let name = if let Some(color) = value.get("color") {
        let cc: ColorConfig = color
            .clone()
            .try_into()
            .with_context(|| format!("parsing [color] in {}", path.display()))?;
        let name = if !cc.preset.is_empty() {
            cc.preset.clone()
        } else if cc.presets.len() == 1 {
            cc.presets.keys().next().unwrap().clone()
        } else {
            bail!(
                "{}: set color.preset to say which of its {} presets to show",
                path.display(),
                cc.presets.len()
            );
        };
        config.color.presets.extend(cc.presets);
        name
    } else {
        let p: ColorPreset = value
            .try_into()
            .with_context(|| format!("parsing the preset in {}", path.display()))?;
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .take(osc_core::color::MAX_PRESET_NAME)
            .collect();
        let name = if name.is_empty() {
            "preview".into()
        } else {
            name
        };
        config.color.presets.insert(name.clone(), p);
        name
    };
    config.color.preset = name.clone();
    config
        .validate()
        .map_err(|e| anyhow!("preset {}:\n{e}", path.display()))?;
    Ok(name)
}

/// MusicState + events → Director (with its lighting desk) → SceneParams, one frame at a time.
struct Driver {
    director: Director,
    script: Option<crate::scripted::Script>,
    prev_t: f64,
}

impl Driver {
    fn scene(&mut self, source: &mut Source, t: f64, dt: f32) -> (SceneParams, Waveform) {
        let (mut state, wave, mut events): (MusicState, Waveform, Vec<Event>) = source.at(t);
        if let Some(sc) = &self.script {
            crate::scripted::overlay(sc, &mut state, t);
            events.extend(crate::scripted::structural_events(sc, self.prev_t, t));
        }
        self.prev_t = t;
        if let Source::Wav { analyzer, .. } = source {
            self.director.set_voices(analyzer.voices());
        }
        (self.director.direct(&state, &events, t, dt), wave)
    }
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
            Some("wav" | "flac") => {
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

    /// State, waveform and new events at stream time `t`. Audio input only moves forward.
    fn at(&mut self, t: f64) -> (MusicState, Waveform, Vec<Event>) {
        match self {
            Source::Wav {
                audio,
                analyzer,
                fed_frames,
                state,
            } => {
                let total = audio.samples.len() / 2;
                let target = ((t * f64::from(audio.sample_rate)) as usize).min(total);
                let mut events = Vec::new();
                if target > *fed_frames {
                    let (s, ev) = analyzer.process(&audio.samples[*fed_frames * 2..target * 2]);
                    **state = s;
                    events = ev;
                    *fed_frames = target;
                }
                (**state, analyzer.waveform().clone(), events)
            }
            Source::Csv { track, knobs } => {
                let s = track.at(t);
                // Phase the synthetic waveform by the frame time, not the hop time, so it moves smoothly.
                let s_now = MusicState { time: t, ..s };
                (
                    s,
                    player::synth_waveform(&s_now, knobs, 48_000.0),
                    Vec::new(),
                )
            }
        }
    }
}

/// The renderer's stage-light report, for the Director's photosensitivity cap (rule 6).
pub fn stage_report(r: osc_render::stage::StageLuminance) -> osc_director::StageReport {
    osc_director::StageReport {
        mean: r.mean,
        bright_area: r.bright_area,
        master: r.master,
        age: r.age,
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

pub(crate) fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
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

pub(crate) fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The `render` command.
pub fn render(args: RenderArgs, mut config: Config) -> Result<()> {
    if let Some(p) = &args.preset {
        let name = apply_preset_file(&mut config, p)?;
        eprintln!("colour preset {name:?} from {}", p.display());
    }
    if args.no_flash_limit {
        eprintln!(
            "WARNING: flash limits opened for testing (--no-flash-limit); output may be unsafe to watch for photosensitive viewers"
        );
        config.flash.max_per_second = 32.0;
        config.flash.max_level = 1.0;
        config.flash.max_luminance_change = 1.0;
        config.flash.large_area_fraction = 1.0;
        config.flash.limit_brightness = false;
        config.flash.limit_rate = false;
    }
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

    let audio_input = matches!(source, Source::Wav { .. });
    let ann_path = if args.no_annotation || !audio_input {
        None
    } else {
        args.annotation
            .clone()
            .or_else(|| crate::annotation::Annotation::find_for(&args.input))
    };
    let script = match &ann_path {
        Some(p) => {
            let a = crate::annotation::Annotation::load(p)?;
            println!("sections and character from {}", p.display());
            Some(crate::scripted::build(&a, &p.to_string_lossy()))
        }
        None => None,
    };
    if let Some(style) = args.style {
        config.show.style = style;
    }
    if let Some(layout) = args.layout {
        // Phase 14G: the rig comes from `show.rig`; a layout name fills it from the preset.
        config.show.layout = layout;
        config.show.rig = osc_core::config::RigPlacement::preset(layout);
    }
    if let Some(q) = args.quality {
        config.show.quality = q;
    }
    if let Source::Wav { analyzer, .. } = &mut source {
        analyzer.set_voices_enabled(config.show.style == osc_core::rig::ShowStyle::Oscilliscape);
    }
    let mut director = Director::new(&config);
    // The rig is laid out for the output's shape; edge mode tones the show down (show.edge_intensity).
    let stereo = Stereo {
        mode: match args.stereo {
            _ if args.edge => osc_core::config::StereoMode::Off,
            Some(m) => m,
            None => config.render.stereo,
        },
        strength: args
            .stereo_strength
            .unwrap_or(config.render.stereo_strength),
        screen: config.render.stereo_screen,
    };
    director.set_view(stereo.view([args.width, args.height.max(1)]), args.edge);
    let mut driver = Driver {
        director,
        script,
        prev_t: f64::NEG_INFINITY,
    };
    let mut off = Offscreen::new(args.width, args.height, &config.render)
        .map_err(|e| anyhow!("can't start the renderer: {e}"))?;
    off.set_edge_overlay(args.edge);
    off.renderer.set_stereo(stereo);
    off.set_stage_quality(config.show.quality);
    let dt = 1.0 / args.fps;
    let frame_at = |n: i64| start + n as f64 * dt;
    let warmup = (args.history / dt).round() as i64;
    let last = ((end - start) / dt).round() as i64;
    println!(
        "rendering {}x{} @ {} fps on {}, {:?} style ({:?} rig, stage {:?}){}",
        args.width,
        args.height,
        args.fps,
        off.adapter(),
        config.show.style,
        config.show.layout,
        off.renderer.stage_tier(),
        if off.renderer.hot_reload() {
            " (shaders hot-reloaded from disk)"
        } else {
            ""
        }
    );

    // Pre-roll (no rendering): the analysis and the Director (its desk, looks and clocks) run from 0 s, so
    // the clip shows the show as it is at that point of the track.
    if !args.no_preroll {
        let mut n = 0i64;
        loop {
            let t = n as f64 * dt;
            if t >= frame_at(-warmup) - 1e-9 {
                break;
            }
            let _ = driver.scene(&mut source, t, dt as f32);
            n += 1;
        }
    }
    // Warm-up: build real phosphor history before the first output frame.
    let t0 = Instant::now();
    let mut warm_frames = 0u32;
    for n in -warmup..0 {
        let t = frame_at(n);
        if t < 0.0 {
            continue;
        }
        driver
            .director
            .set_stage_luminance(stage_report(off.stage_luminance()));
        let (scene, wave) = driver.scene(&mut source, t, dt as f32);
        off.step(&scene, &wave);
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
        driver
            .director
            .set_stage_luminance(stage_report(off.stage_luminance()));
        let (scene, wave) = driver.scene(&mut source, start, dt as f32);
        let rgba = off.frame(&scene, &wave);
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
        driver
            .director
            .set_stage_luminance(stage_report(off.stage_luminance()));
        let (scene, wave) = driver.scene(&mut source, frame_at(n), dt as f32);
        let rgba = off.frame(&scene, &wave);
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
