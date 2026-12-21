# Phase 0 spikes: results

Four throwaway feasibility spikes live in `crates/osc-app/examples/`. They share a tiny beam renderer
(`examples/common/beam.rs` + `beam.wgsl`) and a raw Win32 window helper (`examples/common/win32.rs`).
None of this code is meant to survive. Phases 2, 5 and 7 replace it.

## Test machine (run on 2026-12-18)

| | |
|---|---|
| OS | Windows 11 Home, build 26300 |
| GPUs | Hybrid laptop: **Intel Iris Xe** (integrated, drives the panel) + **NVIDIA GeForce MX450** (discrete, driver 555.97 / 32.0.15.5597) |
| Display | 1920×1080 @ 60 Hz (primary) |
| Audio | "Speakers (Realtek(R) Audio)", shared-mode mix format 48 kHz, 2 ch, f32 |
| Toolchain | rustc 1.100.1 (MSVC), VS 2022 Build Tools 17.14 (MSVC 14.44, SDK 10.0.26100) |

## Pinned crate versions

Checked against crates.io on 2026-12-18. **wgpu and winit are held one major back on purpose:** egui 0.38.1 (the latest)
is built on wgpu 30 and winit 0.30, and Phase 6 needs the egui debug overlay to share our wgpu device. wgpu 31.0.1
and winit 0.31.0-beta.5 exist. Revisit once egui moves.

| crate | version | | crate | version |
|---|---|---|---|---|
| cpal | 0.18.2 | | egui / egui-wgpu / egui-winit | 0.38.1 |
| wasapi (fallback) | 0.28.0 | | tray-icon | 0.28.0 |
| realfft | 3.5.1 | | global-hotkey | 0.11.0 |
| rtrb | 0.4.1 | | serde | 1.0.230 |
| triple_buffer | 9.0.1 | | toml | 1.2.3 |
| wgpu | **30.0.2** | | notify | 9.0.0 |
| winit | **0.30.13** | | windows | 0.101.0 |

API notes that differ from older tutorials (checked against the crate sources):
- cpal 0.18: one `cpal::Error` with `.kind()`; `build_input_stream(config_by_value, data_cb, err_cb, timeout)`;
  `device.description()?.name()` replaces `device.name()`.
- wgpu 30: `InstanceDescriptor::new_without_display_handle()` (there's a new `display` field);
  `queue.present(frame)` replaces `frame.present()`; `get_current_texture()` returns a `CurrentSurfaceTexture` enum;
  `PipelineLayoutDescriptor { bind_group_layouts: &[Option<&_>], immediate_size }`; `multiview_mask` on pipelines and passes;
  `RequestAdapterOptions` gained `apply_limit_buckets` (use `..Default::default()`).

---

## (a) `loopback`: WASAPI loopback via cpal. **Works.**

Opening the default output device with `build_input_stream` gives loopback capture (cpal sets
`AUDCLNT_STREAMFLAGS_LOOPBACK` for render endpoints). The data callback only does `write_chunk_uninit` + `fill_from_iter`
into an `rtrb` ring and bumps an atomic counter. A normal thread runs a 2048-pt Hann FFT and prints the 7 PLAN bands.

Test: played a −20 dBFS tone file (2 s of 45 Hz, then 2 s of 3 kHz) through the speakers while capturing.

| Observation | Result |
|---|---|
| Capture | 48 kHz / 2 ch / f32; ~100 callbacks/s (10 ms packets); 0 samples dropped |
| 3 kHz tone | lands in `highmid` only (−13 dB), all other bands at the floor. **Band mapping is correct.** |
| **Silence** | **Confirmed: no packets at all while nothing plays** (PLAN risk #1). The spike shows `NO PACKETS for Ns`. Phase 2 must synthesise silence from the gap and keep the PLL flywheeling. |
| **45 Hz tone** | **Almost entirely missing** (rms 0.001, `sub` −62 dB). The Realtek speaker path (enhancements / speaker protection APO) high-passes the sub *before* loopback sees it. The 3 kHz part also came back ~6 dB *hotter* than the file. **Loopback captures post-effects audio.** On laptop speakers `sub` will be nearly dead. Use headphones/line-out, or turn off "Audio enhancements" for the device, when tuning. |
| Discontinuities | cpal reports `ErrorKind::Xrun` (from `AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY`) in bursts: ~5 at stream start and ~4 at a signal change. Not continuous. Phase 2 should treat it as "reset onset history", not as an error. |

Note: cpal calls the *error* callback on the audio thread too, so it only counts into atomics (hard rule 1).
The `wasapi` crate fallback was not needed.

## (b) `beam`: wgpu window, additive glowing line following a sine. **Works.**

Each frame, a time-sampled sine (drifting frequency + a little FM) becomes 1,400 segments. Each is drawn as an
**analytic swept Gaussian** (erf along the segment, Gaussian across, core σ 1.1 px + halo σ 9 px). That means
adjacent segments tile without beads at the joints, and since each segment carries equal energy, brightness ∝ 1/beam speed.
Light is accumulated additively into an Rgba16Float buffer with exponential phosphor decay (a fullscreen
`Zero / OneMinusSrcAlpha` blend pass), then tonemapped `1 − e^−x` with hot spots bleeding to white.

| Backend | Adapter (wgpu's high-performance pick) | Surface | Result |
|---|---|---|---|
| default (Vulkan chosen) | NVIDIA GeForce MX450 | Bgra8UnormSrgb, AutoVsync | 60 fps, renders correctly |
| `--backend dx12` | NVIDIA GeForce MX450 | Bgra8UnormSrgb, AutoVsync | 60 fps, renders correctly |

Looked at screenshots: the turning points blaze white-green, the fast slopes are faint, and there's a short phosphor smear in the direction of travel.
It already reads as "light", not as a 2D line. Feel tuning belongs to Phase 5.

## (c) `edge_strips`: four click-through strip windows. **Works.**

These are raw Win32 popups, not winit windows. winit 0.30 recomputes `GWL_EXSTYLE` from its own flags whenever window state
changes and would silently drop `WS_EX_NOACTIVATE`/`WS_EX_TOOLWINDOW`. Styles read back from each window:
`TOPMOST|TRANSPARENT|LAYERED|NOACTIVATE|TOOLWINDOW`. `SetLayeredWindowAttributes(alpha 255)` is required, or a layered window never shows.
Each strip has its own DX12 swapchain (DxgiFromHwnd, opaque, Mailbox), and all four render the **same screen-space trace**
offset by their own origin. That is the "perimeter canvas" from PLAN §3.4 in miniature.

| Check | Result |
|---|---|
| Rendering | 1920×24 / 24×1032 strips, Bgra8UnormSrgb, NVIDIA MX450 DX12, ~58 fps with 4 presents per frame |
| Corners | Zoomed screenshots: the zigzag bends through both corners with no seam or brightness jump |
| Focus | Foreground window unchanged after creation and throughout |
| Click-through | `WindowFromPoint` at each strip centre returns the window *underneath* (terminal, taskbar). Clicks pass through |
| Layered + flip-model DXGI | No problem on this machine (a known worry). `--visual` (DComp swapchains) is available as a fallback if a GPU misbehaves |

Observed: the bottom strip draws over the taskbar (TOPMOST vs taskbar is z-order luck). Phase 7 needs the "which edges" option
and probably a work-area-aware bottom strip.

## (d) `dcomp_overlay`: one fullscreen transparent overlay. **Works on both GPUs.**

wgpu DX12 with `Dx12BackendOptions.presentation_system = Dx12SwapchainKind::DxgiFromVisual`. wgpu-hal creates the
DirectComposition device, target and visual for the HWND itself (`CreateSwapChainForComposition`). The window is a raw Win32 popup with
`TOPMOST|TRANSPARENT|LAYERED|NOACTIVATE|TOOLWINDOW|NOREDIRECTIONBITMAP`.

| | NVIDIA GeForce MX450 (default) | Intel Iris Xe (`--low-power`) |
|---|---|---|
| Surface alpha modes reported | Auto, Inherit, Opaque, PostMultiplied, **PreMultiplied** | same |
| Formats | Bgra8UnormSrgb, Rgba8UnormSrgb, Bgra8Unorm, Rgba8Unorm, Rgb10a2Unorm, Rgba16Float | same |
| Configured | Bgra8Unorm 1920×1080, **PreMultiplied**, AutoVsync | same |
| Desktop visible through it (screenshot) | **yes**: glowing Lissajous + scope trace over the live desktop | **yes** |
| Click-through / focus | ok / not stolen | ok / not stolen |
| Frame rate | **60 fps**, 0 acquire errors | **18 fps** (see below) |

Findings:
- **Use a non-sRGB format for premultiplied output.** wgpu's first-choice format is `Bgra8UnormSrgb`. With it the hardware
  sRGB-encodes colour but not alpha, so colour > alpha and edges composite over-bright. The spike picks `Bgra8Unorm` and
  encodes sRGB in the shader before computing alpha (= brightest channel).
- The NVIDIA dGPU presents through DComp to a panel driven by the Intel iGPU (cross-adapter) at a full 60 fps.
- The **18 fps on Iris Xe is fill-rate, not DComp**: the spike draws ~4,000 full-res analytic segments with 84 px-wide halo quads
  (two erf evaluations per fragment, heavy overdraw). Phase 5 should render the core at full res but put the wide glow in the
  bloom mip chain (as PLAN §3.1 already intends), and must budget for integrated GPUs.

**Recommendation for Phase 7:** the single DComp overlay is viable here, so add it as the optional "single overlay" edge
backend as PROMPTS.md says. Keep the four opaque strips as the default because they're cheaper (only strip pixels are drawn)
and depend on less. Re-verify on any other GPU before making the overlay the default.

---

## How to run each spike

From the repo root (`--release` matters for the beam spikes):

```powershell
# (a) live 7-band meter of whatever Windows is playing. Ctrl+C to stop.
cargo run -p osc-app --example loopback --release
cargo run -p osc-app --example loopback --release -- --plain --seconds 20   # log lines instead of a redrawn meter

# (b) beam window. Esc or close to quit.
cargo run -p osc-app --example beam --release
cargo run -p osc-app --example beam --release -- --backend dx12             # or vulkan / gl

# (c) four strip windows round the primary monitor, 30 s (Ctrl+C to stop early).
cargo run -p osc-app --example edge_strips --release
cargo run -p osc-app --example edge_strips --release -- --thickness 40 --seconds 60

# (d) fullscreen transparent overlay, 20 s (Ctrl+C to stop early).
cargo run -p osc-app --example dcomp_overlay --release
cargo run -p osc-app --example dcomp_overlay --release -- --low-power      # force the Intel iGPU
```
