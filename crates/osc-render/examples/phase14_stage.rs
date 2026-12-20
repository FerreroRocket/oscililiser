//! Phase 14A look development: hand-written test rigs drawn as stage light over a real scope backdrop.
//!
//! `WGPU_BACKEND=gl cargo run --release -p osc-render --example phase14_stage -- <out_dir> [scene...]
//!  [--tier low|medium|high] [--size 960x540]`
//!
//! Scenes:
//! - `truss`: a club truss of 6 moving heads in a fan, panning slowly, through medium haze.
//! - `fans`: green laser fan sheets from the floor sweeping over the audience (towards the camera).
//! - `tunnel`: a laser tunnel aimed near the camera.
//! - `wash`: a wide colour wash, two hard beams and a fog puff.
//! - `motion`: 8 frames of the truss panning (motion and haze drift).
//! - `edge`: the truss in edge mode (overlay band, reduced master), over a grey "desktop".
//! - `clip`: 72 frames of `motion` at 24 fps, for an mp4 (`ffmpeg -i clip_%03d.png`).
//!
//! The Director draws the scope backdrop (groove section, 174 BPM); its old spawns are cleared so only
//! the rig's light is judged. Each capture prints the stage-light luminance report.

use osc_core::config::ShowQuality;
use osc_core::rig::{Fixture, FixtureKind, LaserPattern, LaserShape, RigState, ShowStyle, Vec3};
use osc_core::{Band, Config, Envelope, MusicState, SceneParams, Section};
use osc_director::Director;
use osc_render::Offscreen;
use osc_render::player::{FakePlayerConfig, synth_waveform};
use std::path::Path;
use std::time::Instant;

const FPS: f64 = 60.0;
const BPM: f64 = 174.0;

fn env(x: f32) -> Envelope {
    Envelope {
        value: x,
        fast: x,
        slow: x,
        delta: 0.0,
    }
}

fn state_at(t: f64) -> MusicState {
    let period = 60.0 / BPM;
    let beats = t / period;
    let mut s = MusicState {
        time: t,
        frame: (t * 187.5) as u64,
        tempo_bpm: BPM as f32,
        tempo_conf: 0.95,
        beat_phase: beats.fract() as f32,
        bar_phase: (beats / 4.0).fract() as f32,
        next_beat_at: (beats.floor() + 1.0) * period,
        section: Section::Groove,
        sub_pitch_hz: 55.0,
        sub_pitch_conf: 1.0,
        loudness: env(0.7),
        loudness_lufs: -9.0,
        flow: env(0.6),
        jitter: env(0.3),
        harshness: env(0.1),
        stereo_width: env(0.35),
        ..Default::default()
    };
    s.bands[Band::Sub as usize] = env(0.8);
    s.bands[Band::Bass as usize] = env(0.7);
    s.bands[Band::Mid as usize] = env(0.5);
    s.bands[Band::Presence as usize] = env(0.15);
    s
}

fn norm(v: Vec3) -> Vec3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / l, v[1] / l, v[2] / l]
}

fn head(id: u8, pos: Vec3, dir: Vec3, color: [f32; 3], angle: f32, soft: f32) -> Fixture {
    Fixture {
        kind: FixtureKind::MovingHead,
        id,
        position: pos,
        direction: norm(dir),
        color,
        intensity: 1.0,
        beam_angle: angle,
        softness: soft,
        ..Fixture::default()
    }
}

fn laser(id: u8, pos: Vec3, dir: Vec3, color: [f32; 3], pattern: LaserPattern) -> Fixture {
    Fixture {
        kind: FixtureKind::Laser,
        id,
        position: pos,
        direction: norm(dir),
        color,
        intensity: 1.0,
        laser: pattern,
        ..Fixture::default()
    }
}

fn rig_with(fixtures: &[Fixture], density: f32, puff: f32) -> RigState {
    let mut rig = RigState {
        style: ShowStyle::Stage,
        count: fixtures.len() as u8,
        ..RigState::default()
    };
    rig.fixtures[..fixtures.len()].copy_from_slice(fixtures);
    rig.haze.density = density;
    rig.haze.puff = puff;
    rig
}

/// (a) a club truss in perspective: five heads on the back truss (z = −0.5, lenses just inside the top of
/// the frame) and two on a forward pipe (z = −1.5), aimed at varied depths: some down onto the glass, some
/// out over the floor towards the viewer (foreshortened, widening, brighter near you), crossing in depth.
/// All pan slowly with phase offsets.
fn truss(t: f64, sweep_eye: bool) -> RigState {
    let t = t as f32;
    let cool = [0.65, 0.82, 1.0];
    let blue = [0.25, 0.45, 1.0];
    let magenta = [1.0, 0.2, 0.85];
    let amber = [1.0, 0.6, 0.2];
    // (position, base aim, colour, beam angle, softness, pan depth, pan rate)
    #[allow(clippy::type_complexity)]
    let spec: [(Vec3, Vec3, [f32; 3], f32, f32, f32, f32); 7] = [
        // back truss, left to right
        (
            [-1.7, 0.9, -0.5],
            [0.45, -0.75, -1.0],
            cool,
            0.16,
            0.35,
            0.25,
            0.55,
        ),
        (
            [-0.85, 0.9, -0.5],
            [0.15, -1.0, 0.22],
            magenta,
            0.11,
            0.25,
            0.2,
            0.7,
        ),
        (
            [0.0, 0.9, -0.5],
            [0.0, -0.55, -1.0],
            cool,
            0.22,
            0.5,
            0.18,
            0.45,
        ),
        (
            [0.85, 0.9, -0.5],
            [-0.65, -1.0, -0.35],
            blue,
            0.08,
            0.15,
            0.3,
            0.8,
        ),
        (
            [1.7, 0.9, -0.5],
            [-0.45, -0.75, -1.0],
            cool,
            0.16,
            0.35,
            0.25,
            0.6,
        ),
        // forward pipe: cross back towards the screen, through the other beams
        (
            [-1.15, 0.72, -1.5],
            [0.75, -1.0, 0.45],
            amber,
            0.1,
            0.2,
            0.22,
            0.65,
        ),
        (
            [1.15, 0.72, -1.5],
            [-0.75, -1.0, 0.5],
            magenta,
            0.1,
            0.2,
            0.22,
            0.5,
        ),
    ];
    let mut f = Vec::new();
    for (i, (pos, aim, col, angle, soft, depth, rate)) in spec.into_iter().enumerate() {
        let ph = i as f32 * 1.3;
        let pan = depth * (t * rate + ph).sin();
        let tilt = 0.12 * (t * rate * 0.7 + ph * 0.6).cos();
        let (s, c) = pan.sin_cos();
        // Pan about the vertical axis, tilt by nudging y.
        let mut dir = [
            aim[0] * c - aim[2] * s,
            aim[1] + tilt,
            aim[0] * s + aim[2] * c,
        ];
        if sweep_eye && i == 2 {
            // The centre head tilts up through the viewer's eye and back (glare test).
            let k = ((t - 2.0) / 1.75).clamp(0.0, 1.0);
            dir = [0.0, -0.55 + 0.75 * (k * std::f32::consts::PI).sin(), -1.0];
        }
        // Beams aimed at the viewer forward-scatter hard: run the wide ones lower, as an LD would.
        let towards_viewer =
            (-dir[2] / (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt()).max(0.0);
        let mut fx = head(i as u8, pos, dir, col, angle, soft);
        fx.intensity = 1.0 - 0.6 * towards_viewer * (angle / 0.22).min(1.0);
        f.push(fx);
    }
    rig_with(&f, 0.4, 0.0)
}

/// (b) floor laser fans sweeping up over the audience.
fn fans(t: f64) -> RigState {
    let sweep = 0.38 + 0.12 * (t as f32 * 1.3).sin();
    let p = |rot: f32| LaserPattern {
        shape: LaserShape::Fan,
        count: 24,
        spread: 1.5,
        rotation: rot,
        ..LaserPattern::default()
    };
    let g = [0.05, 1.0, 0.12];
    let f = vec![
        laser(10, [-1.3, -0.95, -0.3], [0.25, sweep, -1.0], g, p(0.05)),
        laser(
            11,
            [1.3, -0.95, -0.3],
            [-0.25, sweep * 0.8, -1.0],
            g,
            p(-0.05),
        ),
        laser(12, [0.0, -1.0, -0.2], [0.0, sweep + 0.1, -1.0], g, p(0.0)),
    ];
    rig_with(&f, 0.45, 0.0)
}

/// (c) a tunnel aimed just off the camera.
fn tunnel(t: f64) -> RigState {
    let pat = LaserPattern {
        shape: LaserShape::Tunnel,
        count: 36,
        spread: 0.32,
        rotation: t as f32 * 0.8,
        ..LaserPattern::default()
    };
    let f = vec![laser(
        20,
        [0.0, 0.25, -0.2],
        [0.05, -0.07, -1.0],
        [0.1, 0.9, 1.0],
        pat,
    )];
    rig_with(&f, 0.5, 0.0)
}

/// (d) a wide colour wash, two hard beams and a fog puff.
fn wash(t: f64) -> RigState {
    let a = t as f32 * 0.5;
    let f = vec![
        Fixture {
            kind: FixtureKind::Wash,
            ..head(
                30,
                [-1.6, 1.0, -0.8],
                [0.6, -1.0, 0.25],
                [1.0, 0.1, 0.6],
                0.85,
                0.9,
            )
        },
        Fixture {
            kind: FixtureKind::Wash,
            ..head(
                31,
                [1.6, 1.0, -0.8],
                [-0.6, -1.0, 0.25],
                [1.0, 0.45, 0.05],
                0.85,
                0.9,
            )
        },
        head(
            32,
            [-0.7, 0.98, -0.5],
            [0.25 + 0.1 * a.sin(), -1.0, -0.45],
            [1.0, 1.0, 1.0],
            0.045,
            0.05,
        ),
        head(
            33,
            [0.7, 0.98, -0.5],
            [-0.3, -1.0, -0.4 - 0.1 * a.cos()],
            [1.0, 1.0, 1.0],
            0.045,
            0.05,
        ),
    ];
    rig_with(&f, 0.3, 0.8)
}

fn rig_for(name: &str, t: f64) -> RigState {
    match name {
        "fans" => fans(t),
        "tunnel" => tunnel(t),
        "wash" => wash(t),
        "debug" => rig_with(
            &[
                head(
                    1,
                    [-2.5, 0.6, -1.0],
                    [1.0, -0.15, 0.0],
                    [1.0, 1.0, 1.0],
                    0.07,
                    0.15,
                ),
                head(
                    2,
                    [0.0, 1.4, -0.5],
                    [0.0, -1.0, -0.6],
                    [0.3, 0.6, 1.0],
                    0.07,
                    0.15,
                ),
                head(
                    3,
                    [1.0, 1.4, -0.5],
                    [0.3, -1.0, 0.0],
                    [1.0, 0.3, 0.6],
                    0.07,
                    0.15,
                ),
            ],
            0.4,
            0.0,
        ),
        "motion" => truss(t, true),
        _ => truss(t, false),
    }
}

fn save(path: &Path, px: &[u8], w: u32, h: u32) {
    let f = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(px).unwrap();
}

/// Premultiplied overlay over a fake desktop (dark blue wallpaper, a white window, a taskbar), for viewing
/// edge mode: any veil over the desktop shows at once on the white window.
fn over_desktop(px: &[u8], w: u32, h: u32) -> Vec<u8> {
    px.chunks(4)
        .enumerate()
        .flat_map(|(i, p)| {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let window = x > w / 5 && x < w * 3 / 5 && y > h / 6 && y < h * 2 / 3;
            let title = window && y < h / 6 + 22;
            let taskbar = y > h - 26;
            let bg: [u8; 3] = if title {
                [60, 90, 160]
            } else if window {
                [235, 235, 232]
            } else if taskbar {
                [30, 30, 34]
            } else {
                [18, 40, 78]
            };
            let a = 1.0 - f32::from(p[3]) / 255.0;
            let c = |v: u8, b: u8| (f32::from(v) + f32::from(b) * a).min(255.0) as u8;
            [c(p[0], bg[0]), c(p[1], bg[1]), c(p[2], bg[2]), 255]
        })
        .collect()
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut tier = ShowQuality::Medium;
    let (mut w, mut h) = (960u32, 540u32);
    if let Some(i) = args.iter().position(|a| a == "--tier") {
        tier = match args[i + 1].as_str() {
            "low" => ShowQuality::Low,
            "high" => ShowQuality::High,
            _ => ShowQuality::Medium,
        };
        args.drain(i..i + 2);
    }
    if let Some(i) = args.iter().position(|a| a == "--size") {
        let (a, b) = args[i + 1].split_once('x').expect("--size WxH");
        (w, h) = (a.parse().unwrap(), b.parse().unwrap());
        args.drain(i..i + 2);
    }
    let out = Path::new(args.first().map(String::as_str).unwrap_or("target/phase14"));
    std::fs::create_dir_all(out).unwrap();
    let names: Vec<&str> = if args.len() > 1 {
        args[1..].iter().map(String::as_str).collect()
    } else {
        vec!["truss", "fans", "tunnel", "wash", "motion", "edge"]
    };
    let knobs = FakePlayerConfig::embedded();
    let mut cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
    // Look-dev override: PHASE14_BLOOM=<share of stage light into bloom>.
    if let Some(b) = std::env::var("PHASE14_BLOOM")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        cfg.render.stage.bloom = b;
    }
    for name in names {
        let edge = name == "edge" || name == "edgeoff";
        let mut director = Director::new(&cfg);
        if edge {
            let mut c = director.controls();
            c.edge_mode = true;
            director.set_controls(c);
        }
        let mut off = Offscreen::new(w, h, &cfg.render).expect("offscreen");
        off.set_edge_overlay(edge);
        off.set_stage_quality(tier);
        let (start, captures): (f64, Vec<f64>) = match name {
            "motion" => (2.0, (0..8).map(|i| 2.0 + i as f64 * 0.25).collect()),
            "clip" => (2.0, (0..72).map(|i| 2.0 + i as f64 / 24.0).collect()),
            _ => (2.0, vec![2.0]),
        };
        let last = *captures.last().unwrap();
        // Phosphor history for the scope: the Director runs from t = 0, the renderer from start − 0.5 s.
        let frames = (last * FPS).round() as usize;
        let mut k = 0;
        for f in 0..=frames {
            let t = f as f64 / FPS;
            let state = state_at(t);
            let mut scene: SceneParams = director.direct(&state, &[], t, (1.0 / FPS) as f32);
            scene.spawns.clear();
            let capture = captures.iter().any(|&c| (c * FPS).round() as usize == f);
            if t < start - 0.5 {
                continue;
            }
            let wave = synth_waveform(&state, &knobs, 48_000.0);
            if !capture {
                // Scope history only (the stage light has none).
                off.step(&scene, &wave);
                continue;
            }
            scene.rig = rig_for(
                if name == "clip" {
                    "motion"
                } else if edge {
                    "truss"
                } else {
                    name
                },
                t,
            );
            if edge {
                scene.rig.master = if name == "edgeoff" {
                    0.0
                } else {
                    cfg.show.edge_intensity
                };
            }
            let t0 = Instant::now();
            let mut px = off.frame(&scene, &wave);
            let ms = t0.elapsed().as_secs_f32() * 1000.0;
            if edge {
                px = over_desktop(&px, w, h);
            }
            let file = if captures.len() > 1 {
                out.join(format!("{name}_{k:03}.png"))
            } else {
                out.join(format!("{name}.png"))
            };
            save(&file, &px, w, h);
            let lum = off.stage_luminance();
            println!(
                "{}  tier {:?}  {ms:.0} ms (software)  stage lum mean {:.3} bright {:.3} (age {})",
                file.display(),
                off.renderer.stage_tier(),
                lum.mean,
                lum.bright_area,
                lum.age
            );
            k += 1;
        }
    }
}
