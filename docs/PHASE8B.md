# Phase 8b: Director accents (spotlights, split lasers, sweeps, busyness)

Branch `phase-8b`. Touches only `crates/osc-director/` (new `accents.rs`), an additive `[director.accents]`
table in `crates/osc-core/src/config.rs` + `config/default.toml`, and `osc-lab direct` (new columns, a
"sweeps / spotlights" panel, spotlight / split-laser rates per section in `summary.md`).

User feedback: in busy tracks (Disconnect) many subtle hits got no effect. Now small drums get small
spotlights, accented hats and recurring sounds get forking lasers, and slow beams wave all the time.

## Mapping

| Input | Effect |
|---|---|
| `Snare` < `ghost_snare_max_strength` (0.55) | zigzag (as before) **+ Spotlight** |
| `Onset` | zigzag (as before) **+ Spotlight** |
| `PatternHit{snare}` / `PatternHit{other}` | Spotlight (snare also nudges the snare impulse) |
| `PatternHit{kick}` | bass-body pulse like a kick (no flare, no flash) |
| `Hat` ≥ `split_hat_strength` (0.7) when busyness ≥ `split_busy_min` (0.35) | **SplitLaser** instead of the laser |
| `PatternHit{hat}` when busy | SplitLaser, otherwise a weaker Laser |
| other `Hat` | Laser (as before); when busyness ≥ `hat_spot_busy` (0.5) also a Spotlight at double the spotlight gap |
| `Motif{id}` | SplitLaser + Spotlight, both with seeds from the id |

Snares, hats, kicks, crashes, drops keep their Phase 6 behaviour; the strobe policy and the FlashLimiter are
unchanged (spotlights/split lasers are small-area and never request a flash).

**Seeds.** With a locked beat clock (`lock ≥ 0.5`), spotlight and hat split-laser seeds are
`hash(tag, stream, 16th-slot)`, where the slot comes from `beat.bar_phase` back-projected to the event time:
the same groove lights the same spots every bar. Motifs: `hash(tag, id)`, so the same sound always gets the same
laser and spot. Unlocked: the old per-event `seed_for`.

**Busyness** (0..1): exponentially smoothed rate of all percussive events + pattern hits over
`busy_window_s` (2 s), × beat period → hits per beat, / `busy_hits_per_beat` (3), smoothstepped. It scales
spawn strengths (`(0.6 + 0.4·busy) × last master`), spawn rates (gaps shrink), `lasers.count` (+3), sweeps
and spotlight params.

**Rate limits** (deterministic, from event times). Spotlights: one per `lerp(0.5, 0.125, busy)` beats,
stretched by `1 + 2·calm` (breakdowns ≈ 2.6×), floor `1/spot_max_per_s` (12/s). Hat split lasers:
`lerp(1.0, 0.5, ·)` beats over the busy range, same calm stretch, cap 4/s shared with motifs. Motifs: one per id
per 0.5 beat.

## Continuous params

- `sweeps.intensity` = `(0.2 + 0.45·flow + 0.35·sustain + 0.15·busy)·(1 − 0.65·calm) + 0.1·drop`
  (sustain = slow mid/low-mid energy). `count` 2–6, `speed` 0.25–1 cycles/bar (slow when flowing, faster when
  jittery/busy), `spread` 0.3–1.2 rad. Springs: intensity `trace`, the rest `glow`.
- `spotlights.intensity` = `(0.35 + 0.4·busy + 0.25·drop)·(1 − 0.5·calm)`, `size` 0.05–0.12 (bigger in drops
  and busy passages), `decay` 0.25 → 0.12 s as it gets busy/jittery.

**Renderer note:** `sweeps.speed` is spring-smoothed, so don't compute the sweep angle as
`bar_phase × speed` (that jumps when speed changes); integrate `phase += speed · dt / bar_seconds` and
optionally nudge it toward `bar_phase` for lock. Spawns can arrive with `at` up to ~0.1 s in the past (motifs).

## Numbers (`osc-lab direct`, scripted annotations, 60 fps)

Strobe flashes unchanged from Phase 6a (Disconnect 14, max 2/s). Spotlights / split lasers per second:

| Track | Breakdown | Drop |
|---|---|---|
| Disconnect | 1.0 / 0.0 | 5.0 / 0.9 |
| Liquor & Cigarettes | 0.3 / 0.1 | 5.6 / 1.6 |
| Omen | 0.3 / 0.1 | 4.5 / 1.4 |
| Thunder | 0.1 / 0.0 | 3.7 / 0.8 |

The scripted states have no PatternHit/Motif events yet; with real Phase 8a analysis expect more in busy drops
(hard caps 12 and 4 per second).

## Tests

`ghost_snares_and_pattern_hits_spawn_spotlights`, `pattern_kick_pulses_the_bass_body_without_flashing`,
`motif_keeps_its_seed`, `same_slot_in_successive_bars_gets_the_same_seed`, `busier_music_spawns_more`,
`breakdowns_are_calmer_than_drops_for_accents`, `accents_never_touch_the_strobe`, `sweeps_follow_flow_and_calm`;
`check_ranges` covers the new fields, and the fuzz test now also sends PatternHit / Motif (incl. out-of-range
stream and id values).

## Tuning (`[director.accents]`, hot-reloadable)

`ghost_snare_max_strength`, `hat_spot_busy`, `split_busy_min`, `split_hat_strength` decide *what* gets an
accent; `spot_gap_beats_*`, `split_gap_beats_*`, `*_max_per_s`, `motif_gap_beats` decide *how many*;
`busy_hits_per_beat` sets what counts as busy (lower = busier visuals sooner).
