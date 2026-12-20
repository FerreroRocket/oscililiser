//! Phase 9b preview: sound-driven sweeps through the real Director, rendered to PNGs.
//!
//! `WGPU_BACKEND=gl cargo run --release -p osc-render --example phase9b_preview -- <out_dir> [scene...]`
//! Scenes: `rising` (strength 0.9, 1.0..1.6 s), `falling` (strength 0.6, 1.0..1.5 s), `seq` (8 consecutive
//! frames of a fast rising whip, strength 1), `spots` (lamp-like spotlights at strengths 0.4..1), `beams`
//! (six SpotBeams), `all` (spotlights + SpotBeams + a sweep). Each writes `<scene>_<ms>.png` at its capture times.

use osc_core::scene::{Lasers, Spawn, SpawnKind, Spotlights};
use osc_core::{Config, Event, EventKind, MusicState, Palette, SceneParams, Section};
use osc_director::Director;
use osc_render::Offscreen;
use osc_render::player::{FakePlayer, FakePlayerConfig, synth_waveform};
use std::path::Path;

const W: u32 = 960;
const H: u32 = 540;
const FPS: f64 = 60.0;
const BPM: f64 = 174.0;

fn save(path: &Path, px: &[u8]) {
    let f = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), W, H);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(px).unwrap();
}

struct Setup {
    /// (start, end, strength, rising); the start is reported `LATE` s after it happened.
    sweep: Option<(f64, f64, f32, bool)>,
    captures: Vec<f64>,
    spawns: Vec<Spawn>,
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

fn spots(at: f64) -> Vec<Spawn> {
    (0..5)
        .map(|i| {
            spawn(
                SpawnKind::Spotlight,
                at + 0.02 * i as f64,
                300 + 11 * i,
                0.4 + 0.15 * i as f32,
            )
        })
        .collect()
}

fn beams(at: f64) -> Vec<Spawn> {
    (0..6)
        .map(|i| {
            spawn(
                SpawnKind::SpotBeam,
                at + 0.03 * i as f64,
                70 + 13 * i,
                0.5 + 0.1 * i as f32,
            )
        })
        .collect()
}

/// Analysis reports a sweep start this late (time = the real start).
const LATE: f64 = 0.06;

fn setup(name: &str) -> Setup {
    match name {
        "falling" => Setup {
            sweep: Some((1.0, 1.5, 0.6, false)),
            captures: vec![1.067, 1.2, 1.35, 1.517, 1.55],
            spawns: vec![],
        },
        "seq" => Setup {
            sweep: Some((1.0, 2.0, 1.0, true)),
            captures: (0..8).map(|i| 1.3 + i as f64 / FPS).collect(),
            spawns: vec![],
        },
        "spots" => Setup {
            sweep: None,
            captures: vec![1.1, 1.15, 1.25, 1.4],
            spawns: spots(1.0),
        },
        "beams" => Setup {
            sweep: None,
            captures: vec![1.2, 1.45, 1.6],
            spawns: beams(1.0),
        },
        "all" => Setup {
            sweep: Some((1.0, 1.6, 0.7, true)),
            captures: vec![1.2],
            spawns: [spots(1.1), beams(1.0)].concat(),
        },
        _ => Setup {
            sweep: Some((1.0, 1.6, 0.9, true)),
            captures: vec![1.067, 1.2, 1.4, 1.617, 1.65],
            spawns: vec![],
        },
    }
}

fn state_at(t: f64) -> MusicState {
    let period = 60.0 / BPM;
    let beats = t / period;
    MusicState {
        time: t,
        tempo_bpm: BPM as f32,
        tempo_conf: 0.95,
        beat_phase: beats.fract() as f32,
        bar_phase: (beats / 4.0).fract() as f32,
        next_beat_at: ((beats).floor() + 1.0) * period,
        section: Section::Drop,
        sub_pitch_hz: 55.0,
        sub_pitch_conf: 1.0,
        ..Default::default()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = Path::new(args.first().map(String::as_str).unwrap_or("target/phase9b"));
    std::fs::create_dir_all(out).unwrap();
    let names: Vec<&str> = if args.len() > 1 {
        args[1..].iter().map(String::as_str).collect()
    } else {
        vec!["rising", "falling", "seq", "spots", "beams", "all"]
    };
    let mut cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
    cfg.director.palette = Palette::Prodigy;
    let mut knobs = FakePlayerConfig::embedded();
    knobs.palette_from_director = true;
    let player = FakePlayer::new(cfg.clone(), knobs.clone());
    for name in names {
        let s = setup(name);
        let mut director = Director::new(&cfg);
        let mut off = Offscreen::new(W, H, &cfg.render).expect("offscreen");
        let end = s.captures.iter().cloned().fold(0.0, f64::max);
        let frames = (end * FPS).round() as usize;
        let mut caps = s.captures.clone();
        let (t0, t1, strength, rising) = s.sweep.unwrap_or((-10.0, -10.0, 0.0, true));
        for f in 0..=frames {
            let t = f as f64 / FPS;
            let prev = t - 1.0 / FPS;
            let state = state_at(t);
            let mut events = Vec::new();
            if t0 + LATE > prev && t0 + LATE <= t {
                events.push(Event {
                    kind: EventKind::SweepStart { rising },
                    strength,
                    time: t0,
                });
            }
            if t1 > prev && t1 <= t {
                events.push(Event {
                    kind: EventKind::SweepEnd,
                    strength: 1.0,
                    time: t1,
                });
            }
            let directed = director.direct(&state, &events, t, (1.0 / FPS) as f32);
            let mut scene: SceneParams = player.scene(&state, (1.0 / FPS) as f32);
            scene.beat = directed.beat;
            scene.sweeps = directed.sweeps;
            scene.phosphor = directed.phosphor;
            scene.master = directed.master;
            scene.scope.intensity = 0.25;
            scene.post.haze = 0.3;
            scene.lasers = Lasers {
                intensity: 0.0,
                fan: 0.9,
                count: 0.0,
                haze: 0.4,
                decay: 0.12,
            };
            scene.spotlights = Spotlights {
                intensity: 0.8,
                size: 0.09,
                decay: 0.18,
            };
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
                println!(
                    "{}  sweeps {:.2} x{} speed {:+.2} spread {:.2} tau_slow {:.2} master {:.2}",
                    p.display(),
                    scene.sweeps.intensity,
                    scene.sweeps.count,
                    scene.sweeps.speed,
                    scene.sweeps.spread,
                    scene.phosphor.tau_slow,
                    scene.master
                );
            } else {
                off.step(&scene, &wave);
            }
        }
    }
}
