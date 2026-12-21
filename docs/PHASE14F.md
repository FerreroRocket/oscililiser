# Phase 14F: a dark stage, crisp hits, coordinated moves, real laser beams

The user's verdict on the 14E show (stage v2 clips): every spotlight and laser was on all the time, they
wobbled like handheld laser pointers, nothing was coordinated, and the lasers looked like a PNG put into 3D.
They were right. In the v2 clips ~8 of the Club rig's 14 fixtures were lit in any groove frame, and every aim
carried continuous noise: idle wander, a shake from harshness, 16th-note twitches from jitter, a ballyhoo
head move, and an underdamped spring (ζ = 0.78) that overshot each target.

14F reprograms the desk (`osc-show`) the way a lighting operator programs cues. No contract change: it uses
the existing `LaserShape::Beams` and `LaserPattern::mask` from `osc-core::rig`.

## What changed

**1. Dark by default; lights flash on with the music.**
- A fixture's intensity is `max(bump, hold)`:
  - a **bump** snaps on with a hit and decays to black (`push_decay_ms` 80 ms; lasers blank at 0.6× that);
  - a **hold** is a deliberate sustained moment: a breakdown single beam, a dim wash accent, a laser
    holding through its move, the chasing projector.
- Below 0.004 the intensity is exactly 0: no idle glow, no `idle_level`.
- Each look's `DimPattern` says which fixtures answer which hits:
  - `Bump`: kicks light the centre pair, snares the outer pair;
  - `Backbeat`: snares light the whole lead group (capped by the density budget);
  - `Chase8` / `Chase16`: one fixture at a time along the truss on the 8th / 16th grid;
  - `PairChase`: mirrored pairs, outside in and back;
  - `Single`: one beam held, lifted on each downbeat.
- Grid chases and moves run only while onsets are coming in.
- **Drops and surges** get short full-rig hits on the downbeat and on the backbeat (the first snare in the
  second half of each bar) for `surge_bars`. They are not a full rig left on.
- The pre-drop dip (14E) is unchanged.
- A crash still swells the washes with the slow `wash_release_ms`. Every other wash bump decays like a hit.
- A quiet break inside the music (no onset for a bar, but some within the last 16, still audible) never
  leaves a dead stage: after a bar with nothing lit, one lead fixture holds a low beam.

**2. No wobble.** All continuous position noise is gone: shake, twitch, idle wander, ballyhoo, pattern-hit
nudges and the hat twinkle.
- Fixtures sit at **named presets** (`HeadPreset`: Centre focus, Fan, Cross, Down, Audience, Ceiling).
  They move between two presets per look on beat boundaries, every 1 / 2 / 4 beats.
- Moves use `physics::Glide`: a cubic Hermite from the current position and velocity to rest at the target.
  The start velocity is clamped so the move is monotone, so it never overshoots or oscillates.
  - Head travel takes `move_beats` (¼ beat; ×(1 + calm)).
  - **All heads take the same duration.** It is stretched so the longest travel stays under `head_max_speed`.
- Symmetry (`Sym`):
  - unison (the truss swings left, then right);
  - mirrored about the centre;
  - a fan;
  - a ripple: an even `ripple_beats` (1/16 beat) delay per head, alternating direction.
- The only slow moves are deliberate group **sweeps**: two bars each way, in breakdowns and intros.
- Sweeping sounds swing the whole truss in unison to the sound's side.
- Impacts (drop, sub return) send every head to the centre focus, then fan them out.
- `Axis` (the old spring) is never underdamped now (ζ < 1 is treated as 1). The desk no longer uses it.
- Every 4 bars a phrase step swaps the preset order and the converge focus point.

**3. Lasers: individually aimed beams** (`LaserShape::Beams`, 3/5/7/9 beams per projector). Each beam has
its own eased galvo move (`galvo_move_beats`, ⅛ beat) relative to the projector axis. Each projector steps
through one `BeamMove` on its move boundaries:
- **converge**: the axis aims at a focus point (haze centre, floor, or high in the haze), with every beam
  on the axis, so all beams of all projectors meet there. The next move **separates** them into a fan.
- **split**: one beam splits into an even fan, then collapses back.
- **cross**: left and right projectors cross their beams over the centre, then swap sides.
- **scan**: the beams sweep across with a lag per beam (a ripple, leading beam first).
- **beam chase**: one beam (or, on odd rotations, a mirrored pair) at a time across *every* beam of the
  active projectors, left to right, stepping on 16ths. Only the projector holding the beam is lit.
- **tunnel**: kept, but aimed across the stage and up so the cone is seen from the side (end-on it read as a
  flat starburst). It opens and closes with the bass (`tunnel_spread`, plus the kick) and pulses on kicks.

A move snaps the projector on and holds it through the move plus `hold_beats`; then it blanks. Lasers in a
laser look are lit only by their moves, not by every drum hit:
- lead lasers move at most every 2 beats;
- supporting lasers move every 2 bars;
- with every laser leading, the floor and truss lasers take turns every two moves.

**4. Fewer things at once.** A `Look` is now `lead` (heads / floor lasers / truss lasers / all lasers) +
`support` (none / heads on kicks / lasers / one dim wash accent), and the rest stays dark. Its other fields:
- `presets` × `sym` × `head` move;
- `dim` pattern;
- `beam` move;
- beam count, move rate (`every`), `rotate` and `color_swap`.

Section templates, mutation and the anti-repetition memory are kept. Evolutions now prefer a change of lead
group, beam move or dimmer pattern. `look_max_bars` went from 16 to 12, so the groups and moves switch
more often (see repetition below).

## Metrics (`osc-lab show --audio testdata/tracks`, Club rig, 60 fps)

The new columns in `osc-lab show` (summary section "Dark stage, hits and moves"):
- **lit**: mean / p90 fixtures with dimmer × master > 0.1 per analyser section.
- **duty**: the share of frames a fixture is lit (mean / max over fixtures; heads, lasers, washes).
- **wobble**: the angular velocity of each aim minus its own ⅛ s moving average (what is left is the
  energy above ~4 Hz), in rad/s. Reported as the median and RMS over all fixture-frames, and as the share of
  fixture-frames above 0.1 rad/s.
- **coord**: the mean correlation of angular speed between the moving fixtures of a group. The speeds are
  smoothed over 0.4 s so that an even ripple counts as coordinated.
- **frozen**: the share of 2-bar windows in which nothing changed (directions compared exactly).
- **beams**: the share of laser beam moves that are converge / separate / split / chase, and beam moves per
  bar. Both come from `DeskStatus::beam_moves`.

"Before" is the 14E desk measured with the same lab code.

| track | lit groove | lit drop | lit breakdown | lit intro | duty mean/max | duty heads/lasers/washes | wobble med / rms / share | coord | frozen | beams | moves/bar |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Disconnect | 8.19/13 → **2.44/3** | 8.62/10 → **2.13/4** | 1.41 → 1.03 | 1.93 → 1.16 | 0.54/0.87 → **0.15/0.28** | 0.63/0.83/0.11 → 0.12/0.25/0.10 | 0.14/0.26/0.64 → **0.00**/0.94/0.22 | 0.85 → 0.86 | 0 → 0 | – → 0.88 | 1.07 |
| Liqour&Cigarettes | 8.28/12 → **2.76/6** | 8.84/12 → **2.49/6** | 2.87 → 1.77 | 2.98 → 1.76 | 0.57/0.92 → **0.18/0.33** | 0.64/0.92/0.11 → 0.17/0.30/0.08 | 0.20/0.34/0.79 → **0.00**/1.27/0.24 | 0.85 → 0.87 | 0 → 0 | – → 0.74 | 1.50 |
| Halcyon | 5.56/6 → **2.07/4** | – | 0.60 → 1.41 | 1.98 → 1.33 | 0.34/0.72 → **0.14/0.29** | 0.31/0.72/0.00 → 0.08/0.28/0.08 | 0.12/0.19/0.58 → **0.00**/0.30/0.10 | 0.74 → 0.79 | 0 → 0.02 | – → 0.80 | 1.31 |
| Breathe | 7.81/10 → **2.37/4** | 8.38/10 → **1.61/3** | 3.84 → 1.17 | 3.09 → 2.18 | 0.55/0.96 → **0.13/0.30** | 0.62/0.94/0.07 → 0.11/0.22/0.06 | 0.14/0.21/0.66 → **0.00**/0.84/0.18 | 0.81 → 0.84 | 0 → 0 | – → 0.88 | 0.99 |
| Omen | 6.46/8 → **1.97/3** | – | 1.20 → 0.80 | 3.55 → 2.16 | 0.42/0.86 → **0.13/0.32** | 0.40/0.86/0.00 → 0.08/0.27/0.08 | 0.15/0.28/0.67 → **0.00**/0.88/0.19 | 0.82 → 0.80 | 0 → 0.02 | – → 0.77 | 1.33 |
| OutofSpace | 8.79/14 → **2.62/4** | 8.25/10 → **2.48/6** | 5.92 → 2.01 | 3.02 → 1.79 | 0.58/0.92 → **0.18/0.31** | 0.62/0.91/0.19 → 0.14/0.30/0.11 | 0.15/0.29/0.67 → **0.00**/1.04/0.21 | 0.79 → 0.85 | 0 → 0 | – → 0.74 | 1.33 |
| Thunder | 7.96/12 → **3.24/7** | 8.65/12 → **2.08/4** | 3.24 → 1.76 | 2.09 → 1.88 | 0.55/0.94 → **0.15/0.26** | 0.63/0.90/0.09 → 0.17/0.23/0.06 | 0.15/0.27/0.69 → **0.00**/0.95/0.20 | 0.81 → 0.84 | 0 → 0.01 | – → 0.76 | 1.12 |

Repetition (mean cosine of consecutive 16-bar windows, lower = more varied) and looks:

| track | rep before → after | looks before → after |
|---|---|---|
| Disconnect | 0.24 → 0.31 | 13 → 14 |
| Liqour&Cigarettes | 0.28 → 0.25 | 17 → 18 |
| Halcyon | 0.21 → 0.23 | 12 → 13 |
| Breathe | 0.37 → 0.39 | 18 → 20 |
| Omen | 0.27 → 0.23 | 12 → 14 |
| OutofSpace | 0.23 → 0.23 | 27 → 29 |
| Thunder | 0.30 → 0.24 | 15 → 18 |
| **mean** | **0.271 → 0.269** | |

**Reading the numbers:**
- **Density:**
  - in a groove, 2.0–3.2 fixtures are lit on average (p90 3–7), from 5.6–8.8;
  - drops average 1.6–2.5 between their full-rig hits, from 8.3–8.8;
  - a fixture is lit 13–18 % of the time, from 34–58 %;
  - lasers are lit 22–30 % of the time, from 72–94 %.
- **Wobble:** the median high-frequency aim velocity is exactly 0: fixtures are still between moves. The RMS
  went *up*, because the deliberate preset moves are now fast (¼ beat). The share of fixture-frames with
  any high-frequency motion fell from 58–79 % to 10–24 %, which is the time spent in deliberate moves.
- **Coordination** went up slightly (0.79–0.87, from 0.74–0.85). This metric does not separate the two desks
  well. The old desk's per-fixture noise was small, and its group sinusoids dominate once smoothed. Ripple
  looks lower the score by design.
- **Frozen 2-bar windows:** one window each on Halcyon and Omen (2 %) and Thunder (1 %), all in their quiet
  ends or breaks, where the stage is dark and still.
- **Beam moves:** 74–88 % of laser beam moves are converge, separate, split or chase, about 1–1.5 per bar.
  The rest are cross, scan and tunnel.
- **Repetition** is unchanged on average (0.271 → 0.269) but noisy per track: worse on Disconnect (+0.07),
  Halcyon (+0.02) and Breathe (+0.02), and better on Liqour, Omen and Thunder. With the old
  `look_max_bars = 16` the mean was also ≈ 0.27, but Halcyon was +0.11 worse.
- **Calm vs dnb** activity: 0.54 (was 0.48). Both fell about 5×, and Halcyon is still about half as busy.

## Look check (960×540, Medium, software GL)
- **Before:** `docs/img/phase14/phase14f_before.jpg`.
- **After:** `docs/img/phase14/phase14f_after.jpg`, frames from the v3 clips.
- Both are 2×2 tiles: Disconnect 31 / 33 s, Breathe 118 s, Halcyon 64 s.

Beat-apart strips (from short clips) showed:
- **Disconnect drop:** single heads in the build. On the drop downbeat, one symmetric full-rig fan hit (with
  the FlashLimiter's strobe, unchanged). Then alternating mirrored pairs of heads on the hits, with dark
  between and positions held between moves.
- **Halcyon:** a dim wash accent and one or two heads per hit. Several frames are dark apart from the accent.
- **Breathe:** a laser look:
  - beams in parallel, coordinated fans that scan and split on the move boundaries;
  - after the fix below, with dark gaps between moves.

  Before that fix, laser looks also took every kick and snare, which kept four 12-beam projectors lit
  continuously. That was the main thing the strips caught; the fix is "lasers light only with their own
  moves", plus 3–9 beams.
- **Disconnect timing:** the analyser has no locked beat clock before ~41 s on Disconnect. Until then moves
  run on the free 120 BPM clock, while the hits still come from the real onsets.

## Clips (/mnt/user-data/outputs/phase14/)
`osc-lab render <track> --clip a..b --width 960 --height 540 --fps 30 --quality medium --no-annotation --history 8`:
- `Disconnect first drop 28-37s (stage v3).mp4`
- `Halcyon 60-69s (stage v3).mp4`
- `Breathe main beat 114-123s (stage v3).mp4`
- `Disconnect first drop 28-37s (scope v3).mp4` (`--style scope`)

## Tests (osc-show)
New:
- `dark_by_default_without_hits`: with no onsets and no pads, and in silence, every intensity is exactly 0
  after the release.
- `a_hit_lights_the_right_fixtures_and_they_return_to_zero`:
  - a backbeat snare lights exactly the heads, which are under half within 80 ms and black after 0.6 s;
  - a `Bump` kick lights exactly the centre pair.
- `moves_have_no_overshoot`: a preset step overshoots by ≤ 2 % (it is 0), never reverses, and then holds
  exactly still.
- `heads_move_as_a_group_on_the_beat`: in unison, mirror, fan and ripple, every head makes the same moves.
  They start within a frame of each other, or an even ≤ 1/16-beat-per-head ripple, on beats. Mirror pairs
  are equal and opposite.
- `lasers_converge_on_the_focus_then_separate`: once each converge move has landed, every beam of every
  projector passes within 3 cm of the focus point. On the separate moves the fans open to > 0.5 rad.
- `one_beam_splits_into_an_even_fan`: collapsed (all beams within 1 mrad) ↔ evenly spaced fan, repeatedly,
  with eased opening.
- `the_beam_chase_steps_on_16ths`:
  - exactly one beam lit across the rig, from exactly one lit projector;
  - it steps by one beam, on 16th boundaries;
  - the fans hold still.
- `the_tunnel_opens_with_the_bass`.
- `a_groove_is_mostly_dark_and_never_frozen`: a synthetic 32-bar groove has a mean of ≤ 3.5 lit (median
  ≤ 3), and every 2-bar window changes.
- `drops_hit_the_full_rig_on_downbeats_and_backbeats_not_continuously`: full-rig frames occur, but the mean
  is under half the rig.
- `physics`: `glide_is_monotone_eased_and_keeps_velocity`; the axis test now asserts no overshoot.

Replaced:
- `head_dimmers_follow_the_mids`, `floor_lasers_follow_the_bass…` and `snare_hits_head_dimmers…`: dimmers
  follow hits now, not band envelopes.
- `never_static_even_in_silence`: silence is now dark and still.
- `the_budget_lights_fewer…` and `dark_fixtures_are_off_not_idling`.

Adapted:
- The pattern-hit and sound-tint tests pin a heads look.
- The dip test checks that the drop's downbeat is a full-rig hit (> 0.7 of the rig, > 2× mid-build).

Kept: determinism, bounds, the speed limit, memory, edge mode, layouts, colours, calm vs busy, and the fuzz test.

## Tunables (`[show.desk]`)
- **New:** `move_beats`, `galvo_move_beats`, `ripple_beats`, `hold_beats`, `tunnel_spread`.
- **Changed defaults:**
  - `push_decay_ms` 140 → 80 (it is now the bump decay);
  - `head_max_speed` 4.5 → 9;
  - `look_max_bars` 16 → 12.
- `budget_curve` now caps how many fixtures one hit may light; `budget_min` is at least 1.
- **Retired:** `head_freq_hz`, `head_damping`, `head_max_accel`, `idle_motion`, `idle_level`, `hat_twinkle`,
  `shake_rad`, `twitch_rad`, `rays_per_stream` and `min_rays`. They are no longer in `default.toml` or the
  panel. Their fields are kept, documented as unused, so older settings files still load.

**What to look and listen for:**
- In a groove, the stage should be mostly black, with fixtures snapping on to the kick and snare.
- Heads should hold still and move as one on the beat.
- Lasers should converge, split and chase on the bar.
- Drop downbeats should hit the whole rig and then let go.

**Tweaks:**
- busier: raise `push_decay_ms` (longer tails) or `budget_curve`;
- slower, smoother moves: raise `move_beats` / `galvo_move_beats`;
- longer laser looks: raise `hold_beats`.
