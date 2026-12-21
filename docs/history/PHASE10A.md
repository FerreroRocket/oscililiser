# Phase 10A: latency audit and quick wins

Measured with `cargo run --release -p osc-lab -- latency --audio testdata/tracks` (reference tracks +
the synthetic fixtures `click_174`, `jungle_170`, `amen_chopped`, 60 fps simulated frame clock).
Stages that only exist on the Windows laptop (capture, swapchain) are estimates from reading the code
and the cpal 0.18 / wgpu 30 sources; they are marked *est.*

## Latency budget: a kick, from the sound to the visual peak (live, 60 Hz display)

| # | stage | before (ms) | after (ms) | what changed |
|---|---|---:|---:|---|
| 1 | WASAPI loopback capture (shared mode, event-driven; one packet per device period, usually 10 ms) | 5–10 *est.* | 5–10 *est.* | We ask for a `capture_buffer_ms = 5` buffer, falling back to the default if WASAPI refuses it. cpal still calls back once per device period, so in practice this changes little. |
| 2 | Ring drain (the analysis thread polls the `rtrb`) | 0–2 (avg 1) | 0–1 (avg 0.5) | It sleeps 1 ms when the ring is empty, not 2 ms. Every packet is drained as soon as it is seen. |
| 3 | Sub-hop leftover: samples already fed but not yet in a completed hop | 0–5.3 (avg 2.7) | 0 | `Snapshot::at` is back-dated by the leftover samples, so `state.time + at.elapsed()` is the stream time of the newest sample. |
| 4 | **Analysis report lag** (kick, median / p90 / max, reference tracks) | 41.5 / 59.4 / 93.7 | unchanged | This is owned by the analysis side; see below. |
| 5 | Triple buffer + waiting for the next frame to pick up the event | 0–16.7 (avg 8) | 0–8.3 (avg 4) with mailbox at 2× refresh | The frame clock is extrapolated, so the snapshot age itself costs 0. |
| 6 | `Live::next` clock sampled *before* the blocking swapchain acquire | 0–16.7 (avg ~8) *est.* | 0 | `draw` now acquires the image first, then reads the stream clock. |
| 7 | **Director attack**: event → peak of `bass_body` (delivery → peak) | 86 (5 frames; first frame shows 16 %) | 0 (first frame 100 %) | Instant attack on hit-driven springs, and impulses decay *before* this frame's hits. |
| 7b | Renderer attack, late spawns: first frame shows (spotlight / spot beam / laser / zigzag) | 77 / 63 / 81 / 92 % | 96 / 90 / 93 / 96 % | Event scheduling: spawns start at `max(e.time, now − 10 ms)`. Element envelopes now peak at age 0 (before: a 12 ms ramp from 50 %, and the split laser started at 0). |
| 8 | Swapchain: AutoVsync (FIFO) with wgpu's default `desired_maximum_frame_latency = 2`, plus DWM composition | 33–50 *est.* | 17–25 *est.* (mailbox) / 25–33 (FIFO-relaxed or FIFO fallback, latency 1) | `display.present_mode = "low_latency"`: mailbox, else FIFO-relaxed, else vsync. `display.frame_latency = 1`. In mailbox mode the loop paces itself at `display.max_fps`, which defaults to 2× the refresh rate. |
| 9 | Display scan-out + panel | 5–15 *est.* | 5–15 *est.* | — |
| | **Total, kick → bass-body peak on glass** | **≈ 180–250** | **≈ 75–110** | |
| | **Total, kick → spawned element on glass** | ≈ 95–150, attack partly skipped | ≈ 75–110, attack intact | |

Loopback taps the mix *before* the endpoint's own output buffer, so the audio you hear lags the captured samples. In shared mode that is ~10–30 ms; over Bluetooth it is 150–250 ms. That offsets part of the total above. So on wired speakers the perceived lag after this phase is about **50–90 ms**, and most of it is analysis (stage 4) plus present (stage 8). `audio.latency_offset_ms` stays at 0 by default. It is only for *adding* delay, e.g. for Bluetooth.

### Analysis report lag per event kind (stream time of the emitting hop − `event.time`)

Reference tracks, all 7 pooled:

| kind | n | median ms | p90 ms | max ms |
|---|---:|---:|---:|---:|
| kick | 2704 | 41.5 | 59.4 | 93.7 |
| snare | 1841 | 46.1 | 46.1 | 46.1 |
| hat | 1114 | 48.5 | 48.5 | 48.5 |
| onset | 301 | 41.7 | 41.7 | 41.7 |
| pattern_hit | 2143 | 37.7 | 40.1 | 40.8 |
| motif | 256 | 87.9 | 87.9 | 89.1 |
| sweep_start | 237 | 149.3 | 325.3 | 394.7 |
| sweep_end | 237 | 81.3 | 85.3 | 85.3 |
| drop_start / sub_return | 13 / 13 | 63.9 | 64.0 | 64.0 |
| silence | 6 | 505 | 505 | 505 (by design: `silence_hold_s`) |

Kick medians per track range from 38 ms (Disconnect) to 53 ms (Halcyon).

Synthetic fixtures. Here the true onset is known:

| kind | report lag median / p90 / max | report time − TRUE onset, median / p90 | `event.time` error, median / p90 |
|---|---|---|---|
| kick | 38.1 / 48.8 / 54.1 | 37.8 / 56.0 | +1.0 / +5.0 |
| snare | 42.4 / 42.4 / 42.4 | 43.0 / 45.3 | +0.7 / +2.9 |
| hat | 44.5 / 44.5 / 44.5 | 44.4 / 47.1 | −0.1 / +2.6 |
| onset | 38.4 / 38.4 / 38.4 | 37.4 / 39.5 | −0.9 / +1.1 |

`event.time` is well calibrated (within a few ms of the true hit), so the delay calibration is applied once, in the analyser, and not again anywhere downstream. The frame clock (`Live::next`) runs on the un-delayed `MusicState::time` (the newest analysed sample). The Director compares `event.time` against it and never subtracts a detector delay itself.

### Director + renderer attack lag (`osc-lab latency`, 60 fps; a hit delivered at its median report lag)

| response | before: hit → peak ms / first-frame % | after |
|---|---|---|
| kick → bass_body.scale_pulse (drop) | 127.2 / 16 % | 43.8 / 100 % |
| kick → bass_body.chroma_kick (drop) | 127.2 / 16 % | 43.8 / 100 % |
| kick → flare (drop) | 43.8 / 99 % | 43.8 / 97 % |
| kick → strobe (drop, unlocked clock) | 43.8 / 100 % | 43.8 / 100 % |
| ghost snare → spotlight | 60.5 / 77 % | 60.5 / 96 % |
| snare → zigzag | 60.5 / 92 % | 60.5 / 96 % |
| strong snare → spot beam | 60.5 / 63 % | 60.5 / 90 % |
| hat → laser | 60.5 / 81 % | 60.5 / 93 % |

"Hit → peak" is the report lag plus the wait for the next 60 fps frame. With zero report lag, i.e. the Director and renderer alone, every response now peaks in the frame that delivers it (10.5 ms = frame quantisation). Before, `bass_body` took 93.8 ms, and flare, zigzag and laser took 27 ms. The few percent still missing is the 10 ms `late_grace_ms`. Set it to 0 for exactly 100 %.

## What changed

- **Event scheduling** (osc-director, the `Event::time` contract). Incoming events go into a queue. Each frame, the events whose `time` ≤ the frame time fire, in time order. Future events (lookahead, predictions) wait. The queue holds at most 512 events and drops anything more than 2 s ahead. It is cleared on a seek-back reset. A late event fires now, and its spawns start at `max(e.time, now − director.late_grace_ms)` (default 10 ms). Slot, seed and rate-limit decisions still use the true `e.time`. Strobe requests keep `at: e.time`: the FlashLimiter fires due requests at once, and all its limits still apply.
- **Instant attacks** (`director.instant_attack = true`): `SpringBank::hit` jumps up at once and springs only on release. It is used for beam width and jitter, scope thickness, zigzag and laser intensity, all four `bass_body` fields, and bloom. Kick, snare, hat and drop impulses now decay *before* this frame's hits raise them, so a hit shows at full strength in its own frame.
- **Renderer**: one `Elements::envelope` (public, so the harness uses the real one). Every spawn kind peaks at age 0. New test `every_spawn_attacks_within_one_frame`.
- **App** (osc-app):
  - The capture buffer request (`audio.capture_buffer_ms`) falls back to the default if refused.
  - The analysis thread polls every 1 ms.
  - The snapshot time base is back-dated by the leftover sub-hop samples.
  - The stream clock is sampled *after* the swapchain acquire.
  - `display.present_mode = "low_latency"` (mailbox → FIFO-relaxed → vsync), `display.frame_latency = 1`, and `display.max_fps` (0 = 2× refresh) pacing in mailbox mode.
  - All of this applies in both the window and edge mode.
- **osc-lab latency**: the measuring harness above.

New config keys (additive), all in `config/default.toml`: `audio.capture_buffer_ms`, `director.late_grace_ms`, `director.instant_attack`, `display.present_mode`, `display.frame_latency`, `display.max_fps`.

## Left for the analysis side (osc-analysis, read-only here)

The onset report lag of about 42–48 ms breaks down like this for a snare: 15.7 ms detection offset (2048-pt window), plus 5.3 ms (one hop of look-ahead for the local maximum), plus **26.7 ms** of ownership wait (`coincidence_ms = 25` rounded up to 5 hops). The detector waits the full ±25 ms window before it decides who owns a hit.

1. **Decide ownership early.** The biggest single win, ~15–20 ms for every percussive event. Emit a candidate as soon as its dominance can no longer be beaten. For example, after 1–2 hops, emit if its dominance is ≥ k× every rival's so far, or if the rivals are below threshold. Wait the full window only for close calls. Hats and snares see their high-frequency attack *first*, so they rarely need the forward half of the window. A kick needs its broadband corroboration, which comes at its click, i.e. before or at the low-end peak.
2. **Kick back-dating** (`KICK_MAX_BACKDATE_S = 60 ms`) makes the kick's report lag vary (p90 59 ms, max 94 ms). The event time is right, but the report comes late when the low end builds slowly (Halcyon median 53 ms). A short-window (512-pt) low-band transient detector would report the click earlier.
3. **Window centre.** The 2048-pt Hann window puts the attack ~11–18 ms late, by its energy centre. A 512- or 1024-pt "attack" FFT just for the onset flux, every hop, would cut that to ~3–5 ms. The long FFT would stay for the spectral features.
4. **Slow kinds.** `motif` (88 ms), `sweep_start` (median 149 ms, max 395 ms) and `drop_start`/`sub_return` (64 ms) are inherently late. With the queue they now keep their attack, but they still land late. These are the case for 10B sync-out mode, where the audio is delayed by D ≥ 150 ms and every event is scheduled at its true `time`.

## What to look and listen for (feel)

- Kicks should "punch" the bass body and beam width in the same frame you hear them, with no swell. If that is too harsh, set `director.instant_attack = false` (the pre-10A behaviour).
- Spotlights, spot beams and zigzags should appear at full brightness, not half-faded.
- If the visuals now feel *early* on wired speakers, the loopback is ahead of the speaker. Add `audio.latency_offset_ms = 10..30`. On Bluetooth use 150–250 as before.
- Mailbox mode renders at 2× the refresh rate. If the laptop runs hot, set `display.max_fps = 60`, or `display.present_mode = "vsync"` (frame latency 1 still applies).
- The console prints the chosen present mode and capture buffer at start-up. Please report these lines from the laptop, because they are the *est.* rows above.
