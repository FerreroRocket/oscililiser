# Phase 15: Selecta drops, busy blinders, Oscilliscape

Requested by the user on 2026-12-22. Three pieces, built in parallel on one contract.

| Stage | What | Owns |
|---|---|---|
| 15A | Drops in loud, dense mixes | `osc-analysis` (`character.rs`, `impact.rs`), `[analysis.sections]`, `[analysis.impact]` |
| 15B | Blinders: runs, beats, all-hits | `osc-show` blinder parts, `flash.rs` chase permit, `[show.desk] blinder_*`, `osc-lab blinders` |
| 15C | Voices for the orbs | `osc-analysis/src/voices.rs`, `[analysis.voices]` |
| 15D | The Oscilliscape | `osc-scape`, `osc-render/src/scape.rs`, `[show.scape]` |
| 15E | Panel card, docs | `osc-panel`, docs |

## 15A: why Selecta's drops were missed
Baseline: 0 of 4 drops. The section machine enters `Drop` at 10.95 s and stays there until 161 s.
- `sub_present` uses levels normalised over 30 s, and takes `max(sub.fast, 0.8 × bass.slow)`. In a mix this
  dense the slow bass never decays below the 0.25 release level during the 0.3–0.6 s cut before a drop, so
  the low end never counts as gone, `SubReturn` can't fire, and `Drop` can't be left or re-entered.
- The impact detector needs +6 dB over the recent bars, or a 10 dB broadband stop. Vocals and effects fill the
  gap at −2 to −5 LUFS, so the mix never "stops", and the drop is no louder than the build.
- What *is* there at every drop: the low end (sub + bass) collapses for 0.2–1 s while the top stays loud, then
  returns at full level with a kick. Often a high centroid (riser, fill, vocal) leads into it.

## 15B: quick blinder runs without breaking rule 6
The limiter allows 3 flashes a second, and blinders get at most 2. That is why they look underused.
Raising the limit is not an option. A **chase** is: the light moves from lamp to lamp on each beat subdivision,
and the next lamp comes up exactly as the last goes down.
- The total blinder light holds steady through a run, so on screen it is one flash onset (when the run starts)
  and then movement, not one flash per step. The start needs a normal permit.
- Every lamp still obeys the per-second limit by itself, so no point on the screen flashes too often. With few
  lamps the run slows down.
- A step that can't hold the total steady (a gap, a new level) is a new onset and needs its own permit.
- Strobe off darkens every blinder at once, as before.

## 15C/15D: Oscilliscape
Seven orbs, one per voice: **bass, kick, snare, hats, vocal, lead (guitar, synth), pad**. Each draws a real XY
trace of its own voice. The voices are estimated in real time with masks and bands. It is not studio stem
separation, so expect bleed.

Data flow: `Analyzer::voices() -> VoiceFrame` → `Director::set_voices` → `osc_scape::Scape` (pure) → `ScapeState`
(3D strokes and glows) → `osc-render/src/scape.rs` → beam segments → phosphor, bloom, CRT.

| Moment | What the scene does |
|---|---|
| Any voice sounds | Its orb swells, its XY figure opens up and turns; silent orbs shrink to a dim ember |
| Kick, snare, hats | The orb punches; a ring runs out over the phosphor ground |
| Harmony (vocal + lead + pad consonant) | Silky strands between those orbs, a standing wave with the interval's node count |
| Sound effect, sweep | An orb is flung along an arc and trails phosphor |
| Harsh passage | Orbs spike and jitter; lightning crawls between the loud ones |
| Drop | Orbs pull in, a strike joins them all to the bass orb, then they burst outward |
| Breakdown | Slow orbits, long trails, drifting motes, ribbons |

Safety: a lightning strike's bright onset needs a FlashLimiter permit. Without one the arc only crawls.

## 15C results
`osc-analysis/src/voices/` splits each hop's audio with a 2048 / 512 stereo STFT and soft masks that sum
to 1 per bin. Tunables: `[analysis.voices]`. Lab: `osc-lab voices <track> --range a..b --out dir`.

- **Cost:** 4–5 % of one core at 48 kHz (`osc-lab voices` on an idle machine: Breathe 4.0 %, Selecta
  4.6 %), nothing when disabled. The lab's figure is wall-clock, so it is only meaningful on an idle machine.
- **Latency:** `VoiceFrame::time` trails `MusicState::time` by 10.7–21 ms (the synthesis uses only the
  newest two hops of each window). Presence takes about 0.5 s to come and go.
- **Synthetic mixes:** energy share in its own voice: bass 1.00, kick 0.57, hats 0.99, vocal 0.90,
  lead 0.75, pad 0.56 (its 220 Hz root also feeds bass).
- **Real tracks:** drum voices flash on every analyser onset; presence drops out in intros and breaks.

Weaknesses: the lead takes most ambiguous mid content (breaks, consonants, stabs), so it is nearly always
present and the vocal orb gets little energy; a vocal without vibrato or syllables reads as lead or pad;
toms and break body split between kick, snare and lead. Nobody has listened to the voices yet: judged by numbers only.

## 15B results
Lab: `osc-lab blinders [--only x] [--steps]`, measured on the drawn light (intensity × luminance), not on what the desk says.

**How it plays.** `osc-show` picks a *run* (one lamp per hit or 8th; five orders), a *beat pattern* (half the lamps, then the
other half, on the kick and snare; the same slot of the bar lights the same half) or rest.
- A run starts when the weighted hit rate is at least `blinder_run_density` and 1.35 × the track's usual rate, so a steady busy
  groove doesn't count. It lasts at most 4 bars.
- A beat pattern needs bass (`blinder_beat_bass`). It starts after a drop, when the bass comes back, or after `blinder_rest_bars`.
- Neither plays in calm music (`blinder_calm_max`). Single accents only play where patterns can't, because an accent would
  use up the flash a run starts with.
- `DropStart` / `SubReturn` light every lamp and end a run. With no flash left in the budget, a running pattern spreads its light over
  all lamps at the same total: all lamps are lit, but dimmer.

**Safety** (`flash.rs`, guarantees 6–8). `FlashLimiter::limit_lamps` sees every lamp's level on every frame.
- The total can't rise more than 10 % above its lowest value since the last granted onset.
- A lamp comes up only with a permit, or in a hand-over that keeps the total within ±10 % of the frame before.
- Each spot gets at most `max_per_second` onsets in a rolling second. Lamps within 8° of each other share a spot, and strobe
  onsets count at every spot (a strobe and a lamp onset within 50 ms count as one there). Runs stop one short of the limit.
- New and stricter: a strobe flash is refused if a lamp's spot has had its share.
- Not covered: glare that overlaps on screen from lamps more than 8° apart.

| Track | Lamp flashes/min, before → after | Runs/min (before: 0) | Any lamp lit | Max flash onsets/s |
|---|---|---|---|---|
| Selecta | 63 → 200 | 5.1 | 10 → 54 % | 3 |
| Disconnect | 64 → 148 | 4.4 | 9 → 42 % | 2 |
| Liqour & Cigarettes | 66 → 216 | 9.2 | 10 → 56 % | 3 |
| Breathe | 49 → 146 | 5.6 | 7 → 50 % | 2 |
| Omen | 40 → 154 | 6.2 | 6 → 44 % | 2 |
| Out of Space | 50 → 172 | 5.6 | 7 → 48 % | 3 |
| Thunder | 61 → 176 | 5.1 | 9 → 54 % | 3 |
| Halcyon | 19 → 47 | 1.8 | 3 → 12 % | 2 |

Runs step 4.8–6.3 times a second, and 99–100 % of steps are within 25 ms of a hit or grid point (before: 92–100 %).

**Selecta's labels:** 7 of 10 on this branch. Both `all` entries (59.46, 97.35) have no drop event here, and the beat at 75.67 starts late for
the same reason. In a trial merge with `phase-15-drops` (335f5de) all ten happen, and flash onsets stay at 3 a second or less.

**Render** (65–67 s, 720p, with and without blinders): they add at most 3.7 % of full luminance to the frame mean, with no rise of 10 % or
more. Lamps are small: this measures the frame mean, not the light next to a lamp. Nobody has judged the feel yet.
