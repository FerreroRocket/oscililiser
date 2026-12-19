# Phase 10: tight sync, density, shape recognition

User feedback after testing Phase 9 live:
- The visuals lag the music, enough to feel sluggish. Effects feel random, probably because they arrive late.
- It is worse on dense tracks (Breathe, Disconnect) and better on sparse ones (Halcyon), but the lag is there everywhere.
- Ideas from the user:
  - Recognise sounds by the shape of their spectrogram, so the same sound is matched at another pitch or speed.
  - If analysis can't be made faster, delay the audio itself through a virtual output so it lines up with the visuals.

## Diagnosis (to be confirmed with measurements in 10A)
The latency in the live chain adds up from several places:
1. **Capture:** the WASAPI loopback buffer.
2. **Ring buffer** to the analysis thread.
3. **Analysis:** the FFT window (2048 samples ≈ 43 ms; its energy centre lags about 21 ms) and onset peak-picking.
   Some events are reported much later:
   - PatternHit: 35 ms.
   - Motif: 100–150 ms.
   - SweepStart: a median of 150 ms, and up to 400 ms.
4. **Director springs:** they smooth attacks, so a hit's peak arrives late.
5. **Late spawns:** spawns are stamped `at: e.time`. When an event arrives late, the renderer draws it as though it started in the past. **The attack has already been skipped**, so the hit looks soft and random rather than punchy.
6. **Presentation:** vsync with wgpu's default frame latency (2 frames) adds about 30–50 ms, plus the display.

**Dense tracks are worse** because more onsets compete. The accents fire on hits that aren't the groove's main hits, so they read as random even when on time.

## The fix, in two parts
- **(a)** Make every stage as fast as it can be, and never skip an attack.
- **(b)** Optional **sync-out mode**. Windows plays to a virtual cable, and the app plays the audio on to the real speakers delayed by D ≈ 80–150 ms. The analysis is then D ahead of what you hear. Every event, including slow ones (sweeps, shapes), is scheduled at its true `time` and lands exactly on the sound. Latency is effectively zero, and recognisers can look at the whole sound before it is heard.

## Stages and agents

### Stage 1 (parallel)
**10A: latency audit and quick wins.** Owns osc-app, osc-audio, osc-render presentation and the event timing in osc-director.
- Add a measuring harness in osc-lab. It reports, per event kind, the report lag (stream time of the report − event time), the director's attack lag, and the expected render/present lag.
- Quick wins:
  - small capture buffer;
  - `desired_maximum_frame_latency = 1`, with low-latency present (Mailbox/FifoRelaxed when available);
  - director attacks that are instant, with no spring on the rise.
- **Event scheduling** (contract in event.rs): queue events until the frame clock reaches `time`. A late event spawns at `now` with its full attack.

**10C: shape recognition.** Owns osc-analysis and the osc-lab eval.
- A log-frequency spectrogram, with sound events segmented at onsets.
- Each segment gets a pitch- and speed-invariant descriptor:
  - its contour relative to its own start, time-normalised;
  - its envelope shape;
  - its spectral-tilt profile.
- Online clustering emits `Shape { id, contour }` (the contract is in event.rs). It replaces Motif where it is better.
- Evaluate against the user's repeat-sound labels: Motif got 2/42.

### Stage 2 (parallel, after Stage 1 is merged)
**10B: sync-out mode** (`--sync-out` / `[audio.sync_out]`). Owns osc-audio and osc-app.
- **Input:** capture from a chosen device. This is the loopback of a virtual cable (VB-Audio Cable) set as Windows' default output.
- **Output:** play to the chosen real device through a delay line of D ms, with clock-drift correction (a tiny adaptive resample).
- Visuals run at analysis time − D + render lag, so they land exactly on the sound.
- Includes a device picker, a setup guide, and a safe fallback if the cable is missing.

**10D: density and prediction.** Owns osc-director and osc-analysis pattern.rs.
- Busyness-adaptive gates for accents. In dense music only strong, on-grid hits fire them.
- Beat-grid priority (kick/snare on the grid beats scattered hits).
- Fewer simultaneous accents.
- Predictive firing of high-confidence pattern slots *at* the slot time, without waiting `decide_ms`.
- New metric in `osc-lab direct`: the share of accents within ±30 ms of a grid slot, and accents per minute per track.

### Stage 3: integration (me)
Merge, check the whole chain, and deliver to the laptop with a test checklist.

## 10C results (shape recognition, `crates/osc-analysis/src/shape.rs`, `osc-lab eval-shapes`)
- Method: 1/8-octave log spectrogram (60 Hz–12 kHz) from the main FFT; segments at the analyser's onsets plus
  its own log-spectral-flux onsets (the drum-tuned streams miss tonal attacks); foreground = power above the
  per-bin median of the 0.5 s before the onset (and above what was sounding just before it); descriptor =
  dominant-peak (or centroid) contour relative to its start, envelope and ±3-octave profile around the dominant,
  16 points each; small-band DTW distance; online leader clustering (≤64 candidates, 32 ids, 3 occurrences);
  early prefix match against stretched templates (7 speed factors) with an ambiguity margin. Config: `[analysis.shapes]`.
- Synthetic tests pass (peows at 3 pitches × 2 speeds → one id, Falling; wops → another id, Dip; steady tone flat/none;
  plain kicks none; deterministic).
- Reference tracks (default config): 12.5 shapes/min; on the 42 repeat-sound labels recall 8/42 (19%) vs 19%
  expected by chance at that event rate, same-id agreement 1/6 pairs (chance 15%). Motif: 4/42 (chance 13%).
  **Not clearly better than Motif on the labels; don't switch the director yet.** Spot checks: some clusters are
  coherent (Thunder id 0, a repeated falling bass sweep; the Out of Space two-note stab is most of its id 0),
  others mix unrelated sounds or kick tails. Report lag median 221 ms, p90 363 ms, max 627 ms (sounds up to
  `max_dur_s` = 0.6 s are reported when they end unless matched early).
