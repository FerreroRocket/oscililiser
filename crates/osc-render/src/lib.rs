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
//! - [`elements`]: Phase 6b zigzag bursts, laser fans, flares, harsh split and repetition ghosts (spawn lifetimes).

pub mod elements;
pub mod gpu;
pub mod offscreen;
pub mod player;
pub mod shaders;
pub mod trace;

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
}
