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
3. **Blinders.** These are the old Classic spotlights (lamp-like twinkly flashes, docs/PHASE9*.md), now as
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
