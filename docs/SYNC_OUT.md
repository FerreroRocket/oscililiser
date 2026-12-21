# Sync-out mode: zero perceived lag by delaying the audio

The analysis needs time to recognise a sound: about 40 ms for a kick, 90 ms for a motif and 150 ms or
more for a sweep (docs/history/PHASE10A.md). In normal mode the visuals can only react *after* that. In
sync-out mode the **sound** waits instead:

```
apps ──▶ "CABLE Input" (Windows default output) ══ virtual cable ══▶ oscililiser ──┬─▶ analysis (now)
                                                                                  └─▶ delay D ─▶ your speakers
```

oscililiser analyses the audio as soon as it arrives and plays the same audio to your real speakers
`D` milliseconds later (default 120 ms). The visuals run on the clock of what you *hear*. Every
event, slow ones included, is known before you hear it, so it lands exactly on the sound.

> **⚠ If oscililiser stops or crashes, you will hear nothing.** All your sound goes through the app
> while this mode is on. To get it back, click the speaker icon in the taskbar (or go to **Settings →
> System → Sound → Output**) and choose your speakers again. oscililiser never changes the Windows
> default device by itself.

## Setup (once)

1. **Install VB-Audio Virtual Cable.** It's a free driver. Download it from
   <https://vb-audio.com/Cable/> and unzip it. Right-click `VBCABLE_Setup_x64.exe` → **Run as
   administrator** → **Install Driver**, then reboot. You now have two new devices:
   - **"CABLE Input (VB-Audio Virtual Cable)"**, a playback device;
   - **"CABLE Output (VB-Audio Virtual Cable)"**, a recording device.
2. **Find your speakers' name.** Run:
   ```
   cargo run -p osc-app --release -- --list-devices
   ```
   It lists every playback and recording device, and marks the Windows default with `*`. Note a
   part of your speakers' or headphones' name, e.g. `Speakers` or `WH-1000`.
3. **Make the cable the default output.** Go to **Settings → System → Sound → Output** and choose
   **CABLE Input**. From now on you hear nothing until oscililiser is running (next step).

## Run

```
cargo run -p osc-app --release -- --sync-out --output "Speakers"
```

Replace `Speakers` with any part of your device's name; case doesn't matter. Edge mode works too:

```
cargo run -p osc-app --release -- --sync-out --output "Speakers" --edge
```

To make it permanent, set this in `oscililiser.toml`:

```toml
[audio.sync_out]
enabled = true
output_device = "Speakers"
```

The other options are `--capture "<name>"` for the cable (the default `CABLE` matches VB-Cable) and
`--delay 150` for D. When done, switch the Windows output back to your speakers.

At startup the console shows:
- the cable it captures. **"CABLE Output" (recording)** is preferred. **"CABLE Input" (loopback)** is
  used if only that one matches.
- the output device and its buffer;
- `D` and the output latency.

About 20 s later it prints a "settled" line with the measured delay and the clock-drift correction.

### What the startup checks tell you

- **"no audio device matches CABLE"**: the cable isn't installed. The app shows how to install it,
  then runs in normal (undelayed) loopback mode.
- **"Windows' default output is the cable … must play to your REAL speakers"**: you didn't give
  `--output`, and the default is the cable, as it should be. Add `--output "<speakers>"`.
- **"the output device … is the virtual cable itself"**: playing into the cable would loop the audio
  back into the capture. oscililiser refuses. Pick your real speakers.
- **"Windows' default output is "Speakers", not the cable"**: apps still play straight to the
  speakers. You hear them undelayed, and the visualiser sees nothing. Do setup step 3.

## Tuning D

- **`[` / `]`** in the window change D by −/+10 ms and print the new value. In edge mode the overlay
  takes no keys, so type `[` or `]` in the console and press Enter. `]]]` + Enter adds 30 ms.
- Start at 120 ms. That covers kicks, snares, hats and motifs (≤ 90 ms). Sweeps report at a median
  of 150 ms and up to 400 ms. With D = 150–200 ms, most sweeps also land on time. Late events still
  play with a full attack, just late.
- A change of D causes a short dropout. Raising D pauses the sound for that long. Lowering it skips
  ahead, with a 5 ms crossfade.
- The visuals are timed by what you hear: `analysed time + elapsed − D − output latency − audio.latency_offset_ms`.
  The output latency is what Windows reports for the speakers (buffer + device). If the driver reports
  nothing, it's `output_latency_ms`. `↑/↓` (`audio.latency_offset_ms`) still trims by ±10 ms if the
  visuals feel a hair early or late.
- A higher D doesn't make the visuals any slower. It only delays the sound. The cost is that
  everything you hear (system sounds, video) is D behind your actions. For video, most players have
  an audio-delay setting.

## Troubleshooting

| symptom | fix |
|---|---|
| Crackles or dropouts; the console prints "underrun" | Raise D (`]`). Or set `[audio.sync_out] output_buffer_ms = 20` (or 30). Close heavy apps. |
| Bluetooth headphones: the visuals are early | Bluetooth adds 150–250 ms that Windows often doesn't report. Set `output_latency_ms = 200` (then tune with `↑/↓`). |
| No sound at all | Is oscililiser running in sync-out mode? Check that `--output` names your speakers (`--list-devices`). If oscililiser has quit, switch Windows' output back to the speakers. |
| Sound, but the visuals are dead | Windows' default output isn't the cable (see the startup warning), or a different cable was captured. Check `--capture`. |
| Audio sounds doubled or echoed | An app plays to the speakers directly *and* to the cable. Set that app's output to the default (the cable). |
| "skipped ahead" messages | The speakers stalled (e.g. unplugged or switched). It recovers on its own; restart if the device changed. |
| Sound drifts out of sync over time | It shouldn't: the drift correction holds D within ±2 ms. Report the "settled" line. A correction of ±1000 ppm (the limit) means the two devices' clocks are further apart than expected. Raise `max_correction_ppm`. |

## How it works (for developers)

- `osc_audio::sync_out` is portable and unit-tested.
  - A lock-free SPSC `rtrb` ring of raw capture frames sits between the capture callback and the
    playback callback.
  - The capture side stamps `(frames pushed, time)` through a seqlock.
  - The playback side measures the delay of its read position continuously. That is the frames
    captured by now (the push count plus the capture time since the last packet) minus the read
    position, so packet sizes don't add jitter.
  - A PI controller (ω ≈ 0.3 rad/s, ζ ≈ 0.7) acts on the smoothed error. It sets a resampling ratio
    offset of at most ±0.1 %.
  - One interpolation step applies both the drift ratio and any rate conversion:
    - Catmull-Rom when the rates match;
    - a 32-tap Kaiser-windowed sinc when they differ (44.1 ↔ 48 kHz: −95 dB error on a 1 kHz tone).
  - Channels are mapped per frame: mono → all, many → mono (L/R average), otherwise channel by
    channel; extra outputs stay silent.
  - Errors larger than `resync_ms`, and every live change of D, resync at once:
    - too much delay: a raised-cosine crossfade skip;
    - too little: fade out, hold silence until D is buffered, fade back in.
  - An underrun fades out over the frames that are left. A full ring drops new capture frames and
    counts them.
  - Neither callback allocates, locks, logs or blocks.
  - Tests (simulated, independent drifting clocks with ±1 ms callback jitter):
    - D held within ±0.4 ms for 10 minutes at ±200 ppm;
    - a 440 Hz sine stays click-free through the drift correction;
    - underrun, overrun and full-ring recovery;
    - live D changes;
    - 44.1 ↔ 48 kHz conversion;
    - channel maps.
- `osc_audio::devices` chooses the devices and makes the startup checks: cable missing, output is
  the cable (any end of it), output not found. It is pure logic, unit-tested.
- osc-app (`sync.rs`):
  - opens the capture stream: the cable's recording endpoint directly, or the loopback of its
    playback endpoint;
  - feeds the analysis ring and the delay line from the same callback;
  - opens the playback stream. Its output latency is cpal's `playback − callback` timestamp.
- The analysis thread holds each `Snapshot` in a `StateDelay` until it is heard (D + output latency),
  then publishes it with `at` set to the moment it was heard. The frame clock and the continuous
  features (levels, waveform) are the *heard* ones. Events go to the Director at once, D early, and
  the Director's queue fires each one at its `time` (the `Event::time` contract).

Not verified on hardware yet:
- the WASAPI side (`CABLE Output` recording vs `CABLE Input` loopback);
- the timestamps cpal reports for the output latency;
- Fixed output buffer requests.
