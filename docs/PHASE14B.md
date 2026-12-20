# Phase 14B: the lighting desk (`osc-show`)

The desk turns `MusicState` + due events + `SceneColors` into a `RigState` every frame. It is pure and
deterministic (rule 2), with no clocks and no randomness beyond hashes of its inputs.

## Structure
- `layout.rs`: **Minimal** (2 heads, 2 floor lasers), **Club** (6 heads on the main truss, 2 floor lasers
  forward at z −1.2, 2 truss lasers forward at z −1.1, 2 truss washes, 2 floor uplights on the screen),
  **Arena** (8 + 6 heads on two trusses at z −0.4 and −1.4, 4 floor lasers, 2 truss lasers, 2 washes,
  2 uplights = 24). Every lens is inside the default camera's frame. Heads alternate between the floor in
  front and shallower angles toward the viewer. Fixtures are reserved for `Shape` and `Motif` accents.
- `physics.rs`: `Axis` (pan/tilt spring, ζ = 0.78, so ≈2 % overshoot; max speed and acceleration;
  sub-stepped at 240 Hz), `Galvo` (critically damped pattern smoothing) and `dimmer` (fast attack,
  configurable release). A final rate limit keeps micro-motion within the max speed.
- `look.rs`: `Look` (head move × head dimmer pattern × floor/truss laser shapes × laser move × wash move ×
  group rotation × colour swap × whip target × density), section templates, and the anti-repetition `Memory`.
- `tint.rs`: `SoundTints` / `event_color`, the Phase 13 sound-rule colour for the fixtures an event pushes.
- `lib.rs`: `Desk::new / set_config / update`, plus `status()` for diagnostics.

## Behaviours
- **Modulators:**
  - head dimmers ← mids + snare onset; floor lasers ← sub/bass + kick; truss lasers ← hats; washes ← pads × flow;
  - tempo (the felt tempo in half-time) → move and chase speed; build-ups → tension speeds up chases (8ths → 16ths) and tilts the heads up;
  - harshness → laser spread, aim shake and colour saturation;
  - jitter → twitches at 16th-note rate;
  - flow → longer arcs, wider and softer beams;
  - bass → tunnel radius; active onset streams → fan count;
  - `Wave` laser ← the last 0.5 s of the sub + bass *envelope* (`MusicState` has no raw samples), plus a ripple at the sub pitch;
  - idle wander and `idle_level`, so nothing is ever static.
- **Event pushes:**
  - kick → floor lasers and the tunnel kick; snare → all heads hit and the chase steps; hat → laser twinkle and ±2 rays;
  - `PatternHit` → a hash of (stream, 16th slot) picks the fixture, which hits with the same nudge every time;
  - sweeps → heads or lasers wind up and whip toward the sound's direction until `SweepEnd`, tinted with the Sweeps colour;
  - `SubReturn` → converge on a point in the audience space for 1 beat, then fan out over 3;
  - `DropStart` → haze puff, then the drop look plus a fan-out on the next downbeat;
  - Shape → contour gestures on the reserved heads; Motif → the reserved truss laser rolls to the motif's own angle; crash → washes.
- **Choreography:**
  - a section change brings a fresh look from that section's template, after it has waited `section_hold_bars`; a drop look holds for `drop_hold_bars`;
  - otherwise the look evolves every 8/12/16 bars (shorter on more novel tracks) by mutating 1–4 fields and rotating the groups;
  - the next look is scored by its distance from the recent looks in memory and is never the current look.
- **Edge mode:** `master = edge_intensity`; beams are steered out toward the screen edges (`edge_bias`), and fixtures near the centre are dimmed.

## Metrics (`osc-lab show --audio testdata/tracks`, Club rig, 60 fps, real Analyzer → Director → Desk)

| track | σdim | σaim | min σaim | r heads~mids | r floor~bass | r wash~pad | r motion~loud | r spread~harsh | rep | static | looks |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| C&S-Disconnect | 0.283 | 0.204 | 0.062 | 0.49 | 0.71 | 0.51 | 0.18 | 0.56 | 0.26 | 0 | 13 |
| C&S-Liqour&Cigarettes | 0.259 | 0.213 | 0.079 | 0.30 | 0.81 | 0.36 | −0.06 | 0.27 | 0.29 | 0 | 17 |
| Orbital-Halcyon | 0.265 | 0.200 | 0.061 | 0.71 | 0.83 | 0.76 | 0.54 | 0.34 | 0.23 | 0 | 12 |
| Prodigy-Breathe | 0.272 | 0.199 | 0.065 | 0.46 | 0.73 | 0.63 | 0.11 | 0.17 | 0.40 | 0 | 18 |
| Prodigy-Omen | 0.268 | 0.190 | 0.056 | 0.74 | 0.79 | 0.80 | 0.63 | 0.10 | 0.29 | 0 | 12 |
| Prodigy-OutofSpace | 0.273 | 0.222 | 0.080 | 0.41 | 0.83 | 0.67 | −0.11 | 0.05 | 0.24 | 0 | 27 |
| Prodigy-Thunder | 0.272 | 0.215 | 0.075 | 0.20 | 0.90 | 0.26 | 0.06 | 0.54 | 0.31 | 0 | 15 |

- `rep` is the mean cosine similarity of consecutive 16-bar windows (mean-centred look + fixture descriptor); lower is more varied.
- `static` is the share of frames in which no light changed, over the whole track and outside breakdowns. It is 0 on every track.
- Every look used is distinct (the `distinct` column equals `looks`).
- Floor ↔ bass is strong (0.71–0.90).
- Heads ↔ mids is weaker on Thunder and Liqour (0.20–0.30). The heads' dimmers are deliberately shaped by chases, density and snare hits, not only by the mids.
- Motion is driven by tempo and look rather than loudness, so r(motion, loud) is low by design.
- Out of Space has the most looks (27) because its section detector flips between drop and breakdown every 1–3 bars; the hold tunables damp this (it was 33).
- Outputs: `target/lab/show/summary.md`, plus per track `drop.png` (top and front schematic, 6 frames 0.5 s apart from 1 s after the drop) and `looks.csv`.

## Tunables (`[show.desk]`)
- Physics: `head_freq_hz`, `head_damping`, `head_max_speed`, `head_max_accel`, `galvo_hz`.
- Dimmers: `dimmer_attack_ms`, `dimmer_release_ms`, `wash_release_ms`, `idle_motion`, `idle_level`.
- Pushes: `kick_push`, `tunnel_kick`, `snare_push`, `hat_twinkle`, `push_decay_ms`.
- Modulators: `shake_rad`, `twitch_rad`, `rays_per_stream`, `min_rays`.
- Impacts and drops: `converge_beats`, `fanout_beats`, `puff_decay_s`.
- Choreography: `look_min_bars`, `look_max_bars`, `memory`, `section_hold_bars`, `drop_hold_bars`.
- Colour and edge: `edge_bias`, `wash_background_mix`, `tint_hold_ms`.
- Clock: `free_bpm`.
- `[show] movement / energy / fog / edge_intensity` are applied, gliding over 0.5 s.

## Director integration (14D)
- Own one `Desk::new(&config, aspect)`.
- Each frame, call `desk.update(time, &state, &due_events, &scene.scene_colors, controls.edge_mode)` with the
  events the Director's queue releases that frame (at their `time`, never early). Put the result in `SceneParams::rig`.
- Forward config edits with `desk.set_config`.
- Sound-rule tints are resolved inside the desk from `config.color`, using the same first-match rules as the
  Director. `osc_show::event_color` / `SoundTints` are public if the Director wants to share them.
- Strobes are not touched (rule 6). The drop dimmer hit is a fixture push, not a flash.
