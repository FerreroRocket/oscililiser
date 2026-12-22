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
