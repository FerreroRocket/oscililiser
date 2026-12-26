# Handoff: read this first

Updated 2026-12-26: v0.9.0 (busier lasers, DMX lights), built on v0.8.6 (Phases 16-19).

## Where things stand
- **Latest release:** v0.9.0 (pre-release), https://github.com/FerreroRocket/oscililiser/releases/tag/v0.9.0
  - It has a portable zip and an Inno Setup installer, built from the `release` branch.
  - Earlier releases: v0.1.0 (first build), v0.2.0 (colour presets), v0.3.0 (light show), v0.3.1 (more lights), v0.4.0 (Oscilliscape),
    v0.5.0 (the Cathedral), v0.6.0 (its new look), v0.6.1 (faster),
    v0.7.0 (reactive worlds), v0.8.0 (DLSS), v0.8.5 (3D, controllers, FPV drone),
    v0.8.6 (explosions on the beat).
- **Branches:** v0.9.0 was built on `claude/gracious-noether-0pm1pk`, which merges the Cathedral branch (`claude/dazzling-mayer-8ji8k0`,
  v0.8.6) with the lasers and DMX. `main` is still at v0.4.0: start new work from `release`, not `main`, until they are merged.
- **Phase 15** (drops, blinders, Oscilliscape) went up as one PR from `phase-15-oscilliscape` to `main`. Check it is merged, then start new work from `main`:
  one branch and one PR (base `main`) per phase.
- **Phase 16** (the Cathedral: a walk-in church that plays the music, `osc-app --cathedral` or the panel's Cathedral tab) is on
  `claude/dazzling-mayer-8ji8k0`: released as v0.5.0, v0.6.0 and v0.6.1, not merged to `main`, no PR. The user tried a first build and liked it; their six wishes are in
  ("After the user's first try" in PHASE16.md). The classic look runs at 140-180 fps at 3440x1440 on their PC.
  They found it dated ("2010"), so there is now a new look (`cathedral.look`, default `new`; `classic` or key `G` for 0.5.0's
  picture), released as v0.6.0; the user says it's looking good: see "The new look" in PHASE16.md.
- **Open (Phase 16):** with v0.6.1 the new look runs at about 70-80 fps inside the whole church on their PC (dips to 65) and
  110-130 once it has broken away (0.6.0: 65-110). The target was above 90, so the whole church is what to speed up next.
  The user wants no loss of quality at all: see the speed-up section in PHASE16.md.
- **Phase 17** (reactive environments: the land and skies outside the Cathedral change shape and colour and dance) is built on the same
  branch, off by default, released as v0.7.0: `docs/history/PHASE17.md`. The first preview ran at about 90 fps on the user's PC; open: the fps
  with the clouds that came after it.
- **Phase 18** (NVIDIA DLSS upscaling for the Cathedral, off by default) is built on the same branch, released as v0.8.0:
  `docs/history/PHASE18.md`. On the user's RTX 4060 Ti at 3440x1440 it gave about 21 % more fps, 26 % with reactive worlds
  (measured before the last change to the floor's reflections); they find the picture much better since. Open: one stop of
  4.3 s on the first frame with DLSS, and frame generation (not built).
- **Phase 19** (stereoscopic 3D in the visualiser and the Cathedral: cross-eye, parallel, squeezed for the user's BenQ W1070) is built on the same
  branch, released as v0.8.5: `docs/history/PHASE19.md`. Open: whether the strength and depth are right on the projector.
- **Controllers in the Cathedral** (`osc-app/src/pad.rs`, `osc-cathedral/src/walk/drone.rs`), released as v0.8.5: flying is an FPV drone in acro. The user
  has a RadioMaster Pocket (EdgeTX) and wants no self-levelling and nothing heavier than a 5". No controller could be tried here.
- **Explosions on the beat** released as v0.8.6: see "Bursting on the beat" in PHASE16.md.
- **Licence:** GPL-3.0 (the user's choice), with a permission to combine it with NVIDIA's SDK (`LICENSE-EXCEPTION`). `Cargo.toml` uses `license = "GPL-3.0-only"`. Ask the user if it should be
  "-or-later".
- **Version:** root `Cargo.toml` is at 0.9.0. Bump it for the next release.

## What the app does now (brief)
Live WASAPI loopback goes to analysis: tempo/beat PLL, sections, drops, onsets, sweeps, motifs and impacts. The Director turns
that into an oscilloscope scope plus a 3D light show (Phase 14). That light show has:
- a rig the user places in the panel;
- a lighting desk that moves spotlights on the beat;
- lasers moving as individual beams;
- blinders (flash lamps) gated by the FlashLimiter;
- volumetric fog.

Around that:
- **Styles:** Stage (default), Hybrid, Scope, Classic (the old effects) and Oscilliscape (Phase 15, marked **experimental** in the panel: XY-scope orbs, one per
  voice of the music, linked by lightning, strands and ribbons).
- **Control panel** (egui, Win98 × green CRT): Simple, Show, Colours, DMX, Advanced and About tabs. Settings are live-reloaded.
- **Sync-out mode:** delays the audio through VB-Cable so visuals land on the sound.
- **Twinkly tree** (`[tree]`, off by default; a personal extra): `osc-app/src/tree.rs` streams the show to Twinkly lights over
  the LAN, and `osc-show/src/tree.rs` maps `SceneParams` to LED colours. Tested against a fake device only.
- **Real stage lights** (`[dmx]`, off by default): `osc-app/src/dmx.rs`, `osc-show/src/dmx.rs` and the panel's DMX tab. Setup guide:
  `docs/DMX.md`.

Architecture and contracts are in `docs/PLAN.md`. Stage-by-stage detail is in `docs/history/` (PHASE18.md is the latest).

## Open issues and ideas (none in progress)
- **Phase 15 (docs/history/PHASE15.md):**
  - **Oscilliscape is experimental** (`show::experimental` in osc-panel puts the badge on; remove it there when the user is happy).
    The user wanted messy, Lissajous-like splats that flash and change size and shape on the beat, not wire balls (15F).
    They haven't given a verdict on the new look. The knobs are in `osc-scape/src/figure.rs` (`Splat::new`: mess, drift, size).
  - Beat flashes come every second beat above 100 BPM: every beat would use up the flash budget the drop's strike needs.
  - Drops: 17 of 22 annotated drops found, 5 false. Missed: Omen (both), Liquor & Cigarettes 88.2 and 165.0, Disconnect 107.0.
    Thresholds were chosen on these eight tracks; try them on new ones. No drop is reported in a song's first 20 bars.
    False full flashes went from 57 to 69 over the set, and Disconnect's section accuracy from 43 to 31 %.
  - Voices: heuristic masks, judged by numbers only. The lead takes too much of the mid range, the vocal too little.
  - Blinders: some lamp is lit about half the time on dnb. If that is too much, raise `show.desk.blinder_rest_bars`.
  - Selecta's blinder labels: the end times in the `.toml` are guesses (the user marked only starts).
  - The Twinkly tree has no rig to follow in Oscilliscape, so it shows only its glow and the strobe.
- **The user's own settings** have both flash limits switched off, sync-out on and the arena rig: test with that setup too.
- **CI's renderer** (Windows' software one, "Microsoft Basic Render Driver") can't cope with very big shaders: the Undercity's boxes hung it
  as one draw, so they are four (`ring`, `street`, `towers`, `towns` in `world_city.wgsl`). Keep new shaders apart too. CI stops after 60 minutes.
- **Cathedral crash on someone's laptop** (v0.9.0, `0xc0000005` right after "present: AutoVsync"): probably its Vulkan driver, not
  confirmed (`cathedral.log` has the GPU's name). `osc-app/src/start.rs` now remembers a crashed start and uses DirectX 12 next time; the panel
  restarts by itself. By hand: `WGPU_BACKEND=dx12`. Not tried on real hardware, and only for the Cathedral.
- **Untested on real hardware:**
  - MX450 frame time. The estimate is about 6 ms at Medium, 1080p. If it stutters, use Low quality.
  - DMX: only simulated receivers and a pseudo-terminal so far. The user has an Usangreen USB adapter; its chip is not confirmed
    to be Open DMX style (serial). If it doesn't show up as a COM port, it needs another driver path.
  - Windows-only paths: the edge-mode stage path, quality auto-switching, F1 opening the panel.
- **Lasers:** lit about a third of the time on the test tracks (before: a fifth). No verdict from the user yet. Knobs: `show.desk.laser_beats`,
  `laser_support_beats`, `laser_sheet_share`, `hold_beats`.
- **Desk tuning:**
  - Thunder groove head duty is 0.46 against a 0.40 target.
  - Breathe repetition is 0.37 against a 0.3 target.
  - Disconnect's beat clock doesn't lock until about 41 s, so before that moves follow hits instead of the grid.
  - Out of Space section detection flips, so breakdowns can stay busy.
  - Halcyon used to have a constant green wash; check whether it's still there.
- **Shape recognition** (Phase 10C) is off by default: it scored at chance level.
- **Settings editing:** array-valued settings (for example `section_drive`) are only editable as inline TOML in Advanced.
- **User feedback history:** see "User feedback" in `docs/history/PHASE14F.md` and `PHASE14G.md`. The user wants:
  - lights locked to the music and deliberate, not wobbly;
  - a dark stage between hits, but visible spotlight moves;
  - lasers moving as individual beams.

## How to work (what has worked well)
- **User preference:** plan first, split the work into stages, and give each stage to a background sub-agent in its own git
  worktree to save tokens. Write the osc-core contract yourself before spawning agents.
  - Agents: always `--release -j 1` (or `-j 2` when alone). Commit on their branch, don't push.
- **Verify every merge:**
  - fmt, clippy `-D warnings` and release tests;
  - `osc-lab show` metrics;
  - render a clip and look at extracted frames. Metrics alone have missed things (for example, spotlights lit only 5% of the
    time).
- **Clips for the user:**
  - Render with
    `osc-lab render "<track>" --clip a..b --quality medium --out "/mnt/user-data/outputs/phase14/<name>.mp4"`, using software
    GL. That takes about 2.5 min per 9 s clip.
  - Standard windows: Disconnect 41–50 s, Breathe 114–123 s, Halcyon 60–69 s.
  - Tracks: `/mnt/user-data/uploads/testdata/tracks`. Never commit audio.
- **Git:**
  - Repo `/home/claude/osc`, remote `gh`. Push with `git -c push.negotiate=true push gh <branch>`.
  - `gh` GraphQL is blocked: use `gh api repos/FerreroRocket/oscililiser/...` (REST) for PRs and releases.
  - Tag pushes fail through the proxy, so the release workflow tags the release itself.
  - Worktrees `/home/claude/wt-a`, `wt-b` and `wt-c` hold old 14G branches and can be reused (`git checkout -B <new> <base>`).
- **On the user's Windows laptop** (Phase 15 was done there; the `/home/claude` paths above are from cloud sessions):
  - Repo `C:\Users\jonny\OneDrive\Documents\oscililiser`, remote `origin`. `gh` is signed in. GPU: MX450, 2 cores.
  - Clips go in `target/phase15-clips/` (a 6 s 720p clip renders in about 15 s). Tracks: `testdata/tracks`.
  - The disk is nearly full: use `CARGO_INCREMENTAL=1` in release, and delete `target/debug` after debug tests.
  - A running `osc-app.exe` blocks rebuilding it. Ask the user to close it; don't stop it yourself.
- **Laptop, from a cloud session:**
  - The user's repo is at `C:\Users\jonny\OneDrive\Documents\oscililiser`.
  - The user can `git fetch` and check out branches themselves.
  - The remote-devices bridge is often disconnected. If you deliver by bundle, put it in `target\agent-handoff\`.
- **Safety (CLAUDE.md rule 6):** never weaken the FlashLimiter. Any new flashing light must ask it for permission.
