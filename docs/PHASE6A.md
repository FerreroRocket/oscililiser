# Phase 6a: Director + FlashLimiter (built in parallel with Phase 3)

Branch `phase-6a-director`, rebased onto `phase-3-rhythm` (so it includes Phases 2, 2b and 3). It touches only:

- `crates/osc-director/`: the whole Director (new).
- `crates/osc-core/src/config.rs` + `config/default.toml`: **additive** `[director]` keys plus validation. No frozen type changed.
- `tools/osc-lab/`: new `direct` subcommand (`direct.rs`, `scripted.rs`), a `mod` line and a `Cmd` variant in `main.rs`, and the `osc-director` dependency.

## What's in it

| Piece | Where | Notes |
|---|---|---|
| `Director::direct(state, events, time, dt) -> SceneParams` | `osc-director/src/lib.rs` | Pure and deterministic. Also available as the free fn `osc_director::direct`. |
| Moods | `mood_targets` | Calm = breakdown 0.8, build-up 0.6, intro/outro ≈0.5. Drop = 0.6 of the mix in a drop, the rest is character (flow/jitter/harsh). Crossfade over `mood_crossfade_s`; **a drop snaps in within ~50 ms**. |
| Dynamics budgeting | master | calm → `calm_master` (0.45), groove → `groove_master` (0.8), drop → 1.0. Rises fast, falls slow. Build-ups add a tension shimmer (beam jitter, lasers, grain). |
| Confidence gating | `beat.rs` | `lock = smoothstep(beat_lock_min_conf, +0.25, tempo_conf)`; 0 when silent or tempo unknown. The beat clock is extrapolated to the frame time. |
| Springs | `spring.rs` | Exact critically damped springs, one per visual parameter, stiffness from `[director.springs]`. |
| **FlashLimiter** | `flash.rs` | The only writer of `strobe.level`. ≤ `floor(max_per_second)` flash onsets in any rolling 1 s; level ≤ `max_level`; large-area luminance cap; frame-to-frame luminance slew cap; strobe off (config or runtime) = exactly 0. Survives hot reload and seeks. |
| Strobe policy | lib.rs | `DropStart` (snapped to the predicted beat) and `SubReturn` flash; then a flash on each predicted downbeat for `drop_flash_bars` (4) bars; with an unlocked beat clock, strong kicks flash inside the same window instead. Nothing flashes in breakdowns. |
| Spawns | lib.rs | Snare → zigzag, hat → laser, kick in a drop / crash / drop → flare, section change or novelty spike → ghost shatter. Seeds are derived from the event, so renders are repeatable. |
| Edge mode | `Controls` | `edge_mode` caps the master at `display.edge.intensity_cap` and marks flashes `edge_only`; `edge_area` feeds the limiter's large-area rule. |

Runtime switches (palette hotkey, strobe toggle, display mode) are `Controls`, set with `Director::set_controls`; hot-reloaded config goes through `Director::set_config`.

## Tests (28 in osc-director, 2 more in osc-lab)

Notable ones:
- `flash_limits_cannot_be_bypassed`: every frame gets DropStart + SubReturn + Kick + Crash at 30/60/144/360 fps; the rate, level, luminance and slew limits hold on every frame.
- `adversarial_streams_never_break_limits` (limiter level): random requests, frame rates, areas and colours.
- `drop_strobe_lands_on_the_predicted_beat`: with tension > 0.7, the drop flash fires within 1 frame of the predicted beat (or of the detection, if the detector is late).
- `breakdowns_are_calm_and_drops_are_bright`, `strobe_off_is_honoured_everywhere`, `edge_mode_caps_master…`, `unlocked_tempo_falls_back_to_reactive_flashes`, `deterministic`, `fuzzed_inputs_stay_in_range` (20k frames of random states including NaN/∞; every documented SceneParams range is checked).

## `osc-lab direct`

```
cargo run -p osc-lab --release -- direct                    # all of testdata/annotations
cargo run -p osc-lab --release -- direct testdata/annotations/Prodigy-Omen.toml --fps 144
cargo run -p osc-lab --release -- direct --audio testdata/tracks   # hybrid: real analysis where audio exists
```

It builds a **scripted MusicState** from each annotation (`scripted.rs`): a beat grid from `bpm`, DnB two-step or four-on-the-floor drums, ghost snares from the jitter rating, snare rolls late in build-ups, sub absent in breakdowns and build-ups, character from the 1–5 ratings, tension ramps and novelty spikes at section changes. Then it runs the Director at the given frame rate exactly as the app will. Output goes to `target/lab/direct/<track>/scene.csv`, `director.png` and `target/lab/direct/summary.md`.

This is **not analysis**. It exists so the Director can be built and tuned before Phases 3–4 land. When they do, `osc-lab` should gain a mode that feeds real `features.csv` + `events.csv` into the same `drive` loop (6c).

![Omen](img/phase6a/omen.png)
![Liquor & Cigarettes](img/phase6a/liquor-and-cigarettes.png)

### Results on the 7 reference annotations (60 fps)

| Track | Flashes | Max/s | Drop flash delay vs. annotation |
|---|---|---|---|
| Disconnect | 14 | 2 | +13, +7, +33 ms |
| Liquor & Cigarettes | 20 | 2 | +83, +3, +10, +3 ms |
| Halcyon | 0 | 0 | no drops |
| Breathe | 10 | 1 | +13, +10 ms |
| Omen | 10 | 1 | +87, +3 ms |
| Out of Space | 20 | 1 | +3, +0, +103, +0 ms |
| Thunder | 15 | 1 | +113, +103, +53 ms |

The larger delays are not lag. The annotations have no `first_downbeat_s`, so the scripted beat grid starts at 0 s and isn't aligned to the music. The Director snaps the drop flash to the nearest predicted beat, which can be up to ¼ beat from the hand label. With real beat tracking, or a `first_downbeat_s` in the annotation, they become ≤ 1 frame.

Mean master per section across all tracks: breakdown ≈0.55, build-up ≈0.60, groove ≈0.80, drop ≈0.92.

### Hybrid mode: real analysis on the actual tracks (after rebasing onto Phase 3)

`osc-lab direct --audio testdata/tracks` runs the **real analyser** (Phases 2–3: bands, onsets, tempo, PLL beat clock,
percussive events) on each track. It takes only what Phase 4 will compute (sections, jitter/flow/harshness, tension,
repetition/novelty, drop events) from the annotation. This is the bridge to 6c.

| Track | Analysed tempo | Flashes | Max/s | Drop flash delay vs. annotation |
|---|---|---|---|---|
| Disconnect | 175.0 | 11 | 2 | +13, +7, +50 ms |
| Liquor & Cigarettes | 175.1 | 20 | 1 | +0, +3, +10, +3 ms |
| Halcyon | 128.0 | 0 | 0 | no drops |
| Breathe | 130.0 | 11 | 3 | +13, +10 ms |
| Omen | 140.1 | 10 | 2 | +3, +3 ms |
| Out of Space | 147.1 | 20 | 2 | +3, +0, +3, +0 ms |
| Thunder | 134.1 | 17 | 3 | +13, +3, +3 ms |

With the real beat clock and the annotations' `first_downbeat_s`, drop flashes land within about one 60 fps frame.

![Thunder, hybrid](img/phase6a/thunder-hybrid.png)

**Finding for Phase 3 (not changed here):** `tempo_conf` (so `beat.lock`) falls to 0 during breakdowns and takes
≈2 s to recover after the drop, e.g. Thunder 80–88 s and 205–212 s. That is the moment beat-locked visuals matter most:
the first drop's downbeat flashes fall back to reactive kick flashes, which bunch up at the 3/s limit. Suggest a longer
`analysis.pll.flywheel_decay_s`, or holding confidence while the tempo estimate is unchanged through a breakdown.

## Tuning knobs (all in `config/default.toml`, hot-reloadable)

| Key | Default | Effect |
|---|---|---|
| `director.calm_master` / `groove_master` | 0.45 / 0.8 | contrast between breakdowns, grooves and drops |
| `director.mood_crossfade_s` | 1.5 | how quickly the look follows the music's character |
| `director.drop_flash_bars` | 4 | how long a drop keeps flashing |
| `director.beat_flash_level` / `drop_flash_level` | 0.55 / 1.0 | requested strobe strength (the limiter still caps it) |
| `director.flash_decay_s` | 0.09 | strobe tail |
| `director.shatter_novelty` | 0.35 | how readily the repetition ghosts shatter |
| `director.springs.*` | | snappiness per element |
| `flash.*` | | safety limits. Don't raise `max_per_second` above 3 lightly. |

## Still to do (6b/6c)

- 6b: draw the elements in `osc-render` from `SceneParams` (zigzag bursts, laser fans, flares, ghost echoes, strobe including edge-only).
- 6c: wire `osc-app` (live MusicState + events → Director → renderer), the egui debug overlay, and replace scripted states with real analysis output once Phases 3–4 merge. Then tune with the user.
- Add to `CLAUDE.md` Commands: `cargo run -p osc-lab -- direct [annotations…] --out target/lab/direct`. Left out of this branch to avoid a merge conflict with in-flight edits to `CLAUDE.md`.
