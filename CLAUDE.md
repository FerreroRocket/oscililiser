# CLAUDE.md — oscililiser

Real-time Windows audio visualiser for 90s rave, drum & bass and jungle.
Feel target: **analog oscilloscope × Prodigy live show**. Phosphor beams, CRT glow,
dancing zigzags, delicate lasers, full-screen strobes on drops.

Full plan: `docs/PLAN.md`. Phase prompts: `docs/PROMPTS.md`. Read PLAN.md before any phase.

## Stack
- Rust (stable, MSVC toolchain), Cargo workspace
- Audio: `cpal` (WASAPI). Opening the default *output* device as an *input* stream enables loopback.
  Fallback: the `wasapi` crate if cpal loopback misbehaves.
- DSP: `realfft`, hand-written analysis (no heavy MIR deps)
- Threads/IPC: `rtrb` (audio→analysis ring buffer), `triple_buffer` (analysis→render state)
- Render: `wgpu` + WGSL shaders, `winit` windows, `windows` crate for Win32 window styles
- UI: `egui` (settings + debug overlay), `tray-icon`, `global-hotkey`
- Config: TOML via `serde`, hot-reloaded with `notify`

## Workspace layout
```
crates/
  osc-core/      shared types: MusicState, Event, config schema. No deps beyond serde.
  osc-audio/     capture (WASAPI loopback) + WAV file source. Feeds the ring buffer.
  osc-analysis/  PURE: samples in -> MusicState out. Deterministic, no IO, no clocks.
  osc-director/  PURE: MusicState stream -> SceneParams (what the visuals should do).
  osc-render/    wgpu: beam/phosphor accumulation, elements, bloom, CRT post.
  osc-settings/  layered user settings (defaults + user overrides), schema + help from default.toml, Host trait.
  osc-panel/     the control panel (egui).
  osc-app/       binary: control panel launcher, visualiser (windows, display modes, live settings), wiring.
tools/
  osc-lab/       CLI: analyse WAV -> CSV/JSON + PNG feature plots; render frames/video offline.
```

## Commands
- `cargo check --workspace` / `cargo clippy --workspace -- -D warnings`
- `cargo test --workspace` (analysis + director tests run on any OS)
- `cargo run -p osc-lab -- gen-fixtures` writes the synthetic fixtures (WAV + truth TOML) to target/lab/fixtures/
- `cargo run -p osc-lab -- import-labels testdata/annotations/<name>.txt --bpm 174 --genre dnb` converts an Audacity
  label export to an annotation TOML (refuses to overwrite a hand-edited one without `--force`)
- `cargo run -p osc-lab -- analyze <file.wav|flac> --out target/lab/<name> [--range 60..68]` writes features.csv,
  events.csv, raw.csv (unnormalised internals: onset ODFs/thresholds, band dB, pitch) and plots.png (`--range` zooms the plot)
  (draws `<stem>.toml` beside the WAV or in testdata/annotations/ as a truth lane)
- `cargo run --release -p osc-lab -- eval [--detail] [--only name]` prints BPM error, beat F-measure and
  downbeat accuracy per reference track (`testdata/tracks/` + `testdata/annotations/`) and fixture
- `cargo run -p osc-lab -- render <file.wav|flac> --at 62.5 --out frame.png` (offline frame render through the real Director;
  `--clip a..b --out clip.mp4` for video with audio; uses `<stem>.toml` for sections/character until Phase 4. Without a GPU,
  set `WGPU_BACKEND=gl` for the software renderer; Phase 14: `--style stage|hybrid|scope|classic --layout minimal|club|arena
  --quality low|medium|high` for the light show)
- `cargo run --release -p osc-lab -- direct [--audio testdata/tracks]` drives the Director from the annotations
  (hybrid with real analysis when audio is given): scene.csv, director.png, summary.md in target/lab/direct/
- `cargo run --release -p osc-lab -- latency [--audio testdata/tracks]` reports analysis report lag per event kind
  and the Director/renderer attack lag (hit → visual peak); see docs/PHASE10A.md
- `cargo check --release -p osc-app` / `cargo clippy --release --workspace --all-targets -- -D warnings` (2 cores: always `--release`)
- `cargo run -p osc-app --release` opens the control panel, which starts the visualiser as a child (`--visualise`) (Windows only).
  `--settings <file>` uses another settings file (default `%APPDATA%\oscililiser\settings.toml`, only changed keys).
  `--visualise` runs the visualiser as the settings say; `--edge`/`--fullscreen`/`--windowed`/`--sync-out [--output …]` run it directly
  with those overrides; `--list-devices` lists audio endpoints. The visualiser applies settings edits live (see PLAN §4, Phase 11).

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

## How to verify your own work (do this, don't guess)
- Analysis changes: run `osc-lab analyze` on the synthetic fixtures and any reference tracks,
  then **open the generated plots.png and look at them**. Compare against `testdata/annotations/*.toml`
  (BPM, drop times, section boundaries) and report the error numbers.
- Render changes: run `osc-lab render` at a few timestamps and **view the PNGs**.
  For motion, render a short clip (`--clip 60..68 --out clip.mp4`, needs ffmpeg) for the human to watch.
- "Feel" is judged by the human. When a change is about feel, end by stating what to listen and look for,
  and which config keys to tweak.

## Conventions
- One phase per branch (`phase-N-short-name`) and one PR per phase. CI must be green.
- Keep `docs/PLAN.md` current: when an interface in osc-core changes, update the contract section in the same PR.
- Prefer small, named feature structs over giant ones; document every MusicState field with units and range.
