# Phase 10D: density and prediction

User feedback: effects feel random, a bit behind, worst on dense tracks (Breathe, Disconnect), better on
delicate ones (Halcyon).

## The metric (`osc-lab direct --audio testdata/tracks`, hybrid mode)

New "Accents (Phase 10D)" table in `target/lab/direct/summary.md`. The harness now delivers each
analysed event at its **report time** (the hop that emitted it), as the live app does. Before, events
were delivered at their own time, i.e. with zero analysis lag. Analysed sweeps (`SweepStart/End`)
now come from the analyser in hybrid mode.

- **Accents per minute by kind.** Flares, spotlights, spot beams and split lasers are counted as spawns.
  Sweeps and strobes are counted as starts.
- **On-grid share.** The share of spawned accents (flare, spot, beam, split) whose `Spawn::at` lies
  within ±30 ms of the analyser's beat grid. The grid comes from the first analysed state after the
  spawn, using the Director's own `beat::clock`, and only locked spawns count. It is reported against
  a 16th slot, an 8th and a beat.
  - **Live** figures use report-time delivery. Spawns start at `max(time, frame − late_grace)`, so they
    include the analysis lag.
  - Figures **in brackets** use zero-lag delivery: the Director's *choice* alone.
  - Chance level at 170 BPM: 16th ≈ 68 %, 8th ≈ 34 %, beat ≈ 17 %. At 130 BPM: 52 / 26 / 13 %.
- **Simultaneous accents.** Accents on screen at once (renderer envelope ≥ 0.3, plus an active sweep
  and strobe), as max / p95.
- Also printed per track: input events per minute by kind, and how many pattern hits were predicted ahead.

## Before / after (default config, 60 fps)

| Track | accents/min before → after | spots | beams | splits | 16th % live (zero-lag) | 8th % | beat % | sim max/p95 |
|---|---|---|---|---|---|---|---|---|
| Disconnect | **144 → 103** | 74 → 39 | 19 → 24 | 37 → 26 | 27 (96) → 39 (99) | 17 (91) → 32 (96) | 12 (58) → 25 (73) | 4/3 → 5/2 |
| Liquor & Cigarettes | 202 → 211 | 95 → 94 | 31 → 38 | 46 → 50 | 38 (95) → 55 (96) | 24 (81) → 45 (84) | 11 (41) → 19 (47) | 5/3 → 5/3 |
| Halcyon (sparse) | 143 → 133 | 77 → 67 | 19 → 28 | 39 → 30 | 68 (67) → 86 (76) | 23 (32) → 55 (56) | 10 (17) → 34 (35) | 4/2 → 4/2 |
| Breathe | **171 → 97** | 102 → 43 | 24 → 25 | 34 → 19 | 27 (78) → 31 (78) | 16 (64) → 19 (71) | 11 (32) → 15 (43) | 5/3 → 4/3 |
| Omen | 119 → 71 | 65 → 30 | 35 → 25 | 4 → 3 | 58 (61) → 52 (72) | 34 (35) → 39 (44) | 20 (19) → 29 (27) | 6/2 → 4/2 |
| Out of Space | 146 → 98 | 70 → 32 | 21 → 23 | 37 → 25 | 41 (73) → 37 (76) | 21 (57) → 20 (65) | 10 (29) → 10 (34) | 5/3 → 4/3 |
| Thunder | **187 → 122** | 102 → 49 | 21 → 30 | 45 → 25 | 22 (90) → 27 (87) | 8 (65) → 8 (76) | 4 (33) → 4 (51) | 5/3 → 5/3 |

Flares, sweeps and strobes are unchanged: flares at 0–6/min, sweeps at 6–17/min, strobes at 0–6/min.

- **Accents on dense and cluttered tracks drop 30–45 %.** Spotlights about halve; split lasers fall by a third.
- **The zero-lag on-grid share rises clearly.** Per beat: Thunder 33 → 51 %, Breathe 32 → 43 %, Disconnect 58 → 73 %. Per 8th: Thunder 65 → 76 %.
- **Spot beams rise a little.** The backbeat anchor now fires every bar, so the beams are more regular.
- **Halcyon stays close:** −7 %. Its on-grid share rises because predictions fire exactly on its slots.
- **Liquor & Cigarettes is not gated:** its density stays ≈ 0.1. Its hits are regular, so it reads as a busy groove rather than clutter.
- **The live on-grid share stays well below the zero-lag one.** The reactive accents still arrive about 35–45 ms after the hit, so they land between the 16ths. This is latency, not choice: see 10B sync-out.

## What changed

### 1. Faster percussive events (osc-analysis `onset.rs`)
A candidate may now be decided `early_hops[stream]` hops after its peak if it already wins clearly:
- its dominance is ≥ `early_margin` (2) × every rival seen so far in its ±`coincidence_ms` window, and
- a kick's broadband attack has been seen.

Rivals only grow, so a candidate that has already lost is dropped at once. Close calls still wait for the whole window.

Defaults are `[kick 1, snare 5, hat 3, other 3]`:
- **Snare** stays at the full window. Deciding it early let the snare's attack claim hits whose kick body arrives a few hops later. Disconnect's beat F fell from 0.966 to 0.83 (snare at 3 hops) and to 0.65 (at 4 hops).
- **Kick** decides as soon as it is corroborated.

The new fixture test `early_ownership_decision_keeps_owners_and_reports_kicks_sooner` checks ≥ 98 % identical (time, kind) events against the full-window decision on jungle_170, amen_chopped and silence_drop.

Report lag, median (`osc-lab latency --audio testdata/tracks`):

| kind | before | after (tracks) | fixtures before → after |
|---|---:|---:|---:|
| kick | 41.5 (p90 59.4) | 38.1 (p90 58.9) | 38.1 → **22.1** |
| hat | 48.5 | **36.9** | 44.5 → 33.9 |
| onset | 41.7 | **30.1** | 38.4 → 27.7 |
| snare | 46.1 | 46.1 | 42.4 → 42.4 |
| pattern_hit | 37.7 | 37.3 (leads: −26.6 on the fixtures) | |

On the tracks the kick gains less than on the fixtures. Its report is limited by the slow build of the
low end: the `KICK_MAX_BACKDATE_S` item in 10A.

**Eval (`osc-lab eval`): no regression.** BPM is within ±1 on 7/7 tracks, and mean beat F is 0.901, as
before. Per track the scores are identical (Out of Space 0.770 → 0.769).

### 2. Predictive firing (osc-analysis `pattern.rs`)
A slot of a very regular groove is predicted ahead: a `PatternHit` is reported `lead_ms` (30 ms) before
its slot, with `time` = the slot time.
- **Gate:** slot weight ≥ `lead_threshold` (0.85, which is ≈ hit in each of the last 6 bars), match ≥ `lead_min_match`, `tempo_conf` ≥ `lead_min_tempo_conf`, and the stream must be in `lead_streams` (kick and snare).
- **Check:** each prediction is checked at `decide_ms`. A slot with no onset of its own stream, and no threshold crossing, is a miss. After `lead_max_misses` (2) misses in a row, that stream's predictions stop for `lead_cooldown_bars` (2).
- **Section changes:** a section change stops all predictions for the same time. The Director also drops queued pattern hits on a `SectionChange`.
- **Rate:** predictions are rare on purpose. Halcyon gets 57/min; the breakbeat and DnB tracks get 1–10/min.

The `Event::time` contract is unchanged: the event can simply arrive ahead. The PatternHit doc in `event.rs` was updated.

### 3. Director (osc-director `gate.rs`, `lib.rs`, `accents.rs`)
- **Density.** Density = smoothstep(busyness over `gate_busy_min..1`) × smoothstep(scatter over `scatter_min..scatter_max`).
  - Scatter is a hit-rate measure per groove slot. It is the share of real onsets that land on 16th slots their stream hits less than half as often as its most-hit slot, over `scatter_bars`.
  - Busyness alone could not tell clutter from a busy groove. Halcyon has the *highest* hit rate (≈ 280 onsets/min), Disconnect the lowest (≈ 180).
- **Relative strength gate.** An accent needs a strength above the running `density × gate_percentile` percentile of its stream's last `gate_history` hits.
- **Grid priority.** With a locked clock, a hit more than `grid_tol_ms` from a beat or an 8th needs the `density × offgrid_percentile` percentile. Off-grid hits still get their zigzag, laser flick and jitter.
- **Cap.** At most `max_active_sparse` → `max_active_dense` accents may be on screen, counting `active_s` each.
- **Anchors.** A kick on a beat, or a snare or snare pattern hit on a backbeat, skips the gate and the cap.
  - A backbeat snare ≥ `anchor_beam_strength` always gets its spot beam: same slot, same seed, every bar.
  - It uses its own rate limiter, so a stray strong hit can't take the backbeat's beam.
- **Merge.**
  - A real onset within `merge_ms` of a pattern hit of the same stream spawns no accents. It only raises the impulse to the max of the two, and keeps its small zigzag or laser.
  - The reverse holds too: a pattern hit after a real onset adds nothing.
  - A predicted kick therefore pulses the bass body on the slot, and its real kick adds nothing visible.

Tests added:
- **Director:** `dense_cluttered_music_fires_fewer_on_grid_accents`, `sparse_regular_groove_is_not_gated`, `backbeat_snare_gets_the_same_beam_every_bar_when_dense`, `predicted_hit_fires_on_the_slot_and_merges_with_the_real_onset`, `gate_and_merge_are_deterministic`.
- **Pattern:** `regular_groove_is_predicted_ahead_at_the_slot_time`, `predictions_stop_after_missed_hits`, `a_section_change_stops_predictions_at_once`.
- **Existing tests still pass:** the fuzz test (`fuzzed_inputs_stay_in_range`), `deterministic` and `early_delivery_equals_on_time_delivery_and_is_deterministic`.

## Config keys (all additive, `config/default.toml`)
- `[analysis.onset]` `early_hops = [1, 5, 3, 3]`, `early_margin = 2.0`. Set to `[5, 5, 5, 5]` for the pre-10D behaviour.
- `[analysis.patterns]` `lead_ms = 30` (0 = off), `lead_threshold = 0.85`, `lead_min_match = 0.85`,
  `lead_min_tempo_conf = 0.5`, `lead_streams = [true, true, false, false]`, `lead_max_misses = 2`,
  `lead_cooldown_bars = 2`.
- `[director.accents]`:
  - density: `gate_busy_min = 0.3`, `scatter_min = 0.36`, `scatter_max = 0.5`, `scatter_bars = 4`;
  - gates: `gate_percentile = 0.6`, `gate_history = 32`, `grid_tol_ms = 30`, `offgrid_percentile = 0.9`;
  - cap: `max_active_sparse = 8`, `max_active_dense = 2`, `active_s = 0.15`;
  - `anchor_beam_strength = 0.45`, `merge_ms = 30`.

## Caveats
- **The scatter band is tuned on these 7 tracks.** On the reference tracks the time-averaged scatter runs 0.27–0.46.
  - It is low (0.27–0.34) for the regular grooves: Liquor & Cigarettes, Disconnect and Halcyon.
  - It is high (≈ 0.45) for the breakbeats: Breathe, Thunder, Omen and Out of Space.
  - Disconnect is gated mainly in its cluttered stretches. Its accents were already well chosen (96 % zero-lag on the 16th grid); what it lacks is latency.
- **Sync-out mode (10B).** There every event arrives ahead of the frame, and the Director handles fill-in and predicted pattern hits identically (the merge rule covers both), so nothing here depends on arrival time.
