# Phase 14A: the stage light (look development)

The rig (`SceneParams.rig`, see `osc-core::rig`) is drawn as **real lights shining through haze in front of the
scope**, in perspective from `rig.camera`. The scope/CRT picture is the backdrop at z = 0.

Code: `crates/osc-render/src/stage.rs` (CPU side, pure and tested), `crates/osc-render/shaders/stage.wgsl`
(scattering + luminance report), the composition in `gpu.rs`, `bloom.wgsl` and `crt.wgsl`.
Previews: `crates/osc-render/examples/phase14_stage.rs`. Images: `docs/img/phase14/`.

**Phase 14C:** Scope and Hybrid styles (the rig as phosphor vectors, and Hybrid's stage pass without lasers) are in
docs/history/PHASE14C.md.

## When it runs
`stage::stage_wanted(rig)`: style **Stage** or **Hybrid**, `rig.count > 0` and `rig.master > 0`. Otherwise the pass
is skipped entirely (no draw, the bloom/CRT bind the 1×1 black texture), so Classic and Scope render exactly as before.
The Classic elements (spawns) are untouched; whether the Director still emits them alongside a rig is 14D's call.

## Technique
One fullscreen fragment pass into an `Rgba16Float` target at the tier's resolution. Per pixel, the camera ray is
clipped to the haze slab z ∈ [-3, 0] (the screen at z = 0 is opaque) and gathers **single scattering**:

- **Cones** (moving heads, washes). Exact ray–cone intersection (the forward nappe is convex, so one interval), then
  **equiangular sampling** about the lens (Kulla & Fajardo 2012): samples are spread ∝ 1/r², so the hot region
  near the lens is sampled densely and a beam seen end-on doesn't get noisy. Each sample multiplies
  haze density × angular profile × Henyey-Greenstein phase. The profile has a soft shoulder from `softness`
  (inner = half·(1−0.75·soft), outer = half·(1+0.6·soft)) and a hotter core. Irradiance is normalised by the
  solid angle, softened (`0.03 / (0.01 + Ω)`): a tight beam is ~40× brighter per area than a wide wash.
  The steps are jittered per pixel (interleaved gradient noise, varied per frame).
- **Lens**: a foreshortened disc at the fixture, with a faint glow whenever it faces the viewer. When the camera
  stands inside the beam it becomes blinding: a hot disc, a 1/θ² glare halo, a wide veil and a faint 4-point star.
- **Lasers**: `laser_rays` on the CPU (the shared contract function), clipped to the volume. Each ray becomes a
  `RayGpu` in a storage buffer. The shader does a closed-form closest approach between the camera ray and the beam
  segment, then draws a Gaussian core and a 7× wider faint halo. The core's width is at least ~0.55 px at that
  depth and its energy is conserved (∝ 1/width), so far beams stay anti-aliased and don't vanish. The path length
  1/sin α is capped (looking down a beam brightens it ≤ 4×). Haze is sampled once, at the closest point, and a
  fine noise channel adds **sparkle** where the haze is dense. The aperture is a bright point that flares when a
  ray points within ~1.3° of the eye. Beams that end on the screen burn a dot there.
- **Haze**: a 64³ RGBA8 tiling value-noise fBm volume, generated once on the CPU (`stage::noise_volume`). Density
  = 3 lookups, **three octaves each drifting at its own speed**: patches (~1.5 m) at 1× `haze.drift`, billows
  (~0.5 m) at 1.8×, wisps (~0.2 m) at 3×, each with a small extra swirl on its own heading. The patches also
  domain-warp the other two. The sum is contrast-stretched and thresholded (`0.04 + 3.4·smoothstep³`) into bright
  **clumps and near-empty voids**. Only beams scatter, so this contrast lives inside the beams and there is no
  ambient veil. `haze_contrast` mixes from a uniform glow (0) to that structure (1). The haze is slightly denser
  low down. `haze.puff` adds a dense turbulent cloud, mostly at floor level. `haze.seed` offsets the field. It fades
  out over the 1.3 m nearest the viewer, so wide cones aimed at you don't flood the picture.
- **Spill**: where the camera ray reaches the screen (z = 0) inside a cone, the cone's irradiance lights the
  glass: a soft hotspot.
- `rig.master` scales everything.

**Composition (HDR, before tone mapping).** `crt.wgsl` samples the stage target bilinearly at the *unwarped* uv and
adds it after scanlines/mask/vignette. The light is in front of the glass, so it isn't curved or scanlined, and
it continues over the bezel. The bloom's first downsample also takes the **hot parts** of the stage light
(`× bloom × smoothstep(0.6, 2.5, peak)`: lenses, laser cores, beams near the lens), sampled through the inverse of
the CRT's barrel warp so its glow lines up with the flat beams. Dim haze light is kept out of the bloom: through
the wide halation levels it laid a grey veil over the whole scope (measured: background 48 → 13 with it removed).
The strobe stays on top, as before.

**Edge mode.** The stage light is composited separately from the scope band:
- It is tone-mapped on its own and faded in by `smoothstep(0.55, 0.9, |ndc|∞)`, so beams reach a little further in
  than the 0.86–0.94 band and fade out towards the centre.
- Alpha follows the beams' own brightness, so there is no glass, no veil and no tint where there is no beam.
- The stage glow is not fed to the bloom.
- The stage shader skips |ndc| < 0.5.

Verified on `f_edge.jpg`, over a fake desktop (dark wallpaper and a white window): 0 of 8160 sampled pixels in the
central half differ from the desktop. The level is `rig.master`, which the desk/Director sets to
`show.edge_intensity` (0.45) in edge mode (the preview does this). The faint lighter strip along the very edge is the
pre-existing scope band.

## Quality tiers
| tier | stage target | steps / cone | laser rays (budget) |
|---|---|---|---|
| Low | 1/4 × 1/4 | 4 | 128 |
| Medium | 1/2 × 1/2 | 6 | 384 |
| High | full | 10 | all (≤ 1152) |

The budget thins each laser evenly when a rig has more rays than this, and boosts the kept beams by √(n/kept).

**Auto** (`StageQuality`): the start tier comes from the adapter (`StageTier::for_adapter`): software or integrated
→ Low; entry discrete (GeForce MX/GT, Quadro P/T, RX 5xx/6400) → Medium; other discrete → High. This start tier
is also the ceiling. Then the app calls **`Renderer::report_frame_time(seconds)`** every frame. The tier drops one
step after the smoothed frame time stays > 1.15 × budget (`1/auto_target_fps`) for 1 s, and climbs back after
5 s under 0.7 × budget. There is a 3 s hold after each change. `Renderer::set_stage_quality(show.quality, &adapter_info)` sets the
mode. **14D: wire these two calls in osc-app** (`set_stage_quality` at start and on a settings change,
`report_frame_time` with the present-to-present time). Until then the renderer uses Medium. `Offscreen` uses Auto
(Low on llvmpipe). The examples pass `--tier`.

### Cost estimate (1080p output)
Per pixel the cost is ≈ cones × (intersection + lens + spill ≈ 80 flops) + cones hit × steps × (3 noise
fetches + ~60 flops) + rays × ~35 flops (most rays early-out before the haze fetch).

For a club rig (8 cones, 96 rays; on average ~2 cones and ~3 rays hit a pixel):

| tier | pixels | per-pixel work | per frame | MX450 estimate* |
|---|---|---|---|---|
| Low | 130 k | 8·80 + 2·4·(3 tex + 60) + 96·35 ≈ 4.5 kflop, 24 tex | 0.6 Gflop, 3 M tex | ~0.4 ms |
| Medium | 518 k | ≈ 4.7 kflop, 36 tex | 2.4 Gflop, 19 M tex | ~1.5–2.5 ms |
| High | 2.07 M | ≈ 5 kflop, 60 tex | 10 Gflop, 124 M tex | ~7–10 ms |

\*MX450: ~1.6 TFLOP/s fp32 peak (assume ~35 % achieved with branching), ~45 GTexel/s. Composition adds 1 fetch in
the CRT pass and 1 in the first bloom downsample at full res; the luminance reduction (32×18 × 16 fetches) and
its 4.6 KB copy are negligible. Worst case (24 lasers × 48 rays at Medium = 384 rays after thinning) ≈ 7 Gflop:
still inside the 16.7 ms budget next to the existing pipeline, and `auto` drops to Low if not.

These are estimates. Software GL here can't measure the MX450. The real check is a frame-time readout on the
laptop (`report_frame_time` makes `auto` correct either way).

## Photosensitivity (rule 6)
A beam aimed into the camera can light a large area. **What I chose:** the renderer *measures* and *exposes*;
policy stays with the FlashLimiter/Director (14D).
- Each stage frame is reduced on the GPU to a 32×18 grid: per cell, the mean **tone-mapped** luminance of the stage
  light alone (same exposure and hue-preserving curve as crt.wgsl), and the share of samples brighter than 0.5.
  The grid is copied into one of 3 read-back buffers and mapped asynchronously. The renderer never blocks; the
  result is 1–3 frames old.
- `Renderer::stage_luminance() -> StageLuminance { mean, bright_area, master, age }`. Its units are the
  FlashLimiter's luminance contribution (level × area × luma ≈ mean tone-mapped luminance).
- `stage::cap_master(&report, requested_master, &flash_cfg)` is the pure cap that the Director should apply to
  `rig.master`, with the same rules as a flash:
  - the mean may rise by at most `max_luminance_change` per frame;
  - when `bright_area > large_area_fraction`, the mean may not exceed `max_luminance_change`.

  It is conservative: the tone map is concave, so luminance grows at most linearly with master. With the user's
  confirmed `limit_brightness = false` there is no cap. "Strobe off" doesn't concern this steady light. The stage
  pass never writes `strobe.level`.
- **For 14D:** feed `renderer.stage_luminance()` back into the Director each frame and run `rig.master` through
  `cap_master`. Ideally the FlashLimiter also counts `report.mean` as background, so a strobe on top of a blinding
  beam stays within `max_luminance_change` in total. That last part is a FlashLimiter change, so it is outside 14A.

Measured on the previews (Medium, before any cap): truss 0.073 mean / 4.4 % bright; laser fans 0.072 / 5.6 %;
tunnel 0.027 / 1.3 %; wash 0.068 / 1.7 %; motion with a head sweeping through the eye ≤ 0.080 / 4.5 %; edge 0.028.

## Knobs (`[render.stage]` in config/default.toml)
| key | default | effect |
|---|---|---|
| `beam_gain` | 1.0 | moving heads / washes in the haze |
| `laser_gain` | 1.0 | lasers in the haze, apertures, screen dots |
| `lens_gain` | 1.0 | lens discs |
| `glare` | 1.0 | glare and star when a fixture aims at the viewer |
| `spill` | 1.0 | hotspots on the glass |
| `sparkle` | 1.0 | laser twinkle in dense haze |
| `haze_contrast` | 0.9 | 0 uniform glow … 1 strong clumps and voids inside the beams |
| `forward_scatter` | 0.45 | HG g: how much brighter beams aimed at you look |
| `laser_width_mm` | 3.0 | laser core diameter |
| `bloom` | 0.6 | share of the *hot* stage light (lenses, laser cores) that feeds bloom/halation |
| `auto_target_fps` | 60 | the frame rate `auto` holds |

Per-frame inputs come from the rig: `haze.density`, `haze.puff`, `haze.drift`, `haze.seed`, `master`, and per
fixture `intensity`, `color`, `beam_angle`, `softness`. Shader calibration constants (`BEAM_K`, `LASER_K`,
`LENS_K`, `SPILL_K`) sit at the top of stage.wgsl, which hot-reloads in debug builds.

## Notes for the desk (14B/14D)
- With the default camera, which frames exactly the screen, the top of the frame is y ≈ 0.267·(z + 4.5): 1.07 at
  z = −0.5 and 0.8 at z = −1.5. **A truss at y = 1.4 is out of frame**: you see beams but no lenses. The preview
  rig puts a back truss at (y 0.9, z −0.5) and a forward pipe at (y 0.72, z −1.5), which gives parallax.
- Depth reads when aims vary in z. Some beams should go down onto the glass (spill), some out over the floor
  towards the viewer (they widen and foreshorten), and the forward pipe can cross back through the others. Wide
  beams aimed at the viewer scatter forward strongly, so run them at a lower dimmer (the preview uses
  1 − 0.6·towards·width).
- **Camera: unchanged on purpose.** The CRT picture always fills the output, so an elevated or tilted camera would
  make the z = 0 plane (where spill and laser dots land) disagree with the scope backdrop. Depth comes from the
  rig instead. A camera move needs the scope re-projected first (a later phase).
- Beams aimed hard towards the audience (−z) leave the frame quickly. Fans "over the audience" need ~0.3–0.5 of
  upward tilt to cross the picture.
- Avoid moving the camera off the default unless the scope backdrop is also re-projected: the CRT picture always
  fills the output, so spill and screen dots only line up with the default framing.

## Previews
`WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless cargo run --release -p osc-render --example phase14_stage -- <dir> [truss fans tunnel wash motion edge clip] [--tier low|medium|high] [--size WxH]`

| file | what |
|---|---|
| `a_truss.jpg` | 5 heads on a back truss + 2 on a forward pipe, aimed at varied depths and crossing, medium haze |
| `b_fans.jpg` | green floor laser fans sweeping over the audience |
| `c_tunnel.jpg` | laser tunnel aimed just off the camera |
| `d_wash.jpg` | two wide washes (magenta, amber), two hard white beams, a fog puff |
| `e_motion_0..7.jpg`, `e_motion_sheet.jpg` | 8 frames, 0.25 s apart: panning, one head sweeping through the eye, haze drift |
| `f_edge.jpg` | the truss in edge mode at master 0.45, over a fake desktop (wallpaper + white window) |
| `tiers.jpg` | fans at Medium, Low, High; the truss at High |
| `motion.mp4` | 3 s at 24 fps of the motion rig |

**What to look for:**
- Beams should have depth: they get wider and brighter as they come towards you, and are hottest near the lens.
- The haze should visibly roll through the beams, both between frames and in the clip.
- Lasers should be crisp and saturated with white-hot overdriven cores, and should twinkle.
- The scope should still read through it all.

**What to tweak:**
- Too foggy or washed out: lower `bloom` or `beam_gain`.
- Haze too smooth: raise `haze_contrast`.
- Lasers too soft: use High, or lower `laser_width_mm`.
