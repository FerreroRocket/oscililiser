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

## 15A results
New module `osc-analysis/src/drops.rs`, tunables in `[analysis.impact.drops]`. It works on raw band levels:
- **Cut and slam**: the low end is ≥ 18 dB down over the last 500 ms and gone for ≥ 1.5 beats while the top stays
  loud, then returns at full level. It is a drop if centroid rise, depth of the cut and contrast add up; otherwise
  a hit (`SubReturn` only, for the blinders).
- **Lift**: the low end was thin for most of the last 8 bars and the hit tops all of them by 7 dB.
- No drops in the first 20 bars of a song, and at most one per 8 bars. Every drop also sends `SubReturn`.
- Reported about 65 ms after the hit (60 ms window plus the FFT edge).

The section machine now treats the low end as gone when its raw level is 12 dB under its usual loud end, so `Drop`
ends in dense mixes, and a new drop can restart it. A sub return alone starts a groove, not a drop, except after a
silence. Also fixed: the impact detector subtracted an onset gain that the band levels never contained.

`DropStart` within ±1.5 s of the label (`osc-lab eval-character`), and shown flashes within ±80 ms
(`osc-lab impact`, fresh run):

| Track | tp/fp/fn before | after | impact hits before | after | false flashes before | after |
|---|---|---|---|---|---|---|
| Selecta | 0/1/4 | 4/0/0 | 0/4 | 3/4 | 8 | 12 |
| Disconnect | 0/1/3 | 2/1/1 | 0/3 | 1/3 | 4 | 7 |
| Liqour & Cigarettes | 0/1/4 | 2/1/2 | 5/9 | 5/9 | 6 | 8 |
| Halcyon | 0/0/0 | 0/0/0 | 0/0 | 0/0 | 0 | 0 |
| Breathe | 2/0/0 | 2/0/0 | 1/2 | 1/2 | 5 | 5 |
| Omen | 0/0/2 | 0/2/2 | 0/2 | 0/2 | 0 | 2 |
| Out of Space | 1/5/3 | 4/0/0 | 1/5 | 2/5 | 20 | 19 |
| Thunder | 2/1/1 | 3/1/0 | 0/3 | 0/3 | 14 | 16 |
| **all** | 5/9/17 | 17/5/5 | 7/28 | 12/28 | 57 | 69 |

- Precision 36 % → 77 %, recall 23 % → 77 %.
- Selecta: 54.12, 75.67, 140.39 and 161.98 s (label 162.10). 59.51 and 97.26 s send `SubReturn`.
- The net 12 extra false flashes are +10 downbeat and +1 kick flashes that the Director adds in the bars after any
  drop (they count as false once more than 2 s from a label), +2 impacts and −1 `drop_start`.
- False drops: Disconnect 82.6, Liqour 120.9 and Thunder 36.0 are full bass returning after a breakdown, which looks
  the same as Breathe's drops. Omen 55.1 and 130.5 sit at the start of labelled build-ups.
- Missed: Omen 58.63 and 133.98 (snare roll into a drop no louder than before, the bass gone for under a beat);
  Liqour 88.18 and 165.03 (gaps of about a beat, like that track's groove); Disconnect 106.95 (little brightening).
- Out of Space 279.2 counts for the drop at 280.70 only because of the ±1.5 s window: it is the bass hit before it.
- Sensitivity: 13 thresholds, each ±20 % (tp/fp/fn over all tracks): never below 14/6/8, and Selecta keeps at least
  3 of 4. Most sensitive: `lift_bars` (14/6/8 both ways), `lift_absent` +20 % (14/3/8), `lift_db` +20 % (15/6/7),
  `min_score` (−20 % 18/8/4, +20 % 15/5/7). The other nine stay within 16–18 tp and 4–7 fp.
- The thresholds were chosen on these eight tracks; there is no held-out track.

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

## 15D results: the Oscilliscape
`osc-scape` (pure) does the choreography; `osc-render/src/scape.rs` only projects it into beam segments. Stills in
`docs/img/phase15/`: drop strike, harsh (Selecta), soft (Halcyon), edge mode over grey and white (Selecta).

| Effect | What it does | Driven by | Knob |
|---|---|---|---|
| Orbs (`figure.rs`) | A messy splat of trace (15F): each voice's Lissajous ratios drawn over several passes with drifting phase and overtones, the real wave on both axes, spikes on hits. Each hit (drums) or beat and attack (the rest) throws a new ratio, stretch, size and tangle within 70 ms; floating music changes once a bar over about a second. The same note on the same beat repeats its figure | voice wave, level, onset, pitch, beat | `brightness`, `orb_size` |
| Dance (`dance.rs`) | Stage, ring, wedge, helix, constellation, cluster: a new one every 8 bars (4 when harsh) or with a section. A step per beat, then hold. The louder of vocal and lead comes forward. Settled orbs keep clear of each other on screen (`settle`); only the pre-drop gather and changes of formation overlap | beat clock, sections | `motion` |
| Lightning (`links.rs`) | Up to 3 forked arcs crawl between lively orbs (rise ≥ 0.35 s). A **strike** joins an orb to several others and fades | harshness, density; kick, snare, crash, drop | `lightning` |
| Harmony strands | Standing waves between pitched orbs, node count from the interval (octave 2, fifth 3, fourth 4 …) | pitch, `harmony` | `softness` |
| Ribbons, motes | Filaments along a slow curl flow, drifting specks | flow, breakdowns | `softness` |
| Comets | Thrown orb to orb; coils widen or narrow with the sweep. The same motif id takes the same path | sweeps, motifs, shapes, onsets | (`brightness`) |
| Ground (`ground.rs`) | 25 scope lines; the spectrum rolls to the horizon, hits send rings out, orb light pools | bands, kick, snare | `landscape` |

- **Drop:** tension gathers the orbs; the drop strikes all six from the bass orb and flings them wide, then 0.8 s later
  they take the next formation. `SubReturn` is a smaller one.
- **Harsh ↔ soft** is one slow value (flow, harshness, jitter, density, section). The Director also sets the phosphor by
  it: `tau_slow` 0.08 s (harsh) to 0.6 s (soft). In this style the beam width and bloom do not pump with kicks.
- **No voices** (`valid = false`): `synth.rs` makes stand-ins from `MusicState`. One `if` in `Scape::voices` switches.
- **Colours:** hues spread from the scope colour, pulled towards the palette's own. Amber and mono stay in family. A preset
  colour on Lissajous, Zigzag, SplitLaser, Spotlight, SpotBeam, Lasers or Sweeps sets bass, kick, snare, hats, vocal, lead or pad.
- **Beat flash (15F):** the orbs flash together every second beat (every beat below 100 BPM). It asks the FlashLimiter
  through the same request as a strike; no permit or strobe off means no flash. None while a build
  pulls in, the low end is cut, or a drop's strike is waiting. That strike may wait up to 1 s for a permit.
- **Safety:** a strike lights only in a granted frame and then only fades; strobe off ends it at once (unit tests). Mean
  linear frame luminance over nine 4–12 s clips (default settings): at most 3 rises of ≥ 0.10 in any second, all on
  drops with the strobe. Without strobe flashes the largest frame-to-frame step was about 0.01.
- **Edge mode (`edge.rs`):** the band shows from 86 % of the way out (`crt.wgsl`), so everything runs on a rounded track at
  93.5 %. Small orbs keep one order round the frame and step along it on the beat; formations are spacings, the gather
  bunches them behind the bass, a drop sets them racing and strikes from neighbour to neighbour. Links are drawn in the unrolled
  band and bent round the corners; the ground becomes one scope trace with the hits running along it. Level:
  `show.edge_intensity` (the panel shows it with this style in edge mode). No strobe: largest luminance step 0.002.
- **Cost on the MX450 at 1080p**, real voices (Selecta 72–77 s, Halcyon 60–65 s), 32–66 % CPU load from another build:
  engine 0.5 ms, projector and encoding 1.3–2.0 ms, GPU 7.8–9.2 ms, so 9.6–11.2 ms a frame; stage style in the same
  conditions 11.0–16.5 ms. Analysis (its own thread in the app) adds 0.9 ms in the lab. Under the 12 ms goal, so nothing was cut.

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

**Selecta's labels:** 10 of 10 on the merged branch (7 of 10 before 15A was merged in: both `all` entries and the beat at 75.67 need its
drop events). Merged figures: Selecta 199 lamp flashes/min, 57 % of the time any lamp lit, at most 3 onsets a second; every lamp fires on 12 of 12
drop events (Liqour 9 of 15, Thunder 12 of 14).

**Drop flashes:** `osc-lab impact` gives the same hit counts with and without the busier blinders on seven tracks (Halcyon not run), so
they don't take the budget the labelled drops need. Selecta scores 3 of 4 there: the last flash comes at 161.98 s, 117 ms before the
label at 162.10, just outside the ±80 ms window.

**Render** (65–67 s, 720p, with and without blinders): they add at most 3.7 % of full luminance to the frame mean, with no rise of 10 % or
more. Lamps are small: this measures the frame mean, not the light next to a lamp. Nobody has judged the feel yet.

With both flash limits switched off and the arena rig: Selecta 226 lamp flashes/min, Halcyon 40, still at most 3 onsets a second.

## 15F: user feedback (blinders, orbs)
- **Blinders looked murky.** Their fog glow was marched with a few jittered samples, which showed as a screen of dots over a wide brown
  haze. It is now closed form: smooth, tighter and dimmer, with a brighter middle, a defined rim and crisper star points.
- **Blinder colour:** new element `blinders` in the Colours tab. Unset, it follows the preset's Spotlight colour as before, else
  `show.desk.blinder_color`.
- **Orbs were too much like wire balls:** replaced by the splats above, with a beat flash and shorter afterglow.
- **Flash check** (6-8 s Oscilliscape clips): rises of 0.10 or more in any second, whole frame / worst quarter of the frame: Selecta 1/1, Breathe 0/1,
  Disconnect 2/2, Halcyon 0/0. Blinders on Selecta (arena): run 1/2, all-lamp hit at 97 s 2/3.
- **Cost** at 720p on the MX450: about 8-11 ms a frame, varying from run to run.
