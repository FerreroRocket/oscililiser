# Phase 14E-1: colour, density budget, contrast, pre-drop dip

The first real-music clips (docs/history/PHASE14D.md) were alive but monochrome, too busy and flat: every fixture was
the same pale yellow-green, ~13 of the Club rig's 14 fixtures were lit in every section (calm Halcyon as
busy as dnb), and a grey veil lifted the whole picture, so drops didn't stand out.

## Why everything was pale yellow-green
1. **The slots.** `SceneColors::from_palette` maps *every* rig slot (Lasers, SplitLaser, SpotBeam, Spotlight,
   Accent) to the palette's single `accent` colour; for `phosphor_green` that is `[0.80, 1.00, 0.40]`, a pale
   yellow-green. Washes mixed that with the background colour.
2. **The desk desaturated it further:** `saturate(0.8 + 0.5·harshness)` is < 1 (desaturating) whenever
   harshness < 0.4, i.e. most of the time.
3. **The tonemap** bleeds everything above peak 2.5 towards white (`WHITE_KNEE`), so the hot parts of beams
   (which run at HDR 2–10 near the lens) went whitish on top.

## What changed
**Colour** (`osc-show`, `osc-core::config`, `crt.wgsl`)
- New additive config `[show.colors.<palette>]` (`ShowConfig.colors: ShowPalettes`, one `ShowColorSet` per
  built-in palette): `lasers`, `heads`, `washes`, 1–4 saturated linear-RGB colours each. Phosphor green:
  green/aqua/blue lasers, white/cyan/magenta heads, deep blue/green/violet washes; amber: red/orange/green
  lasers, amber/warm-white/red heads; prodigy: green/red/blue lasers, magenta/cyan/white/amber heads;
  mono white: whites and ice blues. (Not a field of `PaletteColors`, so its struct literal in osc-panel is
  untouched.)
- The desk takes the active palette from the Director (`Desk::set_palette`, called every frame with the
  preset's base or the hotkey palette). Each look picks a **colour spread**: unison, alternate, left/right
  split or (build/groove/drop) a per-bar chase. The colours step on every look change and every
  `color_phrase_bars` (8) bars. Truss lasers, near heads and uplights are offset by one colour. Colour
  changes take ~0.12 s.
- **Custom presets still win:** if the active preset sets Lasers / SplitLaser, the lasers use them (floor
  ← Lasers, truss ← SplitLaser, either one alone colours both); SpotBeam / Spotlight → heads (alternating
  as before); Accent → washes (with `wash_background_mix`); Sweeps → whipping fixtures. Unset slots use the
  show colours. Sound-rule tints are unchanged.
- Saturation is `1 + 0.3·harshness` (never below the colour's own).
- **Tonemap:** where the light is mostly stage light, the white bleed starts at peak 7 instead of 2.5
  (`STAGE_WHITE_KNEE`, mixed by the stage's share of the pixel). Beams keep their colour; lenses, laser cores
  and blinders still go white-hot. With no stage light the curve is exactly as before (Classic/Scope unchanged).

**Density budget** (`[show.desk]`, all tunable)
- A **drive** 0..1: `section_drive` per section (intro 0.08, groove 0.45, breakdown 0.04, build 0.3,
  drop 0.72 after the surge, outro 0.08) + `loud_drive`·loudness (quiet sections and groove)
  + `tension_drive`·tension while building. Building means a build-up section, or tension ≥ `dip_tension`
  anywhere but a drop: the analyser rarely says "build", but tension does rise.
- **Calm** = flow × (1 − harshness) × (1 − ½ busyness) × (1 − ½ fastness). Busyness is from the active onset
  streams + jitter; fastness from the felt tempo, 110 → 160 BPM. It is stretched from 0.06–0.21 to 0..1
  (Halcyon ≈ 0.6–0.9, dnb/big beat ≈ 0–0.1). Calm cuts the drive by `calm_cut` (0.55), and also:
  - slows the motion (× (1 − 0.45·calm));
  - lengthens the dimmer releases (× (1 + calm)) and the gate fades;
  - softens pushes by up to 40 %;
  - halves the per-stream laser rays.
- **The budget:** `budget_curve` maps the drive to the share of the rig lit (0 → 7 %, 0.3 → 22 %, 0.7 → 55 %,
  1 → 100 %), with at least `budget_min` (1) fixture. Fixtures are ranked per look:
  - mirrored pairs light together;
  - the look picks the lead group (heads, floor or truss lasers), interleaved with the others;
  - pairs grow from the centre or from the outside;
  - washes come last, except in quiet sections, where a deep wash may be the ambient light.

  A fixture's gate fades in over ~0.25 s and out over ~0.5 s. Outside the budget a fixture is **dark
  (intensity 0)**: no idle glow, and pushes don't light it. Groove hits pick among the lit fixtures. The old
  always-on floor (0.35) and truss (0.3) laser levels are gone.
- **Quiet passages follow the music at once:** when the analyser hears intro/breakdown/outro, the drive is
  that section's even while the look still holds (section detectors flap).
- **Surge:** a drop (the drop look on the downbeat) or a sub return *into* the energy brings the full rig up
  at once for `surge_bars` (4). Re-surges don't happen inside a drop or in quiet sections, nor from stale
  events (> 1 s old, delivered at a start or seek). A long drop then settles to drive 0.72 (~8 of 14).
- `wash_level` (0.55): washes and uplights light huge areas, so they run deep and low.

**Contrast and dynamics**
- **Pre-drop dip:** while building, over the last `dip_beats` (2) beats of each bar the rig pulls down to
  `1 − dip_depth` (0.97, a near blackout), ramping in over half a beat. The depth scales with the tension
  above `dip_tension` (0.4 → 0.5). It comes back on the downbeat, or explodes into the surge when the drop
  lands. On Disconnect, tension steps up at 30.0 s, the rig dips at 31.1–31.6 s, and the sub return at
  31.9 s surges it.
- **Haze veil** (`stage.wgsl`): the glare's wide veil was `0.08·e^(−4θ)`, which spanned the whole view
  whenever a head faced the camera. It is now `GLARE_VEIL = 0.03 · e^(−10θ)`. The haze left in the voids
  went from 0.04 to `HAZE_VOID = 0.015`. Most of the veil reduction, though, comes from the density budget:
  fewer wide cones and fewer laser halos. On Halcyon 64 s the interior p25 luma went 44 → 20 of 255, and
  the scope alone is 18.
- The first frame snaps calm and drive, so a show that starts mid-track (or a lab render) starts at the
  right density.

## Metrics (`osc-lab show --audio testdata/tracks`, Club rig, 60 fps)
New in `osc-lab show`:
- **lit**: mean count of fixtures with dimmer × master ≥ 0.05, per *analyser* section;
- **pre→drop**: the rig's light (Σ dimmer × luma(colour) × kind weight; lasers √rays/3, washes 1.5), a proxy
  for what the stage pass draws. It is the light in the 2 s after each drop the analyser reports
  (DropStart / SubReturn, 4 s debounce) over the light in the half bar before it;
- **drop/mean**: drop-frame light over the track mean;
- **hues**: distinct lit hues (30° bins, saturation ≥ 0.25, lit ≥ 0.5 s) per 16 bars;
- **sat**: the mean saturation of lit fixtures;
- **activity**: Σ dimmer × (1 + rad/s).

**Before** (14D):

| track | lit intro | lit groove | lit drop | lit breakdown | lit mean | pre→drop | drop/mean | hues/16 bars | sat | activity |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| C&S-Disconnect | 10.33 | 12.76 | 14.00 | 6.20 | 12.84 | 1.98 | 1.32 | 0.88 | 0.66 | 13.90 |
| C&S-Liqour&Cigarettes | 11.43 | 13.31 | 14.00 | 12.03 | 13.41 | 1.22 | 1.26 | 1.00 | 0.66 | 14.07 |
| Orbital-Halcyon | 10.14 | 12.88 | – | 9.84 | 12.33 | 1.67 | – | 1.00 | 0.62 | 10.50 |
| Prodigy-Breathe | 10.13 | 13.00 | 14.00 | 12.10 | 13.48 | 1.39 | 1.13 | 1.00 | 0.66 | 13.46 |
| Prodigy-Omen | 10.29 | 12.99 | – | 7.98 | 12.41 | 2.29 | – | 1.00 | 0.65 | 10.46 |
| Prodigy-OutofSpace | 10.77 | 13.01 | 13.98 | 12.63 | 13.20 | 1.47 | 1.27 | 1.00 | 0.65 | 13.41 |
| Prodigy-Thunder | 10.98 | 12.76 | 13.99 | 11.88 | 13.54 | 1.38 | 1.15 | 1.00 | 0.66 | 14.28 |

Halcyon / dnb (C&S) activity: **0.75**.

**After:**

| track | lit intro | lit groove | lit drop | lit breakdown | lit mean | pre→drop | drop/mean | hues/16 bars | sat | activity |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| C&S-Disconnect | 2.05 | 8.53 | 9.03 | 2.36 | 7.94 | 3.67 | 1.38 | 4.88 | 0.88 | 9.04 |
| C&S-Liqour&Cigarettes | 3.16 | 8.80 | 9.38 | 4.38 | 8.54 | 2.04 | 1.33 | 5.67 | 0.87 | 9.43 |
| Orbital-Halcyon | 2.21 | 5.75 | – | 1.38 | 4.98 | 0.97 | – | 4.50 | 0.88 | 4.42 |
| Prodigy-Breathe | 3.70 | 8.24 | 8.58 | 4.89 | 8.07 | 5.35 | 1.15 | 5.58 | 0.89 | 8.73 |
| Prodigy-Omen | 3.69 | 6.90 | – | 1.90 | 6.29 | 2.08 | – | 4.50 | 0.89 | 5.85 |
| Prodigy-OutofSpace | 3.26 | 9.16 | 8.45 | 6.77 | 8.52 | 3.87 | 1.28 | 5.50 | 0.86 | 8.76 |
| Prodigy-Thunder | 3.20 | 8.40 | 9.03 | 4.07 | 8.22 | 2.85 | 1.18 | 5.78 | 0.89 | 9.73 |

Halcyon / dnb (C&S) activity: **0.48**. (Thunder's build-up: 13.2 → 8.2 lit.)

**Aliveness (unchanged or better):**

| track | σdim before → after | σaim | rep before → after | static (all / no bd) | looks |
|---|---|---|---|---|---:|
| C&S-Disconnect | 0.283 → 0.281 | 0.204 → 0.205 | 0.26 → 0.24 | 0 / 0 | 13 |
| C&S-Liqour&Cigarettes | 0.259 → 0.255 | 0.213 → 0.216 | 0.29 → 0.28 | 0 / 0 | 17 |
| Orbital-Halcyon | 0.265 → 0.188 | 0.200 → 0.203 | 0.23 → 0.21 | 0 / 0 | 12 |
| Prodigy-Breathe | 0.272 → 0.245 | 0.199 → 0.200 | 0.40 → 0.37 | 0 / 0 | 18 |
| Prodigy-Omen | 0.268 → 0.190 | 0.190 → 0.190 | 0.29 → 0.27 | 0 / 0 | 12 |
| Prodigy-OutofSpace | 0.273 → 0.258 | 0.222 → 0.221 | 0.24 → 0.23 | 0 / 0 | 27 |
| Prodigy-Thunder | 0.272 → 0.269 | 0.215 → 0.216 | 0.31 → 0.30 | 0 / 0 | 15 |

**Reading the numbers:**
- **Intro** drops from ~10 lit to 2–4.
- **Breakdowns** drop to 1.4–4.9, except Out of Space (6.8), whose detector flips between drop and
  breakdown every few bars.
- **Drops** are the full rig for the 4-bar surge (14/14), then ~8. "lit drop" averages the whole drop
  section.
- **Hue diversity** goes from 1 to 4.5–5.7 per 16 bars, and **saturation** from 0.66 to 0.88. White heads
  are white by design, which is why saturation isn't higher.
- **Calm vs dnb:** Halcyon's activity is now 0.48 of dnb (was 0.75), with ~5 fixtures lit vs ~8–9.
- **pre→drop** rises on the dnb and big-beat tracks: Disconnect 2.0 → 3.7, Breathe 1.4 → 5.4, OutofSpace
  1.5 → 3.9, Thunder 1.4 → 2.9.
  - Halcyon and Omen fall (1.7 → 1.0, 2.3 → 2.1). Their "drops" are sub returns inside breakdowns and
    intros, which deliberately no longer surge the rig.
  - The proxy counts the drop's blinders less than the eye does.
- **Correlations moved:**
  - wash↔pad fell to ≈ 0, because washes are now mostly dark (gated by the budget, not by the pads);
  - heads↔mids fell on Disconnect (0.49 → 0.34);
  - the floor↔bass correlation fell to 0.38–0.83 (was 0.71–0.90), because the gate, not the band, now
    decides whether a laser is on.

  This is the intended trade: density follows the arrangement first, and the bands modulate what is lit.

## Look check (960×540, Medium, software GL)
Interior luma of the frames (p25 / median / mean of 255; centre 80 %):

| frame | before | after |
|---|---|---|
| Disconnect 31 s (pre-drop, dip starting) | 54 / 80 / 90 | 47 / 72 / 83 |
| Disconnect 33 s (drop) | 53 / 81 / 87 | 61 / 105 / 111 |
| Halcyon 64 s | 44 / 69 / 84 | 20 / 32 / 46 |
| Breathe 118 s | 84 / 121 / 123 | 58 / 92 / 101 |

Before, the drop frame was no brighter than the frame before it; now it is the brightest of the four. Halcyon
is dark between beams (the scope alone is p25 18). Images: `docs/img/phase14/phase14e_before.jpg`,
`docs/img/phase14/phase14e_after.jpg` (2×2 tiles: Disconnect 31 / 33, Halcyon 64, Breathe 118). The after frames
were rendered with `--history 8 --fps 30` so the desk has settled; the before frames used the 14D defaults
(3 s, 60 fps).

## Clips
`osc-lab render <track> --clip a..b --width 960 --height 540 --fps 30 --quality medium --no-annotation --history 8`
(+ `--style scope|hybrid`), in /mnt/user-data/outputs/phase14/:
- `Disconnect first drop 28-37s (stage v2).mp4`
- `Halcyon 60-69s (stage v2).mp4`
- `Breathe main beat 114-123s (stage v2).mp4`
- `Disconnect first drop 28-37s (scope v2).mp4`
- `Disconnect first drop 28-37s (hybrid v2).mp4`

**What the clips show** (frames extracted and checked; interior luma p25 / median / mean):
- **Disconnect** (stage), as one sequence:
  - **30.9 s**: a coloured, restrained build (blue and green fans, magenta and white heads; 33 / 57 / 64).
  - **31.45 s**: the dip, nearly dark (20 / 33 / 50).
  - **32.1 s**: the drop lands. Mostly this is the FlashLimiter strobe (unchanged) over the full rig
    (157 / 167 / 176).
  - **33 s**: a saturated full rig of blue, green and magenta, with a blinder (42 / 67 / 80).

  The drop is now plainly the brightest moment, with a visible pull-back before it.
- **Halcyon** (stage, 64 s): two or three fixtures (a cyan head, a white head, faint laser fans), slow and
  soft, dark between beams (25 / 40 / 53; it was 44 / 69 / 84).
- **Breathe** (stage, 118 s): saturated and varied (cyan, magenta, white heads; green and blue fans), but
  still dense. The analyser calls this passage a drop, so after the 4-bar surge it holds about 8 of 14
  fixtures with a lot of motion. It is less cluttered than before (median 121 → 92) but still the busiest clip.
- **Scope / Hybrid** (Disconnect): the same desk, so the dip reads as near-black phosphor and the drop as
  coloured vectors. Hybrid keeps the saturated cones and draws the lasers as thin coloured vectors.

## Tests (osc-show)
- `a_synthetic_drop_is_colourful_and_saturated`: ≥ 4 hues and mean saturation ≥ 0.6 over a 16-bar drop.
- `custom_preset_slots_override_the_show_colours`: Lasers and SpotBeam set by a preset colour the lasers
  and heads.
- `the_budget_lights_fewer_fixtures_in_a_breakdown_than_in_a_drop`: 1–4 lit in breakdown and intro, ≥ 90 %
  of the rig after a drop.
- `dark_fixtures_are_off_not_idling`: in an intro, ≤ 4 fixtures have any light and ≥ 1 stays on.
- `calm_music_gets_fewer_and_slower_lights_than_busy_music`: a Halcyon-like state gets ≥ 2 fewer lit fixtures
  and < 0.8× the head motion of a dnb-like one.
- `the_rig_dips_before_the_drop_and_explodes_on_it`: in the last half beat before the drop the rig is
  < 25 % of mid-build, and the bar after the drop is > 1.3× mid-build.
- `budget_curve_interpolates`.
- Determinism and the fuzz test cover the new state. The snare and pattern-hit tests run with a full budget
  (they test pushes and slot mapping, not density); the snare test allows for calm-softened pushes.

## Tunables
- `[show.desk]`: `section_drive`, `loud_drive`, `tension_drive`, `calm_cut`, `budget_curve`, `budget_min`,
  `surge_bars`, `dip_tension`, `dip_beats`, `dip_depth`, `color_phrase_bars`, `wash_level`
  (`rays_per_stream` 6 → 4.5).
- `[show.colors.<palette>]`: `lasers`, `heads`, `washes`.
- Shader constants: `STAGE_WHITE_KNEE` (crt.wgsl), `GLARE_VEIL`, `GLARE_VEIL_FALLOFF`, `HAZE_VOID`
  (stage.wgsl).

**For the Show tab (14E panel):** `show.colors.*` are arrays of `[r, g, b]` (up to 4). `show.desk.budget_curve`
is an array of `[drive, share]` pairs, and `section_drive` is a 6-float array. All are live keys.
