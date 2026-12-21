# Phase 8c: spotlights, split lasers and sweeps (renderer)

Branch `phase-8c`. Only `crates/osc-render` changed. Everything is drawn into the HDR phosphor accumulators by the
beam pipeline, so all three effects get phosphor persistence, bloom, haze, CRT and the edge-overlay band.

## How each effect is drawn (`crates/osc-render/src/elements.rs`)

- **Spotlight** (`SpawnKind::Spotlight`): the beam shader has a new **pool mode**. A segment with a negative width
  (`Segment::pool(centre, radius, squash, peak_colour)`) is drawn as a radial profile: a flat-topped core with a soft
  penumbra, a slightly brighter lens rim, a hot centre and a faint wide halo (`pool()` in `shaders/beam.wgsl`, constants
  `POOL_*`). Each spotlight is a pool, a smaller whiter hot core that dies faster, and three faint wide "haze shaft" rays
  from a fixture above the screen (scaled by `post.haze`). The position comes from the seed
  (`Elements::spotlight_centre`: x 10–90 %, y 15–85 %). The colour comes from the seed too (accent 45 %, flash tint 30 %,
  beam 25 %, normalised to a peak of 1). Radius = `size · height · (0.75 + 0.5·strength)`. The envelope is an 8 ms attack,
  then `exp(−age/decay)`. Peak = `beam.k · intensity · strength^0.7 · SPOT_GAIN`.
- **SplitLaser**: one thin beam from a seeded edge (bottom 55 %, top 15 %, sides 15 % each), aimed at a seeded point in
  the middle of the screen. Over the first `SPLIT_AT` (35 %) of its life it forks 1 → 2 → 4 → 8. Branches start at the
  mean position of their group and snap open after holding for `SPLIT_HOLD` of each step, so the phosphor keeps clean
  stages instead of a smear. There are `2 + round(6·strength)` branches, and the fan is
  `max(lasers.fan, 0.15) · (0.6 + 0.6·strength)`. Branches share the light (`/n^0.6`), so the unsplit trunk starts hot.
  Each branch has a haze sheath (`SHEATH_*`, scaled by `lasers.haze`), and there is a hot spot at the projector.
  Life = `clamp(5·lasers.decay, 0.4, 1.6)` s; it holds, then fades from 30 % of its life.
- **Sweeps**: up to 8 fixtures on the bottom edge, added in this order: two corners, two crossing centre beams, then
  pairs moving inwards (`SWEEP_SLOTS`). Mirrored pairs swing mirrored (scissor). The swing is a sine of a **continuous
  phase** advanced by the wrap-corrected `bar_phase` step × `speed` (it never goes backwards and never jumps at bar
  wraps). Level and count are smoothed (`SWEEP_SMOOTH` = 0.35 s), and the fractional last beam fades. Beams dim with
  distance and widen into a soft cone, with up to 8 sub-frame copies per frame (motion blur) so fast swings leave a
  continuous fan in the phosphor.

## Look (960×540, software GL, Prodigy palette; `cargo run --release -p osc-render --example phase8c_preview -- <dir>`)

Spotlights, 8 seeds with strength from 0.35 to 1:
![spotlights](img/phase8c/spotlights.png)

Split laser (strength 1 from the bottom, 0.35 from the right) at ages 17, 83, 167 and 250 ms:
![split](img/phase8c/split-laser-ages.png)

Sweeps (4.5 beams, 0.5 cycles/bar, 2 s bars) at bar phases 0.5, 0.75, 0 and 0.25:
![sweeps](img/phase8c/sweeps-bar-phases.png)

Everything together over the scope trace, and the edge overlay (composited on black):
![all](img/phase8c/all-together.png)
![edge](img/phase8c/edge-overlay.png)

## Integration notes

- Useful ranges: `spotlights.size` 0.05–0.12, `decay` 0.15–0.4 s, `intensity` ≤ 0.8. Several large pools at once light up
  the CRT haze and halation, so don't fire more than about 4–6 per beat. `sweeps.speed` 0.25–1 cycles/bar,
  `spread` 0.5–1.2 rad, `count` 2–6.
- Cost: a spotlight is 5 segments, a split laser at most 17, sweeps at most about 8 × 8 × 12 segments when swinging fast
  (12 per beam when slow). Pools and shafts are large quads: on the software GL backend, a busy scene takes about 130 ms
  per frame instead of about 100 ms.
- Tunables are still `const`s in elements.rs and beam.wgsl (`SPOT_GAIN`, `SPOT_SHAFT_GAIN`, `SPLIT_*`, `SWEEP_*`,
  `SHEATH_*`, `POOL_*`). Moving them to config is a follow-up.
