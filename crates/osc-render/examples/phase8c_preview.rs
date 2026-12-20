//! Phase 8c preview: renders synthetic scenes with spotlights, split lasers and sweeps to PNGs.
//!
//! `WGPU_BACKEND=gl cargo run --release -p osc-render --example phase8c_preview -- <out_dir> [scene...]`
//! Scenes: spots, split, sweeps, all, edge. Each writes `<scene>_<ms>.png` at a few capture times.

use osc_core::scene::{Lasers, Spawn, SpawnKind, Spotlights, Sweeps};
use osc_core::{Config, MusicState, Palette, SceneParams};
use osc_render::Offscreen;
use osc_render::player::{FakePlayer, FakePlayerConfig, synth_waveform};
use std::path::Path;

const W: u32 = 960;
const H: u32 = 540;
const FPS: f64 = 60.0;
const BAR_S: f64 = 2.0;

fn save(path: &Path, px: &[u8]) {
    let f = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), W, H);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(px).unwrap();
}

struct Setup {
    spawns: Vec<Spawn>,
    captures: Vec<f64>,
    scope: f32,
    sweeps: Sweeps,
    edge: bool,
}

fn spawn(kind: SpawnKind, at: f64, seed: u32, strength: f32) -> Spawn {
    Spawn {
        kind,
        strength,
        at,
        seed,
        color: None,
    }
}

fn setup(name: &str) -> Setup {
    let none = Sweeps::default();
    let rig = Sweeps {
        intensity: 0.8,
        count: 4.5,
        speed: 0.5,
        spread: 0.9,
    };
    let spots: Vec<Spawn> = (0..8)
        .map(|i| {
            spawn(
                SpawnKind::Spotlight,
                0.05 + 0.07 * i as f64,
                1000 + i * 37,
                0.35 + 0.65 * (i as f32 / 7.0),
            )
        })
        .collect();
    match name {
        "spots" => Setup {
            spawns: spots,
            captures: vec![0.56, 0.62, 0.8],
            scope: 0.25,
            sweeps: none,
            edge: false,
        },
        "split" => Setup {
            spawns: vec![
                spawn(SpawnKind::SplitLaser, 0.5, 7, 1.0),
                spawn(SpawnKind::SplitLaser, 0.5, 12, 0.35),
            ],
            captures: vec![0.52, 0.58, 0.66, 0.75, 0.9],
            scope: 0.25,
            sweeps: none,
            edge: false,
        },
        "sweeps" => Setup {
            spawns: vec![],
            captures: vec![1.0, 1.5, 2.0, 2.5],
            scope: 0.25,
            sweeps: rig,
            edge: false,
        },
        "edge" => Setup {
            spawns: spots,
            captures: vec![2.0],
            scope: 0.6,
            sweeps: rig,
            edge: true,
        },
        _ => {
            let mut s = spots;
            s.push(spawn(SpawnKind::SplitLaser, 1.85, 21, 0.9));
            s.extend(
                (0..4).map(|i| spawn(SpawnKind::Spotlight, 1.7 + 0.06 * i as f64, 50 + i, 0.8)),
            );
            Setup {
                spawns: s,
                captures: vec![1.95, 2.05],
                scope: 0.7,
                sweeps: Sweeps {
                    count: 3.0,
                    intensity: 0.6,
                    ..rig
                },
                edge: false,
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = Path::new(args.first().map(String::as_str).unwrap_or("target/phase8c"));
    std::fs::create_dir_all(out).unwrap();
    let names: Vec<&str> = if args.len() > 1 {
        args[1..].iter().map(String::as_str).collect()
    } else {
        vec!["spots", "split", "sweeps", "all", "edge"]
    };
    let mut cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
    cfg.director.palette = Palette::Prodigy;
    let mut knobs = FakePlayerConfig::embedded();
    knobs.palette_from_director = true;
    let player = FakePlayer::new(cfg.clone(), knobs.clone());
    for name in names {
        let s = setup(name);
        let mut off = Offscreen::new(W, H, &cfg.render).expect("offscreen");
        off.set_edge_overlay(s.edge);
        let end = s.captures.iter().cloned().fold(0.0, f64::max);
        let frames = (end * FPS).round() as usize;
        let mut caps = s.captures.clone();
        for f in 0..=frames {
            let t = f as f64 / FPS;
            let state = MusicState {
                time: t,
                sub_pitch_hz: 55.0,
                sub_pitch_conf: 1.0,
                bar_phase: ((t / BAR_S) % 1.0) as f32,
                ..Default::default()
            };
            let mut scene: SceneParams = player.scene(&state, (1.0 / FPS) as f32);
            scene.scope.intensity = s.scope;
            scene.post.haze = 0.3;
            scene.lasers = Lasers {
                intensity: 0.8,
                fan: 0.9,
                count: 5.0,
                haze: 0.4,
                decay: 0.12,
            };
            scene.spotlights = Spotlights {
                intensity: 0.8,
                size: 0.08,
                decay: 0.25,
            };
            scene.sweeps = s.sweeps;
            let prev = t - 1.0 / FPS;
            scene.spawns = s
                .spawns
                .iter()
                .filter(|sp| sp.at > prev && sp.at <= t)
                .copied()
                .collect();
            let wave = synth_waveform(&state, &knobs, 48_000.0);
            if let Some(i) = caps.iter().position(|&c| (c * FPS).round() as usize == f) {
                caps.remove(i);
                let px = off.frame(&scene, &wave);
                let p = out.join(format!("{name}_{:04}.png", (t * 1000.0).round() as u32));
                save(&p, &px);
                println!("{}", p.display());
            } else {
                off.step(&scene, &wave);
            }
        }
    }
}
