# CLAUDE.md — oscililiser

Real-time Windows audio visualiser for 90s rave, drum & bass and jungle.
Feel target: **analog oscilloscope × Prodigy live show**. Phosphor beams, CRT glow,
dancing zigzags, delicate lasers, full-screen strobes on drops.

Start with `docs/HANDOFF.md` (current state, open issues, how to work). Architecture and contracts: `docs/PLAN.md`.
Per-phase history (read only when you need its detail): `docs/history/`.

## Stack
Rust workspace. cpal WASAPI loopback → rtrb → analysis → triple_buffer → render. wgpu + WGSL, winit, egui panel,
TOML config (serde) hot-reloaded with notify.

## Crates
- osc-core: contracts (MusicState, Event, SceneParams, Config, rig, color). serde only.
- osc-audio: capture plus a WAV/FLAC file source.
- osc-analysis: PURE, samples to MusicState.
- osc-director: PURE, MusicState to SceneParams. It owns the FlashLimiter and the Desk.
- osc-show: PURE, the lighting desk (RigState). Also maps scenes to Twinkly LEDs (`tree.rs`) and real DMX lights (`dmx.rs`).
- osc-scape: PURE, the Oscilliscape (VoiceFrame to ScapeState).
- osc-render: wgpu: phosphor, bloom, CRT, stage.rs (volumetric), vector.rs.
- osc-cathedral: PURE, the Cathedral (Phase 16): ground plan, procedural church, Conductor (music → CathedralState), walker.
- osc-cathedral-render: wgpu: draws a CathedralState (church and the worlds outside).
- osc-dlss: NVIDIA DLSS as the Cathedral's upscaler (cargo feature `dlss`; needs NVIDIA's SDK, which is never committed).
- osc-settings: layered settings.
- osc-panel: egui control panel.
- osc-app: binary (panel launcher, visualiser, Cathedral).
- tools/osc-lab: CLI for analysis, eval, director, show metrics and offline renders.

## Commands (2 cores: always `--release`)
- `cargo fmt --check`, then `cargo clippy --release --workspace --all-targets -- -D warnings`, then
  `cargo test --release --workspace`. CI uses a newer clippy: no needless_range_loop, use `then_some`. CI runs tests in debug, so
  egui panel tests must clear `textures_delta`.
- `osc-lab analyze <track> --out dir [--range a..b]`
- `osc-lab eval [--detail]`
- `osc-lab direct --audio <dir>`
- `osc-lab latency`
- `osc-lab show --audio <dir> [--only name]` (desk metrics), `osc-lab blinders [--only name]`, `osc-lab voices <track> --out dir`,
  `osc-lab dmx [--only name]` (how well real moving heads follow)
- `osc-lab render <track> --at t --out f.png`, or `--clip a..b --out c.mp4`, with `[--style stage|hybrid|scope|classic|oscilliscape]
  [--quality low|medium|high] [--edge]`. Without a GPU, set `WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless`.
- `osc-lab cathedral <track|annotation.toml> --at t --out f.png`, or `--clip a..b --out c.mp4`, with
  `[--view walk|tour|"x,y,z,yaw,pitch[,roll]"] [--look new|classic] [--theme ..] [--world ..] [--whole|--broken] [--skeleton] [--reactive] [--upscale 0.667] [--state-csv f]`;
  `osc-lab cathedral-hits <track|annotation.toml>` prints how fast the church bursts after each drop;
  `osc-lab cathedral-song --out song.wav` writes a synthesised drum & bass track to try it with.
- `cargo run -p osc-app --release` opens the panel (Windows), which runs the visualiser as a child. Flags: `--visualise`,
  `--cathedral`, `--edge`, `--fullscreen`, `--windowed`, `--sync-out`, `--settings <file>`, `--list-devices`.
  Settings live in `%APPDATA%\oscililiser\settings.toml` (changed keys only) and apply live.

## Hard rules
1. **Audio callback never allocates, locks, logs or blocks.** It copies samples into `rtrb` and returns.
2. **osc-analysis and osc-director are pure** and deterministic: same input gives the same output.
   They take a sample rate and sample blocks; they never read the clock. This is what makes them testable.
3. **The render thread never waits on analysis.** It reads the latest triple-buffered state and interpolates.
4. All features are **normalised to roughly 0..1 with adaptive (running-percentile) scaling**, so mastering loudness doesn't matter.
5. Tunable numbers live in `config/default.toml`, not in code. Shaders live in `.wgsl` files and hot-reload in debug builds.
6. **Photosensitivity safety:** strobes and full-screen flashes always go through the one `FlashLimiter`
   (the only writer of `strobe.level`). Never bypass it. The safe limits are on by default: at most 3 flashes
   per second, a large-area / frame-to-frame luminance-change cap and a `max_level` ceiling; the numeric
   settings can only make them stricter (`Config::validate`). The user may turn the limits off, each with an
   explicit "not recommended" warning and confirmation (`[flash] limit_brightness`, `limit_rate`); even then
   the limiter keeps a technical ceiling (one flash onset per frame, 32 per second), and "strobe off" is
   honoured everywhere, whatever the toggles say. `osc-lab render --no-flash-limit` is for lab renders only.
7. Never commit audio files. Reference tracks live in `testdata/tracks/` (gitignored).
   Synthetic test signals are generated in code.

## Verify your own work (don't guess)
- Analysis: run `osc-lab analyze` or `eval`, look at plots.png, and report the error numbers against `testdata/annotations`.
- Render and light show: render frames or clips and **look at them**. Run `osc-lab show` for desk metrics. "Feel" is judged by
  the human: send clips and say which config keys to tweak.

## Conventions
- One phase per branch and one PR per phase, with CI green. When an osc-core interface changes, update PLAN.md in the same PR.
- Tunables live in `config/default.toml` with a comment. A new key needs a matching `Config` field plus validation, and the
  settings schema test must still pass.
- Release: bump `version` in the root Cargo.toml and update `packaging/RELEASE_NOTES.md`. Once CI is green, run
  `git push gh HEAD:refs/heads/release`, which builds the zip and installer and publishes a GitHub pre-release.
