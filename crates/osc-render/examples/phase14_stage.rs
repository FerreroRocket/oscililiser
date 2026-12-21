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
//! - Phase 14G: `blinders` (a lit front row of 8 blinders), `blinders_dark` (the row at level 0), `floor`
//!   (floor heads aimed up), `rig24` (24 fixtures, 8 of them blinders: the perf rig), and `edge_<scene>`
//!   for any scene in edge mode.
//! - `--perf N`: after each capture, time N more frames of the same scene and print the mean.
//!
//! The Director draws the scope backdrop (groove section, 174 BPM); its old spawns are cleared so only
//! the rig's light is judged. Each capture prints the stage-light luminance report.

use osc_core::config::ShowQuality;
use osc_core::{Config, SceneParams};
use osc_director::Director;
use osc_render::Offscreen;
use osc_render::player::{FakePlayerConfig, synth_waveform};
use std::path::Path;

#[path = "common/phase14_rigs.rs"]
mod rigs;
use rigs::*;
use std::time::Instant;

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
    let mut perf = 0usize;
    if let Some(i) = args.iter().position(|a| a == "--perf") {
        perf = args[i + 1].parse().expect("--perf N");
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
        let edge = name.starts_with("edge");
        // `edge_<scene>`: any scene in edge mode (`edge` alone is the truss).
        let inner = name.strip_prefix("edge_").unwrap_or("truss");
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
                    inner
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
            if perf > 0 {
                // Wall time per frame (render + read-back), averaged; software GL, so only ratios matter.
                let t1 = Instant::now();
                for _ in 0..perf {
                    off.frame(&scene, &wave);
                }
                println!(
                    "{name}: {:.1} ms/frame over {perf} frames ({} fixtures, tier {:?})",
                    t1.elapsed().as_secs_f32() * 1000.0 / perf as f32,
                    scene.rig.count,
                    off.renderer.stage_tier()
                );
            }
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
