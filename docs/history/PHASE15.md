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

- **Cost:** about 2–3 % of one core at 48 kHz (per-stage timing on a loaded machine: 2.1 % at the 10th
  percentile, 2.9 % median), nothing when disabled. The lab's own CPU line is wall-clock: it is only
  meaningful on an idle machine.
- **Latency:** `VoiceFrame::time` trails `MusicState::time` by 10.7–21 ms (the synthesis uses only the
  newest two hops of each window). Presence takes about 0.5 s to come and go.
- **Synthetic mixes:** energy share in its own voice: bass 1.00, kick 0.57, hats 0.99, vocal 0.90,
  lead 0.75, pad 0.56 (its 220 Hz root also feeds bass).
- **Real tracks:** drum voices flash on every analyser onset; presence drops out in intros and breaks.

Weaknesses: the lead takes most ambiguous mid content (breaks, consonants, stabs), so it is nearly always
present and the vocal orb gets little energy; a vocal without vibrato or syllables reads as lead or pad;
toms and break body split between kick, snare and lead; the level normalisers are not reset on a song
change. Nobody has listened to the voices yet: judged by numbers only.
