# Handoff: read this first

Updated 2026-12-22, after Phase 15 (on branch `phase-15-oscilliscape`, not released).

## Where things stand
- **Latest release:** v0.3.1 (pre-release), https://github.com/FerreroRocket/oscililiser/releases/tag/v0.3.1
  - It has a portable zip and an Inno Setup installer, built from the `release` branch.
  - Earlier releases: v0.1.0 (first build), v0.2.0 (colour presets).
- **`main` is current.** On 2026-12-21 all phase PRs (#3–#18) were merged by fast-forwarding `main`. Start new work from `main`:
  one branch and one PR (base `main`) per phase.
- **Licence:** GPL-3.0 (the user's choice). `Cargo.toml` uses `license = "GPL-3.0-only"`. Ask the user if it should be
  "-or-later".
- **Version:** root `Cargo.toml` is at 0.3.1. Bump it for the next release.

## What the app does now (brief)
Live WASAPI loopback goes to analysis: tempo/beat PLL, sections, drops, onsets, sweeps, motifs and impacts. The Director turns
that into an oscilloscope scope plus a 3D light show (Phase 14). That light show has:
- a rig the user places in the panel;
- a lighting desk that moves spotlights on the beat;
- lasers moving as individual beams;
- blinders (flash lamps) gated by the FlashLimiter;
- volumetric fog.

Around that:
- **Styles:** Stage (default), Hybrid, Scope, Classic (the old effects) and Oscilliscape (Phase 15: XY-scope orbs, one per
  voice of the music, linked by lightning, strands and ribbons).
- **Control panel** (egui, Win98 × green CRT): Simple, Show, Colours, Advanced and About tabs. Settings are live-reloaded.
- **Sync-out mode:** delays the audio through VB-Cable so visuals land on the sound.
- **Twinkly tree** (`[tree]`, off by default; a personal extra): `osc-app/src/tree.rs` streams the show to Twinkly lights over
  the LAN, and `osc-show/src/tree.rs` maps `SceneParams` to LED colours. Tested against a fake device only.

Architecture and contracts are in `docs/PLAN.md`. Stage-by-stage detail is in `docs/history/` (PHASE15.md is the latest).

## Open issues and ideas (none in progress)
- **Phase 15 (docs/history/PHASE15.md):**
  - Drops: 17 of 22 annotated drops found, 5 false. Missed: Omen (both), Liquor & Cigarettes 88.2 and 165.0, Disconnect 107.0.
    Thresholds were chosen on these eight tracks; try them on new ones. No drop is reported in a song's first 20 bars.
  - Voices: heuristic masks, judged by numbers only. The lead takes too much of the mid range, the vocal too little.
  - Blinders: some lamp is lit about half the time on dnb. If that is too much, raise `show.desk.blinder_rest_bars`.
  - Oscilliscape and the busier blinders have not been judged by the user. The live app was only started in
    silence (style switched live, no errors), not played with music.
  - The Twinkly tree has no rig to follow in Oscilliscape, so it shows only its glow and the strobe.
- **Untested on real hardware:**
  - MX450 frame time. The estimate is about 6 ms at Medium, 1080p. If it stutters, use Low quality.
  - Windows-only paths: the edge-mode stage path, quality auto-switching, F1 opening the panel.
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
- **Laptop:**
  - The user's repo is at `C:\Users\jonny\OneDrive\Documents\oscililiser`.
  - The user can `git fetch` and check out branches themselves.
  - The remote-devices bridge is often disconnected. If you deliver by bundle, put it in `target\agent-handoff\`.
- **Safety (CLAUDE.md rule 6):** never weaken the FlashLimiter. Any new flashing light must ask it for permission.
