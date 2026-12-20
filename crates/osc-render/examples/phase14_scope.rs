//! Phase 14C previews: the Phase 14A test rigs drawn in **Scope** style (every fixture as phosphor vectors)
//! and in **Hybrid** style (stage haze for heads and washes, vector lasers).
//!
//! `WGPU_BACKEND=gl cargo run --release -p osc-render --example phase14_scope -- <out_dir> [scene...]
//!  [--style scope|hybrid|classic|both] [--tier low|medium|high] [--size 960x540]`
//!
//! Scenes: `truss`, `fans`, `tunnel`, `wash`, `motion` (8 frames 0.25 s apart), `edge` (the truss in edge
//! mode at `show.edge_intensity`, over a fake desktop), `clip` (72 frames at 24 fps of `motion`).
//! Files are `<style>_<scene>.png` (`<style>_<scene>_<k>.png` for sequences).
//!
//! Unlike the stage light, vectors have phosphor history: the rig is drawn on every frame from 1.5 s
//! before the first capture, so moving fixtures leave trails. The Director draws the scope backdrop
//! (groove, 174 BPM) with its old spawns cleared.

use osc_core::config::ShowQuality;
use osc_core::rig::ShowStyle;
use osc_core::{Config, SceneParams};
use osc_director::Director;
use osc_render::Offscreen;
use osc_render::player::{FakePlayerConfig, synth_waveform};
use std::path::Path;
use std::time::Instant;

#[path = "common/phase14_rigs.rs"]
mod rigs;
use rigs::*;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut tier = ShowQuality::Medium;
    let (mut w, mut h) = (960u32, 540u32);
    let mut styles = vec![ShowStyle::Scope, ShowStyle::Hybrid];
    if let Some(i) = args.iter().position(|a| a == "--tier") {
        tier = match args[i + 1].as_str() {
            "low" => ShowQuality::Low,
            "high" => ShowQuality::High,
            _ => ShowQuality::Medium,
        };
        args.drain(i..i + 2);
    }
    if let Some(i) = args.iter().position(|a| a == "--style") {
        styles = match args[i + 1].as_str() {
            "scope" => vec![ShowStyle::Scope],
            "hybrid" => vec![ShowStyle::Hybrid],
            "classic" => vec![ShowStyle::Classic],
            _ => styles,
        };
        args.drain(i..i + 2);
    }
    if let Some(i) = args.iter().position(|a| a == "--size") {
        let (a, b) = args[i + 1].split_once('x').expect("--size WxH");
        (w, h) = (a.parse().unwrap(), b.parse().unwrap());
        args.drain(i..i + 2);
    }
    let out = Path::new(
        args.first()
            .map(String::as_str)
            .unwrap_or("target/phase14c"),
    );
    std::fs::create_dir_all(out).unwrap();
    let names: Vec<&str> = if args.len() > 1 {
        args[1..].iter().map(String::as_str).collect()
    } else {
        vec!["truss", "fans", "tunnel", "wash", "motion", "edge"]
    };
    let knobs = FakePlayerConfig::embedded();
    let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
    for style in styles {
        let tag = match style {
            ShowStyle::Hybrid => "hybrid",
            ShowStyle::Classic => "classic",
            _ => "scope",
        };
        for &name in &names {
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
            let frames = (last * FPS).round() as usize;
            let rig_name = match name {
                "clip" => "motion",
                "edge" => "truss",
                n => n,
            };
            let mut k = 0;
            for f in 0..=frames {
                let t = f as f64 / FPS;
                let state = state_at(t);
                let mut scene: SceneParams = director.direct(&state, &[], t, (1.0 / FPS) as f32);
                scene.spawns.clear();
                if t < start - 1.5 {
                    continue;
                }
                scene.rig = rig_for(rig_name, t);
                scene.rig.style = style;
                if edge {
                    scene.rig.master = cfg.show.edge_intensity;
                }
                let wave = synth_waveform(&state, &knobs, 48_000.0);
                if !captures.iter().any(|&c| (c * FPS).round() as usize == f) {
                    off.step(&scene, &wave);
                    continue;
                }
                let t0 = Instant::now();
                let mut px = off.frame(&scene, &wave);
                let ms = t0.elapsed().as_secs_f32() * 1000.0;
                if edge {
                    px = over_desktop(&px, w, h);
                }
                let file = if captures.len() > 1 {
                    out.join(format!("{tag}_{name}_{k:03}.png"))
                } else {
                    out.join(format!("{tag}_{name}.png"))
                };
                save(&file, &px, w, h);
                let v = off.renderer.vector_stats();
                println!(
                    "{}  {ms:.0} ms (software)  vectors {} segs, rays {}/{} × {} pieces, cones full {}  stage rays {}",
                    file.display(),
                    v.segments,
                    v.rays_kept,
                    v.rays_wanted,
                    v.laser_pieces,
                    v.cones_full,
                    off.renderer.stage_rays(),
                );
                k += 1;
            }
        }
    }
}
