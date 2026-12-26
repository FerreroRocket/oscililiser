//! The photosensitivity guard, measured on the finished pixels. Skips quietly without a GPU.

use osc_cathedral::Model;
use osc_cathedral::model::{Module, Piece, Vertex, material};
use osc_cathedral_render::offscreen::Offscreen;
use osc_cathedral_render::rebuild::Rebuild;
use osc_cathedral_render::stereo::Stereo;
use osc_cathedral_render::upscale::{Frame, Upscaler};
use osc_core::VoiceFrame;
use osc_core::cathedral::{
    CathedralState, KeyLight, LandShape, LandShock, LandShow, NUM_ZONES, Skin, SkinMix, World,
};
use osc_core::config::{CathedralLook, ShowQuality, StereoMode};

const W: u32 = 192;
const H: u32 = 108;

/// A wall across the whole view: left third stone, middle glass, right third blazing.
fn wall() -> Model {
    let mut m = Model::default();
    for (i, mat) in [material::STONE, material::GLASS, material::FLAME]
        .into_iter()
        .enumerate()
    {
        let first = m.vertices.len() as u32;
        for (x, y) in [(-6.0, -20.0), (6.0, -20.0), (6.0, 20.0), (-6.0, 20.0)] {
            m.vertices.push(Vertex {
                pos: [x, y, 0.0],
                normal: [0, 0, 127, 0],
                flow: y,
                vein: 255,
                ao: 255,
                edge: 0,
                material: mat,
                cell: 3,
            });
        }
        let first_index = m.indices.len() as u32;
        m.indices.extend([0, 1, 2, 0, 2, 3].map(|k: u32| first + k));
        m.modules.push(Module {
            name: "wall",
            first_index,
            index_count: 6,
            lod_first_index: first_index,
            lod_index_count: 6,
            first_piece: i as u32,
            piece_count: 1,
            radius: 21.0,
            casts_shadow: false,
            ..Default::default()
        });
        m.pieces.push(Piece {
            pos: [i as f32 * 12.0 - 12.0, 0.0, -14.0],
            seed: 0.3,
            quat: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            flow_base: 0.0,
            flow_scale: 1.0,
            zone: 0,
            lamps: [0, 6, 1, 7, 23, 29, 2, 8],
        });
    }
    m
}

const LOOKS: [CathedralLook; 2] = [CathedralLook::Classic, CathedralLook::New];

/// With and without an upscaler (the stand-in for DLSS).
const CASES: [(CathedralLook, bool); 4] = [
    (CathedralLook::Classic, false),
    (CathedralLook::New, false),
    (CathedralLook::Classic, true),
    (CathedralLook::New, true),
];

fn rebuild() -> Box<dyn Upscaler> {
    Box::new(Rebuild::default())
}

/// Works for a while.
struct Failing(Rebuild, u32);

impl Upscaler for Failing {
    fn name(&self) -> &'static str {
        "failing"
    }
    fn another(&self) -> Box<dyn Upscaler> {
        Box::new(Failing(Rebuild::default(), self.1))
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
        frame: &Frame<'_>,
    ) -> Result<(), String> {
        self.1 = self.1.checked_sub(1).ok_or("broken")?;
        self.0.encode(device, queue, encoder, frame)
    }
}

fn open(look: CathedralLook) -> Option<Offscreen> {
    match Offscreen::new(W, H, &wall(), ShowQuality::Low) {
        Ok(mut o) => {
            o.renderer().set_look(look);
            Some(o)
        }
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

/// Everything black, or everything as bright as a state can make it.
fn state(bright: bool, time: f32) -> CathedralState {
    let k = if bright { 1.0 } else { 0.0 };
    let mut s = CathedralState {
        time,
        windows: 1.5 * k,
        veins: k,
        lines: 1.5 * k,
        ambient: [k; 3],
        exposure: 1.3 * k,
        haze: k,
        max_rise: 0.3,
        skin: SkinMix {
            a: Skin::Glass,
            b: Skin::Rings,
            mix: 0.5,
            level: 1.5 * k,
            phase: time,
            hit: k,
        },
        colors: [[k; 3]; 4],
        ..Default::default()
    };
    for a in &mut s.alcoves {
        a.color = [k; 3];
        a.level = 1.5 * k;
    }
    s.keys = [KeyLight {
        pos: [0.0, 5.0, -4.0],
        target: [0.0, 1.0, -14.0],
        color: [6.0 * k; 3],
        cone: 1.2,
    }; 2];
    s.world.kind = World::Nebula;
    s.world.next = World::Armada;
    s.world.level = k;
    s.world.reveal = k;
    // Reactive environments at their loudest.
    s.land = LandShow {
        amount: k,
        a: LandShape::Peaks,
        b: LandShape::Vortex,
        mix: 0.5,
        height: 1.5 * k,
        waves: 2.0,
        wobble: 2.0,
        travel: time,
        hue: time,
        glow: k,
        bands: [k; 8],
        shocks: [LandShock {
            radius: 80.0,
            level: k,
            width: 30.0,
            hue: 0.0,
        }; 4],
    };
    s
}

/// Mean relative luminance of 4 x 4 tiles.
fn tiles(px: &[u8]) -> [f32; 16] {
    let mut sum = [0.0f32; 16];
    for (i, p) in px.chunks_exact(4).enumerate() {
        let (x, y) = (i as u32 % W, i as u32 / W);
        let lin = |v: u8| {
            let e = f32::from(v) / 255.0;
            if e <= 0.04045 {
                e / 12.92
            } else {
                ((e + 0.055) / 1.055).powf(2.4)
            }
        };
        sum[(y * 4 / H * 4 + x * 4 / W) as usize] +=
            0.2126 * lin(p[0]) + 0.7152 * lin(p[1]) + 0.0722 * lin(p[2]);
    }
    sum.map(|v| v / (W * H / 16) as f32)
}

/// Rounding to 8 bits and dither.
const SLACK: f32 = 0.004;

/// Plays `frames` at 60 fps and asserts that no quarter of the screen brightens too fast. Returns the
/// brightest mean seen.
fn play(gpu: &mut Offscreen, frames: u32, bright: impl Fn(u32) -> bool) -> f32 {
    let voices = VoiceFrame::default();
    let mut last: Option<[f32; 16]> = None;
    let mut best = 0.0f32;
    for f in 0..frames {
        let s = state(bright(f), f as f32 / 60.0);
        let now = tiles(&gpu.frame(&s, &voices));
        if let Some(l) = last {
            let fast = (0..16)
                .filter(|&t| now[t] - l[t] > s.max_rise / 60.0 + SLACK)
                .count();
            assert!(fast < 4, "frame {f}: {fast} of 16 tiles rose too fast");
        }
        best = best.max(now.iter().sum::<f32>() / 16.0);
        last = Some(now);
    }
    best
}

#[test]
fn a_blinding_reveal_rises_slowly() {
    for (look, up) in [CASES[0], CASES[1], CASES[2]] {
        let Some(mut gpu) = open(look) else { return };
        gpu.renderer().set_upscaler(up.then(rebuild));
        let best = play(&mut gpu, 150, |f| f > 3);
        assert!(best > 0.3, "it must still get bright in the end: {best}");
    }
}

#[test]
fn alternating_at_10_hz_never_flashes() {
    for (look, up) in [CASES[0], CASES[1], CASES[3]] {
        let Some(mut gpu) = open(look) else { return };
        gpu.renderer().set_upscaler(up.then(rebuild));
        // The first frame passes, so start in the dark.
        let best = play(&mut gpu, 90, |f| f > 2 && f % 6 < 3);
        assert!(best < 0.06, "flashes must stay faint: {best}");
    }
}

#[test]
fn resizing_or_changing_the_tier_does_not_reset_it() {
    for (look, up) in CASES {
        let Some(mut gpu) = open(look) else { return };
        gpu.renderer().set_upscaler(up.then(rebuild));
        let voices = VoiceFrame::default();
        let dark = tiles(&gpu.frame(&state(false, 0.0), &voices));
        assert!(dark.iter().all(|&v| v < 0.01));
        gpu.renderer().set_quality(ShowQuality::Medium);
        let now = tiles(&gpu.frame(&state(true, 1.0 / 60.0), &voices));
        let fast = now.iter().filter(|&&v| v > 0.3 / 60.0 + SLACK).count();
        assert!(fast < 4, "{fast}");
    }
}

#[test]
fn the_strobe_passes_and_is_not_remembered() {
    for (look, up) in CASES {
        let Some(mut gpu) = open(look) else { return };
        gpu.renderer().set_upscaler(up.then(rebuild));
        let voices = VoiceFrame::default();
        gpu.frame(&state(false, 0.0), &voices);
        let mut s = state(false, 1.0 / 60.0);
        s.strobe = 0.8;
        let flash = tiles(&gpu.frame(&s, &voices));
        assert!(flash.iter().all(|&v| (v - 0.8).abs() < 0.03), "{flash:?}");
        // Straight after it, bright content still starts from the dark.
        let now = tiles(&gpu.frame(&state(true, 2.0 / 60.0), &voices));
        assert!(now.iter().filter(|&&v| v > 0.3 / 60.0 + SLACK).count() < 4);
    }
}

#[test]
fn off_means_off() {
    for look in LOOKS {
        let Some(mut gpu) = open(look) else { return };
        let voices = VoiceFrame::default();
        gpu.frame(&state(false, 0.0), &voices);
        let mut s = state(true, 1.0 / 60.0);
        s.max_rise = 1000.0;
        s.broken.zones = [Default::default(); NUM_ZONES];
        let now = tiles(&gpu.frame(&s, &voices));
        assert!(now.iter().sum::<f32>() / 16.0 > 0.2);
    }
}

#[test]
fn switching_the_look_does_not_reset_it() {
    for look in LOOKS {
        let Some(mut gpu) = open(look) else { return };
        let voices = VoiceFrame::default();
        gpu.frame(&state(false, 0.0), &voices);
        let other = LOOKS[usize::from(look == CathedralLook::Classic)];
        for f in 1..4 {
            // There and back, so both the first build and the kept one are covered.
            gpu.renderer().set_look(if f == 2 { look } else { other });
            let now = tiles(&gpu.frame(&state(true, f as f32 / 60.0), &voices));
            let most = f as f32 * 0.3 / 60.0 + SLACK;
            let fast = now.iter().filter(|&&v| v > most).count();
            assert!(fast < 4, "{fast}");
        }
    }
}

#[test]
fn toggling_reactive_worlds_in_every_world_never_flashes() {
    let Some(mut gpu) = open(CathedralLook::New) else {
        return;
    };
    let voices = VoiceFrame::default();
    for world in World::ALL {
        let mut last: Option<[f32; 16]> = None;
        for f in 0..14 {
            let mut s = state(true, f as f32 / 60.0);
            s.world.kind = world;
            s.world.next = world;
            // On and off at 10 Hz, far faster than the Conductor's glide.
            if f % 6 < 3 {
                s.land = LandShow::default();
            }
            let now = tiles(&gpu.frame(&s, &voices));
            // The change of world itself isn't the question.
            if let Some(l) = last {
                let fast = (0..16)
                    .filter(|&t| now[t] - l[t] > s.max_rise / 60.0 + SLACK)
                    .count();
                assert!(fast < 4, "{world:?} frame {f}: {fast} of 16 rose too fast");
            }
            last = Some(now);
        }
    }
}

#[test]
fn switching_the_upscaler_does_not_reset_it() {
    for look in LOOKS {
        let Some(mut gpu) = open(look) else { return };
        let voices = VoiceFrame::default();
        gpu.frame(&state(false, 0.0), &voices);
        for f in 1..6 {
            gpu.renderer().set_upscaler((f % 2 == 1).then(rebuild));
            let now = tiles(&gpu.frame(&state(true, f as f32 / 60.0), &voices));
            let most = f as f32 * 0.3 / 60.0 + SLACK;
            let fast = now.iter().filter(|&&v| v > most).count();
            assert!(fast < 4, "{fast}");
        }
    }
}

/// Each eye's picture has a guard of its own; a new one must know what was shown before it.
#[test]
fn switching_the_3d_does_not_reset_it() {
    for (look, up) in [CASES[0], CASES[1], CASES[3]] {
        let Some(mut gpu) = open(look) else { return };
        gpu.renderer().set_upscaler(up.then(rebuild));
        let voices = VoiceFrame::default();
        gpu.frame(&state(false, 0.0), &voices);
        let mut mode = StereoMode::Off;
        for f in 1..12 {
            // Every mode for a frame, then for a few.
            if f < 6 || f % 3 == 0 {
                mode = mode.next();
            }
            gpu.renderer().set_stereo(Stereo {
                mode,
                ..Default::default()
            });
            let now = tiles(&gpu.frame(&state(true, f as f32 / 60.0), &voices));
            let most = f as f32 * 0.3 / 60.0 + SLACK;
            let fast = now.iter().filter(|&&v| v > most).count();
            assert!(fast < 4, "{mode:?} frame {f}: {fast}");
        }
    }
}

#[test]
fn a_failing_upscaler_gives_way() {
    let Some(mut gpu) = open(CathedralLook::New) else {
        return;
    };
    let voices = VoiceFrame::default();
    let failing = Failing(Rebuild::default(), 20);
    gpu.renderer().set_upscaler(Some(Box::new(failing)));
    let mut last = 0.0;
    for f in 0..40 {
        let mut s = state(true, f as f32 / 60.0);
        s.max_rise = 1000.0;
        let now = tiles(&gpu.frame(&s, &voices)).iter().sum::<f32>() / 16.0;
        if f > 2 {
            assert!((now - last).abs() < 0.12, "frame {f}: {last} to {now}");
        }
        last = now;
    }
    assert!(last > 0.2);
    assert_eq!(gpu.renderer().upscaling(), None);
    assert_eq!(
        gpu.renderer().take_upscale_error().as_deref(),
        Some("broken")
    );
    assert_eq!(gpu.renderer().take_upscale_error(), None);
}

#[test]
fn no_exposure_is_black() {
    // How new graphics start in the middle of the show.
    for look in LOOKS {
        let Some(mut gpu) = open(look) else { return };
        let mut s = state(true, 0.0);
        s.exposure = 0.0;
        let now = tiles(&gpu.frame(&s, &VoiceFrame::default()));
        assert!(now.iter().all(|&v| v < 0.01), "{now:?}");
    }
}
