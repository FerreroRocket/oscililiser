# Phase 16: the Cathedral

A walk-in 3D Gothic church that plays the music, as its own app started from the control panel (`osc-app --cathedral`).
Think "Light of Creation" (Votivkirche, Vienna) made for Orbital and the Prodigy.

## The request, in short
- Walk around inside a giant church. Every alcove has its own lamp, any colour. Light flows and pulses in the veins of the stone.
- The key light moves, so the carving throws completely new shadows.
- On drops the walls fall or explode out and show vast worlds: space with many orbs, a giant glowing fish, golden plains under
  aurora, a cyber undercity, a sky full of ships. The building splits into floating stones that gather and burst with the music.
- At times it is only a Tron neon skeleton; at times it just stands there, majestic, with the alcoves flashing.
- Smooth on an RTX 4060 Ti.

## Decisions
- **Rust + wgpu, not Unreal.** The analysis runs in-process (no IPC latency), the app stays one small installer, the model is
  procedural (no assets), and frames can be rendered and checked headless.
- **Closed-form.** Each frame is a function of `CathedralState` and the static model: stones fly in the vertex shader.
- **Forward shading, 4× MSAA, depth prepass.** Intricate stone and thin neon lines need real antialiasing. Each stone knows
  the ≤ 8 alcove lamps that reach it, so 36 lamps cost almost nothing. Two shadow-mapped key lights.
- **Flashes.** `strobe` comes only from a `FlashLimiter`. Everything else that brightens (worlds, alcoves, explosions) goes
  through the renderer's *guard*: the brightness of a quarter of the screen can't rise faster than `max_rise` per second.

## Contracts
`osc-core/src/cathedral.rs` (state), `osc-cathedral/src/{plan,model}.rs` (plan and model), `osc-cathedral-render/src/frame.rs`
with `shaders/frame.wgsl` (uniform), `[cathedral]` in `config/default.toml`.

## Budget (RTX 4060 Ti, 1440p, 60 fps or better)
≤ 2.5 M triangles full, ≤ 0.7 M simplified, ≤ 6000 stones; ≤ 12 ms a frame at High. Resolution scales down by itself to hold
`cathedral.target_fps`.

## How the show works
- `osc-cathedral/src/conductor/`: `arc` holds the score of a 32-bar drop (explosion, gathered shapes, neon skeleton, three
  worlds, home); `breakup` flies the stones; `drift` opens the building gently in songs that never drop; `lamps`, `looks`
  and `tune` do the lamps, key light, skins, worlds and colours; `veins` sends light along the stone; `ear` smooths the music.
- Only a real `DropStart` may open the church in the first 45 s of a song.
- `walk.rs` is the visitor (walk, fly, collisions), `walk/tour.rs` the camera that takes over after `cathedral.tour_after_s`.
- Worlds: nebula with orbs, cyber koi, aurora plain, undercity, armada, night landscape (`shaders/world_*.wgsl`).

## Checked
- All unit and integration tests, clippy with `-D warnings`, a Windows cross-check of `osc-app`.
- Eight annotated songs and the synthesised demo song through the conductor: each one with drops shows 18–45 s of skeleton and
  four or more worlds; Halcyon (no drops) opens gently, without strobes.
- Frames and clips rendered in software and looked at.
- A code review for faults that only show on real GPUs. Fixed: powers of slightly negative numbers (NaN on some GPUs, spread by
  the bloom), jumps when animation clocks started over, the resolution governor chasing a frame rate the display can't
  show, the window freezing while loading, both apps running at once.

## Not checked yet
- **Frame rate on a real GPU.** Everything here ran on a software renderer. If it is slow: `cathedral.quality`,
  then `cathedral.target_fps`. Press `I` for a debug line; resolution changes are printed.
- **Windows:** mouse capture, loopback audio and DX12 in this app.
- **Real recordings.** The songs were played from their annotations; only the demo song went through the analysis as audio.

## Known weak spots
- The choir walls are plain, and the statues are simple.
- Low quality has no reflections in the floor.
- The church is at its budget (5,982 stones, 2.5 M triangles): new detail has to replace something.
