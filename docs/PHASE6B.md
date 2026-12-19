# Phase 6b: render elements + the Director in the renderer

Branch `phase-6b-elements` = `phase-6a-director` + `phase-5-render` (merged) + the work below.

## What's in it

- **`osc-render/src/elements.rs`** (new, pure CPU, deterministic, 6 tests). Owns the lifetimes of the
  Director's one-shot `Spawn`s and draws everything as beam segments, so it shares the phosphor/bloom/CRT look:
  - **Zigzag bursts** ride the scope trace at a seeded x position. Teeth = `zigzag.density`, height = `zigzag.amplitude`,
    shape morphs from rounded to razor with `zigzag.sharpness` (harshness). They taper out of the beam and decay over `zigzag.decay`.
  - **Laser fans** come mostly from the bottom edge (stage-rig style), sometimes the sides, with `lasers.count` beams over
    `lasers.fan` radians. Accent colour; they drift as they fade.
  - **Flares**: anamorphic horizontal streaks with a hot vertical core, on drops and the first big kicks of a drop.
  - **Harsh split**: up to 3 noisy parallel copies of the scope trace (`harsh.split`, `harsh.spread`), shifted to the accent colour.
  - **Repetition ghosts**: the scope trace is captured at every bar line. Up to 4 earlier bars are redrawn faintly and stacked
    (`echo.ghosts`, `echo.intensity`), then **shatter** outward on `echo.shatter` (section change or novelty spike).
  - Spawns scheduled for a predicted beat (`at` in the future) wait for it.
- **Brightness applied once:** `master` is now applied only by the CRT pass (`exposure × master`). Before, Phase 5's trace
  and the Director both folded it in again (master² to master³ on beams).
- **`osc-lab render` uses the real Director** (the provisional `FakePlayer` is now only used to synthesise waveforms for
  features.csv input). It accepts FLAC, feeds analyser events to the Director, and takes `--annotation` (auto-found by file stem)
  for sections/character/drops until Phase 4 lands. `--no-annotation` gives the analyser-only view.
- Tuning after looking at frames: flares only in the first `drop_flash_bars` of a drop, softer flares and drop haze. Every
  kick flaring was washing the glass grey.

- **Beat hold** (`director.beat_hold_bars`, default 16): after a confident lock, the Director keeps trusting the beat clock
  through a sag in `tempo_conf` while the tempo is unchanged (±2%). This fixes the 6a finding that Phase 3's confidence drops
  to 0 in breakdowns, which made the first drop flashes fall back to bunched kick flashes. Hybrid results afterwards: every
  track is at most **2 flashes/s** (Breathe and Thunder were at the 3/s limit), and drop flashes land 0–13 ms after the beat.
  It is still worth lengthening the PLL flywheel in Phase 3/4.

- **Independent safety review of the strobe path, and the fixes.** A separate agent reviewed the FlashLimiter and renderer.
  Everything it found is fixed and has a test:
  - The rate window now runs on an internal clock of summed frame `dt`. Before, stream time stepping backwards (a seek, or
    latency compensation) wiped it, which allowed 15 flashes/s. `Director::reset` also keeps the limiter now.
  - Onsets and slew are measured on the **luminance contribution** (`level × area × luma`), not the level. Before, area or
    colour changes at a flat level could flicker uncounted.
  - The edge-strobe area is now 0.25. The shader mask lights ≈0.243 of the screen; it was reported as 0.1.
  - Config values are sanitised: NaN is the strictest setting, never a panic. The window is closed [t−1 s, t]. The strobe
    colour is clamped to 0..1 in both the luminance estimate and the shader.
  - `Config::validate` bounds `render.post` exposure/bloom/halation (≤4) and haze (≤1), so glow can't pulse large areas
    outside the limiter.
  - Ghost traces are resampled without repeated points.

  Hybrid results are unchanged: at most 2 flashes/s, and drop flashes land 0–13 ms after the beat.

## Look

Rendered with real analysis on the actual track (sections from the annotation), software GPU, 960×540:

![sections](img/phase6b/liquor-and-cigarettes-sections.png)

Top left: build-up, with laser fans over a dimmed scope. Top right: the drop lands, a full-screen strobe (capped at 50% by the
FlashLimiter's large-area rule) with flare streaks. Bottom left: the drop. Bottom right: breakdown, calm with faint lasers.

![drop lasers](img/phase6b/liquor-and-cigarettes-drop-lasers.png)

Clips with audio: `osc-lab render testdata/tracks/<track>.flac --clip 38..52 --out clip.mp4`.

## Not done yet (6c)

- Wire `osc-app` live: WASAPI → analysis → Director (with `Controls` from hotkeys/tray) → renderer, edge-mode strips, egui debug overlay.
- Laser haze/volumetrics beyond the global `post.haze`; per-element hot-reloadable constants (the `*_GAIN` consts in elements.rs).
- Swap the annotation stand-in for Phase 4's real sections/character, then tune by ear with the user.
