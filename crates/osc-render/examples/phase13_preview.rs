//! Phase 13 preview: custom colour presets through the real Director and renderer, to PNGs.
//!
//! `WGPU_BACKEND=gl cargo run --release -p osc-render --example phase13_preview -- <out_dir> [scene...]`
//! Scenes:
//! - `radial`: blue in the centre fading to purple at the edges (radial scope gradient).
//! - `rainbow`: a horizontal 5-stop rainbow across the scope.
//! - `amplitude`: an amplitude gradient (quiet parts deep blue, peaks hot pink).
//! - `drops`: 4 frames across two drops, the radial gradient rotating 90° in hue on each drop.
//! - `kicks`: strong kicks light blue (their effects, and a scope tint), at a strong kick and 0.3 s later.

use osc_core::{Band, Config, Envelope, Event, EventKind, MusicState, Section};
use osc_director::Director;
use osc_render::Offscreen;
use osc_render::player::{FakePlayerConfig, synth_waveform};
use std::path::Path;

const W: u32 = 960;
const H: u32 = 540;
const FPS: f64 = 60.0;
const BPM: f64 = 174.0;
/// Frames rendered before a capture, for phosphor history.
const HISTORY_S: f64 = 0.8;

const RADIAL: &str = r##"
[color]
preset = "ice"
[color.presets.ice]
base = "prodigy"
scope.mode = "radial"
scope.stops = [{ at = 0.0, color = "#1060ff" }, { at = 0.3, color = "#2050ff" }, { at = 0.8, color = "#a020ff" }]
"##;

const RAINBOW: &str = r##"
[color]
preset = "rainbow"
[color.presets.rainbow]
scope.mode = "horizontal"
scope.stops = [
  { at = 0.05, color = "#ff1a1a" },
  { at = 0.27, color = "#ffd000" },
  { at = 0.5,  color = "#20ff40" },
  { at = 0.73, color = "#1a70ff" },
  { at = 0.95, color = "#c020ff" },
]
"##;

const AMPLITUDE: &str = r##"
[color]
preset = "amp"
[color.presets.amp]
base = "prodigy"
scope.mode = "amplitude"
scope.stops = [{ at = 0.0, color = "#1838ff" }, { at = 0.6, color = "#a020ff" }, { at = 1.0, color = "#ff3090" }]
"##;

fn drops_preset() -> String {
    format!(
        "{RADIAL}cycle.trigger = \"drop\"\ncycle.style = \"rainbow\"\ncycle.step_degrees = 90\ncycle.glide_ms = 300\n"
    )
}

const KICKS: &str = r##"
[color]
preset = "kicks"
[color.presets.kicks]
base = "prodigy"
[[color.presets.kicks.sounds]]
sound = "kick"
min_strength = 0.7
color = "#88ccff"
target = "both"
hold_ms = 120
mix = 0.85
"##;

fn save(path: &Path, px: &[u8]) {
    let f = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), W, H);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(px).unwrap();
}

fn env(x: f32) -> Envelope {
    Envelope {
        value: x,
        fast: x,
        slow: x,
        delta: 0.0,
    }
}

fn state_at(t: f64, section: Section) -> MusicState {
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
        section,
        sub_pitch_hz: 55.0,
        sub_pitch_conf: 1.0,
        loudness: env(0.75),
        loudness_lufs: -9.0,
        flow: env(0.7),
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

struct Setup {
    preset: String,
    section: fn(f64) -> Section,
    events: Vec<Event>,
    captures: Vec<f64>,
}

fn ev(kind: EventKind, strength: f32, time: f64) -> Event {
    Event {
        kind,
        strength,
        time,
    }
}

fn setup(name: &str) -> Setup {
    let groove = |_: f64| Section::Groove;
    match name {
        "rainbow" => Setup {
            preset: RAINBOW.into(),
            section: groove,
            events: vec![],
            captures: vec![1.5],
        },
        "amplitude" => Setup {
            preset: AMPLITUDE.into(),
            section: groove,
            events: vec![],
            captures: vec![1.5],
        },
        "drops" => Setup {
            preset: drops_preset(),
            section: |t| {
                if (2.0..4.0).contains(&t) || t >= 7.0 {
                    Section::Drop
                } else {
                    Section::Breakdown
                }
            },
            events: vec![
                ev(EventKind::DropStart, 1.0, 2.0),
                ev(EventKind::DropStart, 1.0, 7.0),
            ],
            captures: vec![1.9, 2.6, 6.9, 7.6],
        },
        "kicks" => {
            // a groove of kicks on every beat (the 3rd one strong), hats on the offbeats
            let period = 60.0 / BPM;
            let mut events = Vec::new();
            for b in 0..12 {
                let t = 0.3 + b as f64 * period;
                let strong = b % 4 == 2;
                events.push(ev(EventKind::Kick, if strong { 0.95 } else { 0.5 }, t));
                events.push(ev(EventKind::Hat, 0.6, t + 0.5 * period));
                if b % 2 == 1 {
                    events.push(ev(EventKind::Snare, 0.85, t));
                }
            }
            let strong_kick = 0.3 + 10.0 * period;
            Setup {
                preset: KICKS.into(),
                section: |t| {
                    if t >= 1.0 {
                        Section::Drop
                    } else {
                        Section::Groove
                    }
                },
                events,
                captures: vec![strong_kick + 0.02, strong_kick + 0.3],
            }
        }
        _ => Setup {
            preset: RADIAL.into(),
            section: groove,
            events: vec![],
            captures: vec![1.5],
        },
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = Path::new(args.first().map(String::as_str).unwrap_or("target/phase13"));
    std::fs::create_dir_all(out).unwrap();
    let names: Vec<&str> = if args.len() > 1 {
        args[1..].iter().map(String::as_str).collect()
    } else {
        vec!["radial", "rainbow", "amplitude", "drops", "kicks"]
    };
    let knobs = FakePlayerConfig::embedded();
    for name in names {
        let s = setup(name);
        let mut cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        cfg.color = toml::from_str::<toml::Value>(&s.preset)
            .unwrap()
            .get("color")
            .unwrap()
            .clone()
            .try_into()
            .unwrap();
        cfg.validate().expect("preset validates");
        let mut director = Director::new(&cfg);
        let mut off = Offscreen::new(W, H, &cfg.render).expect("offscreen");
        let end = s.captures.iter().cloned().fold(0.0, f64::max);
        let frames = (end * FPS).round() as usize;
        for f in 0..=frames {
            let t = f as f64 / FPS;
            let prev = t - 1.0 / FPS;
            let state = state_at(t, (s.section)(t));
            let events: Vec<Event> = s
                .events
                .iter()
                .filter(|e| e.time > prev && e.time <= t)
                .copied()
                .collect();
            let scene = director.direct(&state, &events, t, (1.0 / FPS) as f32);
            let capture = s.captures.iter().any(|&c| (c * FPS).round() as usize == f);
            let near = s.captures.iter().any(|&c| t <= c && t > c - HISTORY_S);
            if !(capture || near) {
                continue;
            }
            let wave = synth_waveform(&state, &knobs, 48_000.0);
            if capture {
                let px = off.frame(&scene, &wave);
                let p = out.join(format!("{name}_{:04}.png", (t * 1000.0).round() as u32));
                save(&p, &px);
                let sc = &scene.scene_colors;
                println!(
                    "{}  mode {:?} stop0 {:?} tint {:.2} coloured spawns {}",
                    p.display(),
                    sc.scope_mode,
                    sc.scope_stops[0].1,
                    sc.scope_tint_mix,
                    scene.spawns.iter().filter(|x| x.color.is_some()).count()
                );
            } else {
                off.step(&scene, &wave);
            }
        }
    }
}
