# Phase prompts for Claude Code

Paste one prompt per phase into Claude Code (running natively on Windows, in the repo folder).
Start each in **plan mode** (Shift+Tab), review the plan, then let it run.

---

## Phase 0: kickoff (run in an empty folder that holds CLAUDE.md and docs/)

```
Read CLAUDE.md, docs/PLAN.md and docs/history/PROMPTS.md fully before doing anything.

1. Create the GitHub repo:  gh repo create oscililiser --private --source . --remote origin
   (ask me before making it public). Add a Rust .gitignore plus testdata/tracks/ and target/lab/.
   Add a README with the one-paragraph pitch and an MIT licence. Commit and push main.
2. Create branch phase-0-skeleton. Scaffold the Cargo workspace exactly as in CLAUDE.md
   (crates/osc-core, osc-audio, osc-analysis, osc-director, osc-render, osc-app, tools/osc-lab).
   Use current stable versions of the crates listed in CLAUDE.md. Check docs.rs for current APIs; don't rely on memory.
3. Add GitHub Actions CI on windows-latest: fmt check, clippy -D warnings, test.
4. Build four throwaway spikes as examples under crates/osc-app/examples/:
   a) loopback.rs: capture default output via cpal loopback and print 7 band levels as a live text meter
   b) beam.rs: a wgpu window drawing an additive-blended glowing line following a sine
   c) edge_strips.rs: four always-on-top, click-through, no-activate, toolwindow strip windows around the primary monitor, animating
   d) dcomp_overlay.rs: attempt one fullscreen transparent overlay (wgpu DX12 with presentation_system = DxgiFromVisual
      and a premultiplied alpha mode). Record clearly whether it worked and on what adapter.
5. Write docs/history/SPIKES.md with results, then open a PR.
Stop and tell me exactly how to run each spike so I can check them on my machine.
```

## Phase 1: contracts and lab
```
Phase 1 per docs/PLAN.md §2.3, §3.3 and §4. Branch phase-1-contracts.
- In osc-core, define MusicState (every field from §2.3, doc-commented with units and range), Event/EventKind,
  Section, SceneParams (everything the renderer needs from §3.2), and the Config schema plus config/default.toml.
- osc-analysis: an Analyzer with new(sample_rate, &Config) and process(&[f32] stereo interleaved) -> (MusicState, Vec<Event>).
  Stub implementation for now.
- tools/osc-lab: `analyze <wav> --out <dir>` writes features.csv, events.csv and plots.png
  (stacked time plots of every feature with event ticks, using plotters). `gen-fixtures` writes the synthetic fixtures from §2.5.
- testdata/annotations/example.toml documents the annotation format.
After this PR the osc-core types are FROZEN. Write that clearly at the top of osc-core/src/lib.rs.
```

## Phase 2: analysis front end  (Track A)
```
Phase 2 per PLAN §2.2–2.3 (energy, tone and onsets only). Branch phase-2-frontend.
Implement FFTs, the 7 bands, fast/slow/delta envelopes, adaptive percentile normalisation, centroid/rolloff/flatness,
stereo width, loudness, sub pitch, and the 4 onset streams with an adaptive threshold.
Unit-test against the synthetic fixtures with exact tolerances. Run osc-lab analyze on the fixtures and on everything in
testdata/tracks/, LOOK at the plots, and put a few in the PR description. Benchmark process() per hop (criterion) and report CPU %.
```

## Phase 3: rhythm  (Track A)
```
Phase 3 per PLAN §2.3 Rhythm and §2.4. Branch phase-3-rhythm.
Tempo estimation with genre priors and explicit half/double hypothesis tracking, a PLL for beat_phase and bar_phase
with flywheel and confidence decay, downbeat templates (including half-time jungle), and next_beat_at prediction.
Add `osc-lab eval` printing a table of BPM error and beat F-measure per reference track against the annotations.
Target: BPM within ±1 on ≥90% of tracks; no octave errors on the DnB/jungle tracks.
```

## Phase 4: character  (Track A)
```
Phase 4 per PLAN §2.3 Character. Branch phase-4-character.
Implement jitter, flow, harshness, repetition/novelty (beat-synchronous SSM, last 32 bars), tension,
the section state machine, and the DropStart, BreakdownStart, BuildUpStart, SubReturn and SectionChange events.
Extend eval: drop-time error, plus correlation of jitter/flow/harshness against my 1–5 annotations.
Produce plots per reference track, then STOP and ask me to compare the curves with what I hear before tuning further.
```

## Phase 5: renderer core  (Track B, run in a separate worktree in parallel with 2–4)
```
Phase 5 per PLAN §3.1. Branch phase-5-render. Work in a git worktree.
Build osc-render: an HDR (Rgba16Float) accumulation target, a beam pipeline (Gaussian quads,
speed-dependent intensity), exponential phosphor decay with configurable two-component decay, mip-chain bloom, and a CRT post pass
(curvature, scanlines, mask, halation, vignette, grain, chromatic aberration), then tonemap.
WGSL in files, hot-reloaded in debug. Drive it from a features.csv (from osc-lab) using a scripted fake MusicState player,
so no live audio is needed. Add `osc-lab render <wav|csv> --at <t>` for PNGs and `--clip a..b` for mp4 via ffmpeg.
Render frames and inspect them yourself; iterate until the trace really looks like light on a CRT, not a 2D line.
Include frames in the PR.
```

## Phase 6: director and elements
```
Phase 6 per PLAN §3.2–3.3. Branch phase-6-director. Merge Tracks A and B first.
Implement the Director (moods, crossfades, dynamics budgeting, confidence gating, palettes) as a pure function with unit tests,
then each element from the §3.2 table in osc-render. Implement FlashLimiter (≤3 flashes/s default, large-area luminance cap)
with tests proving it can't be bypassed. Wire everything live in a windowed mode with the egui debug overlay.
Render clips of: a calm breakdown, a build-up into a drop, a chopped amen section, and a rolling reese section.
Give me the clip paths and tell me what to look for.
```

## Phase 7: display modes and app shell  (can start any time after Phase 0)
```
Phase 7 per PLAN §3.4. Branch phase-7-app.
Fullscreen (monitor selectable), the edge mode using the four strip windows and a shared perimeter canvas (beams travel continuously
around corners), windowed/debug mode, tray icon, global hotkeys, an egui settings window, a persisted config in %APPDATA%,
default-device-change handling, silence/idle throttling, and pause when a fullscreen app has focus. If SPIKES.md says the DComp overlay worked,
add it as an optional "single overlay" edge backend.
```

## Phase 8: tuning and release
```
Phase 8. Branch phase-8-release.
Profile (Tracy or puffin) and hit the PLAN §3.5 targets. Add latency calibration (tap-along or a click test), presets,
and a first-run photosensitivity notice. Add a release workflow that builds a zip with the exe and default config on tag push.
Then run tuning sessions with me: I'll play tracks and describe what feels wrong; you translate that into config or shader changes and explain each one.
```
