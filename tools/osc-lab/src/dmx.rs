//! `osc-lab dmx`: how well real moving heads, which only turn so fast, can follow the show.
//!
//! Per track and virtual light: how far the beam of a simulated head is from where the virtual one points
//! while it is lit, and how often a lit head is sent on a long swing.

use crate::wav;
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::dmx::{Channel, DmxFixture, LightId};
use osc_core::{Config, Event, MusicState};
use osc_director::Director;
use osc_show::dmx::{DmxDesk, virtual_aim};
use std::path::{Path, PathBuf};

/// How fast a small real head turns, degrees per second (pan, tilt).
const SPEED: [f32; 2] = [180.0, 140.0];
/// A light counts as lit from this level up.
const LIT: f32 = 0.1;

const LIGHTS: [&str; 6] = [
    "floor.spotlight.1",
    "floor.spotlight.3",
    "top.spotlight.1",
    "top.spotlight.3",
    "floor.laser.1",
    "left.spotlight.1",
];

#[derive(Default, Clone)]
struct Tally {
    lit: usize,
    error: f64,
    far: usize,
    swings: usize,
    swinging: bool,
}

fn beam(aim: [f32; 2]) -> [f32; 3] {
    let (p, t) = (aim[0].to_radians(), aim[1].to_radians());
    [t.sin() * p.sin(), t.cos(), -t.sin() * p.cos()]
}

fn track(config: &Config, path: &Path, fps: f64) -> Result<Vec<Tally>> {
    let audio = wav::read(path)?;
    let mut cfg = config.clone();
    cfg.show.style = osc_core::rig::ShowStyle::Stage;
    cfg.dmx.fixtures = LIGHTS
        .iter()
        .enumerate()
        .map(|(i, l)| DmxFixture {
            follow: LightId::try_from((*l).to_owned()).unwrap_or_default(),
            address: 1 + 5 * i as u16,
            channels: vec![
                Channel::Pan,
                Channel::PanFine,
                Channel::Tilt,
                Channel::TiltFine,
                Channel::Dimmer,
            ],
            tilt_range: 210.0,
            ..DmxFixture::default()
        })
        .collect();
    let mut analyzer = Analyzer::new(audio.sample_rate, &cfg);
    let mut director = Director::new(&cfg);
    director.set_view(16.0 / 9.0, false);
    let mut blocks = audio.samples.chunks(2 * analyzer.hop_size());
    let mut state = MusicState::default();
    let mut desk = DmxDesk::default();
    let mut heads = vec![[0.0f32; 2]; LIGHTS.len()];
    let mut out = vec![Tally::default(); LIGHTS.len()];
    for i in 0..(audio.duration() * fps) as u64 {
        let t = i as f64 / fps;
        let mut fresh: Vec<Event> = Vec::new();
        while state.time < t {
            let Some(b) = blocks.next() else { break };
            let (s, ev) = analyzer.process(b);
            state = s;
            fresh.extend(ev);
        }
        let scene = director.direct(&state, &fresh, t, (1.0 / fps) as f32);
        let u = desk.show(t, &scene, &cfg.show.rig, &cfg.flash, true, &cfg.dmx);
        for (k, f) in cfg.dmx.fixtures.iter().enumerate() {
            let c = &u[usize::from(f.address) - 1..];
            let word = |i: usize| f32::from(u16::from_be_bytes([c[i], c[i + 1]])) / 65535.0 - 0.5;
            let want = [word(0) * f.pan_range, word(2) * f.tilt_range];
            for ((h, w), v) in heads[k].iter_mut().zip(want).zip(SPEED) {
                let step = v / fps as f32;
                *h += (w - *h).clamp(-step, step);
            }
            let o = &mut out[k];
            let lit = f32::from(c[4]) / 255.0 > LIT;
            let far = (want[0] - heads[k][0]).abs() > 90.0;
            if lit {
                let (a, b) = (
                    beam(heads[k]),
                    virtual_aim(f, &scene, &cfg.show.rig).unwrap_or([0.0, 1.0, 0.0]),
                );
                let dot: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
                let e = f64::from(dot.clamp(-1.0, 1.0).acos().to_degrees());
                o.lit += 1;
                o.error += e;
                o.far += usize::from(e > 25.0);
                o.swings += usize::from(far && !o.swinging);
            }
            o.swinging = far && lit;
        }
    }
    Ok(out)
}

/// Print the table.
pub fn run(config: &Config, audio: &Path, fps: f64, only: Option<&str>) -> Result<()> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(audio)
        .with_context(|| format!("reading {}", audio.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "wav" || x == "flac"))
        .filter(|p| only.is_none_or(|o| p.to_string_lossy().contains(o)))
        .collect();
    files.sort();
    println!(
        "track                    light              lit s  error°  >25° off  long swings while lit"
    );
    for f in &files {
        let name = f.file_stem().unwrap_or_default().to_string_lossy();
        for (l, o) in LIGHTS.iter().zip(track(config, f, fps)?) {
            println!(
                "{name:<24.24} {l:<18} {:5.0}  {:6.1}  {:7.1}%  {}",
                o.lit as f64 / fps,
                o.error / o.lit.max(1) as f64,
                100.0 * o.far as f64 / o.lit.max(1) as f64,
                o.swings
            );
        }
    }
    Ok(())
}
