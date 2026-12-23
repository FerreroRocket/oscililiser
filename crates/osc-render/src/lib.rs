//! wgpu renderer: beam/phosphor accumulation, bloom, CRT post (PLAN §3.1).
//!
//! Everything is drawn as **emitted light** into HDR (Rgba16Float) accumulators, then tone-mapped:
//! - [`trace`]: CPU geometry. Scope and XY traces become equal-time beam segments (pure, unit-tested).
//! - [`gpu::Renderer`]: two-component phosphor (fast tinted flash + slow trail) with `exp(−dt/τ)` decay,
//!   analytic Gaussian beam segments with `k / max(len, ε)` intensity, mip-chain bloom, CRT post, tonemap.
//! - [`shaders`]: WGSL in `crates/osc-render/shaders/`, hot-reloaded in debug builds.
//! - [`offscreen::Offscreen`]: headless rendering with read-back (lab, tests).
//! - [`player`]: **provisional** stand-in for the Phase 6 Director (features → `SceneParams`).
//!
//! The renderer only reads `SceneParams` + `Waveform`; it never looks at `MusicState`.
//! - [`stage`]: Phase 14A stage light: the rig's fixtures shining through haze in front of the scope.
//! - [`vector`]: Phase 14C scope style: the rig as phosphor vectors through the beam pipeline.
//! - [`elements`]: Phase 6b zigzag bursts, laser fans, flares, harsh split and repetition ghosts (spawn lifetimes).

pub mod depth;
pub mod elements;
pub mod gpu;
pub mod offscreen;
pub mod player;
pub mod scape;
pub mod shaders;
pub mod stage;
pub mod trace;
pub mod vector;

pub use gpu::Renderer;
pub use offscreen::Offscreen;

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::Config;

    /// GPU smoke test: one frame of a sine must light up pixels. Skips (passes) without a GPU adapter.
    #[test]
    fn renders_a_non_black_frame() {
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let mut off = match Offscreen::new(160, 90, &cfg.render) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipping GPU smoke test: {e}");
                return;
            }
        };
        let player = player::FakePlayer::new(cfg, player::FakePlayerConfig::embedded());
        let state = osc_core::MusicState {
            time: 1.0,
            sub_pitch_hz: 55.0,
            sub_pitch_conf: 1.0,
            ..Default::default()
        };
        let scene = player.scene(&state, 1.0 / 60.0);
        let wave = player::synth_waveform(&state, &player::FakePlayerConfig::embedded(), 48_000.0);
        let mut px = Vec::new();
        for _ in 0..10 {
            px = off.frame(&scene, &wave);
        }
        assert_eq!(px.len(), 160 * 90 * 4);
        let max_g = px.chunks(4).map(|p| p[1]).max().unwrap();
        assert!(
            max_g > 100,
            "frame is dark: max green {max_g} ({})",
            off.adapter()
        );
    }

    /// A bar of light, the scope, lasers and the Oscilliscape in one picture; the last of a few frames.
    fn in_3d(mode: osc_core::config::StereoMode, size: [u32; 2]) -> Option<(Vec<u8>, f32)> {
        use osc_core::rig::{Fixture, FixtureKind, ShowStyle};
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let mut off = Offscreen::new(size[0], size[1], &cfg.render)
            .map_err(|e| eprintln!("skipping GPU test: {e}"))
            .ok()?;
        off.renderer.set_stereo(osc_core::stereo::Stereo {
            mode,
            strength: 3.0,
            screen: 0.75,
        });
        let player = player::FakePlayer::new(cfg, player::FakePlayerConfig::embedded());
        let state = osc_core::MusicState {
            time: 1.0,
            sub_pitch_hz: 55.0,
            sub_pitch_conf: 1.0,
            ..Default::default()
        };
        let mut scene = player.scene(&state, 1.0 / 60.0);
        scene.rig.style = ShowStyle::Hybrid;
        scene.rig.master = 1.0;
        scene.rig.count = 1;
        scene.rig.fixtures[0] = Fixture {
            kind: FixtureKind::MovingHead,
            position: [-1.0, 1.0, -1.5],
            direction: [0.3, -1.0, 0.2],
            color: [0.2, 0.5, 1.0],
            intensity: 1.0,
            beam_angle: 0.08,
            softness: 0.2,
            ..Default::default()
        };
        let wave = player::synth_waveform(&state, &player::FakePlayerConfig::embedded(), 48_000.0);
        let mut px = Vec::new();
        for _ in 0..8 {
            px = off.frame(&scene, &wave);
        }
        let light = off.stage_luminance().mean;
        Some((px, light))
    }

    fn part(px: &[u8], w: usize, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> Vec<u8> {
        y.flat_map(|y| px[(y * w + x.start) * 4..(y * w + x.end) * 4].to_vec())
            .collect()
    }

    fn difference(a: &[u8], b: &[u8]) -> f32 {
        let sum: u32 = a
            .iter()
            .zip(b)
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum();
        sum as f32 / a.len() as f32
    }

    /// Nothing of one eye's picture leaks into the other's: crossing them only swaps them. Skips without a GPU.
    #[test]
    fn a_picture_for_each_eye() {
        use osc_core::config::StereoMode::{CrossEye, Off, Parallel, SideBySide, TopBottom};
        let (w, h) = (320usize, 160usize);
        let size = [w as u32, h as u32];
        let Some((parallel, light)) = in_3d(Parallel, size) else {
            return;
        };
        let (crossed, _) = in_3d(CrossEye, size).unwrap();
        let halves = |px: &[u8]| [part(px, w, 0..w / 2, 0..h), part(px, w, w / 2..w, 0..h)];
        let ([a, b], [c, d]) = (halves(&parallel), halves(&crossed));
        // The pictures' coordinates are rounded differently in different places of the window.
        let worst = |x: &[u8], y: &[u8]| x.iter().zip(y).map(|(x, y)| x.abs_diff(*y)).max();
        let off = [worst(&a, &d), worst(&b, &c)];
        let mean = [difference(&a, &d), difference(&b, &c)];
        assert!(off < [Some(3); 2] && mean < [0.02; 2], "{off:?} {mean:?}");
        assert!(difference(&a, &b) > 1.0, "{}", difference(&a, &b));
        // Rule 6: what the stage light adds is still measured. An eye's picture is a small window's.
        let (_, alone) = in_3d(Off, [size[0] / 2, size[1]]).unwrap();
        assert!(
            alone > 0.0 && (light / alone - 1.0).abs() < 0.25,
            "{light} {alone}"
        );
        // The squeezed ones show the whole picture in each half.
        let mean = |px: &[u8]| px.iter().map(|&v| f32::from(v)).sum::<f32>() / px.len() as f32;
        let (flat, _) = in_3d(Off, size).unwrap();
        let (sides, _) = in_3d(SideBySide, size).unwrap();
        let (rows, _) = in_3d(TopBottom, size).unwrap();
        let [l, r] = halves(&sides);
        let (t, u) = (
            part(&rows, w, 0..w, 0..h / 2),
            part(&rows, w, 0..w, h / 2..h),
        );
        for half in [l, r, t, u] {
            assert!(
                (mean(&half) / mean(&flat) - 1.0).abs() < 0.15,
                "{} {}",
                mean(&half),
                mean(&flat)
            );
        }
    }

    /// Switching 3D never lights the picture up beyond what it was. Skips without a GPU.
    #[test]
    fn switching_3d_does_not_flash() {
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let mut off = match Offscreen::new(160, 90, &cfg.render) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        let player = player::FakePlayer::new(cfg, player::FakePlayerConfig::embedded());
        let state = osc_core::MusicState {
            time: 1.0,
            sub_pitch_hz: 55.0,
            sub_pitch_conf: 1.0,
            ..Default::default()
        };
        let scene = player.scene(&state, 1.0 / 60.0);
        let wave = player::synth_waveform(&state, &player::FakePlayerConfig::embedded(), 48_000.0);
        let mean = |px: Vec<u8>| px.iter().map(|&v| f32::from(v)).sum::<f32>() / px.len() as f32;
        let mut steady = 0.0;
        for _ in 0..90 {
            steady = mean(off.frame(&scene, &wave));
        }
        let mut stereo = osc_core::stereo::Stereo {
            screen: 0.75,
            ..Default::default()
        };
        for f in 0..30 {
            if f % 3 == 0 {
                stereo.mode = stereo.mode.next();
                off.renderer.set_stereo(stereo);
            }
            let now = mean(off.frame(&scene, &wave));
            assert!(
                now < steady * 1.1,
                "{:?} frame {f}: {now} {steady}",
                stereo.mode
            );
        }
    }

    /// Edge overlay: the centre is fully transparent, the frame band is opaque-ish and lit. Skips without a GPU.
    #[test]
    fn edge_overlay_is_transparent_inside() {
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let (w, h) = (320u32, 180u32);
        let mut off = match Offscreen::new(w, h, &cfg.render) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        off.set_edge_overlay(true);
        let player = player::FakePlayer::new(cfg, player::FakePlayerConfig::embedded());
        let state = osc_core::MusicState {
            time: 1.0,
            ..Default::default()
        };
        let mut scene = player.scene(&state, 1.0 / 60.0);
        scene.strobe.level = 0.5;
        scene.strobe.edge_only = true;
        scene.strobe.color = [1.0, 1.0, 1.0];
        let wave = player::synth_waveform(&state, &player::FakePlayerConfig::embedded(), 48_000.0);
        let px = off.frame(&scene, &wave);
        let at = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        let centre = at(w / 2, h / 2);
        assert_eq!(
            centre,
            [0, 0, 0, 0],
            "centre must be fully transparent: {centre:?}"
        );
        let edge = at(2, h / 2);
        assert!(edge[3] > 200, "frame band is opaque: {edge:?}");
        assert!(edge[0] > 30, "edge strobe lights the band: {edge:?}");
        // (Premultiplication is exact only on a non-sRGB target, which the overlay uses; this offscreen
        // target is sRGB, so the hardware re-encodes colour after the shader. Not asserted here.)
    }

    /// Spotlight pools (beam shader pool mode) light their seeded spot. Skips without a GPU.
    #[test]
    fn spotlight_pool_lights_its_spot() {
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let (w, h) = (320u32, 180u32);
        let mut off = match Offscreen::new(w, h, &cfg.render) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        let player = player::FakePlayer::new(cfg, player::FakePlayerConfig::embedded());
        let state = osc_core::MusicState::default();
        let mut scene = player.scene(&state, 1.0 / 60.0);
        scene.scope.intensity = 0.0;
        scene.lissajous.intensity = 0.0;
        scene.spotlights = osc_core::scene::Spotlights {
            intensity: 1.0,
            size: 0.1,
            decay: 0.5,
        };
        scene.spawns = vec![osc_core::scene::Spawn {
            kind: osc_core::scene::SpawnKind::Spotlight,
            strength: 1.0,
            at: 0.0,
            seed: 5,
            color: None,
        }];
        let wave = osc_core::Waveform::default();
        let mut px = Vec::new();
        for i in 0..4 {
            scene.time = f64::from(i) / 60.0;
            px = off.frame(&scene, &wave);
            scene.spawns.clear();
        }
        let c = elements::Elements::spotlight_centre(5, w as f32, h as f32);
        let lum = |x: f32, y: f32| {
            let i = ((y as u32 * w + x as u32) * 4) as usize;
            u32::from(px[i]) + u32::from(px[i + 1]) + u32::from(px[i + 2])
        };
        let centre = lum(c[0], c[1]);
        let far = lum(
            (c[0] + w as f32 * 0.5) % w as f32,
            (c[1] + h as f32 * 0.5) % h as f32,
        );
        assert!(
            centre > 150 && centre > far * 2,
            "pool {centre} vs far {far}"
        );
    }

    /// Phase 14A: a moving head shining sideways through the haze lights its beam and leaves the rest
    /// dark; the luminance report sees it; without a rig the stage pass doesn't run. Skips without a GPU.
    #[test]
    fn stage_light_draws_a_beam() {
        use osc_core::rig::{Fixture, FixtureKind, RigState};
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let (w, h) = (320u32, 180u32);
        let mut off = match Offscreen::new(w, h, &cfg.render) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        off.set_stage_quality(osc_core::config::ShowQuality::Medium);
        let player = player::FakePlayer::new(cfg, player::FakePlayerConfig::embedded());
        let mut scene = player.scene(&osc_core::MusicState::default(), 1.0 / 60.0);
        scene.scope.intensity = 0.0;
        scene.lissajous.intensity = 0.0;
        scene.spawns.clear();
        let wave = osc_core::Waveform::default();
        let lum_at = |px: &[u8], x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            u32::from(px[i]) + u32::from(px[i + 1]) + u32::from(px[i + 2])
        };

        // No rig: no stage pass, and the report says nothing is lit.
        let dark = off.frame(&scene, &wave);
        assert_eq!(off.renderer.stage_passes(), 0);

        let mut rig = RigState::default();
        rig.fixtures[0] = Fixture {
            kind: FixtureKind::MovingHead,
            id: 0,
            position: [-2.6, 0.0, -1.0],
            direction: [1.0, 0.0, 0.0],
            color: [1.0, 1.0, 1.0],
            intensity: 1.0,
            beam_angle: 0.08,
            softness: 0.2,
            ..Fixture::default()
        };
        rig.count = 1;
        rig.haze.density = 0.5;
        scene.rig = rig;
        let mut px = Vec::new();
        for _ in 0..3 {
            px = off.frame(&scene, &wave);
        }
        assert_eq!(off.renderer.stage_passes(), 3);
        // The beam runs along the middle row; the top and bottom stay as dark as without it.
        let beam = lum_at(&px, w / 2, h / 2);
        let top = lum_at(&px, w / 2, h / 6);
        assert!(beam > 150, "beam {beam} ({})", off.adapter());
        assert!(beam > top * 4 + 30, "beam {beam} vs top {top}");
        assert!(
            top <= lum_at(&dark, w / 2, h / 6) + 40,
            "top {top} vs no rig {}",
            lum_at(&dark, w / 2, h / 6)
        );
        let lum = off.stage_luminance();
        assert!(lum.age >= 1 && lum.mean > 0.005, "{lum:?}");
        assert!(lum.bright_area < 0.5, "{lum:?}");

        // Classic style: no stage pass.
        scene.rig.style = osc_core::rig::ShowStyle::Classic;
        off.frame(&scene, &wave);
        assert_eq!(off.renderer.stage_passes(), 3);
        off.frame(&scene, &wave);
        let lum = off.stage_luminance();
        assert_eq!(lum.mean, 0.0, "{lum:?}");
    }

    /// Phase 14C: style switching on the GPU. Scope draws the rig as vectors without a stage pass (and the
    /// laser lights its line), Hybrid runs the stage pass without lasers and draws the lasers as vectors,
    /// Classic draws nothing from the rig. Skips without a GPU.
    #[test]
    fn scope_style_draws_vectors_and_styles_switch() {
        use osc_core::rig::{Fixture, FixtureKind, LaserPattern, LaserShape, RigState, ShowStyle};
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let (w, h) = (320u32, 180u32);
        let mut off = match Offscreen::new(w, h, &cfg.render) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        off.set_stage_quality(osc_core::config::ShowQuality::Low);
        let player = player::FakePlayer::new(cfg, player::FakePlayerConfig::embedded());
        let mut scene = player.scene(&osc_core::MusicState::default(), 1.0 / 60.0);
        scene.scope.intensity = 0.0;
        scene.lissajous.intensity = 0.0;
        scene.spawns.clear();
        let wave = osc_core::Waveform::default();
        let lum_at = |px: &[u8], x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            u32::from(px[i]) + u32::from(px[i + 1]) + u32::from(px[i + 2])
        };
        let dark = off.frame(&scene, &wave);

        // A single green beam from the left edge straight across the middle, landing far right; and a head.
        let mut rig = RigState {
            style: ShowStyle::Scope,
            count: 2,
            ..RigState::default()
        };
        rig.fixtures[0] = Fixture {
            kind: FixtureKind::Laser,
            id: 0,
            position: [-2.0, 0.0, -0.5],
            direction: [0.97, 0.0, 0.24],
            color: [0.1, 1.0, 0.2],
            intensity: 1.0,
            laser: LaserPattern {
                shape: LaserShape::Single,
                ..LaserPattern::default()
            },
            ..Fixture::default()
        };
        rig.fixtures[1] = Fixture {
            kind: FixtureKind::MovingHead,
            id: 1,
            position: [0.0, 0.9, -0.5],
            direction: [0.0, -1.0, 0.3],
            color: [1.0, 0.3, 0.8],
            intensity: 1.0,
            beam_angle: 0.15,
            ..Fixture::default()
        };
        scene.rig = rig;
        let mut px = Vec::new();
        for _ in 0..4 {
            px = off.frame(&scene, &wave);
        }
        let v = off.renderer.vector_stats();
        assert_eq!(off.renderer.stage_passes(), 0, "Scope runs no stage pass");
        assert!(v.segments > 10 && v.rays_kept == 1, "{v:?}");
        // The beam crosses the middle row (y = 0 in the world is the centre line).
        let beam = lum_at(&px, w * 2 / 5, h / 2);
        let off_beam = lum_at(&px, w * 2 / 5, h * 5 / 6);
        assert!(beam > 120, "beam {beam} ({})", off.adapter());
        assert!(beam > off_beam * 2, "beam {beam} vs {off_beam}");
        assert!(lum_at(&dark, w * 2 / 5, h / 2) < 60);

        // Hybrid: the stage pass runs with no laser rays; the laser is still a vector, the head is not.
        scene.rig.style = ShowStyle::Hybrid;
        off.frame(&scene, &wave);
        let v = off.renderer.vector_stats();
        assert_eq!(off.renderer.stage_passes(), 1);
        assert_eq!(off.renderer.stage_rays(), 0);
        assert!(v.segments > 0 && v.rays_kept == 1, "{v:?}");
        let mut lasers_only = scene.rig.clone();
        lasers_only.style = ShowStyle::Scope;
        lasers_only.fixtures[1].kind = FixtureKind::Off;
        let mut want = Vec::new();
        vector::VectorRig::build(
            &lasers_only,
            vector::VectorParts::All,
            scene.beam.k,
            w as f32,
            h as f32,
            &mut want,
        );
        assert_eq!(v.segments, want.len());

        // Stage: the lasers go back into the haze.
        scene.rig.style = ShowStyle::Stage;
        off.frame(&scene, &wave);
        assert_eq!(off.renderer.vector_stats().segments, 0);
        assert!(off.renderer.stage_rays() > 0);

        // Classic: nothing from the rig.
        scene.rig.style = ShowStyle::Classic;
        off.frame(&scene, &wave);
        assert_eq!(off.renderer.vector_stats().segments, 0);
        assert_eq!(off.renderer.stage_passes(), 2);
    }

    /// A blinder facing the default camera, its lamp at `pos`.
    fn blinder_at(id: u8, pos: [f32; 3], level: f32) -> osc_core::rig::Fixture {
        let d = [-pos[0], -pos[1], -4.5 - pos[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        osc_core::rig::Fixture {
            kind: osc_core::rig::FixtureKind::Blinder,
            id,
            position: pos,
            direction: [d[0] / l, d[1] / l, d[2] / l],
            color: [1.0, 0.8, 0.55],
            intensity: level,
            ..osc_core::rig::Fixture::default()
        }
    }

    /// Phase 14G: a blinder at level 0 draws nothing (the frame equals the one without a rig, and the
    /// luminance report is zero); a lit one lights its lamp with a glint and haze glow around it, leaves
    /// the far side of the picture dark, and its glare is in the luminance report. Skips without a GPU.
    #[test]
    fn blinder_off_draws_nothing_and_lit_glare_is_reported() {
        use osc_core::rig::RigState;
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let (w, h) = (320u32, 180u32);
        let mut off = match Offscreen::new(w, h, &cfg.render) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        off.set_stage_quality(osc_core::config::ShowQuality::Medium);
        let player = player::FakePlayer::new(cfg, player::FakePlayerConfig::embedded());
        let mut scene = player.scene(&osc_core::MusicState::default(), 1.0 / 60.0);
        scene.scope.intensity = 0.0;
        scene.lissajous.intensity = 0.0;
        scene.spawns.clear();
        let wave = osc_core::Waveform::default();
        let lum_at = |px: &[u8], x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            u32::from(px[i]) + u32::from(px[i + 1]) + u32::from(px[i + 2])
        };
        let mut dark = Vec::new();
        for _ in 0..3 {
            dark = off.frame(&scene, &wave);
        }

        // Two lamps at level 0 in haze: the stage pass runs but adds nothing.
        let mut rig = RigState::default();
        rig.fixtures[0] = blinder_at(0, [-0.6, 0.5, -1.3], 0.0);
        rig.fixtures[1] = blinder_at(1, [0.6, 0.5, -1.3], 0.0);
        rig.count = 2;
        rig.haze.density = 0.5;
        scene.rig = rig;
        let mut px = Vec::new();
        for _ in 0..3 {
            px = off.frame(&scene, &wave);
        }
        assert!(off.renderer.stage_passes() > 0);
        let diff = px
            .iter()
            .zip(&dark)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(diff <= 1, "blinders at 0 changed the picture by {diff}");
        assert_eq!(off.stage_luminance().mean, 0.0);

        // Lit: the lamp (projected at ndc (±0.6·…, 0.586)) is hot, the bottom corner stays dark.
        scene.rig.fixtures[0].intensity = 1.0;
        scene.rig.fixtures[1].intensity = 1.0;
        for _ in 0..4 {
            px = off.frame(&scene, &wave);
        }
        let tan = 1.2f32 / 4.5;
        let ndc_x = 0.6 / 3.2 / tan / (w as f32 / h as f32);
        let lamp_x = ((1.0 + ndc_x) * 0.5 * w as f32) as u32;
        let lamp_y = ((1.0 - 0.5 / 3.2 / tan) * 0.5 * h as f32) as u32;
        let lamp = lum_at(&px, lamp_x, lamp_y);
        let corner = lum_at(&px, w / 10, h * 9 / 10);
        assert!(lamp > 600, "lamp {lamp} ({})", off.adapter());
        assert!(
            corner <= lum_at(&dark, w / 10, h * 9 / 10) + 30,
            "corner {corner}"
        );
        // Glow around the lamp (fog and glint), not just the disc.
        let near = lum_at(&px, lamp_x, lamp_y + h / 12);
        assert!(
            near > lum_at(&dark, lamp_x, lamp_y + h / 12) + 20,
            "no haze glow below the lamp: {near}"
        );
        let lum = off.stage_luminance();
        assert!(
            lum.age >= 1 && lum.mean > 0.01,
            "glare not reported: {lum:?}"
        );
        assert!(lum.bright_area > 0.0 && lum.bright_area < 0.5, "{lum:?}");
    }

    /// The biggest rig the settings allow, everything lit, fits the GPU buffers at the High tier (an
    /// overflow is a wgpu validation panic). Skips without a GPU.
    #[test]
    fn a_full_capacity_rig_renders() {
        use osc_core::rig::{
            Fixture, FixtureKind, LaserPattern, LaserShape, MAX_FIXTURES, MAX_LASER_RAYS, RigState,
        };
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let mut off = match Offscreen::new(64, 36, &cfg.render) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        off.set_stage_quality(osc_core::config::ShowQuality::High);
        let player = player::FakePlayer::new(cfg, player::FakePlayerConfig::embedded());
        let mut scene = player.scene(&osc_core::MusicState::default(), 1.0 / 60.0);
        let wave = osc_core::Waveform::default();
        for kind in [FixtureKind::Laser, FixtureKind::MovingHead] {
            let fixtures: Vec<Fixture> = (0..MAX_FIXTURES)
                .map(|i| Fixture {
                    kind,
                    id: i as u8,
                    position: [-2.0 + 4.0 * i as f32 / MAX_FIXTURES as f32, 0.9, -0.5],
                    direction: [0.0, -0.6, 0.8],
                    intensity: 1.0,
                    laser: LaserPattern {
                        shape: LaserShape::Fan,
                        count: MAX_LASER_RAYS as u8,
                        spread: 0.3,
                        ..LaserPattern::default()
                    },
                    ..Fixture::default()
                })
                .collect();
            scene.rig = RigState {
                count: MAX_FIXTURES as u8,
                fixtures,
                ..RigState::default()
            };
            off.frame(&scene, &wave);
            assert!(off.renderer.stage_passes() > 0);
            if kind == FixtureKind::Laser {
                assert!(off.renderer.stage_rays() > 24 * MAX_LASER_RAYS);
            }
        }
    }

    /// Phase 14G: in edge mode a lit blinder row in the top band leaves the desktop (the centre half)
    /// fully transparent and lights the band. Skips without a GPU.
    #[test]
    fn edge_mode_blinders_leave_the_desktop_untouched() {
        use osc_core::rig::RigState;
        let cfg: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        let (w, h) = (320u32, 180u32);
        let mut off = match Offscreen::new(w, h, &cfg.render) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        off.set_edge_overlay(true);
        off.set_stage_quality(osc_core::config::ShowQuality::Medium);
        let player = player::FakePlayer::new(cfg.clone(), player::FakePlayerConfig::embedded());
        let mut scene = player.scene(&osc_core::MusicState::default(), 1.0 / 60.0);
        scene.scope.intensity = 0.0;
        scene.lissajous.intensity = 0.0;
        scene.spawns.clear();
        let mut rig = RigState::default();
        for i in 0..6u8 {
            let x = -1.25 + 0.5 * f32::from(i);
            rig.fixtures[i as usize] = blinder_at(i, [x, 0.8, -1.3], 1.0);
        }
        rig.count = 6;
        rig.haze.density = 0.5;
        rig.master = cfg.show.edge_intensity;
        scene.rig = rig;
        let wave = osc_core::Waveform::default();
        let mut px = Vec::new();
        for _ in 0..3 {
            px = off.frame(&scene, &wave);
        }
        let mut touched = 0;
        for y in h / 4..h * 3 / 4 {
            for x in w / 4..w * 3 / 4 {
                let i = ((y * w + x) * 4) as usize;
                if px[i..i + 4] != [0, 0, 0, 0] {
                    touched += 1;
                }
            }
        }
        assert_eq!(touched, 0, "blinders veil the desktop");
        let top = (0..w * 12)
            .map(|i| u32::from(px[(i * 4 + 3) as usize]))
            .max()
            .unwrap();
        assert!(top > 100, "the lamps light the band: alpha {top}");
    }
}
