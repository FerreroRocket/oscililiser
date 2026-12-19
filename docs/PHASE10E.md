# Phase 10E: impact flashes and song changes

User feedback (live, sync-out): full-screen flashes miss the big bass hits in Liquor & Cigarettes (it
"does hit it at the start a few times") and some of the subtler Disconnect drops. The user's hypothesis: the
previous song and the silence after it turned the dynamic sensitivity up, and it came down again during L&C.

## Harness: `osc-lab impact`

```
cargo run --release -p osc-lab -- impact [--only name] [--detail] [--sync-ms 120] [--tol-ms 80] [--prefix-s 60] [--gap-s 3]
```

- **Fully live**: one `Analyzer` → one `Director`, unlike `direct --audio`, which takes sections and drops from the annotation.
  - Events are delivered at their report time, minus `D` in sync-out mode (default `D` = 120 ms).
  - States are held back to the frame clock. 60 fps.
- **Two runs per track**:
  - **fresh**;
  - **playlist**: the last 60 s of another track, then 3 s of digital silence, then the track, all through the same Analyzer and Director. The pairs are L&C ← Disconnect, Disconnect ← L&C, Breathe ↔ Thunder, Omen ↔ Out of Space, and Halcyon ← Thunder.
- **Impact moments**: the annotation's `drops`, plus every original label containing "impact", "bass drop", "beat drop", "beat resumes", "bass resumes" or "bass starts again". Labels with "buildup" are skipped. That gives 24 moments; Halcyon has none.
- **Hit**: a *shown* flash starts within ±80 ms of the moment. A shown flash is a new rise of the FlashLimiter's output.
- **False flash**: a shown flash more than 2 s from every labelled moment (impact moments, section starts and all original labels).
- **Diagnostics**:
  - `--detail` prints, for each moment, the flash requests with their source (`FlashSource`: drop_start, sub_return, drop_downbeat, drop_kick, impact), the structural events, and the state and raw sub/bass dB before and after.
  - The playlist run also prints mean |Δ| against the fresh run per 15 s.
  - The Director's new `flash_requests()` exposes the per-frame requests.

## Diagnosis (before)

**L&C: 0/9 fresh, 0/9 playlist.** The 5 flashes it showed were all a drop window at 120.9–126.4 s, which the section machine misread as a drop.

| moment | what the audio does | why no flash |
|---|---|---|
| 44.15 | ~0.3 s gap, then one sub hit at −7 dB (from about −50) | No DropStart or SubReturn. The sub (normalised, with hysteresis) was never "absent" for `sub_return_min_bars` = 2 bars, so the section stayed Groove. |
| 46.79 | 0.3 s of near-total silence, then the sub jumps from −109 to −7 dB and holds | Same: the gap is far shorter than 2 bars. |
| 56.06, 57.81 | stops of 0.8 s and 0.35 s, then the beat resumes | Same. |
| 88.18, 142.99 | one hit, then the low end *drops out* (a breakdown) | Not an upward contrast. The section machine went to Breakdown 0.7 s later, which isn't a flash event. |
| 90.72, 145.62 | the sub returns from silence to −10 dB | Absent less than 2 bars: no SubReturn. Section Breakdown or Drop. |
| 165.03 | a "mini drop": the low end cuts out 0.2 s later | No upward contrast. |

- **Disconnect (0/3).**
  - At 32.42 the low end enters at 31.94 (−45 → −20 dB). A SubReturn fired there, 0.5 s before the label, which is when the drums land.
  - The DropStart flashes at 31.92 and 54.73 come ~0.5 s early. At 55.31 a second, bigger hit is 0.5 s after the first, so a rate limit can't take both.
  - At 106.95 the sub came back too soon to count.
- **The user's hypothesis is only half right.** The playlist runs had the same hit rate as fresh. Mean |Δ| of `loudness.slow`, playlist vs fresh, in L&C:
  - 0.49 for 0–15 s, 0.25 for 15–30 s, and 0.00 from 30 s on;
  - `section` differed for 100 % of the first 15 s.

  The adaptive normalisers *did* carry the old song for about 30 s. They had settled long before 44 s, though. The misses are structural: the only flash paths were DropStart and SubReturn from the section machine, which never sees a short stop, and the drop window.
- **"It hits at the start a few times."** In the playlist run there was a flash at L&C 11.27. The 3 s silence put the section machine into Breakdown, because `had_groove` was carried over from the old song, so the new song's first bass became a DropStart. Halcyon after Thunder likewise got 7 flashes (5 false) at its start, where fresh it gets 0.

## What changed

### 1. Impacts (osc-analysis `impact.rs`, emitted as `SubReturn`)
- **Levels.** All contrasts are relative dB of the raw band levels with the onset gain removed, so they are immune to the 30 s normalisation drift.
  - `L` = sub + bass power. `B` = broadband power.
- **Candidate.** A hop where `L` rises `rise_db` (12) above the power mean of the previous `pre_ms` (350).
- **Judgement**, after `post_ms` (60) of post-hit level. It is an impact if all of these hold:
  - **void** ≥ `min_void_db` (15): post level minus the pre-gap mean; and
  - **contrast** ≥ `min_contrast_db` (6): post level minus the 90th percentile of `L` over `baseline_bars` (2). It must be louder than anything in the last bars, so groove kicks never count, even sparse kicks over silence. Or:
  - **stop** ≥ `min_stop_db` (10), with contrast ≥ −3 dB: the broadband p90 minus the broadband mean in the gap. The whole mix stopped and the beat resumes at full level.
- **Strength** is 0.5..1, from the larger of contrast and stop. It reaches 1 at `extreme_db` (15).
- **Rate limit.** At most one per `min_gap_bars` (2), unless extreme.
- **Time.** The event time is the hit itself (¼ of the FFT window before the hop). The report lag is about 60–70 ms, which sync-out hides.
- No allocation per hop.

### 2. Director (`[director.impact]`)
- **Flash.** A `SubReturn` requests a flash through the FlashLimiter: `flash_level × strength` at the event's own time (no longer snapped to the beat).
- **Rate limit.** At most one per `min_gap_bars` (2), unless strength ≥ `extreme_strength` (0.95).
- **Window.** With strength ≥ `section_strength` (0.9), it re-arms the drop-flash window for `window_bars` (1). That window flashes the downbeat even when the section mood isn't "drop".
- **FlashLimiter.** Every request now goes through one `request_flash()` with a `FlashSource` tag. That function is the only caller of `limiter.request`, and a test enforces this. Rule 6 is unchanged.

### 3. Song changes (`song_change_silence_s` = 1.5 s, analysis and director)
A `Resume` after at least 1.5 s of silence is treated as a possible new song.
- **Analyzer.**
  - The adaptive normalisers (bands, loudness, centroid, rolloff, flatness, width) reset to a cold start, not toward the previous song's range.
  - The section machine and sub presence restart as fresh, and the impact history clears.
  - The onset gain is held for 4 s while loudness re-learns. Without that hold, the first kicks of a silence-then-drop were lost.
- **Same-track check.** The beat clock flywheels through silence. If the first drum hit after the resume lands within 0.08 beat of that grid, the gap was a stop inside the track: the old section state comes back, so the `silence_drop` fixture still gets its DropStart.
- **Director.** The density gate, busyness, drop window, beat hold, merge memory and impact rate limit go back to their start-up state.
- **Quiet intros.** The normalisers recompute every `update_every_hops`, so a loud part after a quiet intro saturates only briefly. The impact contrasts are relative dB anyway.

## Results (default config, sync-out D = 120 ms, 60 fps, 24 moments on 7 tracks)

| | hit ±80 ms fresh | playlist | hit ±150 ms fresh | flashes/min fresh | playlist | false fresh | playlist |
|---|---|---|---|---|---|---|---|
| before | 2/24 (8 %) | 2/24 (8 %) | 4/24 (17 %) | 2.1 | 2.9 | 34 | 45 |
| after | **7/24 (29 %)** | **7/24 (29 %)** | 10/24 (42 %) | 4.1 | 4.0 | 54 | 51 |

Plain live mode (`--sync-ms 0`): from 4/24 before to 7/24 fresh and 6/24 playlist after (the report lag costs one).

Per track, after (fresh / playlist):

| Track | hits | flashes/min | false |
|---|---|---|---|
| Disconnect | 0/3 / 0/3 | 3.6 / 2.9 | 4 / 3 |
| **Liquor & Cigarettes** | **5/9 / 5/9** (was 0/9) | 5.7 / 5.7 | 6 / 6 |
| Halcyon | – | 0.3 / 0.3 (playlist was 1.8) | 0 / 0 (playlist was 5) |
| Breathe | 1/2 / 1/2 | 2.0 / 2.2 | 5 / 5 |
| Omen | 0/2 / 0/2 | 0.3 / 0.6 | 0 / 0 |
| Out of Space | 1/5 / 1/5 | 8.7 / 8.7 | 22 / 23 |
| Thunder | 0/3 / 0/3 | 7.2 / 6.5 | 17 / 14 |

- **Liquor & Cigarettes hits 44.15, 46.79, 56.06, 90.72 and 145.62**, 13–60 ms from the labels, fresh and in a playlist alike.
  - It misses 57.81, where the stop is only 0.35 s and the hit is no louder than the groove.
  - It also misses the three "breakdown / mini drop" labels (88.18, 142.99, 165.03). There the low end *leaves* after one hit, so they aren't upward contrasts.
- **Fresh and playlist now behave the same.** L&C's mean |Δ| for 0–15 s fell from 0.49 to 0.01, and its sections now differ on 24 % of the first 15 s instead of 100 % (a section switch lands a little later, because the tempo was first learned on the old song), and on 0 % after that. Halcyon after Thunder no longer flashes at its start.
- **False flashes.** About two thirds come from drop-window downbeats, the existing behaviour on section drops: by the 2 s rule, bars 2–4 of every drop count as false. The rest come from impacts in the breakbeat tracks (Out of Space 9, Thunder 5), where real stop-and-hit moments aren't labelled.
- **Near misses.** Thunder 86.32 and 215.33 flash 120–160 ms *before* the label, on the first sub hit. Breathe 107.62 flashes 90 ms before. Within ±150 ms the hit rate is 42 %.
- **Disconnect's subtle drops are still missed.**
  - At 32.42 and 55.31 the low end arrives about 0.5 s before the labelled drum entry, and that earlier moment gets the flash.
  - At 106.95 the hit is only about 3 dB above the recent bars.

  Lowering `min_contrast_db` to 2–4 added no hits on the labels and only added false flashes (checked offline on raw.csv).
- **`osc-lab eval`: unchanged.** BPM is within ±1 on 7/7 tracks, and mean beat F is 0.901.

## Tests
- **osc-analysis `impact.rs`:**
  - `stop_then_bass_drop_is_an_impact` (within 30 ms);
  - `steady_groove_has_no_impacts` (including sparse kicks over silence);
  - `impacts_are_rate_limited_unless_extreme`;
  - `reset_needs_a_new_baseline`;
  - `deterministic`.
- **osc-analysis `lib.rs`:**
  - `playlist_matches_fresh_after_a_song_change`: a quiet track after a loud one plus 3 s of silence. Mean |Δ| < 0.05, sections differ < 10 %, and it is at least 2× better than without the song-change handling.
  - `playlist_run_is_deterministic`.
  - `silence_drop_has_a_drop` still passes.
- **osc-director:**
  - `impact_flashes_outside_a_drop`;
  - `impact_flashes_are_rate_limited` (extreme skips the limit; the limiter caps still hold);
  - `flash_limiter_is_the_only_strobe_writer`;
  - `song_change_resets_density_but_a_short_gap_does_not`.
  - The existing fuzz, `flash_limits_cannot_be_bypassed` and `deterministic` tests pass. `SubReturn`, `Silence` and `Resume` are part of their random input.

## Config keys (additive; both tables are optional in user configs)
- `[analysis.impact]`:
  - `enabled`;
  - `rise_db = 12`, `pre_ms = 350`, `post_ms = 60`, `baseline_bars = 2`;
  - `min_void_db = 15`, `min_contrast_db = 6`, `min_stop_db = 10`, `extreme_db = 15`;
  - `min_gap_bars = 2`, `song_change_silence_s = 1.5`.
- `[director.impact]`:
  - `flash_level = 1.0` (0 = no impact flashes);
  - `min_gap_bars = 2`, `extreme_strength = 0.95`;
  - `section_strength = 0.9`, `window_bars = 1`;
  - `song_change_silence_s = 1.5`.

**More impact flashes:** lower `min_contrast_db` or `min_void_db`.
**Fewer:** raise them, or raise `min_gap_bars`.
**No follow-up downbeat flashes after an impact:** set `window_bars = 0`. On the 7 tracks that loses no labelled hit and saves 5 false flashes (54 → 49), but it also drops the downbeat flash on the bar after a big impact.

## What to look and listen for
- **Liquor & Cigarettes.**
  - A full-screen flash on the lone hit at 44.1 and on the massive drop at 46.8, then single flashes where the beat crashes back in at 56.1, 90.7 and 145.6.
  - The same when it follows another song after a gap.
- **Playlists.** The start of a new song after a pause shouldn't flash unless it really opens on a hit.
- **If flashes feel too frequent in the Prodigy breakbeat tracks,** raise `[analysis.impact] min_contrast_db` to 8.
