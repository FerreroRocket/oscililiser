//! A picture for each eye, looked at as pixels. Skips quietly without a GPU.

use osc_cathedral_render::offscreen::Offscreen;
use osc_cathedral_render::rebuild::Rebuild;
use osc_cathedral_render::stereo::Stereo;
use osc_cathedral_render::upscale::Upscaler;
use osc_core::VoiceFrame;
use osc_core::cathedral::{CathedralState, KeyLight};
use osc_core::config::{CathedralLook, ShowQuality, StereoMode};

const W: u32 = 240;
const H: u32 = 120;

/// Walking up the nave.
fn scene(n: u32) -> CathedralState {
    let t = n as f32;
    let mut s = CathedralState {
        time: t / 60.0,
        exposure: 1.0,
        ambient: [0.05, 0.06, 0.09],
        windows: 2.0,
        max_rise: 1000.0,
        ..Default::default()
    };
    s.colors = [[2.0, 0.6, 0.3], [0.3, 0.8, 2.0], [1.0; 3], [1.5; 3]];
    s.keys[1] = KeyLight {
        pos: [0.0, 20.0, 30.0],
        target: [0.0, 5.0, -30.0],
        color: [600.0, 500.0, 400.0],
        cone: 0.6,
    };
    s.camera.pos = [0.4 + 0.01 * t, 1.7, 40.0 - 0.05 * t];
    s.camera.fov_deg = 72.0;
    s
}

/// The last of a few frames, as rows of pixels.
fn shoot(mode: StereoMode, look: CathedralLook, upscaled: bool) -> Option<Vec<Vec<[u8; 3]>>> {
    let model = osc_cathedral::build();
    let mut o = Offscreen::new(W, H, &model, ShowQuality::Medium)
        .map_err(|e| eprintln!("skipped: {e}"))
        .ok()?;
    let r = o.renderer();
    r.set_look(look);
    r.set_stereo(Stereo {
        mode,
        strength: 2.0,
        ..Default::default()
    });
    if upscaled {
        let u: Box<dyn Upscaler> = Box::new(Rebuild::default());
        r.set_upscaler(Some(u));
    }
    let mut px = Vec::new();
    for n in 0..5 {
        px = o.frame(&scene(n), &VoiceFrame::default());
    }
    let row = |r: &[u8]| r.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect();
    Some(px.chunks_exact(W as usize * 4).map(row).collect())
}

fn halves(rows: &[Vec<[u8; 3]>]) -> [Vec<[u8; 3]>; 2] {
    let half = W as usize / 2;
    [0, half].map(|x| rows.iter().flat_map(|r| r[x..x + half].to_vec()).collect())
}

fn difference(a: &[[u8; 3]], b: &[[u8; 3]]) -> f32 {
    let each = a.iter().flatten().zip(b.iter().flatten());
    let sum: u32 = each.map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
    sum as f32 / (a.len() * 3) as f32
}

/// Which eye is drawn first must not matter: nothing of one leaks into the other.
fn swapping_the_eyes_swaps_the_pictures(look: CathedralLook, upscaled: bool) {
    let Some(parallel) = shoot(StereoMode::Parallel, look, upscaled) else {
        return;
    };
    let Some(crossed) = shoot(StereoMode::CrossEye, look, upscaled) else {
        return;
    };
    let ([a, b], [c, d]) = (halves(&parallel), halves(&crossed));
    let (same, eyes) = ([difference(&a, &d), difference(&b, &c)], difference(&a, &b));
    eprintln!("{look:?} upscaled {upscaled}: {same:?}, between the eyes {eyes}");
    assert!(same.iter().all(|&x| x < 0.05), "{same:?}");
    assert!(eyes > 2.0, "both eyes see the same: {eyes}");
}

#[test]
fn the_eyes_are_independent_classic() {
    swapping_the_eyes_swaps_the_pictures(CathedralLook::Classic, false);
}

#[test]
fn the_eyes_are_independent_new() {
    swapping_the_eyes_swaps_the_pictures(CathedralLook::New, false);
}

#[test]
fn the_eyes_are_independent_upscaled() {
    swapping_the_eyes_swaps_the_pictures(CathedralLook::New, true);
}

#[test]
fn top_and_bottom_fills_both_halves() {
    let Some(rows) = shoot(StereoMode::TopBottom, CathedralLook::Classic, false) else {
        return;
    };
    let light = |r: &[Vec<[u8; 3]>]| {
        let sum: u32 = r.iter().flatten().flatten().map(|&v| u32::from(v)).sum();
        sum as f32 / (W * H / 2 * 3) as f32
    };
    let (top, bottom) = rows.split_at(H as usize / 2);
    let (top, bottom) = (light(top), light(bottom));
    assert!(
        top > 3.0 && (top - bottom).abs() < top * 0.2,
        "{top} {bottom}"
    );
}
