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

## 15D results: the Oscilliscape
`osc-scape` (pure) does the choreography; `osc-render/src/scape.rs` only projects it into beam segments. Stills in
`docs/img/phase15/`: drop strike and breakdown (Breathe), harsh (Selecta), soft (Halcyon).

| Effect | What it does | Driven by | Knob |
|---|---|---|---|
| Orbs (`figure.rs`) | Bass: four gimbal rings. Kick: wound coil. Snare: folded rose. Hats: star polygons. Vocal: 3-axis Lissajous. Lead: torus knot. Pad: woven ball. The voice's wave (triggered on a rising crossing, whole periods, mid plus quarter-period/stereo copy) coils along the curve. The same note always draws the same figure; notes morph it | voice wave, level, onset, pitch | `brightness`, `orb_size` |
| Dance (`dance.rs`) | Stage, ring, wedge, helix, constellation, cluster: a new one every 8 bars (4 when harsh) or with a section. A step per beat, then hold. The louder of vocal and lead comes forward. Orbs make way on screen | beat clock, sections | `motion` |
| Lightning (`links.rs`) | Up to 3 forked arcs crawl between lively orbs (rise ≥ 0.35 s). A **strike** joins an orb to several others and fades | harshness, density; kick, snare, crash, drop | `lightning` |
| Harmony strands | Standing waves between pitched orbs, node count from the interval (octave 2, fifth 3, fourth 4 …) | pitch, `harmony` | `softness` |
| Ribbons, motes | Filaments along a slow curl flow, drifting specks | flow, breakdowns | `softness` |
| Comets | Thrown orb to orb; coils widen or narrow with the sweep. The same motif id takes the same path | sweeps, motifs, shapes, onsets | (`brightness`) |
| Ground (`ground.rs`) | 25 scope lines; the spectrum rolls to the horizon, hits send rings out, orb light pools | bands, kick, snare | `landscape` |

- **Drop:** tension gathers the orbs; the drop strikes all six from the bass orb and flings them wide, then 0.8 s later
  they take the next formation. `SubReturn` is a smaller one.
- **Harsh ↔ soft** is one slow value (flow, harshness, jitter, density, section). The Director also sets the phosphor by
  it: `tau_slow` 0.15 s (harsh) to 0.8 s (soft). In this style the beam width and bloom do not pump with kicks.
- **No voices** (`valid = false`): `synth.rs` makes stand-ins from `MusicState`. One `if` in `Scape::voices` switches.
- **Colours:** hues spread from the scope colour, pulled towards the palette's own. Amber and mono stay in family. A preset
  colour on Lissajous, Zigzag, SplitLaser, Spotlight, SpotBeam, Lasers or Sweeps sets bass, kick, snare, hats, vocal, lead or pad.
- **Safety:** a strike lights only in a granted frame and then only fades; strobe off ends it at once (unit tests). Mean
  linear frame luminance over nine 4–12 s clips (default settings): at most 3 rises of ≥ 0.10 in any second, all on
  drops with the strobe. Without strobe flashes the largest frame-to-frame step was about 0.01.
- **Cost on the MX450 at 1080p:** 8–11 ms a frame, geometry and GPU together (stage style: 12 ms). Geometry alone 1.0–1.1 ms.
