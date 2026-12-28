# oscililiser — Master Plan

## 1. The core idea in one paragraph
Three decoupled loops. **Capture** grabs whatever Windows is playing (WASAPI loopback).
**Analysis** turns sound into an understanding of the music: a `MusicState` at about 190 updates per second,
covering continuous parameters plus discrete events across five time scales.
**Render** runs at monitor refresh. A *Director* maps that understanding onto visual intent, and a physically
inspired beam/phosphor renderer draws it so it looks like light on glass, not flat 2D vectors.
Analysis and Director are pure functions, so Claude can test them offline against WAV files without hearing anything.

```
 WASAPI loopback ─► [rtrb ring] ─► Analysis thread ─► [triple buffer] ─► Render thread @ vsync
  (cpal, 48k f32)                  hop 256 @ 48k       MusicState          Director → SceneParams
                                   ≈5.3 ms / frame     + Event queue       Beam/phosphor → bloom → CRT
```

Latency budget (audio to photon): capture ≤10 ms, analysis ≤6 ms, render ≤1 frame.
The beat-phase predictor lets kick- and drop-locked visuals fire *on* the beat despite the remaining latency.
A user "latency offset" slider covers Bluetooth headphones etc.

---

## 2. The analysis backbone (the "understanding")

### 2.1 Time scales
Every feature exists on several time scales. "Understanding the music" mostly means relating them:

| Scale | Window | Used for |
|---|---|---|
| Instant | 5–20 ms | transients, laser flicks, beam jitter |
| Beat | ~0.35 s (170 BPM) | kick/snare pulses, zigzag triggers |
| Bar | ~1.4 s | repetition, groove pattern |
| Phrase | 8–16 bars | build-ups, tension, breakdowns |
| Section | 30 s + | adaptive normalisation, "is this a drop?" baseline |

Each continuous feature gets `value`, `fast` env (attack ~5 ms / release ~60 ms), `slow` env (~1 s),
and `delta = fast − slow`, which flags "something new happening". This one pattern gives a lot of musical awareness for free.

### 2.2 Front end
- Mono mix plus Mid/Side. 2048-point FFT, Hann window, hop 256 (at 48 kHz). A second 8192-point FFT every 4th hop for bass pitch resolution.
- Log-frequency bands (frequencies in Hz):
  `sub 20–60`, `bass 60–150`, `lowmid 150–400`, `mid 400–2k`, `highmid 2k–6k`, `presence 6k–12k`, `air 12k+`.
- Adaptive normalisation per feature: running 5th/95th percentile over ~30 s (P² estimator or a decimated histogram).
  *As built (Phase 2):* exact percentiles of a ring of the last ~30 s, recomputed every 16 hops
  (`select_nth_unstable`, 0.7 % of a core in total for the whole front end). Levels are anchored at the top
  (95th percentile ↦ 1, a steady signal reads ≈1); values below an absolute digital-silence floor
  or more than `span_db` below the learned top read 0 and are not learned, so a quieter master gives the
  same output. Ratios (flatness, width) keep 0 ↦ 0. Nothing is learned while silent.

### 2.3 Feature catalogue (the `MusicState` contract)

**Energy and tone**
- `bands[7]`: normalised energy with fast/slow/delta.
- `loudness`: short-term, roughly LUFS-weighted.
- `sub_pitch_hz`, `sub_pitch_conf`: bass fundamental from the 8192 FFT (harmonic-sum) plus low-passed autocorrelation.
  This tracks reese and 808 glides, which bend the scope trace.
- `centroid`, `rolloff`, `flatness`: brightness, and noise versus tone.
- `stereo_width`: Side/Mid energy ratio; spreads visuals horizontally.

**Rhythm**
- Onsets per stream using spectral flux with an adaptive threshold (median + k·MAD over ~0.5 s):
  `kick` (sub+bass, sharp attack), `snare` (lowmid body + highmid noise), `hat` (presence/air), `broadband`.
  Each produces an `Event { kind, strength, time }`.
  *As built (Phase 2):* flux is computed on ⅓-octave groups of `ln(1 + λ·g·|X|)`, where `g` scales the
  music's adaptive loudness top to `reference_lufs`, so detection doesn't depend on mastering level.
  Kick = bass-band level rise × sub+bass share of the new power × breadth², where breadth is the
  fraction of low ⅓-octave groups with headroom that rose (a kick lifts the whole low end; a bass note
  only its partials); kicks are dated from the start of their rise. Snare = √(lowmid·highmid flux) ×
  their share; hat = presence+air flux × √share; broadband = mean band flux. Threshold = max(median +
  k·MAD, rel·median, `threshold_mean_ratio`·mean, floor, fraction of the stream's p99, decaying mask of
  recent peaks). The mean term matters on dense mixes, where median and MAD of the rectified flux are ≈0.
  FFT and hop sizes are for 48 kHz and scale by the nearest power of two of sr/48k. One hit lifts
  several streams, so each candidate waits `coincidence_ms` and is kept only if its stream owns the
  largest share of new power in that window. Event times are corrected per stream for the window lag
  (measured on fixtures) and land within one hop of the truth. Known limits: 32nd-note snare rolls are
  partly missed, and a kick tail beating against a sustained sub gives extra kicks (see `tests/fixtures.rs`).
  *On reference tracks (Phase 2b):* with no per-hit truth, onsets are scored by alignment to the
  annotated tempo's 16th-note grid. Snares and hats align 70–100 %. Kicks align 43–74 % (random would
  be ≈35 %) and trail the grid by 10–25 ms on modern productions, whose low end builds after the
  click. Recall on dense breakbeats is moderate, especially for hats; the continuous `onset_*`
  strengths still carry those hits.
  `sub_pitch_hz` reports the lowest periodic component. With no bassline that can be a drum body (a kick
  sweep or snare tone), which is still the right period for the scope trigger.
- `tempo_bpm`, `tempo_conf`: autocorrelation of the onset envelope, then a comb-filter bank with **genre priors**.
  Prefer 160–180 for DnB and jungle, 125–150 for rave and hardcore. Resolve 85↔170 halving and doubling explicitly; jungle is often *felt* at half time.
- `beat_phase` (0..1) and `bar_phase` (0..1) from a PLL that locks to kick and snare onsets. It keeps running through breakdowns (flywheel) with decaying confidence.
- `downbeat_conf`: kick-on-1 plus snare-on-2/4 template (also the half-time jungle template).
  *As built (Phase 3, `rhythm.rs`):* the onset envelope is each stream's ODF over its typical peak,
  weighted (`envelope_weights`). Every `update_every_s` its autocorrelation over `window_s` is scored by
  a comb (lags L..4L) across `min_bpm..max_bpm` in 0.05 BPM steps, times the genre priors. Estimator
  confidence = peakiness × periodicity (comb value / `full_periodicity`), so a sparse intro or a
  build-up's noise counts for little. Scores go into a **tempo memory** (confidence-weighted average
  over `memory_s`), and the best tempo is picked from the memory. Explicit octave handling: the double
  of the best wins when it scores ≥ `double_preference` of the best (a half-time groove reports its
  tactus with `half_time`, not half tempo), and any other octave or unrelated tempo must beat the
  current one by `octave_switch_ratio` for `octave_hold_updates` estimates. The PLL acquires its phase by
  folding `acquire_s` of envelope over the period, then each kick/snare (hats at `hat_weight`) within
  `capture_window` corrects phase and period. A **half-beat hypothesis** runs beside it: kick/snare
  evidence on the beat vs on the half-beat (snares weighted `snare_beat_weight`). When the off-beat wins
  by `offbeat_switch_ratio`, the clock shifts half a period. Without this, an off-beat bassline read as
  kicks (Orbital – Halcyon) holds the PLL on the off-beat, since the true beats sit outside its capture
  window. While nothing locks, the clock flywheels and its lock decays with `flywheel_decay_s`;
  `tempo_conf` = √(estimator confidence × lock). Downbeats: kicks/snares within 0.12 beat of a beat
  accumulate per bar position (decaying over `downbeat_memory_bars`), and the standard and half-time
  templates (half-time scaled by 0.7, since a standard bar with a weak 2 or 4 looks half-time) are
  scored at each offset with 1.25× hysteresis. `beats_per_bar` must be 4.
  *Results (`osc-lab eval`):* every fixture is within ±0.15 BPM with beat F ≥ 0.98; `halftime_174`
  reads 174 with `half_time`. On the 7 reference tracks: 7/7 within ±1 BPM (median error ≤ 0.12),
  no octave errors, mean beat F 0.90 against a fitted reference grid (no annotated downbeats yet).
  Known limits: the first ~20 s while the tempo memory fills, and on 8th-note drum patterns the
  on/off-beat choice is ambiguous to both the tracker and the fitted reference (Out of Space 25–65 s).
  The estimate costs ~3 ms every 0.5 s on the analysis thread (mean per hop 37 → 70 µs).

**Character (the user-specified "feel" parameters)**
- `jitter` (0..1), "it feels jittery". Combines:
  inter-onset-interval entropy, onset density per beat, the fraction of onsets off the 16th grid (chopped breaks, ghost notes),
  and short-term flux variance. Amen-break edits score high.
- `flow` (0..1), "it flows". Combines:
  spectral stability (low frame-to-frame cosine distance), high sustained-energy ratio (pads, reese drones), low onset density, smooth sub-pitch glides.
  `flow` and `jitter` are computed independently and are *not* forced to sum to 1; music can be both (a rolling bassline under chopped drums).
- `harshness` (0..1): flatness in highmid and presence, a sensory-roughness proxy (beating between strong partials 20–150 Hz apart),
  crest-factor collapse (heavy distortion or limiting), and presence/mid energy ratio. Hoover synths and distorted 303s score high.
- `repetition` (0..1) and `novelty` (0..1): a beat-synchronous feature vector (band energies, chroma-lite, onset pattern) compared
  against a ring buffer of the last 32 bars. High similarity to bar N−1, N−2, N−4 means a loop is repeating.
  A Foote-style checkerboard novelty on the self-similarity matrix gives `novelty` spikes at section changes.
- `tension` (0..1): rising slope of energy and high-band centroid over a phrase (filter sweeps, risers), snare-roll density increase,
  and sub energy *absent* while everything else rises.
- `section`: enum {Intro, Groove, Breakdown, BuildUp, Drop, Outro} from a small state machine over tension, sub presence and novelty.

**Events** (queued, timestamped, with strength): `Kick, Snare, Hat, Crash, DropStart, BreakdownStart, BuildUpStart, SectionChange,
SubReturn` (sub comes back after ≥2 bars away, or since Phase 10E an impact: the low end jumps well above the recent bars after a short gap; usually *the* moment), and `Silence/Resume`.

### 2.4 Interpolation and anticipation
- The render side holds the two most recent analysis states and interpolates by timestamp, so motion is smooth at 144 Hz+.
- A per-parameter critically damped spring (mass-spring smoothing) replaces naive lerp. Each visual parameter gets its own stiffness from config: lasers snappy, glow slow.
- Beat-locked visuals use the **predicted** beat time from the PLL (`next_beat_at`), not the onset. Strobes therefore land on the beat even with latency.
- A confidence-gating rule applies everywhere: when `tempo_conf` is low, beat-locked behaviour fades into purely reactive behaviour, instead of confidently doing the wrong thing.

### 2.5 Validation data
- **Synthetic fixtures** (generated in tests): a 174 BPM click track, a kick+snare jungle pattern, an amen-like chopped pattern with known IOIs,
  a sine sub gliding 40→80 Hz, a white-noise riser, and a 2-bar silence followed by a sub drop. Each has exact expected outputs.
- **Reference tracks** (the user supplies 10–20 WAV or FLAC files in `testdata/tracks/`, gitignored) with hand annotations in
  `testdata/annotations/<name>.toml`: BPM, drop timestamps, breakdown ranges, and a subjective 1–5 for jitter, flow and harshness per section.
  `osc-lab eval` prints the error table. This is the regression suite for "does it understand the music".

### 2.6 The frozen contract (`osc-core`, since Phase 1)
The types below are **frozen**: Track A (analysis) and Track B (renderer) build against them in parallel.
Field-level docs (units, ranges) live in the source; this is the map.

| Type | Where | What |
|---|---|---|
| `MusicState` | `osc-core/src/music.rs` | One per hop. Every §2.3 feature. Continuous features are `Envelope { value, fast, slow, delta }`; plus `onsets` (per-stream strength), tempo/PLL fields incl. `half_time` and `next_beat_at`, `section` + `section_time`, `silent`. Flat CSV encoding via `column_names` / `write_row` / `from_row` (91 columns, order frozen). |
| `Event`, `EventKind` | `osc-core/src/event.rs` | `{ kind, strength 0..1, time }`. Kinds: Kick, Snare, Hat, Onset (other broadband), Crash, DropStart, BreakdownStart, BuildUpStart, SectionChange{from,to}, SubReturn, Silence, Resume. |
| `Section` | `music.rs` | Intro, Groove, Breakdown, BuildUp, Drop, Outro. |
| `Waveform` | `osc-core/src/waveform.rs` | Latest 2048 raw L/R frames for the scope and XY traces (`Analyzer::waveform()`). |
| `SceneParams` | `osc-core/src/scene.rs` | Director → renderer, one per frame: moods, palette colours, gated `BeatClock`, phosphor, beam, one struct per §3.2 element (scope, lissajous, zigzag, lasers, strobe [post-FlashLimiter], bass_body, harsh, echo), post/CRT strengths, and one-shot `spawns`. |
| `ColorConfig`, `SceneColors`, `Spawn::color` | `osc-core/src/color.rs`, `scene.rs` | Phase 13 colour presets (`[color]`, `[color.presets.<name>]`: element colours, scope gradient, colour cycle, sound-colour rules; validated in `Config::validate` with exact paths). The Director resolves them every frame into `SceneParams::scene_colors` (linear RGB per `ElementSlot`, scope gradient stops + mode, scope tint, and the additive `varied` bitmask that keeps the built-in per-spawn colour variety of spotlights, spot beams and sweeps) and colours rule-matched spawns via `Spawn::color`. The renderer draws only from `scene_colors` (not `colors`). Helpers: `gradient_at`, `rotate_hue`, `mix_rgb`, `SoundClass::matches`, `ElementSlot::name`/`bit`. See docs/history/PHASE13.md. |
| `Config` | `osc-core/src/config.rs` + `config/default.toml` | **Additive**: new keys allowed (also added to default.toml), existing keys keep their meaning. No numbers in code; `deny_unknown_fields` everywhere. |

Time base: all times are **stream time** in seconds (input frames consumed / sample rate), never wall-clock.
`Analyzer::new(sample_rate, &Config)` and `process(&[f32] stereo interleaved) -> (MusicState, Vec<Event>)`; results never depend on block size.
Changing a frozen type needs a prominent PR note, an update to this section, and a rebase of every in-flight track.

---

## 3. The visual system (the "feel")

### 3.1 Rendering philosophy: light, not shapes
Everything is drawn into an **HDR float accumulation buffer as emitted light**, then tone-mapped. This is what makes it look real.
- **Beam model:** traces are line segments drawn as Gaussian-profile quads. A real scope beam's brightness is inversely proportional
  to its speed, so fast swings are faint and turning points blaze. Per-segment intensity is `k / max(seg_len, ε)`, with additive blending.
- **Phosphor persistence:** the accumulation buffer decays each frame (`exp(−dt/τ)`), with τ driven by `flow`:
  long trails when flowing, crisp short ones when jittery. Optional two-component decay (fast blue flash plus slow green tail, like P7 phosphor).
- **Bloom:** a 6–8 level mip-chain downsample/upsample bloom; a wide, soft halo is the "soft glow".
- **CRT post:** barrel curvature, scanlines, faint shadow mask or aperture grille, halation (glass-scattered glow), vignette,
  temporal grain, slight chromatic aberration that grows with bass hits. Every element has a strength in config.
- **Haze/volumetrics** for lasers: a screen-space fake fog with beams as light sources, plus light streaks and flares on high-intensity hits.

### 3.2 Visual elements (the "instruments")
| Element | Driven by | Behaviour |
|---|---|---|
| **Scope trace** | raw waveform, sub pitch | Time-domain trace triggered on the sub's zero-crossings so it stands still on steady bass and *bends* on glides. Thickness from `bands.sub`. |
| **Lissajous / XY** | L vs R channels | Phosphor XY figure; shape from stereo content. Dominant during high `flow`. |
| **Zigzags** | snare/hat events, `jitter` | Sharp sawtooth or square bursts that spawn on hits, ride the beam and decay; amplitude and density follow `jitter`, edge sharpness follows `harshness`. |
| **Lasers** | hat events, `presence/air`, small transients | Thin, very bright beams with haze, fanning from edges. Delicate for small noises, wider fans as density rises. |
| **Strobe / flash** | `DropStart`, `SubReturn`, big kicks when `tension` high | Full-screen white or colour flash, beat-predicted. **Always through FlashLimiter.** In edge mode, flashes only the frame. |
| **Bass body** | `bands.sub/bass`, kicks | Whole-scene "breathing": scale pulse, camera micro-shake, CRT bulge, chromatic-aberration kick. |
| **Harsh mode** | `harshness` | Beam splits into noisy multi-traces, colour shifts toward acid red/UV, grain up. |
| **Repetition echo** | `repetition` | When a loop repeats, ghost copies of the previous bar's trace overlay faintly, so the visuals visibly "recognise" the pattern. On `novelty` spikes the ghosts shatter. |

### 3.3 The Director
A pure function `fn direct(state: &MusicState, mem: &mut DirectorMemory, dt) -> SceneParams`.
- Holds **"moods"** (FlowScope, JitterZigzag, HarshAcid, Breakdown/Calm, DROP). It crossfades between them using `flow`, `jitter`, `harshness` and `section`.
- Enforces **dynamics budgeting**: big moments need contrast, so the director deliberately *calms* visuals in breakdowns and build-ups
  (raising tension through subtle shimmer) so the drop's strobe hits hard. A visualiser that is always at 100% feels dead.
- Holds palettes: Phosphor Green (P31), Amber, Prodigy (acid green, red, UV), Mono White.
- Emits `SceneParams` as plain data, so it can be unit-tested ("on DropStart with tension>0.7, strobe fires within 1 frame of predicted beat").

### 3.4 Display modes
- **Fullscreen:** borderless fullscreen on a chosen monitor.
- **Edge / ambient mode** (work in Word while it plays). Primary design: **four separate thin, opaque, borderless windows** (top, bottom, left, right strips).
  They are always-on-top, click-through (`WS_EX_TRANSPARENT | WS_EX_LAYERED`), don't steal focus (`WS_EX_NOACTIVATE`) and stay off the taskbar (`WS_EX_TOOLWINDOW`).
  This avoids needing a transparent swapchain, which is **unreliable with wgpu on Windows**: many GPUs and drivers only report `Opaque`.
  Transparency needs the DX12 backend's composition-visual swapchain (`Dx12BackendOptions.presentation_system = DxgiFromVisual`).
  The scene renders once into a virtual "perimeter" canvas whose coordinate runs around the screen, so beams and zigzags travel continuously around the edges.
  Each strip window samples its part of that canvas.
  Stretch goal: a single DirectComposition transparent overlay (spike it in Phase 0; adopt it only if it works on the user's GPU).
  Options: strip thickness, which edges, intensity cap, and "pause when a fullscreen app is focused".
- **Windowed** for debugging, with an egui debug overlay showing every MusicState feature as live meters plus event ticks.
- Tray icon and global hotkeys: cycle mode, toggle strobe, toggle debug overlay, palette next.
- **Sync-out** (Phase 10B, `--sync-out`, `[audio.sync_out]`, docs/SYNC_OUT.md): Windows plays into a virtual cable; the app
  analyses it at once and plays it on to the real speakers `D` ms later (`osc_audio::sync_out`: drift-corrected delay line).
  Snapshots are held until heard, events arrive `D` early and the Director fires them at their `time`. Works with every mode.

### 3.5 Performance targets
Below 3% CPU for analysis. GPU frame ≤4 ms at 1440p on a mid-range card. When silent for more than 5 s, drop to 10 fps and dim (laptop battery).

---

## 4. Build phases
Each phase is one branch and one PR. Prompts are in `PROMPTS.md`. Start every phase in **plan mode**.

| # | Phase | Deliverable / exit criteria | Can parallelise? |
|---|---|---|---|
| 0 | **Repo, skeleton, spikes** | Workspace compiles, CI (windows-latest) green. Spikes: (a) loopback capture prints live band levels; (b) wgpu window clears + draws a line; (c) 4 click-through always-on-top strip windows; (d) try a DComp transparent overlay and record the result. | — |
| 1 | **Contracts + lab** | `osc-core` types frozen (MusicState, Event, SceneParams, config). `osc-lab analyze` writes CSV+plots with stub analysis. Synthetic fixture generator. | — |
| 2 | Analysis: front end | FFT, bands, envelopes, normalisation, onset streams. Fixture tests pass. | Track A |
| 3 | Analysis: rhythm | Tempo with priors, half-time handling, PLL beat/bar phase, downbeat. BPM within ±1 on the reference set. | Track A |
| 4 | Analysis: character | jitter, flow, harshness, repetition/novelty, tension, section machine, drop events. Eval table vs annotations. | Track A |
| 5 | Renderer core | HDR accumulation, beam model, phosphor decay, bloom, CRT post, hot-reload shaders. Driven by **recorded feature CSVs**, so it needs no live audio. | Track B (parallel with 2–4) |
| 6 | Director + elements | Moods, scope, lissajous, zigzags, lasers, strobe + FlashLimiter, bass body, repetition echoes. | needs A+B |
| 7 | Display modes + app shell | Fullscreen, edge strips, multi-monitor, tray, hotkeys, settings UI, device-change handling. | can start after 0 |
| 8 | Tuning + release | Tuning sessions with the user, presets, perf pass, latency calibration, idle mode, release workflow producing a signed-or-zipped exe. | — |
| 14 | Light show | Persistent rig + lighting desk (`osc-show`) + volumetric stage renderer (default) and scope-style renderer; Show tab. See Phase 14 below. | 14A ∥ 14B, then 14C ∥ 14D, then 14E |
| 11 | Settings + control panel | `osc-settings`: layered user settings (defaults + only the changed keys, `%APPDATA%\oscililiser\settings.toml`), schema with help text parsed from `default.toml`, restart classification, `Store`. `osc-panel`: egui control panel. Process model below. | 11A (settings + app) ∥ 11B (panel) |

### Phase 11 process model
- `osc-app` with no mode flags opens the **control panel** (`osc_panel::run(store, ChildHost)`); one panel at a time (`panel.lock`).
- The panel runs the **visualiser as a child process**, `osc-app --visualise --settings <file>`; its mode comes from `display.mode` +
  `audio.sync_out.enabled`. Stop = kill. One visualiser at a time (`visualiser.lock` beside the settings file); Start reuses a
  running one, also one started by an earlier panel. Its output goes to `visualiser.log`; the panel shows the latest line.
  Closing the panel leaves the visualiser running. F1 in the visualiser window opens the panel.
- The visualiser watches the settings file (notify, 150 ms debounce) and applies changes live: Director config (director, flash via
  the FlashLimiter, palettes, render post/beam), latency offset, sync-out delay; other `analysis.*` / `audio.silence_*` keys rebuild the
  Analyzer on its thread (state reset: tempo and sections relearn). Keys with `Setting::restart` (FFT/hop sizes, devices,
  capture buffer, sync-out except `delay_ms`, display mode/monitor/present mode/frame latency/max fps, bloom levels, hotkeys) are
  held at their start-up values and reported; the panel restarts the child. A broken file keeps the previous settings.
- The old flags (`--edge`, `--fullscreen`, `--windowed`, `--sync-out`, `--output`, `--capture`, `--delay`) run the visualiser directly
  and override the settings for that run.

### Phase 14: the light show (released in v0.3.0)
Spawned "PNG" accents are replaced by a **persistent 3D rig** run by a **lighting desk**. Detail per stage is in
`docs/history/PHASE14A–G.md`; the current state and open issues are in `docs/HANDOFF.md`.
- **Contract (`osc-core/src/rig.rs`):** `RigState { style, fixtures (Vec, ≤ 240), count, haze, camera, master }`, world metres. The screen
  is at z=0 (height `SCREEN_HEIGHT` 2.4) and the camera at (0,0,-4.5). `FixtureKind` is Laser, MovingHead, Wash or Blinder.
  `LaserPattern` holds the shape (Fan, Tunnel, Sheet, Wave, Single, Beams), per-beam `beams[32]` and a `mask`. `ShowStyle` is
  Stage (default), Hybrid, Scope or Classic, and Classic is bit-identical to the pre-14 output.
- **Config:**
  - `[show]`: style, quality, movement, energy, fog, edge_intensity.
  - `[show.rig.top|front|floor|sides]`: `RigPlacement` counts of spotlights, lasers, blinders and washes. At most 12 of a kind per
    slot. 24 in all is the recommended maximum (`RECOMMENDED_FIXTURES`), not a limit; sides are mirrored, so they count twice. `layout` is only the preset last applied.
  - `[show.desk]`: the desk's tunables.
  - `[render.stage]`: the renderer's look.
- **Desk (`osc-show`, pure):** owned by the Director. `Desk::update(time, &state, &due_events, &scene_colors, edge_mode) -> RigState`.
  - The stage is dark unless the music lights it.
  - Head moves start on the beat grid (or on hits when the beat isn't locked), are lit while they move, land on the beat and hold
    still. Truss and floor heads take turns.
  - Lasers converge, separate, split and chase as individual beams.
- **Safety (rule 6):**
  - Blinders: the Director reads `Desk::blinder_request()` and asks `FlashLimiter::permit_blinder`, which shares the strobe's rate
    budget, allows one onset per frame and none with strobe off. It then calls `Desk::resolve_blinders`.
    Phase 15B: runs and beat patterns. Before `update` the Director passes `FlashLimiter::chase_room` and `impact_ready` to
    `Desk::set_chase_room`; accents and run starts use `permit_blinder_spare` (impacts keep `permit_blinder`); after
    `resolve_blinders` every lamp goes through `FlashLimiter::limit_lamps`, which has the last word, and the result goes back
    with `Desk::blinders_shown`. A desk that never gets `set_chase_room` never runs the lamps. Lab: `osc-lab blinders`.
  - Glare: the renderer's `stage_luminance()` feeds `Director::set_stage_luminance`, and `cap_master` can only lower the rig
    master.
- **Renderers (`osc-render`):** `stage.rs` is volumetric. It runs a scattering pass at tiered resolution (Low ¼, Medium ½, High),
  with drifting haze plus ground fog, analytic cones, laser rays, blinder lamps with a starburst, and glare. `vector.rs` draws the
  scope-style rig. In edge mode only the beams are drawn, so the desktop shows through.
- **Panel:** the Show tab has style cards, the rig placement editor (`osc-panel/src/rig.rs`; its fixture order is cross-checked
  against `osc_show::interleave`), quality and look sliders.
- **Lab:** `osc-lab show` writes the desk metrics (lit/duty, wobble, coordination, repetition, on_grid, hold_still, hit_sync,
  lit_moves, blinders/min). `osc-lab render --style/--layout/--quality` renders clips, with pre-roll from 0 s.

### Phase 15: Oscilliscape, drops in dense mixes, blinder runs
Detail and results are in `docs/history/PHASE15.md`. Contract additions:
- **`osc-core/src/voice.rs`:** `VoiceFrame` (7 voices: bass, kick, snare, hats, vocal, lead, pad; level, presence, onset,
  pitch, stereo position and 512 stereo points of audio each). `Analyzer::set_voices_enabled` / `voices()`. It travels beside
  `Waveform` in the app's snapshot and reaches the Director through `Director::set_voices`. Only the Oscilliscape enables it.
- **`osc-core/src/scape.rs`:** `ScapeState { active, master, camera, strokes, glows }` in `SceneParams::scape`. `osc-scape` (pure)
  makes it and `osc-render/src/scape.rs` projects it into beam segments. `ShowStyle::Oscilliscape` selects it; there is no rig
  and no scope trace in that style. Config: `[show.scape]`, `[analysis.voices]`.
- **Drops:** `osc-analysis/src/drops.rs` finds a low-end cut followed by a slam, on raw dB (`[analysis.impact.drops]`).
- **Colour:** `ElementSlot::Blinders` / `elements.blinders` (unset: the preset's Spotlight colour, else `show.desk.blinder_color`).
- **Safety (rule 6):** a lightning strike, or the orbs' flash on the beat, needs a `permit_blinder` onset. `FlashLimiter::limit_lamps` has the last word on every
  blinder, every frame: a run may move light from lamp to lamp only while the total stays within ±10 %, and no spot gets more
  than `max_per_second` onsets.

### Phase 16: the Cathedral
A separate app in the same binary (`--cathedral`): a procedural Gothic church to walk around in, lit, broken open and
turned to neon by the same analysis. Detail and results: `docs/history/PHASE16.md`.
- **Contract:** `osc-core/src/cathedral.rs`. `CathedralState` is one frame of the show: camera, key lights, 36 alcove lamps,
  veins, stone skins, skeleton, how each zone is broken, and the world outside. The renderer keeps no show state of its own.
  `ZoneBreak::bones` takes the stone skeleton down after the panels, `Break::heavy` (new look) gives stones weight and `Break::blast` says how violently they part, `FloorShow` sinks, lights and dances the floor,
  `overlay` is neon over the whole stone. `Collider`s and `Module`s carry a `crumble::Role`.
- **Reactive environments** (Phase 17): `CathedralState::land` (`LandShow`): shape and next shape, height, travel, colour cycle, 8 bands
  and 4 shocks. `amount` 0 = the worlds as before. Made by `conductor/land.rs`, on with `cathedral.reactive_world` or key `R`.
  `waves` and `wobble` are the user's sliders (`cathedral.land_waves`, `cathedral.building_wobble`).
- **Controllers:** `osc-app/src/pad.rs` (gilrs on Windows; the rest is pure). Sticks go into `WalkInput` (`turn` is an angle, unlike the mouse's `look`), buttons are key commands. Flying, `WalkInput::drone` holds an FPV drone's sticks and `osc-cathedral/src/walk/drone.rs` flies it (`CathedralCamera::roll` is then any angle); `controller_fpv = false` flies as it walks. An RC radio (`Pad::radio`) bypasses gilrs's names: its first four axes by number, in `radio_channels` order.
- **`osc-cathedral`** (pure): plan and model of the church, `Conductor` (music → `CathedralState`), `Walker` (camera).
- **Upscaling** (Phase 18): `cathedral.dlss` or key `U`. `osc-cathedral-render` draws small and hands an `Upscaler` (`upscale.rs`) the
  picture, depth, motion and jitter; `osc-dlss` implements it with NVIDIA DLSS behind the cargo feature `dlss`. The flash guard comes after it.
- **Stereoscopic 3D** (Phase 19): `StereoMode` and `osc_core::stereo` (places, eyes), shared. The visualiser: `Renderer::set_stereo`, a phosphor per eye, `osc-render/src/depth.rs` for the flat pieces. The Cathedral: `CathedralRenderer::set_stereo` draws a picture per eye, each with its own flash guard.
- **`osc-cathedral-render`**: draws a `CathedralState`. `strobe` comes from the `FlashLimiter`; all other brightening passes
  the renderer's guard, which limits how fast the picture can get brighter.
- **Tunables:** `[cathedral]` in `config/default.toml`. `cathedral.look` = `new` (default: bounced light, scanned
  materials) | `classic` (0.5.0's picture); key `G` switches it for the session.
- The panel runs the visualiser or the Cathedral, never both.

### Twinkly tree (`[tree]`)
`TreeConfig` is an additive `Config` section. The render thread hands `SceneParams` to a `tree` thread with `try_send` (never
waits); `osc_show::tree` (pure) maps it to LED colours. Its only full-tree flash is `strobe.level`, after the FlashLimiter.

### Real stage lights (`[dmx]`)
`osc-core/src/dmx.rs` is an additive `Config` section: `DmxConfig` with a list of `DmxFixture`s (`[[dmx.fixtures]]`). Each one
follows a virtual light by name (`LightId`: `floor.spotlight.2`, `left.blinder.1`, `strobe`) and lists what its channels do
(`Channel`: `pan`, `tilt_fine`, `dimmer`, `red`, … or a fixed value). As with the tree, the render thread hands scenes over with
`try_send`; the `dmx` thread (`osc-app/src/dmx.rs`) maps them with `osc_show::dmx` (pure) and sends them over a USB adapter,
Art-Net or sACN.
- **Aim:** mid-range, a head points straight away from its base. A light that follows a truss light is mirrored, so it can stand
  on the floor. Of the pan/tilt pairs that hit the same spot, the closest one is used. `dmx.test_aim` points the light under
  test up, at the viewers, left or right, to set up its directions. `osc-lab dmx` measures how well a head of ordinary speed follows.
- **Safety (rule 6):** real lights fill a room, so `FlashMeter` counts flashes for each lamp and for the whole room, and refuses
  those above `flash.max_per_second` (32 with `limit_rate` off; the normal limit again whenever strobes are off). The strobe and
  blinders have been through the FlashLimiter already.
- **Going dark:** when scenes stop for a second, when DMX is switched off and when the app ends. The panel's Stop asks through a
  `visualiser.stop` file first, because killing the process would leave the lights on.

### Lasers (after Phase 15)
Four more `BeamMove`s: `Liquid` and `Wave` (sheets: `LaserShape::Sheet` / `Wave`), `Scissor` and `Roll`. How busy the lasers are:
`show.desk.laser_beats`, `laser_support_beats`, `laser_sheet_share`, `hold_beats`.

### How Claude runs this project now
- Development happens in Claude's Linux container on a clone of the GitHub repo (`/home/claude/osc`, remote `gh`). Builds are
  always `--release` on 2 cores. GPU work uses software GL: `WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless`.
- **Work split:** Claude plans and writes the osc-core contract first, then hands each stage to a background sub-agent in its own
  git worktree. Claude then merges, verifies (fmt, clippy, tests, metrics, and looking at the rendered frames), pushes, and runs CI.
- Windows-only paths (live capture, edge windows, the panel's child process) are tested by the user on the laptop. "Feel" is judged
  by the user from mp4 clips.

## 5. Risks and mitigations
| Risk | Mitigation |
|---|---|
| WASAPI loopback delivers **no packets during silence** | Treat a gap as silence, emit `Silence`, keep the PLL flywheeling. |
| Default output device changes (headphones plugged in) | Listen for device-change notifications and rebuild the stream within 500 ms. |
| Sample-rate mismatch (44.1 vs 48 k) | Analysis is parameterised by sample rate; band edges are in Hz, never bins. |
| Transparent overlays flaky | Opaque strip windows are the primary design (see 3.4). |
| Tempo octave errors on jungle | Genre priors plus explicit half/double-time hypothesis tracking; expose a manual "×2 / ÷2" hotkey. |
| Photosensitive users | FlashLimiter, a first-run warning, and "strobe off" in the tray. Safe limits on by default; `[flash] limit_brightness` / `limit_rate` are explicit, confirmed, not-recommended opt-outs (Phase 12). |
| Over-reactive, "always busy" visuals | Director dynamics budgeting and confidence gating. |
