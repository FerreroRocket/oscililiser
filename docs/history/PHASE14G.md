# Phase 14G: locked-in moves, floor lights, rig placement, blinders

## User feedback (after 14F, v3 clips)

> It's still not feeling as locked in as the old version, i think the spotlight movements especially should
> feel more deliberate, also it could do with some lights at the bottom as well. I think if instead of the
> minimal club and arena it would be good if you could just pick where you wanted lasers and spotlights.
> Because at the moment it's missing spotlights on the bottom. I also think that having the twinkly flashing
> streight on spotlights like before would work well, but still with the volumetric fog and the depth.

"The old version" means Classic (pre-14). Its accents were born on the event itself (a snare fired a spot
at that instant), so every light change sat on a hit. The 14F desk glides heads between presets on its own
schedule, so changes often land between hits and read as drifting.

## Contract (done, on `phase-14-light-show`)

- `FixtureKind::Blinder` (osc-core `rig.rs`): a flash lamp facing the viewer. `direction` points roughly at
  the camera; `intensity` is its flash level.
- `[show.rig]` → `ShowConfig.rig: RigPlacement { top, front, floor, sides: RigSlot { spotlights, lasers,
  blinders, washes } }` (u8 counts). `sides` is per side, mirrored, so it counts twice. Validation: at most
  `RigPlacement::MAX_PER_KIND` (12) of a kind per slot and `MAX_FIXTURES` (24) in total.
  `RigPlacement::preset(RigLayout)` holds the quick-fill presets.
- `ShowConfig.layout` is legacy: the desk ignores it and the panel writes it when a preset is applied.
- The default rig (Club) is:

  | Position | Fixtures |
  |---|---|
  | top | 6 spotlights, 2 lasers, 2 washes |
  | front | 4 blinders |
  | floor | 4 spotlights, 2 lasers, 2 washes (uplights) |

- Stopgaps to keep the build green: the renderer draws a Blinder as a cone, osc-lab as a head line, and the
  desk never emits one yet.

## Rules for every stage

- Safety (CLAUDE.md rule 6) is not optional:
  - A blinder flash is a flash. Every blinder onset must be permitted by the Director's FlashLimiter rules:
    the same `max_per_second` budget shared with strobe, `strobe_enabled = false` means no blinder flashes,
    and the luminance caps apply.
  - The renderer's stage luminance report must include blinder glare so `cap_master` still works.
  - Twinkle is a small, sparkly modulation of a lit lamp. It is never a full-area on/off flicker.
  - No test may be weakened.
- Classic output stays bit-identical (existing test).
- Builds: `cargo … --release` only, 2 jobs. Before you finish, run `cargo fmt`, `cargo clippy --release
  --workspace --all-targets -- -D warnings` (newer clippy: no needless_range_loop, use `then_some`) and the
  release workspace tests.
- Commit on your branch in your worktree. Don't push. Don't touch files outside your stage's list unless
  that's unavoidable, and say so if you did.

## 14G-1 Desk: placement, floor lights, deliberate locked moves, blinders (osc-show, osc-director, osc-lab)

1. **Layout from `RigPlacement`.**
   - Replace `layout::build(RigLayout, aspect)` with `build(&RigPlacement, aspect)`.
   - Positions, in world metres (see the `rig.rs` conventions):
     - top: truss y≈0.92, z≈-0.5;
     - front: y≈0.8, z≈-1.3;
     - floor: y≈-0.9, z≈-1.0..-1.2, aimed up;
     - sides: x≈±(w+0.15), a vertical column from y -0.7..0.7, z≈-0.8, aimed inward.
   - Kinds are interleaved symmetrically across each position's width, so a mix like 4 spotlights + 2
     lasers gives S L S S L S, mirrored.
   - Every fixture must stay inside the default camera frame.
   - Groups:
     - floor spotlights are a new `FloorHeads` group that shoots up through the haze (bass/kick driven,
       counter-moving against the truss heads);
     - side heads become a `SideHeads` group;
     - existing groups keep their behaviour.
   - Reserve slots (Shape/Motif) must not depend on fixed indices.
   - `Desk::set_config` rebuilds the rig when the placement changes (live reload).
2. **Deliberate, locked-in spotlight movement.** This is the main complaint.
   - Every head move **starts on a beat-grid point**: a downbeat, beat or 8th, chosen by the move type.
     - Big re-aims land on bar or beat.
     - Hit accents land at the hit time.
   - A move lasts a whole number of grid steps and uses a firm ease-in-out (no spring overshoot, no
     velocity carry-over from an interrupted move).
   - After a move, the head **holds dead still** until the next scheduled move. No retargeting during a
     move, except an impact, which snaps.
   - Heads move as coordinated groups (mirror, unison, alternate halves, chase with a fixed grid offset).
     No head moves alone unless it is a featured solo.
   - Fewer, bigger, purposeful moves: about 1 re-aim per beat at most in drops, and 1 per bar or less in
     grooves.
   - The dimmer change for a hit lands on the hit frame, exactly like Classic did. Use the Director's
     due-event timing (Phase 10A scheduling) so the light is on the frame of the sound.
   - Free-running clock (no beat lock): moves follow the hits (onsets), never a guessed grid.
   - Add osc-lab metrics:
     - `on_grid`: share of move starts within 15 ms of a grid point or hit;
     - `hold_still`: share of lit-head time with angular speed < 0.05 rad/s;
     - `hit_sync`: share of dimmer rises within one frame of an event.
   - Targets: on_grid ≥ 0.9 when locked, hold_still ≥ 0.6, hit_sync ≥ 0.9.
   - Keep the 14F gains: dark stage, low duty, no wobble (median 0), coordination ≥ 0.79, repetition ≤ 0.3.
3. **Blinders.** These are the old Classic spotlights (lamp-like twinkly flashes, docs/history/PHASE9*.md), now as
   fixtures.
   - They fire on what Classic spotlights fired on: accented snares/hats, ghost snares in busy passages,
     motifs, and impacts (all blinders as one hit).
   - Patterns: a single lamp, a pair mirrored, a chase across the row on a fill, or all of them on an
     impact or drop.
   - Each flash: instant on at the hit frame, a short decay (~80–150 ms), and a small twinkle (a fast,
     random ±15% shimmer) while lit. Strobe safety: see the rules above.
   - The Director gives the desk a permit per flash onset from the FlashLimiter rules. Add a small API (for
     example, the desk returns blinder onset requests and the Director grants or denies them through a
     limiter method that shares the strobe budget; a denied request means the lamp stays dark). Test it:
     with `strobe_enabled = false`, no blinder ever exceeds a gentle non-flashing glow, and onsets per
     second never exceed `max_per_second` combined with strobe.
   - Blinder colours: warm white by default (tungsten-ish, about [1.0, 0.8, 0.55]); a custom preset's
     Spotlight element colour overrides it.
   - Aim: `direction` points at the camera position with a small per-lamp spread.
4. Tests:
   - layout from placement (counts, symmetry, in frame, the total cap);
   - the grid-move metrics on synthetic music;
   - the blinder limiter tests above;
   - the existing desk tests still pass (update expectations only where a behaviour was deliberately
     changed, and explain each one).
5. Write the results (metrics before and after, on the reference tracks with `osc-lab show`) into this
   file under "14G-1 results".

## 14G-2 Renderer: blinders with fog and depth, floor beams (osc-render)

1. **Blinder look.** A blinder is a hot lens facing the viewer, as the old twinkly spotlight was, but in 3D:
   - a bright disc at the projected lens position, sized by depth (perspective) with a soft falloff;
   - a 4- or 6-point starburst / diffraction glint whose length scales with intensity and rotates slowly per
     lamp (seeded by id);
   - a short, wide cone of volumetric light through the haze towards the camera, so the fog around it
     glows. This uses the existing scattering pass with the cone aimed at the camera, and in-scattering
     must read as a halo in the fog, not a flat sprite;
   - a gentle spill onto nearby haze.
   Intensity 0 must draw nothing.
2. **Twinkle detail.** The twinkle level comes from the desk, but the glint may add a tiny per-frame
   sparkle in the shader (deterministic from time and id). It stays within ±10% luminance and is never
   large-area.
3. **Glare and luminance.** Include blinder glare in `stage_luminance()`, so the Director's stage guard
   (`cap_master`) still bounds the screen's mean luminance change.
4. **Floor heads.** Check that beams from y≈-0.9 aimed up read well: the lens is visible at the bottom and
   the beam rises through the haze, fading with height. Fix anything that looks wrong for upward beams (for
   example, haze density vs height).
5. **Edge mode.** Blinders draw toned down (by `edge_intensity`) and must not veil the desktop. Pixels away
   from any light are unchanged.
6. **Performance.** Medium tier with a 24-fixture rig, 8 of them blinders, must stay within the 14A budget.
   Report your timing method and numbers.
7. Tests: blinder off means no pixels; glare in the luminance report; edge mode leaves the desktop
   untouched.
8. Render stills with `osc-lab` (software GL: `WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1
   EGL_PLATFORM=surfaceless`) of:
   - a lit blinder row;
   - floor heads aimed up;
   - the same scene in edge mode.

   Put them in `docs/img/phase14/14g/`. Write results under "14G-2 results".

Until 14G-1 lands, test with a hand-built `RigState`. Don't depend on desk changes.

## 14G-2 results

Code: `crates/osc-render/src/stage.rs` (packing), `shaders/stage.wgsl` (`blinder_light`, haze, luminance
report), `shaders/bloom.wgsl` (bloom mask), tests in `src/lib.rs` and `stage.rs`, preview scenes in
`examples/phase14_stage.rs` + `examples/common/phase14_rigs.rs`. No files outside osc-render; no config keys.

**Blinder look** (`FixtureKind::Blinder` → a `ConeGpu` of kind 3; the stopgap cone is gone):
- *Lamp*: a disc of radius `BLINDER_LENS_M` (6.5 cm) / distance (perspective), soft rim, white-hot core
  (the colour burns halfway to white), and a tight eye halo that ends ~14 lens radii out (a 1/θ² tail summed
  over a row of lamps veiled the screen).
- *Glint*: 2 or 3 lines through the lamp (4 or 6 points, by the per-lamp hash), tapered spikes of slightly
  different lengths, rotating slowly in either direction (seeded by id). Length = lens radius × (1.5 + 4.5 ×
  level). Shader sparkle: ±10 % on the glint only, a hash of (frame time at 30 Hz, lamp), deterministic.
- *Fog*: the camera ray inside a 0.65 m sphere around the lamp is sampled equiangularly about the lamp
  (steps − 2 samples): the lamp's own short wide cone towards the camera (full within 0.22 rad of the aim,
  dark beyond 0.55; the desk's `beam_angle` is ignored) × HG phase, plus a gentle isotropic spill (6 %),
  both × the real haze (billows + patches; wisps skipped for cost) and a soft reach falloff. So the lamp sits
  in a cloud that rolls with the haze, not a sprite.
- Gains: `lens_gain` (disc), `glare` (halo + glint), `beam_gain` (fog), `rig.master`. Calibration constants
  `BLINDER_*` at the top of stage.wgsl.
- Intensity 0: not packed at all; the test checks the frame is identical to no rig (max diff ≤ 1) and the
  luminance report is 0.

**Bloom.** A row of hot lamps blooming in full laid a beige veil over the whole scope (via halation). The
stage target's alpha is now the share of each pixel that may bloom: 1 for everything that existed (heads,
lasers: unchanged), 0.3 for blinder lamps/glints, 0 for their fog glow. `bloom.wgsl` multiplies by it.

**Luminance (rule 6).** The glare, glint and fog are drawn in the stage target, so the 32×18 report sees
them. In addition the report now counts what the stage light adds through the bloom, as an upper bound: the
bloomed share × the chain's total gain (`stage_bloom × (bloom × Σ wⁱ + halation + haze)`) in linear
luminance (≥ its tone-mapped increment). This only makes `cap_master` stricter: the 14A truss reads 0.105
instead of 0.073. Measured (Medium, 960×540): blinder row 0.093 mean / 4.9 % bright; floor 0.075 / 0.7 %;
edge blinders 0.024 / 1.2 %; the overloaded 24-fixture perf rig 0.347 / 10.5 % (which `cap_master` would
cap: bright area < 25 %, so by the per-frame rise rule).

**Floor heads.** Lenses at y −0.9 aimed up read: the beam root is hottest at the lens and the beams thin as
they rise. Added a ground-fog layer to the haze (+45 % below y ≈ −0.3, fading out by −0.3), so floor beams
start in thick haze; the truss look is unchanged apart from slightly brighter beam ends at floor level.
Note for 14G-1: at z −1.1 the frame bottom is y −0.907, so a lens at −0.9 is half cut off by the frame;
y ≈ −0.85 would show the whole lens.

**Edge mode.** `rig.master` = `edge_intensity` tones everything down; on top, the glint/halo are halved and
the fog glow × 0.35, so lamps read as points of light in the band without a fog veil. The test
`edge_mode_blinders_leave_the_desktop_untouched` checks every pixel of the centre half stays [0, 0, 0, 0]
with a lit row of 6 lamps, and that the band is lit.

**Tests** (GPU ones skip without an adapter, run here on llvmpipe): `blinder_off_draws_nothing_and_lit_glare_is_reported`,
`edge_mode_blinders_leave_the_desktop_untouched`, `stage::blinders_pack_as_lamps_and_dark_ones_are_skipped`.

**Stills** (`docs/img/phase14/14g/`, Medium, 960×540, llvmpipe):
| file | what |
|---|---|
| `a_blinder_row.jpg` | 8 blinders on the front truss at mixed levels (1, 0.85, 0.55, 0.3) over 4 dim blue heads |
| `b_floor_heads.jpg` | 4 cyan floor heads shooting up through the haze, 4 magenta truss heads |
| `c_edge_blinders.jpg` | the blinder row in edge mode over the fake desktop |
| `d_edge_floor.jpg` | the floor scene in edge mode |
| `e_rig24_perf.jpg` | the 24-fixture perf rig, everything at full (not a look, a load test) |

Regenerate: `WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless cargo run --release -p osc-render
--example phase14_stage -- <dir> blinders floor edge_blinders edge_floor rig24`.

**Performance.** Rig `rig24`: 6 top heads, 2 washes, 2 top + 2 floor laser fans (24 rays each), 8 blinders,
4 floor heads = 24 fixtures. Method: `phase14_stage --size 1920x1080 --perf N` (Medium tier; N frames of
the scene after the capture), process CPU time per frame with llvmpipe single-threaded (`LP_NUM_THREADS=1`),
minus a run with N = 0. The machine is shared (load ≈ 3–4 on 2 cores), so the numbers scatter by ±30 %:

| scene | CPU ms / frame (llvmpipe, 3 runs) |
|---|---|
| no rig (rest of the pipeline) | 372 – 620 |
| 14A truss (7 heads) | 486 – 687 |
| rig24 with the blinders dark | 773 – 1094 |
| rig24 | 860 – 1379 |

Before the optimisation (full steps, 3 haze fetches, 0.9 m reach) the blinders roughly doubled the rig's
stage cost on llvmpipe (whose 3D texture fetches are very expensive); nearly all of it was the fog loop, so it now
uses 2 fetches, steps − 2 samples, a 0.65 m reach and skips samples with negligible weight.

GPU estimate with the 14A model (Medium = 518 k px at 1080p): 12 cones ≈ 2.0 kflop + 54 tex/px, 96 rays ≈
3.4 kflop/px, 8 blinders ≈ 0.7 kflop (lamp + glint, mostly early-outs) + ~2 sphere hits × 4 samples × (2 tex
+ 70 flop) ≈ 0.6 kflop + 16 tex/px. Total ≈ 6.7 kflop + 70 tex/px ≈ 3.5 Gflop, 36 M tex per frame →
**≈ 6 ms on an MX450** (35 % of 1.6 TFLOP/s), of which the blinders ≈ 1.2 ms. Inside the 16.7 ms budget with
the rest of the pipeline, and `auto` drops to Low if a real machine disagrees. This is an estimate: the real
check is `report_frame_time` on the laptop.

**Look for / tweak:** lamps should read as hot discs with a twinkling star sitting inside a rolling cloud,
not stickers; the scope should stay dark below the row. Too much fog glow: `beam_gain` (or `BLINDER_FOG_K`);
glint too long/strong: `glare` (or `BLINDER_STAR_LEN`/`_K`); lamp too hot: `lens_gain`.

## 14G-3 Panel: rig placement editor (osc-panel)

Replace the Show tab's Minimal / Club / Arena selector with a **rig placement editor**:

- A small stage diagram, CRT-green on black in the existing Win98 frame, drawn with the egui painter:
  - the screen as a rectangle;
  - the top truss above it and the front truss above that (drawn nearer and bigger);
  - the floor along the bottom;
  - a side tower on each side.
- Each fixture is drawn as a little icon at its position:
  - spotlight: a circle with a short beam;
  - laser: a small diamond with a thin line;
  - blinder: a circle with a starburst;
  - wash: a wide soft wedge.
- Next to the diagram, a grid with rows top / front / floor / sides and columns Spotlights / Lasers /
  Blinders / Washes. Each cell is a −/+ stepper, 0..12.
  - Show the running total "N / 24", and turn it red and block the + buttons at 24.
  - Sides are labelled "per side ×2".
- Preset buttons "Minimal", "Club", "Arena" fill the grid from `RigPlacement::preset` and set `layout`.
  When the grid matches no preset, show "Custom".
- Changes are written to the settings store like every other setting (layered `settings.toml`, live
  reload), and the visualiser picks them up live.
- Also add a sentence to the Simple tab's style area if it helps, and keep the Advanced tab working with the
  16 new `show.rig.*` keys. They need sensible groups and labels.
- Tests: the preset round trip; the total cap blocks +; Custom detection; the settings write produces valid
  TOML that passes `Config::validate`. Clear `textures_delta` in egui tests (the debug assert).
- Screenshot the tab (existing panel screenshot tooling, if any; otherwise describe it) into
  `docs/img/phase14/14g/`. Write results under "14G-3 results".

## 14G-3 results

The Show tab's Minimal / Club / Arena radio and top-down schematic are replaced by the rig placement editor
(`crates/osc-panel/src/rig.rs`, wired in from `show.rs`). The RIG box is now the wider left column (62 %);
QUALITY sits under it and LOOK is on the right.

- **Stage diagram** (front view, egui painter, CRT green on black): the screen with a faint trace, the top
  truss just above it, the front truss above that (wider, deeper lattice, icons 1.35× bigger), the floor
  with hatching, and a lattice side tower each side. Each fixture is an icon: a spotlight is a ringed lamp
  with a short beam; a laser is a diamond with a thin line; a blinder is a warm lamp with an 8-point
  starburst; a wash is a wide soft cyan wedge. Icons aim the way the fixture does (down from trusses, up from
  the floor, inward from the towers) and shrink to fit a crowded truss. Kinds are interleaved and mirrored
  across each position (`rig::interleave`: half of each kind per side by share, odd ones in the middle, so
  4 spotlights + 2 lasers draw S L S S L S). This is the panel's own copy of the rule in this file;
  it doesn't call the 14G-1 desk layout, so the panel doesn't depend on that branch. If the desk's order ends
  up different, `interleave` is the one function to align.
- **Grid** beside it: rows top / front / floor / sides (with "per side ×2" under it), columns Spotlights /
  Lasers / Blinders / Washes (each with its icon), a `- n +` stepper per cell, 0..12. Hover text gives the
  key and why a + is blocked. Overridden counts are drawn hot.
- **Total** "N / 24" top right. It turns red at 24, and every + that would pass 24 is blocked (a side-tower
  + is blocked at 23 too, since it adds two). The status line then says the rig is full.
- **Presets** Minimal / Club / Arena fill the grid from `RigPlacement::preset` and set `show.layout`.
  "Custom" is selected when the grid matches no preset. The selection is matched on the counts, so building
  a preset by hand selects it too. Grid edits leave `show.layout` alone (it's legacy). A preset writes the
  decreases before the increases, so every intermediate write passes the store's validation.
- All writes go through `Panel::apply` (the layered `settings.toml`, the debounced save, live reload),
  like every other setting. Going back to Club removes the `[show.rig]` overrides from the file.
- Classic dims the diagram and says "not used by Classic (no rig)". The grid stays editable.
- **Advanced tab:** each `[show.rig.<slot>]` gets a group heading from its position ("Top truss (above
  the screen)", "Front truss (nearer you)", "Floor (along the bottom, aimed up)", "Side towers (per side,
  counts x2)"). The headings are searchable, so "tower" finds the four side keys. Keys without a comment in
  `default.toml` (front / floor / sides) get a generated help line (kind, position, 0..12, the 24 cap), and
  the first rig section has a "Rig editor on the Show tab >" button. The desk group chips only count
  `[show.desk]` keys. `desk_keys_are_grouped_and_searchable` is unchanged and passes.
- Simple tab: the SHOW line's tooltip now points at the Show tab for "where the lights go".
- `osc-panel` no longer depends on `osc-show` (the old schematic was its only use).

**Contract fix (outside osc-panel, unavoidable):** `RigPlacement::preset(Arena)` totalled 34 fixtures
(top 12, front 8, floor 10, sides 2×2), above `MAX_FIXTURES` = 24. `Config::validate` rejected it, so the
Arena button couldn't work. The shape is unchanged. Only Arena's counts changed, to the full 24: top 6
spotlights + 2 lasers, front 2 spotlights + 4 blinders, floor 4 spotlights + 2 lasers + 2 washes, sides 1
spotlight each. Because Club is already 22, Arena can't have "more of everything". It adds the front-truss
heads and the side towers, and has 2 fewer washes. A new test, `osc-core
every_rig_preset_validates`, checks that every preset validates and that Minimal < Club < Arena. 14G-1
should pick this up: its layout tests may use Arena.

Tests (osc-panel):
- `rig::tests`: keys match the schema and the default is Club; the preset round trip (every preset to every
  preset, `show.layout` set, back to Club leaves no overrides); writes go down before up; the total cap
  blocks + (including side towers at 23 and the per-kind 12); Custom detection; the interleave is symmetric;
  summaries count the sides twice.
- `model::tests::rig_keys_are_grouped_labelled_and_searchable`.
- `tests::rig_editor_writes_valid_toml_to_the_real_store`: drives the editor on the real `Store` with egui
  frames (clearing `textures_delta`): Arena, Minimal, Arena, blocked +, a custom edit. The saved file parses
  as TOML, the layered config passes `Config::validate`, and the rig and layout round-trip.
- `show::tests::layouts_have_fixtures` now checks the presets (it used the old `osc_show::build_layout`).

Screenshots (`cargo run --release -p osc-panel --example screenshots -- docs/img/phase14/14g rig`, software
GL), in `docs/img/phase14/14g/`:
- `panel_rig_club.png`: the default rig.
- `panel_rig_custom_full.png`: Custom at 24 / 24 in red, + blocked, floor blinders, a head on each tower.
- `panel_rig_arena_classic.png`: Arena under Classic, dimmed.
- `panel_rig_advanced.png`: Advanced > show.rig.

Checks: `cargo fmt`, `cargo clippy --release -j 1 --workspace --all-targets -- -D warnings` clean,
`cargo test --release -j 1 --workspace` green, `cargo test -j 1 -p osc-panel` (debug, the egui texture
assert) green: 49 passed.

## 14G-1 results

### What changed (osc-show, osc-director, osc-lab)

**Rig from placement.** `layout::build(&RigPlacement, aspect)` replaces the fixed layouts.
- Positions:
  - top: y 0.92, z −0.5;
  - front: y 0.8, z −1.3;
  - floor: y −0.85 (so the whole lens shows above the frame's bottom edge; the metrics below were measured
    at −0.9, before this change), z −1.0 / −1.08 (the depth alternates in mirrored pairs), aimed up;
  - sides: a column at y −0.7..0.7, z −0.8, aimed inward. x = min(w + 0.15, 0.92 × the visible half
    width), because w + 0.15 alone falls outside the default camera's frame at z −0.8.
- Each row's width is a share of the *visible* half width at its depth, so every lens stays inside the
  frame at any aspect ratio (tested at 1, 4:3, 16:9 and 21:9).
- Kinds are interleaved symmetrically, so `osc-panel`'s `rig::interleave` can match it. The rule
  (`osc_show::layout::interleave(counts)`, counts in the order spotlights, lasers, blinders, washes):
  1. Each kind puts `count / 2` in the left half.
  2. The left half is filled position by position (i = 0..h−1, where h is the half's length). Each position
     takes the kind with the largest deficit `half_k × (i + 1) / h − placed_k`. Ties go to the earlier
     kind (S, then L, then B, then W), and a kind stops once it has placed its half.
  3. Then come the odd ones: one of each kind with an odd count, in S, L, B, W order, in the centre.
  4. Then the left half, reversed.

  Examples:
  - 4 S + 2 L → S L S S L S;
  - 6 S + 2 L + 2 W → S L S W S S W S L S.

  Fixtures are spread evenly across the row's width in that order. Side towers use the same order from
  top to bottom.
- New groups:
  - `FloorHeads` (shoot up, counter-moving, kick-driven);
  - `SideHeads`;
  - `Blinders` (aimed at the camera with a few degrees of spread per lamp).
- Front heads are `NearHeads`. Front and side lasers are `TrussLasers`, and floor washes are `Uplights`.
- Reserves are picked by group, not by index:
  - Shape: the centre pair of the first head group present;
  - Motif: the centre pair of the truss lasers, else the floor lasers, else the blinders.
- `Desk::set_config` rebuilds the rig when `show.rig` changes.
- A placement over 24 fixtures (it can only come from an unvalidated file) is capped by dropping mirrored
  pairs from the biggest counts.
- The 14G contract's `RigPlacement::preset(Arena)` totalled 34. The panel stage fixed it to 24; 14G-1
  doesn't touch `preset`. The desk's cap is only a safety net.

**Deliberate, locked moves.**
- Every head move is an eased move from rest (`Glide::ease`: no velocity carry-over). It starts on an
  8th-note grid point and lasts a whole number of 8ths (`move_beats` rounded up, more if
  `head_max_speed` needs it). It is **scheduled to land on the beat**, and then the head holds dead still.
- Moves are back-dated to the exact grid time between frames.
- Moves land every `head_every` beats: ≥ 1 in drops, ≥ 2 in builds and ≥ 4 otherwise (one per bar); a
  `Sweep` look is one bar out and one bar held.
- No retargeting while any head is busy. The exception is an impact: the converge snaps at the hit, and
  the fan-out waits for the next grid point or hit.
- The whole head rig moves as one: truss, front, side and floor heads (the floor heads mirror the pan
  offsets).
- `Ripple` is now *alternate halves*: every other head starts one 8th later.
- Without a beat lock, moves start on kick / snare hits.
- **Moves happen in the dark.** Pattern hits (drum bumps, chases, pattern hits, sweeps) skip a head that is
  in a move, so the light lands with the head. Full-rig drop hits still light everything.

**Hit-locked dimmers.** Every dimmer rise happens on a hit frame (the Director's due events):
- chases (heads, and the laser beam chase) step *on hits*, at most one step per 8th / 16th slot;
- laser move bumps, the Single look's bar lift, and the drop surge's downbeat hit are armed on the grid and
  fire on the next hit (within half a beat);
- a sustained hold may only *start* on a hit, or after a beat with no hits (breaks, pads).

**Floor heads:**
- In `Backbeat` looks the snare lights the truss and the kick answers from a floor pair.
- `Support::Heads` kicks go to the floor heads when there are any.

**Blinders.**
- Cues, from this frame's hits:
  - an accented snare (≥ `blinder_accent`) → a mirrored pair;
  - a ghost snare, or an accented hat / onset / pattern hit in a busy passage → a single lamp;
  - a motif → its own pair;
  - a fill (4 snares in 1.5 beats) → a chase across the row, one lamp per hit;
  - a fresh SubReturn, or the drop's first hit → all lamps.
- The desk asks at most once per `blinder_gap_ms`, and only while the drive is ≥ `blinder_min_drive`
  (impacts excepted).
- Each flash snaps on at the hit frame and decays over `blinder_decay_ms`. While lit it has a 40 Hz ±15 %
  shimmer (`blinder_twinkle`, validated ≤ 0.15), capped at the ceiling.
- Colour: `blinder_color` (warm tungsten white); a custom preset's Spotlight colour overrides it.

**Blinder permit API** (osc-show ↔ osc-director):
- `Desk::update` always leaves blinders at intensity 0. Then:
  ```rust
  let granted = desk.blinder_request().is_some() && limiter.permit_blinder(strobe_toggle);
  desk.resolve_blinders(&mut rig, BlinderGate { enabled: limiter.enabled(strobe_toggle), granted,
                                                ceiling: limiter.blinder_ceiling() });
  ```
- `FlashLimiter::permit_blinder` grants only when:
  - flashes are enabled (the runtime toggle **and** `strobe_enabled`);
  - no onset (strobe or blinder) happened this frame;
  - the strobe's **shared rolling window** has room, always leaving one onset per second for the strobe
    (so with `max_per_second = 1` blinders never flash).
- A granted permit is recorded in the same window, so the strobe sees it.
- `blinder_ceiling()` is `max_level` (1 with the brightness limit off).
- Strobe off darkens every blinder on that frame.
- A denied request leaves the lamps dark.
- If `resolve_blinders` is never called, blinders stay dark. That is the safe default.

### Metrics (`osc-lab show`, default rig, 60 fps)

The before (14F desk, old Club layout, measured with the same new lab code) → after:

| track | on_grid locked / all | hold_still | hit_sync | head moves / head / bar | blinders /min, max flash onsets per s |
|---|---|---|---|---|---|
| Disconnect | 0.81 / 0.73 → **0.96 / 0.93** | 0.53 → **0.74** | 0.50 → **0.99** | 2.20 → 1.24 | – → 49.5, 3 |
| Breathe | 0.78 / 0.78 → **0.99 / 0.99** | 0.57 → **0.81** | 0.60 → **0.98** | 2.21 → 1.35 | – → 43.0, 2 |
| Halcyon | 0.59 / 0.58 → **1.00 / 0.98** | 0.54 → **0.96** | 0.72 → **1.00** | 1.49 → 0.68 | – → 52.8, 2 |
| Thunder | 0.82 / 0.80 → **0.96 / 0.92** | 0.51 → **0.78** | 0.59 → **1.00** | 2.24 → 1.58 | – → 50.5, 3 |

Targets:
- on_grid ≥ 0.9 when locked: **met**;
- hold_still ≥ 0.6: **met**;
- hit_sync ≥ 0.9: **met**;
- flash onsets (blinders + strobe) ≤ `max_per_second` (3) in every rolling second: **met**.

The 14F gains are kept:

| track | lit groove (mean / p90) | lit drop | duty mean / max | wobble median | coord | frozen | rep |
|---|---|---|---|---|---|---|---|
| Disconnect | 2.44 / 3 → 2.23 / 3 | 2.13 → 1.74 | 0.15 / 0.28 → 0.08 / 0.25 | 0 → 0 | 0.87 → 0.93 | 0 → 0 | 0.31 → 0.29 |
| Breathe | 2.37 / 4 → 2.42 / 4 | 1.61 → 1.39 | 0.13 / 0.30 → 0.07 / 0.26 | 0 → 0 | 0.84 → 0.79 | 0 → 0 | 0.39 → 0.39 |
| Halcyon | 2.07 / 4 → 2.16 / 4 | – | 0.14 / 0.29 → 0.09 / 0.29 | 0 → 0 | 0.84 → 0.85 | 0.02 → 0.03 | 0.23 → 0.23 |
| Thunder | 3.24 / 7 → 3.33 / 11 | 2.08 → 1.92 | 0.15 / 0.26 → 0.09 / 0.24 | 0 → 0 | 0.84 → 0.88 | 0.01 → 0.01 | 0.24 → 0.24 |

Notes:
- **Thunder's groove p90 of 11** comes from the full-rig surge hits on a 22-fixture rig (14 before).
- **Breathe's coordination** is at the 0.79 floor.
- **The lab's `angle`** now uses the chord in f64. The f32 `acos` of a dot product cannot resolve angles
  under ~4e-4 rad, which hid the eased start of small moves. All "before" numbers above were measured with
  the new lab code.
- **Halcyon's blinder rate** (≈ 53 per minute) is a feel question for the human. Raise `blinder_min_drive`
  or `blinder_gap_ms` if calm tracks should twinkle less.

### Tests
New:
- osc-show:
  - `layout::interleave_is_symmetric`;
  - `layouts_from_placement_fit_and_have_their_fixtures` (counts, in frame at four aspects, floor heads
    up, blinders at the camera);
  - `layouts_are_mirror_symmetric`;
  - `the_total_cap_holds`;
  - `blinders_flash_only_with_a_permit_and_twinkle_gently`;
  - `synthetic_music_moves_on_the_grid_holds_still_and_hits_in_sync` (the three lab metrics on a
    synthetic groove and drop).
- osc-director:
  - `flash::blinder_permits_share_the_strobe_budget`;
  - `blinders_flash_on_hits_within_the_shared_flash_budget` (combined onsets ≤ `max_per_second` at 60 and
    120 fps, plus hostile input);
  - `strobe_off_means_no_blinder_flashes` (toggle, config switch, and toggled off mid-flash).

Changed deliberately:
- `heads_move_as_a_group_on_the_beat` → `heads_move_as_a_group_on_the_grid`: moves now start on an 8th
  and land on the beat, once a bar in a groove, and include the floor heads. Ripple is alternate halves.
- `moves_have_no_overshoot`: the move now waits for the grid with music playing (drums), instead of
  happening the frame the preset changes.
- `the_beam_chase_steps_on_16ths` → `the_beam_chase_steps_on_the_hits`: every step is on a hit frame;
  ≥ 12 steps in 2 bars of 8th-note hats (was ≥ 24 on the 16th grid).
- The rig-wide hit tests count fixtures *the desk* lights (blinders need the Director's permit).
- Layout tests fill `show.rig` from the preset.
- The director's `events_reach_the_desk_at_their_scheduled_time` compares everything but blinder
  intensity.

Other changes outside the 14G-1 file list:
- `osc-panel/src/show.rs`: `build_layout` now takes a placement; the 14G-3 editor replaces this code anyway.
- `osc-panel/src/model.rs`: `blinder_*` keys go in "Event pushes".
- `osc-lab render --layout` also fills `show.rig`.

### Tunables (`[show.desk]`)
- **New:**
  - `blinder_accent` 0.75;
  - `blinder_level` 0.9;
  - `blinder_decay_ms` 120;
  - `blinder_twinkle` 0.15 (validated 0..0.15);
  - `blinder_gap_ms` 450;
  - `blinder_min_drive` 0.2;
  - `blinder_color` [1.0, 0.8, 0.55].
- **Changed:** `move_beats` 0.25 → 0.5. It is now rounded up to whole 8ths.

**What to look and listen for:**
- Heads swing on the "and" in the dark and land lit on the beat, then stay still for the bar (in drops,
  for the beat).
- Floor beams answer the kick from below and move against the truss.
- Blinders pop on accented snares and ghost notes, chase on fills, and all fire on the drop. No more than
  3 flashes a second, including the strobe.

**Tweaks:**
- slower, bigger moves: raise `move_beats`;
- fewer blinders: raise `blinder_gap_ms`, `blinder_accent` or `blinder_min_drive`;
- longer blinder tails: raise `blinder_decay_ms`.

### 14G-1b: the head moves are seen

Review: on Disconnect 41–50 s the moving heads were barely seen. Head duty was 0.05, and because heads
re-aimed in the dark, the deliberate moves were never visible.

**What changed** (osc-show; new `[show.desk]` keys):
- **Lit moves.** In grooves, builds and drops a head move is lit:
  - the moving group glows from the grid point where the move starts, through the eased sweep and the
    landing on the beat;
  - it holds lit for `head_hold_beats` (1.25), then fades with the dimmer release;
  - the glow fades up over about 70 ms, or snaps on when a hit lands on that frame, so `hit_sync` holds;
  - its level is `head_glow` (0.8).
- **Only the lit group moves.** The others hold still, dark.
- **The groups take turns (call and response).** One re-aim per bar at most: the truss heads (top, front,
  sides) on even turns, the floor heads (counter-moving, aimed up through the haze) on odd turns.
  - In a look led by the lasers, the floor heads still take every other turn and the truss every fourth.
  - A group of up to 6 moves and lights whole. Bigger groups (Arena) go by mirrored pairs, rotating
    (`head_lit_share` of the density budget).
- **No moves where they can't be seen.** Intros and breakdowns have no head moves at all.
- **Impacts.** Converge and fan-out moves are lit for the move only (no hold), and the fan-out starts
  exactly on the grid point. Pattern hits still skip a head in an *unlit* move.
- **Preset alternation.** `Swap` alternates per group turn (a phrase change no longer cancels a turn), and
  `Hold` re-aims at half that rate. The floor heads' "Down" (straight up) preset is now 1.2 rad, not 1.4,
  so the beam visibly leans into the haze.
- **Calm blinders.** The gap between blinder asks is multiplied by:
  - (1 + `blinder_calm_slow` × calm);
  - (1 + `blinder_calm_slow` × max(0, 0.7 − drive));
  - (1 + `blinder_calm_slow`) in intros, breakdowns and outros.
  `blinder_calm_slow` is 5.
- **osc-lab show:**
  - new metrics: `head duty` per section, and `lit moves` (the share of head moves whose mean
    dimmer × master during the move is > 0.3);
  - a hit now also counts at the frame the desk saw it.
- **osc-lab render** pre-rolls the analysis and the Director from 0 s without rendering (`--no-preroll`
  to skip). Without it, a clip started the desk cold in an intro look. This was why earlier clips at 41 s
  showed a different show from the one `osc-lab show` measured.

**Metrics** (before = merged `phase-14-light-show` 0ead02d; after = 14G-1b; `osc-lab show`, 60 fps):

| track | head duty groove / drop / breakdown | lit moves | lit groove mean / p90 | lit drop mean / p90 | hold_still | on_grid (locked) | hit_sync | coord | rep | blinders /min |
|---|---|---|---|---|---|---|---|---|---|---|
| Disconnect | 0.05 / 0.05 / 0.00 → **0.32 / 0.38 / 0.12** | 0.03 → **0.98** | 2.23 / 3 → 4.83 / 9 | 1.74 / 4 → 4.98 / 9 | 0.74 → 0.68 | 1.00 → 1.00 | 0.99 → 0.99 | 0.93 → 0.93 | 0.29 → 0.29 | 49.5 → 44.8 |
| Breathe | 0.07 / 0.05 / 0.00 → **0.35 / 0.34 / 0.01** | 0.01 → **0.97** | 2.42 / 4 → 5.14 / 9 | 1.39 / 3 → 4.29 / 8 | 0.81 → 0.71 | 1.00 → 1.00 | 0.98 → 0.98 | 0.79 → 0.87 | 0.39 → 0.37 | 43.0 → 35.7 |
| Halcyon | 0.06 / – / 0.01 → **0.30 / – / 0.02** | 0.01 → **0.97** | 2.16 / 4 → 4.55 / 8 | – | 0.96 → 0.75 | 1.00 → 1.00 | 1.00 → 1.00 | 0.85 → 0.88 | 0.24 → 0.24 | 52.8 → **14.2** |
| Thunder | 0.18 / 0.08 / 0.06 → **0.46 / 0.37 / 0.09** | 0.01 → **0.88** | 3.33 / 11 → 6.07 / 11 | 1.92 / 4 → 4.80 / 9 | 0.78 → 0.74 | 1.00 → 1.00 | 1.00 → 1.00 | 0.88 → 0.91 | 0.24 → 0.22 | 50.5 → 45.2 |

Against the targets:
- **Head duty in grooves and drops:** 0.30–0.40, except Thunder's groove at **0.46** (a little over 0.40;
  its looks are mostly led by the heads, with backbeat bumps on top).
- **Breakdown and intro:** ≤ 0.12.
- **Lit moves:** 0.88–0.98 (target ≥ 0.7).
- **Lit drop p90:** 8–9 of 22. **Lit groove mean:** 4.6–6.1.
- **Kept:** hold_still ≥ 0.68, on_grid = 1.00, hit_sync ≥ 0.98, wobble median 0, coordination ≥ 0.87.
- **Blinders:** dnb keeps 36–45 a minute; Halcyon is down to 14.2 a minute. Safety is unchanged (≤ 3
  flash onsets per second, the permit API is unchanged).
- **Repetition:** ≤ 0.29, except Breathe's 0.37, which was 0.39 before.

**Look check:** `docs/img/phase14/14g/desk_1b_disconnect_41-45.png` (Disconnect 41–45 s, 4 frames a
second, software GL, Medium):
- the truss heads sweep out into a mirrored fan on a grid point, land and hold lit;
- the floor heads answer, crossing up through the haze against the truss;
- lasers and blinders sit on top.

The earlier 41–45 s clip (before the pre-roll) showed only lamps and lasers.

**Tests:**
- `heads_move_as_a_group_on_the_grid`: over 16 bars each group re-aims 5–8 times. Truss and floor moves
  never overlap, every move is lit mid-move, and the grid, landing and mirror checks are kept.
- `synthetic_music_moves_on_the_grid_holds_still_and_hits_in_sync` adds lit moves ≥ 0.7 and a head duty of
  0.15–0.5.
- `a_groove_is_mostly_dark…`: the bound is now mean ≤ 7, median ≤ 7 (was 3.5 / 3); a group is now lit
  through its move and hold.
- `a_hit_lights_the_right_fixtures…` turns lit moves off (`head_glow = 0`): it tests bumps.

**Tunables:**
- `head_hold_beats` 1.25;
- `head_glow` 0.8;
- `head_lit_share` 0.6;
- `blinder_calm_slow` 5.

**What to look for:**
- the spotlight beams sweep as a group from one position to the next, land on the beat and hold;
- then the floor beams answer from below.

**Tweaks:**
- fewer lit heads: lower `head_hold_beats` or `head_glow`;
- busier or calmer blinders: adjust `blinder_calm_slow`.
