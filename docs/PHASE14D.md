# Phase 14D: integration (Director → desk → `SceneParams.rig`)

## What changed
- **The Director owns the lighting desk** (`osc_show::Desk`). Each frame, after the colours are resolved, it calls
  `desk.update(time, &state, &due, &scene_colors, controls.edge_mode)` with exactly the events its queue
  released this frame (each at its `time`, never early; late ones at once), and puts the rig in `SceneParams.rig`
  (`rig.style = show.style`). `set_config` forwards to the desk. A `reset` (seek) starts a fresh desk.
  Classic doesn't run the desk at all.
- **`Director::set_view(aspect, edge_mode)`** (additive). It sets the aspect (the rig is laid out for the screen's
  world width: `osc_show::Desk::set_aspect`, also additive, rebuilds the layout and keeps the look, clocks and
  memory) and `Controls::edge_mode` (the desk runs at `show.edge_intensity` and steers the beams out to the edges).
  The default before any call is 16:9, not edge.
- **Style gating.** In Stage, Hybrid and Scope the rig replaces the spawned accents: `Laser`, `SplitLaser`,
  `Spotlight`, `SpotBeam` and `Flare` spawns are dropped and `sweeps.intensity = 0`. The rest is untouched:
  scope, Lissajous, zigzags (spawns too), ghosts/shatter, bass body, strobe (FlashLimiter), colour presets,
  post. The accent bookkeeping (gate, rate limits) still runs, so switching style live is seamless.
  **Classic** is the pre-14 output, bit for bit (checked against the pre-14D Director over 6000 fuzzed frames
  when this landed), with an empty rig (`style = Classic, count = 0`). The test
  `classic_is_unchanged_and_the_rig_styles_only_drop_the_replaced_accents` keeps it so: the rig styles may
  differ from Classic only in the rig, the replaced spawns and the sweeps.
- **Photosensitivity (rule 6), `stage_guard.rs`.** `Director::set_stage_luminance(StageReport)` takes the
  renderer's report (`Renderer::stage_luminance()`, 1–3 frames old; `StageReport` mirrors `StageLuminance`
  because the Director can't depend on the renderer). `rig.master` is capped, never raised:
  - `limit_brightness` (default on): the stage light's mean may rise by ≤ `max_luminance_change` per frame and,
    while more than `large_area_fraction` of the screen is bright, may not exceed `max_luminance_change`
    (the rules of `stage::cap_master`);
  - always: a *large-area onset* (the bright share crossing above `large_area_fraction`) counts like a flash
    onset. At most `max_per_second` per rolling second with `limit_rate`, else the technical ceiling of 32/s.
    A refused onset holds the stage light at mean ≤ 0.9 × 0.5 × `large_area_fraction` (so it can't cover a large
    area) until the window frees. This is what stops a head sweeping through the eye from strobing.
  - The report lags and the renderer's exposure also scales the stage light by `scene.master`, so the estimate
    is per unit of `rig.master × scene.master`, using the smallest scene master since the measured frame, and
    the dim hold uses the largest per-unit estimate of the last ~1 s. Both err strict.
  - The FlashLimiter remains the only writer of `strobe.level`. Not done (FlashLimiter change): counting the
    stage light's mean as background so a strobe *on top of* a bright stage stays within the per-frame step.
    On the real tracks the stage mean is ≈0.05–0.09, so this is a small margin today.
- **App.** `set_stage_quality(show.quality, adapter_info)` at start-up and when `show.quality` / `render.stage.*`
  change (also `set_stage_look`); every frame `report_frame_time(present-to-present)` and
  `set_stage_luminance(stage_luminance())` before `Live::next` (`stage_frame` in main.rs, shared by the window and
  the edge overlay); `set_view` at start-up, on every resize (a fullscreen toggle is a resize) and in edge mode.
  All `show.*` keys are live (none is in `osc_settings::needs_restart`); they reach the desk through
  `Director::set_config`, a layout change rebuilds the rig.
- **Lab.** `osc-lab render` drives the real Director and its desk, with `--style stage|hybrid|scope|classic`,
  `--layout minimal|club|arena`, `--quality auto|low|medium|high`, `set_view` from `--width/--height/--edge`,
  and the luminance report fed back every frame. `osc-lab show` now measures the Director's own desk
  (`scene.rig`, `Director::desk_status`).

## Clips (960×540, 30 fps, Medium, software GL, real analysis, no annotation)
`osc-lab render <track> --clip a..b --width 960 --height 540 --fps 30 --quality medium --no-annotation`
- `Disconnect first drop 28-37s (stage).mp4`
- `Halcyon 60-69s (stage).mp4`
- `Breathe main beat 114-123s (stage).mp4`

**What they show (honest read of extracted frames):**
- Alive: heads pan and chase, laser fans open and roll, haze drifts; nothing is ever static, and the scope still
  reads through it. Disconnect's drop lands (strobe from the limiter, then a busier look), Breathe is busy.
- Not yet right (desk/colour tuning for 14E, not integration):
  - **monochrome**: with the default phosphor palette every fixture is the same pale yellow-green (the slots are
    all green and overdriven cores bleed to white); colour presets mapped onto fixtures should fix it;
  - **too much at once**: 4 laser fans of ~15–27 rays plus 6 heads and 2 washes are lit in most frames, so Breathe
    reads as cluttered and Halcyon (a calm, flowing track) looks nearly as busy as the dnb; quiet passages need
    fewer fixtures lit, not just dimmer ones (`[show.desk] rays_per_stream`, `idle_level`, look density);
  - **low drop contrast**: mean frame luma ≈ 80/255 before Disconnect's drop and ≈ 100 after; the haze veil from
    wide cones lifts the whole picture (`[show] fog`, `[render.stage] beam_gain`).
