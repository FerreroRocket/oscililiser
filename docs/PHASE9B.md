# Phase 9b: sweeps flash with sweeping sounds (director + renderer)

Branch `phase-9b`. Touches `crates/osc-director` (new `sweeps.rs`), `crates/osc-render/src/elements.rs` (sweeps),
additive `sweep_*` keys in `[director.accents]` (`crates/osc-core/src/config.rs`, `config/default.toml`) and a new
example `crates/osc-render/examples/phase9b_preview.rs` (`osc-director` is now a dev-dependency of osc-render).

User feedback: the slow, always-on waving beams did not fit the fast light show. Now they are **off** unless a
sweeping sound plays (`EventKind::SweepStart` .. `SweepEnd` from analysis, Phase 9a). When one plays they flash on, whip
across fast in the sound's direction, and snap off when it ends.

## Director (`crates/osc-director/src/sweeps.rs`)

- No sweep sound → `SceneParams.sweeps == Sweeps::default()` (all zero). The old flow / sustain / busyness mapping
  and its springs are gone.
- `SweepStart { rising }` with strength `s` snaps on **in the same frame** (no spring), also when it is reported late
  (`time` in the past: it switches on now, its age counts from the real start):
  `intensity = lerp(0.6, 1.0, s) · build · (1 − 0.25·calm)`, `count = round(lerp(2, 6, s))`,
  `speed = ±lerp(1.0, 3.5, s) · build` cycles per bar (+ rising, − falling), `spread = lerp(0.6, 1.4, s)` rad.
  `build` grows from 1 to 1.25 over the first second of the hold (risers get a bit brighter and faster).
- `SweepEnd` → off in that frame. Exception: if it arrives less than `sweep_min_on_s` (50 ms) after the switch-on
  (e.g. start and end of a short whip reported in one frame), the flash still lasts 50 ms.
- Safety net: off `sweep_max_s` (3 s) after the start without an end. A new start while active retriggers
  (new strength and direction). Silence switches it off. An end with nothing active is ignored.
- Deterministic: only event times and frame times are used.

## Renderer (`build_sweeps` / `update_sweeps` in `elements.rs`)

- **Flash envelope**: the level jumps to the requested intensity within `SWEEP_ATTACK_S` (12 ms, i.e. the first frame)
  and to 0 within `SWEEP_RELEASE_S` (25 ms, two frames at 60 fps). A **strike** adds `SWEEP_STRIKE` (1.2×) extra light,
  decaying with `SWEEP_STRIKE_TAU` (60 ms), and whitens the colour; it fires on switch-on, on a direction flip and on an
  intensity jump (> 0.1, i.e. a retrigger). Geometry (count, speed, spread) is latched during the release ramp.
- **Signed phase**: `phase += bar-phase step × speed` (falls back to `dt / (4·beat_period)` when the bar phase doesn't move).
  It runs forward for speed > 0 and backward for < 0 and never jumps while visible. Switching on from dark re-anchors it
  (invisible) so the first scan starts at the right end: at the floor for rising, at the top for falling.
- **Direction reads clearly**: each beam *scans* its elevation range once per cycle (a sawtooth, not a sine) and blanks
  for `SWEEP_BLANK` (10 %) at each end, like a scanning laser: rising = beams lift from the floor towards and past
  vertical; falling = they drop from high to the floor. Rig (`SWEEP_SLOTS`): corners first, then a centre pair leaning
  out, then crossing pairs; small phase lags give a slight chase.
- **Motion blur**: up to `SWEEP_MAX_SUBS` (16) sub-frame beams between the previous and current phase, one per
  `SWEEP_BLUR_PX` (4 px) of tip travel. `SWEEP_HEAD` (35 %) of the light is in a thin head at the current position;
  the rest goes to a trail that ramps up towards the head, with each trail beam widened to cover the gap to its neighbour
  (brightness / width, so energy is kept). The haze sheath is drawn only around the head (a smeared sheath turns into a wash).
  With many beams they share light (`(count/3)^−0.35`).

## Look (960×540, software GL, Prodigy palette, real Director, phosphor from the Director in a drop)

`cargo run --release -p osc-render --example phase9b_preview -- <dir> [rising|falling|seq]`

Rising sweep, strength 0.9 (6 beams), 1.0..1.6 s, start reported 60 ms late: at switch-on (strike), 0.2 s, 0.4 s,
17 ms after the end, 50 ms after the end:
![rising](img/phase9b/rising.jpg)

Falling sweep, strength 0.6 (4 beams), 1.0..1.5 s, same moments:
![falling](img/phase9b/falling.jpg)
![strike](img/phase9b/falling-strike.jpg)

Eight consecutive frames (1/60 s apart) of a strength-1 rising whip: the beams fan up, blank at the top and re-enter at
the floor; fast motion smears into arcs in the phosphor:
![whip](img/phase9b/whip-sequence.jpg)

The remaining glow just after the end is the global phosphor (`tau_slow` ≈ 0.25 s in a drop), not the sweep envelope.

## Tests

Director: `no_sweeps_without_sweep_events`, `sweep_snaps_on_and_off_with_the_sound`,
`sweep_direction_follows_rising_and_retriggers`, `sweep_without_an_end_switches_off`, `very_short_sweep_still_flashes`,
`breakdown_sweeps_are_gentler`, `sweeps_are_deterministic_and_stop_on_silence`; `check_ranges` checks off = all zero and
the configured ranges when on; the fuzz test now sends both sweep directions.
Renderer: `sweep_phase_is_continuous_both_ways` (incl. a direction flip), `rising_sweeps_lift_and_falling_sweeps_drop`,
`sweeps_flash_on_and_off_crisply`, `fast_sweeps_smear_into_a_fan`; `phase8_deterministic_and_bounded` covers determinism.

## Tuning

`[director.accents]` (hot-reloadable): `sweep_speed_min/max` (whip rate; 1.0–3.5 cycles per bar — the suggested 6 filled
the whole screen with phosphor at 174 BPM because each cycle is a full scan), `sweep_count_min/max`,
`sweep_intensity_min/max`, `sweep_spread_min/max`, `sweep_build`, `sweep_build_s`, `sweep_max_s`, `sweep_min_on_s`,
`sweep_calm_gain`. Renderer constants in `elements.rs`: `SWEEP_GAIN`, `SWEEP_STRIKE`, `SWEEP_STRIKE_TAU`,
`SWEEP_ATTACK_S`, `SWEEP_RELEASE_S`, `SWEEP_BLANK`, `SWEEP_HEAD`, `SWEEP_BLUR_PX`, `SWEEP_MAX_SUBS`.

What to look for: beams should appear exactly with the riser / dive / whip, travel in its direction, and vanish when it
stops; on a 6-beam riser the screen should not wash out (lower `SWEEP_GAIN` or `sweep_count_max` if it does).

## Spotlights → looking into a lamp; new SpotBeam

User feedback: spotlights were too gentle ("snowflakes on a lens"); wanted brighter, more like looking into a spotlight,
plus a wider, stationary version of the sweep beam.

**Spotlight** (`build_spotlight`): no more large soft pool and haze shafts. Now a tiny **blinding core** (peak
`SPOT_CORE_GAIN` = 12 × beam k, clips to white and drives bloom / halation), a tight lens disc (`SPOT_DISC_R` = 0.18 ×
`spotlights.size` × height), an **anamorphic horizontal streak** (`SPOT_STREAK_*`), **6 starburst spikes** rotated by the
seed (`SPOT_SPIKE_*`), and a faint lens ring (`SPOT_RING_*`). All glare elements taper outwards. Instant attack, then
`exp(−age / spotlights.decay)`; the core dies fastest (`env^1.5`). Still small-area (< 5 % of the height); not a strobe.

![closeup](img/phase9b/spotlight-closeup.jpg)
![spotlights](img/phase9b/spotlights.jpg) (5 spotlights, strength 0.4–1, at 0.1, 0.15, 0.25, 0.4 s after the hits)

**`SpawnKind::SpotBeam`** (new in osc-core; `build_spot_beam`): a wide stationary stage beam from the top (60 %) or a side
edge (20 % each), aimed into the lower-middle of the screen, cone half-angle 0.06–0.14 rad, all from the seed
(`Elements::spot_beam_geometry`; same seed → same beam). Drawn as 7 Gaussian-weighted rays × 12 pieces that widen and
dim along the beam (soft edges, brighter near the source) plus a hot source glint. On at once with a short strike,
holds `BEAM_HOLD_MIN..MAX` (0.15–0.4 s, by strength) with a slight sag, then fades with `BEAM_FADE` (70 ms). Pans at most
`BEAM_PAN` (0.12 rad/s). Brightness: `BEAM_GAIN · beam.k · (0.4 + 0.6·spotlights.intensity) · (0.5 + 0.5·strength)`.

![beams](img/phase9b/spot-beams.jpg) (six SpotBeams at 0.2, 0.45, 0.6 s)

Everything together (spotlights, spot beams, a rising sweep):
![all](img/phase9b/all-together.jpg)

**Director** (`[director.accents]`, `beam_*`): SpotBeams fire for snares ≥ `beam_snare_strength` (0.8), snare
PatternHits ≥ `beam_pattern_strength` (0.6) on a backbeat slot (beats 2 and 4, locked clock; instead of the spotlight),
and Motifs (instead of the motif's spotlight; seed from the motif id). Snare / pattern beams only while the calm mood is
≤ `beam_calm_max` (0.5), so not in breakdowns. Rate limit: one per `beam_gap_beats_idle` → `_busy` (2 → 1 beats) as it
gets busier, stretched by `1 + 2·calm`, hard cap `beam_max_per_s` (2). Seeds: `hash(Beam, stream, 16th slot)` with a
locked clock (same groove slot → same beam). Spotlights stay on the small drums. Strength
`(0.4 + 0.6·s) · accent gain`.

Tests: `strong_snares_and_motifs_fire_spot_beams`, `spot_beam_seeds_are_stable` (director);
`spot_beam_holds_then_fades_and_keeps_its_seed`, `spotlight_core_is_blinding_but_small` (renderer); SpotBeams are also in
the hostile-input and determinism tests.

Integration: `osc-lab direct` doesn't count SpotBeams yet (its per-kind columns list the old kinds).

## Dense scope trace: from a flat blob to a living, ragged trace

User feedback: in dense, equally loud passages (Disconnect) the scope blends into a solid blob with straight edges.

**Cause.** There is no clip in the renderer: the trace is `y · scope.gain`. Disconnect is mastered loud and limited, so every
window's peaks sit at the same level along the whole x axis (in places the master itself clips: the flat lines at the
bottom). The sub trigger is low, so the window is usually the whole 2048-sample buffer (43 ms of a dense mix). With
phosphor persistence, frame after frame of the same-height waveform fills a flat-topped rectangle.

**Fix** (`crates/osc-render/src/trace.rs`, pure and deterministic): `trace_busyness` scores each window 0..1. It needs
many swings (path / 2·peak, `BUSY_LO..HI` = 10..40) **and** flat peaks along x (mean of 24 bin maxima / peak,
`FLAT_LO..HI` = 0.6..0.76). Dynamic or sparse traces score 0 and are drawn as before (Halcyon, Omen, Breathe intros
measure flat 0.55–0.63). When busy:
- the band height varies along x: two slow sines moving with the bar (`BUSY_WOBBLE` ±22 %), so no straight top or bottom edge;
- on hits (beam jitter from onsets / snares, kick chroma, harshness) up to 3 Gaussian **overshoot** bumps
  (`OVERSHOOT_*`, up to +90 %) lift the trace past the band edge; they are re-placed 6× per second and decay with the hit;
- up to 4 thin **escaped fragments** (`FRAG_*`): short pieces of the real trace drawn 1.5–2.3× taller;
- the raw trace dims by `BUSY_DIM` (45 %), and a **smoothed copy** (moving average, `BUSY_SMOOTH_*`) is drawn over it, so
  individual lines stay readable inside the band;
- a **soft knee** (`KNEE` 0.75 → `LIMIT` 0.98 of the half height) keeps overshoots on screen without a hard clip.

Disconnect at 60, 95 and 140 s (`osc-lab render … --no-flash-limit`), before (top) and after (bottom):
![disconnect](img/phase9b/disconnect-before-after.jpg)

Test: `sparse_traces_are_untouched_and_dense_ones_come_alive` (a sine is not busy; limited dense noise is busy, gets
extra lines, leaves the band but stays on screen, has a varying top edge, and is deterministic).
Tuning: `FLAT_LO/HI` and `BUSY_LO/HI` decide what counts as a blob; `BUSY_WOBBLE`, `OVERSHOOT_GAIN` and `FRAG_MAX` decide how
alive it gets.
