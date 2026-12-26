//! `osc-lab cathedral`: offline frames and clips of the Cathedral (Phase 16).
//!
//! Input is a WAV/FLAC (analysed with voices, as the app does) or an annotation `.toml`: its audio when
//! that can be found, else the scripted song built from it. The analysis, the Conductor and the walker run
//! from 0 s, so a frame shows the show as it is at that point of the track.

use crate::scripted::Script;
use crate::wav;
use anyhow::{Context, Result, anyhow, bail};
use clap::Args;
use osc_analysis::Analyzer;
use osc_cathedral::{Conductor, Input, Model, WalkInput, WalkMode, Walker};
use osc_cathedral_render::offscreen::Offscreen;
use osc_cathedral_render::stereo::Stereo;
use osc_core::cathedral::{CathedralCamera, CathedralState, World};
use osc_core::config::{CathedralLook, CathedralTheme, ShowQuality, StereoMode};
use osc_core::{Config, Event, MusicState, VoiceFrame};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

/// Where the camera is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum View {
    /// The walker where it starts, inside the west door.
    Walk,
    /// The automatic tour.
    Tour,
    /// Fixed: position; yaw, pitch and roll (radians).
    Fixed([f32; 3], [f32; 3]),
}

/// `walk`, `tour` or `x,y,z,yaw,pitch`, perhaps with `,roll` (metres and degrees).
fn parse_view(s: &str) -> Result<View, String> {
    match s {
        "walk" => return Ok(View::Walk),
        "tour" => return Ok(View::Tour),
        _ => {}
    }
    let v: Vec<f32> = s
        .split(',')
        .map(|x| x.trim().parse::<f32>().map_err(|e| format!("{x}: {e}")))
        .collect::<Result<_, _>>()?;
    let finite = v.iter().all(|x| x.is_finite());
    match v[..] {
        [x, y, z, yaw, pitch, ref roll @ ..] if finite && roll.len() < 2 => {
            let roll = roll.first().copied().unwrap_or(0.0);
            let turned = [yaw, pitch, roll].map(f32::to_radians);
            Ok(View::Fixed([x, y, z], turned))
        }
        _ => Err(format!(
            "expected walk, tour or x,y,z,yaw,pitch[,roll], got `{s}`"
        )),
    }
}

fn parse_theme(s: &str) -> Result<CathedralTheme, String> {
    toml::Value::String(s.to_ascii_lowercase())
        .try_into()
        .map_err(|_| {
            format!("unknown theme `{s}` (auto | glacier | ember | prism | neon | aurora | acid)")
        })
}

fn parse_world(s: &str) -> Result<World, String> {
    toml::Value::String(s.to_ascii_lowercase())
        .try_into()
        .map_err(|_| {
            format!("unknown world `{s}` (night | nebula | koi | aurora | undercity | armada)")
        })
}

/// Arguments of `osc-lab cathedral`.
#[derive(Args)]
pub struct CathedralArgs {
    /// A .wav / .flac, or an annotation .toml.
    input: PathBuf,
    /// Render one frame at this time (seconds) to a PNG.
    #[arg(long, conflicts_with = "clip")]
    at: Option<f64>,
    /// Render a clip `a..b` (seconds) to an mp4 (needs ffmpeg), with the audio if there is any.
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
    /// Seconds rendered before the first output frame (the renderer's own history).
    #[arg(long, default_value_t = 1.0)]
    history: f64,
    /// auto | low | medium | high (default: `cathedral.quality`).
    #[arg(long, value_parser = crate::render::parse_quality)]
    quality: Option<ShowQuality>,
    /// new | classic (default: `cathedral.look`).
    #[arg(long, value_parser = crate::render::parse_look)]
    look: Option<CathedralLook>,
    /// walk | tour | "x,y,z,yaw,pitch[,roll]" (metres; degrees, yaw 0 looks at the altar, positive left).
    #[arg(long, default_value = "walk", value_parser = parse_view, allow_hyphen_values = true)]
    view: View,
    /// Colour theme (default: `cathedral.theme`).
    #[arg(long, value_parser = parse_theme)]
    theme: Option<CathedralTheme>,
    /// Hold this world.
    #[arg(long, value_parser = parse_world)]
    world: Option<World>,
    /// Hold the building whole.
    #[arg(long, conflicts_with = "broken")]
    whole: bool,
    /// Hold the building broken open.
    #[arg(long)]
    broken: bool,
    /// Hold the neon skeleton on.
    #[arg(long)]
    skeleton: bool,
    /// Turn reactive environments on (`cathedral.reactive_world`).
    #[arg(long)]
    reactive: bool,
    /// Draw this share of each edge (0.33..1) and rebuild the full size over time, with a plain stand-in for
    /// DLSS that gets the same inputs. It gathers during `--history`.
    #[arg(long)]
    upscale: Option<f32>,
    /// Stereoscopic 3D: off | cross_eye | parallel | side_by_side | top_bottom (default: `cathedral.stereo`).
    #[arg(long, value_parser = crate::render::parse_stereo)]
    stereo: Option<StereoMode>,
    /// Its strength, 0.05..5 (default: `cathedral.stereo_strength`).
    #[arg(long)]
    stereo_strength: Option<f32>,
    /// Also write the show's state, one row per output frame.
    #[arg(long)]
    state_csv: Option<PathBuf>,
}

/// The music: analysed audio or a scripted song.
pub struct Source {
    audio: Option<(PathBuf, wav::Audio, Box<Analyzer>)>,
    script: Option<Script>,
    fed_frames: usize,
    state: MusicState,
    prev_t: f64,
}

/// The annotation's audio: beside it, or in testdata/tracks.
fn audio_of(annotation: &Path, file: &str) -> Option<PathBuf> {
    [
        annotation.with_file_name(file),
        Path::new("testdata/tracks").join(file),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

impl Source {
    pub fn open(input: &Path, config: &Config) -> Result<Source> {
        let is_toml = input
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("toml"));
        let mut script = None;
        let audio_path = if is_toml {
            let a = crate::annotation::Annotation::load(input)?;
            let found = audio_of(input, &a.file);
            if found.is_none() {
                println!("no audio for {}: using the scripted song", input.display());
                script = Some(crate::scripted::build(&a, &input.to_string_lossy()));
            }
            found
        } else {
            Some(input.to_owned())
        };
        let audio = match audio_path {
            Some(p) => {
                let a = wav::read(&p)?;
                let mut analyzer = Box::new(Analyzer::new(a.sample_rate, config));
                analyzer.set_voices_enabled(true);
                Some((p, a, analyzer))
            }
            None => None,
        };
        Ok(Source {
            audio,
            script,
            fed_frames: 0,
            state: MusicState::default(),
            prev_t: f64::NEG_INFINITY,
        })
    }

    pub fn duration(&self) -> f64 {
        match (&self.audio, &self.script) {
            (Some((_, a, _)), _) => a.duration(),
            (None, Some(s)) => s.duration,
            (None, None) => 0.0,
        }
    }

    /// The voices behind the last state.
    pub fn voices(&self) -> VoiceFrame {
        let a = self.audio.as_ref();
        a.map_or_else(VoiceFrame::default, |(_, _, a)| a.voices().clone())
    }

    /// State and new events at stream time `t` (which only moves forward).
    pub fn at(&mut self, t: f64) -> (MusicState, Vec<Event>) {
        let mut events = Vec::new();
        if let Some((_, audio, analyzer)) = &mut self.audio {
            let total = audio.samples.len() / 2;
            let target = ((t * f64::from(audio.sample_rate)) as usize).min(total);
            if target > self.fed_frames {
                let (s, e) = analyzer.process(&audio.samples[self.fed_frames * 2..target * 2]);
                self.state = s;
                events = e;
                self.fed_frames = target;
            }
        } else if let Some(sc) = &self.script {
            let hops = (t * crate::scripted::HOP_RATE) as usize;
            if let Some(s) = sc.states.get(hops.min(sc.states.len().saturating_sub(1))) {
                self.state = *s;
            }
            events = sc
                .events
                .iter()
                .filter(|e| e.time > self.prev_t && e.time <= t)
                .copied()
                .collect();
        }
        self.prev_t = t;
        (self.state, events)
    }
}

/// Music → Conductor and walker, one frame at a time.
struct Show {
    source: Source,
    conductor: Conductor,
    walker: Walker,
    model: Model,
    view: View,
    fov_deg: f32,
    /// The Conductor's last state (before the camera is put in).
    last: CathedralState,
}

impl Show {
    /// The frame at `t`: what to draw, the voices and the analysis behind it.
    fn frame(&mut self, t: f64, dt: f32) -> (CathedralState, VoiceFrame, MusicState) {
        let (music, events) = self.source.at(t);
        let voices = self.source.voices();
        let eye = match self.view {
            View::Fixed(pos, ..) => pos,
            _ => {
                self.walker.step(
                    &WalkInput::default(),
                    &self.model.colliders,
                    &self.last,
                    dt.min(0.1),
                );
                self.walker.eye()
            }
        };
        self.last = self.conductor.update(&Input {
            time: t,
            dt,
            state: &music,
            events: &events,
            voices: &voices,
            eye,
        });
        let mut state = self.last;
        state.camera = match self.view {
            View::Fixed(pos, turned) => fixed(pos, turned, self.fov_deg, &self.last.camera),
            _ => self.walker.camera(&self.last),
        };
        (state, voices, music)
    }
}

/// A fixed camera plus the show's offsets (shake).
fn fixed(
    pos: [f32; 3],
    [yaw, pitch, roll]: [f32; 3],
    fov_deg: f32,
    offset: &CathedralCamera,
) -> CathedralCamera {
    CathedralCamera {
        pos: std::array::from_fn(|i| pos[i] + offset.pos[i]),
        yaw: yaw + offset.yaw,
        pitch: pitch + offset.pitch,
        roll: roll + offset.roll,
        fov_deg: fov_deg + offset.fov_deg,
    }
}

const CSV_HEADER: &str = "t,section,bpm,strobe,exposure,skeleton,lines,windows,veins,haze,skin,\
world,next,mix,reveal,level,out,fall,float,gather,crack,alcoves,pulses,x,y,z,yaw,pitch,\
bones,sink,neon,dance,overlay,\
land_amount,land_a,land_b,land_mix,land_height,land_travel,land_hue,land_glow,land_bass,land_shocks";

fn csv_row(t: f64, s: &CathedralState, m: &MusicState) -> String {
    let z = &s.broken.zones;
    let max = |f: fn(&osc_core::cathedral::ZoneBreak) -> f32| z.iter().map(f).fold(0.0, f32::max);
    let alcoves = s.alcoves.iter().map(|a| a.level).sum::<f32>() / s.alcoves.len() as f32;
    let pulses = s.pulses.iter().filter(|p| p.level > 0.0).count();
    let c = &s.camera;
    let l = &s.land;
    let shocks = l.shocks.iter().filter(|s| s.level > 0.0).count();
    let land = format!(
        "{:.3},{:?},{:?},{:.3},{:.3},{:.2},{:.3},{:.3},{:.3},{shocks}",
        l.amount, l.a, l.b, l.mix, l.height, l.travel, l.hue, l.glow, l.bands[0],
    );
    format!(
        "{t:.3},{},{:.1},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:?},{:?},{:?},{:.3},{:.3},{:.3},\
         {:.3},{:.3},{:.3},{:.3},{:.3},{alcoves:.3},{pulses},{:.2},{:.2},{:.2},{:.3},{:.3},\
         {:.3},{:.3},{:.3},{:.3},{:.3},{land}",
        m.section.name(),
        m.tempo_bpm,
        s.strobe,
        s.exposure,
        s.skeleton,
        s.lines,
        s.windows,
        s.veins,
        s.haze,
        s.skin.a,
        s.world.kind,
        s.world.next,
        s.world.mix,
        s.world.reveal,
        s.world.level,
        max(|z| z.out),
        max(|z| z.fall),
        max(|z| z.float),
        max(|z| z.gather),
        s.broken.crack,
        c.pos[0],
        c.pos[1],
        c.pos[2],
        c.yaw,
        c.pitch,
        max(|z| z.bones),
        s.floor.sink,
        s.floor.neon,
        s.floor.dance,
        s.overlay,
    )
}

/// The `cathedral` command.
pub fn run(args: CathedralArgs, mut config: Config) -> Result<()> {
    if let Some(t) = args.theme {
        config.cathedral.theme = t;
    }
    if let Some(q) = args.quality {
        config.cathedral.quality = q;
    }
    if let Some(l) = args.look {
        config.cathedral.look = l;
    }
    config.cathedral.reactive_world |= args.reactive;
    if let Some(m) = args.stereo {
        config.cathedral.stereo = m;
    }
    if let Some(x) = args.stereo_strength {
        config.cathedral.stereo_strength = x;
    }
    if !(args.fps >= 1.0 && args.width > 0 && args.height > 0) {
        bail!("--width, --height and --fps must be positive");
    }
    let (start, end, clip) = match (args.at, &args.clip) {
        (Some(t), None) => (t, t, false),
        (None, Some(r)) => {
            let r = crate::parse_range(r).map_err(|e| anyhow!("--clip {r}: {e}"))?;
            (r.start, r.end, true)
        }
        _ => bail!("give exactly one of --at <t> or --clip a..b"),
    };
    let source = Source::open(&args.input, &config)?;
    if start > source.duration() + 1e-6 {
        bail!(
            "time {start} s is past the end of the input ({:.2} s)",
            source.duration()
        );
    }
    if clip && !crate::render::ffmpeg_available() {
        bail!("--clip needs ffmpeg on PATH");
    }

    let model = osc_cathedral::build();
    let mut off = Offscreen::new(args.width, args.height, &model, config.cathedral.quality)
        .map_err(|e| anyhow!("can't start the renderer: {e}"))?;
    off.renderer().set_look(config.cathedral.look);
    off.renderer().set_stereo(Stereo {
        mode: config.cathedral.stereo,
        strength: config.cathedral.stereo_strength,
        screen: config.cathedral.stereo_screen_m,
    });
    if let Some(share) = args.upscale {
        off.renderer().set_upscaled_share(share);
        off.renderer().set_upscaler(Some(Box::new(
            osc_cathedral_render::rebuild::Rebuild::default(),
        )));
    }
    let mut conductor = Conductor::new(&config);
    let mut controls = conductor.controls();
    controls.world = args.world;
    controls.whole = match (args.whole, args.broken) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    };
    controls.skeleton = args.skeleton.then_some(true);
    conductor.set_controls(controls);
    let mut walker = Walker::new(&config.cathedral);
    if args.view == View::Tour {
        walker.set_mode(WalkMode::Tour);
    }
    let mut show = Show {
        source,
        conductor,
        walker,
        model,
        view: args.view,
        fov_deg: config.cathedral.fov_deg,
        last: CathedralState::default(),
    };
    println!(
        "rendering {}x{} @ {} fps on {}",
        args.width,
        args.height,
        args.fps,
        off.adapter()
    );

    let dt = 1.0 / args.fps;
    let frame_at = |n: i64| start + n as f64 * dt;
    let warmup = (args.history.max(0.0) / dt).round() as i64;
    // Pre-roll without drawing, then the renderer's history.
    let mut n = 0i64;
    loop {
        let t = n as f64 * dt;
        if t >= frame_at(-warmup) - 1e-9 {
            break;
        }
        let _ = show.frame(t, dt as f32);
        n += 1;
    }
    for n in -warmup..0 {
        let t = frame_at(n);
        if t >= 0.0 {
            let (state, voices, _) = show.frame(t, dt as f32);
            let _ = off.frame(&state, &voices);
        }
    }

    let mut csv = match &args.state_csv {
        Some(p) => {
            let mut f = std::io::BufWriter::new(
                std::fs::File::create(p).with_context(|| format!("creating {}", p.display()))?,
            );
            writeln!(f, "{CSV_HEADER}")?;
            Some(f)
        }
        None => None,
    };

    let mut ffmpeg = if clip {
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
        let audio = show.source.audio.as_ref().map(|(p, ..)| p);
        if let Some(a) = audio {
            cmd.args(["-ss", &start.to_string(), "-t", &(end - start).to_string()])
                .arg("-i")
                .arg(a);
        }
        cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18"]);
        if audio.is_some() {
            cmd.args(["-c:a", "aac", "-shortest"]);
        }
        cmd.arg(&args.out).stdin(Stdio::piped());
        Some(cmd.spawn().context("starting ffmpeg")?)
    } else {
        None
    };

    let last = ((end - start) / dt).round() as i64;
    let t0 = Instant::now();
    for n in 0..=last {
        let t = frame_at(n);
        let (state, voices, music) = show.frame(t, dt as f32);
        if let Some(f) = &mut csv {
            writeln!(f, "{}", csv_row(t, &state, &music))?;
        }
        let rgba = off.frame(&state, &voices);
        match &mut ffmpeg {
            Some(child) => child
                .stdin
                .as_mut()
                .expect("piped stdin")
                .write_all(&rgba)
                .context("writing frames to ffmpeg")?,
            None => crate::render::write_png(&args.out, args.width, args.height, &rgba)?,
        }
    }
    if let Some(mut child) = ffmpeg {
        drop(child.stdin.take());
        let status = child.wait()?;
        if !status.success() {
            bail!("ffmpeg failed ({status})");
        }
    }
    if let Some(mut f) = csv {
        f.flush()?;
    }
    println!(
        "wrote {} ({} frames, {:.1} ms/frame incl. read-back)",
        args.out.display(),
        last + 1,
        t0.elapsed().as_secs_f64() * 1000.0 / (last + 1) as f64
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_parse() {
        assert_eq!(parse_view("walk"), Ok(View::Walk));
        assert_eq!(parse_view("tour"), Ok(View::Tour));
        let Ok(View::Fixed(p, [yaw, pitch, roll])) = parse_view("-5, 1.7,-20,90,-10") else {
            panic!()
        };
        assert_eq!(p, [-5.0, 1.7, -20.0]);
        assert!((yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6 && pitch < 0.0 && roll == 0.0);
        assert!(parse_view("1,2,3,4,5,-90").is_ok());
        assert!(parse_view("1,2,3,4,5,6,7").is_err());
        assert!(parse_view("1,2,3").is_err());
        assert!(parse_view("1,2,3,4,nan").is_err());
    }

    #[test]
    fn a_scripted_song_drives_the_source() {
        let toml = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testdata/annotations/example.toml"
        ));
        let config: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let mut s = Source::open(toml, &config).unwrap();
        assert!(s.script.is_some());
        assert!((s.duration() - 187.0).abs() < 1e-9);
        let (state, first) = s.at(60.0);
        assert!(state.tempo_bpm > 170.0 && !first.is_empty());
        let (_, next) = s.at(60.5);
        assert!(next.iter().all(|e| e.time > 60.0 && e.time <= 60.5));
    }
}
