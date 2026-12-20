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

/// (a) six moving heads on a truss just inside the top of the frame, fanned out, panning slowly.
fn truss(t: f64, sweep_eye: bool) -> RigState {
    let mut f = Vec::new();
    let cols = [[0.6, 0.8, 1.0], [1.0, 0.2, 0.85], [0.6, 0.8, 1.0]];
    for i in 0..6 {
        let x = -1.75 + 0.7 * i as f32;
        let s = i as f32 / 5.0 - 0.5; // -0.5..0.5
        let pan = s * 0.7 + 0.22 * (t as f32 * 0.6 + i as f32 * 0.5).sin();
        let fwd = 0.45 + 0.2 * (t as f32 * 0.8 + i as f32 * 0.9).cos();
        // Aim down and out over the audience (−z), fanning in x.
        let mut dir = [pan.sin(), -1.0, -fwd];
        if sweep_eye && i == 2 {
            // This one tilts up through the viewer's eye and back (glare test).
            let k = ((t as f32 - 2.0) / 1.75).clamp(0.0, 1.0);
            let up = -1.0 + 1.25 * (k * std::f32::consts::PI).sin();
            dir = [0.05 + 0.25 * (k - 0.5), up, -1.6];
        }
        f.push(head(i as u8, [x, 0.98, -0.6], dir, cols[i % 3], 0.05, 0.12));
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

/// Premultiplied overlay over a grey desktop with a lighter "window", for viewing edge mode.
fn over_desktop(px: &[u8], w: u32) -> Vec<u8> {
    px.chunks(4)
        .enumerate()
        .flat_map(|(i, p)| {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let bg: u8 = if (x / 40 + y / 40) % 2 == 0 { 120 } else { 140 };
            let a = 1.0 - f32::from(p[3]) / 255.0;
            let c = |v: u8| (f32::from(v) + f32::from(bg) * a).min(255.0) as u8;
            [c(p[0]), c(p[1]), c(p[2]), 255]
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
    let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
    for name in names {
        let edge = name == "edge";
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
                scene.rig.master = cfg.show.edge_intensity;
            }
            let t0 = Instant::now();
            let mut px = off.frame(&scene, &wave);
            let ms = t0.elapsed().as_secs_f32() * 1000.0;
            if edge {
                px = over_desktop(&px, w);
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
