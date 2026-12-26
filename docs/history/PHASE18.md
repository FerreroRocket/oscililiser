# Phase 18: DLSS upscaling for the Cathedral

The user's wish: "togglable dlss upscaling that works with the adaptive resolution fps target and togglable dlss frame gen".
Off by default (`cathedral.dlss`, the panel's DLSS tick beside AUTO-SCALE TO, key `U`). With it off every picture is byte for
byte that of 0.7.0 (compared in all six worlds, both looks).

**Frame generation isn't built.** NVIDIA's (Streamline) has to own the swapchain, which wgpu keeps to itself.

## How it works
- `osc-cathedral-render/src/upscale.rs`: the trait `Upscaler` and what it gets. The renderer knows nothing of NVIDIA.
- With an upscaler set, the main view has one sample per pixel and moves by a fraction of a pixel every frame (Halton).
  Order: scene → haze → haze joined into the picture (`Post::join`) → motion vectors → upscaler → bloom, tone, flash guard at the
  full size. So the guard still measures what is shown; `tests/guard.rs` runs with an upscaler too, with switching it and one that fails.
- Size of the small picture: two thirds of each edge, or whatever AUTO-SCALE TO (`target_fps`) picks, within DLSS's range.
- Motion vectors (`motion.rs`, `motion*.wgsl`): first the camera's part from the depth, for every pixel; then what moves by itself
  is drawn over it: stones whose pose changed, neon lines, chunks, and the worlds' solid things (`MOVING` in `world.rs`; grass only
  while the land heaves). `motion::twice` writes each shader out a second time for the last frame (`F` → `F_was`, `poses` →
  `poses_was`), so a vertex shader is written once and can't disagree with itself.
  A new thing that moves by itself has to go into `MOVING`, or it smears.
- `FrameUniform::sharpen`: material gradients one step finer than the output deserves, and points, thin beams and grass blades as thin
  as they would be at the full size (`F.land3.zw`; 1, 1 without an upscaler).
- `osc-dlss`: DLSS through `dlss_wgpu` 6.0.1 (SDK 310.9.1), Vulkan only, behind the cargo feature `dlss`. Without it the crate only says so.
  DLSS needs its extensions on the instance and device, so switching it on for the first time makes the graphics again (the show
  carries on; the picture starts from black). If DLSS can't run, one line says why and the picture is drawn without it.

## Checking it without an RTX card
DLSS itself can't run here. `rebuild.rs` is a plain temporal upscaler of our own that gets exactly the same inputs:
- `tests/upscale.rs` compares its picture with a supersampled one, and with falsified inputs (jitter mirrored in x or y, no motion):
  the true ones have to win while the camera walks, the stones fly and the land heaves. This is what proves the sign conventions.
- `osc-lab cathedral … --upscale 0.667` renders with it. It is softer and blockier than DLSS; judge positions and smearing, not sharpness.

## Known limits
- One pixel has one motion: light beams, clouds, sparks and glass have none of their own, so they can smear in front of moving
  things (measurable in the Undercity, where still beams stand before swaying houses).
- A target below what the PC reaches at the full size gives no speed-up: it then draws at the full size.

## Building with it
`DLSS_SDK` = a checkout of github.com/NVIDIA/DLSS at v310.9.1, `VULKAN_SDK` = a folder with `Include/vulkan/vulkan.h` (`include/` on Linux),
libclang, then `--features dlss` for `osc-app`. `release.yml` does this and ships `nvngx_dlss.dll` with its notices.
NVIDIA's library is for MSVC: the mingw cross-build can only make the version without DLSS.
From Linux: `cargo xwin build --release -p osc-app --features dlss --target x86_64-pc-windows-msvc` (needs aka.ms and
download.visualstudio.microsoft.com; link `Include` to `include` in `VULKAN_SDK`). Releases have the C++ runtime built in
(`+crt-static`). Cross-compiling, `dlss_wgpu` 6.0.1 then still links `nvsdk_ngx_d.lib`: give it a `DLSS_SDK` where that name is a copy of
`nvsdk_ngx_s.lib`.

## Licence
The user accepted NVIDIA's licence, had the GPL exception added (`LICENSE-EXCEPTION`) and wants the DLL in the releases. Never commit
any of the SDK. Still the user's to do: NVIDIA asks for its mark on an about or splash screen and for a notice before a commercial release.

## Open
- The user's verdict on an RTX card: does it start, how fast, does anything smear?

## After the first test on an RTX card
Reported: the distant neon skeleton turned murky, and lights reflected in the floor flickered while moving.
- **Neon lines** no longer go through the upscaler. They are drawn afterwards at the full size, without the jitter
  (`lines_over.wgsl`), hidden by the small picture's depth and with its haze.
- **The floor's reflections** neither (`floor_over.wgsl`): a reflection moves differently from the floor it is in, and
  an upscaler follows only one motion per pixel. The mirror image also had no jitter, and shrank with the picture; it is
  now half the finished picture's size, as without an upscaler.
  They have the floor's own full-size depth (the brass lies 3 mm above the marble) and four samples, are dimmed by the
  neon floor like the rest of it, and go through `settle.rs`, which steadies the scene without an upscaler. Shimmer of
  the reflections in a walk (lab, frame against the mean of its neighbours): 2.8 without an upscaler, 4.3 with one
  before that step, 2.5 after. Brass strips thinner than the small picture can show let the reflection through:
  the upscaler spreads their light, and cut out they would be black lines.
- `form_tex` (normals, roughness) is no longer sharpened beyond what the full size shows: glints flickered.
- Without an upscaler the pictures are unchanged. OptiScaler was looked at for frame generation: its OptiFG needs
  DirectX 12, its other inputs a game that already has frame generation or hooks a DirectX swapchain.
