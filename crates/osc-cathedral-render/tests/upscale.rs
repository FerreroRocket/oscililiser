//! What an upscaler is given (jitter, motion, depth), checked with our own stand-in: the picture it rebuilds
//! has to come closer to the truth than with falsified inputs. Skips quietly without a GPU.

use osc_cathedral::Model;
use osc_cathedral_render::offscreen::Offscreen;
use osc_cathedral_render::rebuild::Rebuild;
use osc_cathedral_render::upscale::{Frame, Upscaler};
use osc_core::VoiceFrame;
use osc_core::cathedral::{CathedralState, KeyLight, LandShape, LandShow, World, ZoneBreak};
use osc_core::config::{CathedralLook, ShowQuality};
use std::sync::OnceLock;

const W: u32 = 240;
const H: u32 = 136;
/// Supersampling of the truth, per axis.
const FINE: u32 = 3;
const FRAMES: u32 = 16;

/// How to falsify what the upscaler is given.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lie {
    None,
    JitterX,
    JitterY,
    NoMotion,
}

struct Liar(Rebuild, Lie, Option<wgpu::TextureView>);

impl Upscaler for Liar {
    fn name(&self) -> &'static str {
        "liar"
    }
    fn another(&self) -> Box<dyn Upscaler> {
        Box::new(Liar(Rebuild::default(), self.1, None))
    }
    fn ready(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
    ) -> Result<([u32; 2], [u32; 2]), String> {
        self.0.ready(device, queue, size)
    }
    fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        f: &Frame<'_>,
    ) -> Result<(), String> {
        let [x, y] = f.jitter;
        let still = self.2.get_or_insert_with(|| {
            let d = wgpu::TextureDescriptor {
                label: None,
                size: f.motion.texture().size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: f.motion.texture().format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            };
            device.create_texture(&d).create_view(&Default::default())
        });
        let frame = Frame {
            jitter: match self.1 {
                Lie::JitterX => [-x, y],
                Lie::JitterY => [x, -y],
                _ => [x, y],
            },
            motion: if self.1 == Lie::NoMotion {
                still
            } else {
                f.motion
            },
            ..*f
        };
        self.0.encode(device, queue, encoder, &frame)
    }
}

/// The church in plain light. `n` = frame.
fn scene(n: u32) -> CathedralState {
    let mut s = CathedralState {
        ambient: [0.5; 3],
        exposure: 1.0,
        windows: 0.4,
        colors: [[0.6, 0.5, 0.7]; 4],
        time: 10.0 + n as f32 / 60.0,
        ..Default::default()
    };
    s.keys = [KeyLight {
        pos: [0.0, 12.0, 10.0],
        target: [0.0, 4.0, -20.0],
        color: [2.0; 3],
        cone: 1.2,
    }; 2];
    s.world.kind = World::Night;
    s.world.next = World::Night;
    s.world.level = 1.0;
    s.camera.pos = [0.0, 1.7, -4.0];
    s.camera.yaw = 0.1;
    s.camera.pitch = 0.1;
    s
}

fn church() -> &'static Model {
    static MODEL: OnceLock<Model> = OnceLock::new();
    MODEL.get_or_init(osc_cathedral::build)
}

fn open(w: u32, h: u32) -> Option<Offscreen> {
    match Offscreen::new(w, h, church(), ShowQuality::Low) {
        Ok(mut o) => {
            o.renderer().set_look(CathedralLook::Classic);
            Some(o)
        }
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

/// Mean difference from the truth (0..255), away from the edge.
fn errors(at: impl Fn(u32) -> CathedralState, lies: &[Lie]) -> Option<Vec<f32>> {
    let voices = VoiceFrame::default();
    let mut fine = open(W * FINE, H * FINE)?;
    let mut truth = Vec::new();
    for n in FRAMES - 1..=FRAMES {
        truth = fine.frame(&at(n), &voices);
    }
    drop(fine);
    let mean = |x: u32, y: u32, c: u32| {
        let mut sum = 0;
        for i in 0..FINE * FINE {
            let (px, py) = (x * FINE + i % FINE, y * FINE + i / FINE);
            sum += u32::from(truth[((py * W * FINE + px) * 4 + c) as usize]);
        }
        sum as f32 / (FINE * FINE) as f32
    };
    let mut out = Vec::new();
    for &lie in lies {
        let mut o = open(W, H)?;
        o.renderer()
            .set_upscaler(Some(Box::new(Liar(Rebuild::default(), lie, None))));
        let mut px = Vec::new();
        for n in 0..=FRAMES {
            px = o.frame(&at(n), &voices);
        }
        assert_eq!(o.renderer().take_upscale_error(), None);
        if let Ok(dir) = std::env::var("OSC_SHOTS") {
            std::fs::write(format!("{dir}/{lie:?}.rgba"), &px).unwrap();
        }
        let (mut sum, mut count) = (0.0, 0);
        for y in 8..H - 8 {
            for x in 8..W - 8 {
                for c in 0..3 {
                    let v = f32::from(px[((y * W + x) * 4 + c) as usize]);
                    sum += (v - mean(x, y, c)).abs();
                    count += 1;
                }
            }
        }
        out.push(sum / count as f32);
    }
    eprintln!("{lies:?}: {out:?}");
    Some(out)
}

#[test]
fn the_jitter_is_what_it_says() {
    let lies = [Lie::None, Lie::JitterX, Lie::JitterY];
    let Some(e) = errors(scene, &lies) else {
        return;
    };
    assert!(e[1] > e[0] * 1.1 && e[2] > e[0] * 1.05, "{e:?}");
}

#[test]
fn the_motion_follows_the_camera() {
    let walk = |n: u32| {
        let mut s = scene(n);
        let t = n as f32;
        s.camera.pos[0] += 0.03 * t;
        s.camera.pos[2] -= 0.05 * t;
        s.camera.yaw += 0.006 * t;
        s
    };
    let Some(e) = errors(walk, &[Lie::None, Lie::NoMotion]) else {
        return;
    };
    assert!(e[1] > e[0] * 1.2, "{e:?}");
}

#[test]
fn the_motion_follows_the_stones() {
    // They fly while the camera stands still.
    let fall = |n: u32| {
        let mut s = scene(n);
        s.broken.shock = 1e4;
        s.broken.drift = n as f32 / 30.0;
        for z in &mut s.broken.zones {
            z.float = 1.0;
            z.bones = 1.0;
            z.out = 0.1 + 0.002 * n as f32;
        }
        s
    };
    let Some(e) = errors(fall, &[Lie::None, Lie::NoMotion]) else {
        return;
    };
    assert!(e[1] > e[0] * 1.05, "{e:?}");
}

#[test]
fn the_motion_follows_the_land() {
    // The church has gone; the ground outside heaves.
    let heave = |n: u32| {
        let mut s = scene(n);
        for z in &mut s.broken.zones {
            *z = ZoneBreak {
                fall: 1.0,
                bones: 1.0,
                ..Default::default()
            };
        }
        s.broken.shock = 1e4;
        s.world.reveal = 1.0;
        s.world.kind = World::Aurora;
        s.world.next = World::Aurora;
        s.floor.sink = 1.0;
        s.camera.pos = [0.0, 40.0, 60.0];
        s.camera.pitch = -0.25;
        s.land = LandShow {
            amount: 1.0,
            a: LandShape::Peaks,
            b: LandShape::Peaks,
            height: 1.0,
            waves: 1.0,
            wobble: 1.0,
            glow: 0.5,
            bands: [0.5 + 0.5 * ((n + 8) as f32 * 0.15).sin(); 8],
            ..Default::default()
        };
        s
    };
    let Some(e) = errors(heave, &[Lie::None, Lie::NoMotion]) else {
        return;
    };
    assert!(e[1] > e[0] * 1.05, "{e:?}");
}

/// Mean difference from the truth in the lower half of the picture, over a few frames: without an upscaler and
/// with one.
fn floor_errors(at: impl Fn(u32) -> CathedralState) -> Option<[f32; 2]> {
    let voices = VoiceFrame::default();
    let shoot = |w: u32, h: u32, upscaled: bool| {
        let mut o = Offscreen::new(w, h, church(), ShowQuality::Medium)
            .map_err(|e| eprintln!("skipped: {e}"))
            .ok()?;
        o.renderer().set_look(CathedralLook::Classic);
        if upscaled {
            o.renderer()
                .set_upscaler(Some(Box::new(Rebuild::default())));
        }
        // The truth needs no run-up.
        let from = if upscaled { 0 } else { FRAMES - 4 };
        let mut all: Vec<Vec<f32>> = Vec::new();
        for n in from..FRAMES {
            let px = o.frame(&at(n), &voices);
            let k = w / W;
            let rows = (H / 2..H - 4).flat_map(|y| (4..W - 4).map(move |x| (x, y)));
            all.push(
                rows.flat_map(|(x, y)| (0..3).map(move |c| (x, y, c)))
                    .map(|(x, y, c)| {
                        let sum: u32 = (0..k * k)
                            .map(|i| ((y * k + i / k) * w + x * k + i % k) * 4 + c)
                            .map(|i| u32::from(px[i as usize]))
                            .sum();
                        sum as f32 / (k * k) as f32
                    })
                    .collect(),
            );
        }
        Some(all.split_off(all.len() - 4))
    };
    let truth = shoot(W * FINE, H * FINE, false)?;
    let error = |upscaled| {
        let got = shoot(W, H, upscaled)?;
        let all = got.iter().flatten().zip(truth.iter().flatten());
        Some(all.map(|(a, b)| (a - b).abs()).sum::<f32>() / (got.len() * got[0].len()) as f32)
    };
    Some([error(false)?, error(true)?])
}

/// Walking over the floor under bright windows.
fn floor_walk(n: u32) -> CathedralState {
    let mut s = scene(n);
    let t = n as f32;
    s.keys[1].target = [0.0, 10.0, -40.0];
    s.windows = 3.0;
    s.colors = [[2.0, 0.6, 0.3], [0.3, 0.8, 2.0], [1.0; 3], [1.5; 3]];
    s.camera.pos[2] = 0.0;
    s.camera.pos[0] += 0.02 * t;
    s.camera.pos[2] -= 0.05 * t;
    s.camera.yaw += 0.006 * t;
    s.camera.pitch = -0.3;
    s
}

#[test]
fn the_floor_keeps_its_reflections() {
    let Some(e) = floor_errors(floor_walk) else {
        return;
    };
    eprintln!("{e:?}");
    // 1.8 when the upscaler got the reflections with the floor, which moves differently.
    assert!(e[1] < e[0] * 1.6, "{e:?}");
}

#[test]
fn the_neon_floor_dims_its_reflections() {
    let Some(e) = floor_errors(|n| {
        let mut s = floor_walk(n);
        s.floor.neon = 1.0;
        s
    }) else {
        return;
    };
    eprintln!("{e:?}");
    assert!(e[1] < e[0] * 1.6, "{e:?}");
}
