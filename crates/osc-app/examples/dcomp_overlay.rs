//! Phase 0 spike (d): one fullscreen *transparent* click-through overlay on the primary monitor,
//! using wgpu's DX12 backend with `presentation_system = DxgiFromVisual` (a DirectComposition
//! visual swapchain) and a premultiplied-alpha surface.
//!
//! If it works you see a glowing green Lissajous figure and a scope trace floating over your
//! normal desktop, everything underneath stays visible and clickable, and focus never moves.
//! If it fails you see a black (or no) fullscreen window, or the program reports which stage failed.
//!
//! Run:   cargo run -p osc-app --example dcomp_overlay --release
//!        Stops after --seconds (default 20) or Ctrl+C in the terminal.
//! Flags: --seconds N
//!        --no-click-through   drop WS_EX_TRANSPARENT|WS_EX_LAYERED (diagnostic)
//!        --hwnd               use DxgiFromHwnd instead, to show the opaque baseline (diagnostic)
//!        --low-power          prefer the integrated GPU (hybrid laptops)
//!
//! Throwaway spike: see docs/history/SPIKES.md.

mod common;

#[cfg(not(windows))]
fn main() {
    eprintln!("dcomp_overlay is Windows-only");
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    imp::run()
}

#[cfg(windows)]
mod imp {
    use std::time::Instant;

    use anyhow::{Context, Result, bail};

    use crate::common::beam::{BeamRenderer, polyline};
    use crate::common::{self, win32};

    pub fn run() -> Result<()> {
        let args = common::Args::from_env();
        let seconds = args.value::<f32>("--seconds", 20.0);
        let click_through = !args.flag("--no-click-through");
        let use_visual = !args.flag("--hwnd");
        let power_preference = if args.flag("--low-power") {
            wgpu::PowerPreference::LowPower
        } else {
            wgpu::PowerPreference::HighPerformance
        };

        win32::set_dpi_aware();
        let rect = win32::primary_monitor();
        let foreground_before = win32::foreground();
        println!(
            "stage 1/5 window: fullscreen {}x{} popup, click-through={click_through}, \
             presentation={}",
            rect.2,
            rect.3,
            if use_visual {
                "DxgiFromVisual"
            } else {
                "DxgiFromHwnd"
            }
        );
        let hwnd = win32::create_overlay(
            "oscililiser dcomp overlay",
            rect,
            &win32::OverlayOptions {
                click_through,
                no_redirection_bitmap: use_visual,
            },
        )?;
        println!("  ex-style: {}", win32::ex_style_report(hwnd));
        win32::pump();

        let mut backend_options = wgpu::BackendOptions::default();
        backend_options.dx12.presentation_system = if use_visual {
            wgpu::Dx12SwapchainKind::DxgiFromVisual
        } else {
            wgpu::Dx12SwapchainKind::DxgiFromHwnd
        };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            backend_options,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        println!("stage 2/5 adapters (DX12):");
        for a in pollster::block_on(instance.enumerate_adapters(wgpu::Backends::DX12)) {
            println!("  - {}", common::describe_adapter(&a));
        }

        // SAFETY: hwnd outlives the surface (destroyed after the surface is dropped below).
        let surface = unsafe { instance.create_surface_unsafe(win32::surface_target(hwnd)) }
            .context("stage 3/5 FAILED: create_surface on the DX12 backend")?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .context("stage 3/5 FAILED: no DX12 adapter compatible with the surface")?;
        let adapter_desc = common::describe_adapter(&adapter);
        println!("stage 3/5 surface created; adapter: {adapter_desc}");
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;

        let caps = surface.get_capabilities(&adapter);
        println!(
            "stage 4/5 capabilities: formats {:?}\n            alpha modes {:?}\n            present modes {:?}",
            caps.formats, caps.alpha_modes, caps.present_modes
        );
        let alpha_mode = [
            wgpu::CompositeAlphaMode::PreMultiplied,
            wgpu::CompositeAlphaMode::PostMultiplied,
        ]
        .into_iter()
        .find(|m| caps.alpha_modes.contains(m));
        let alpha_mode = match alpha_mode {
            Some(m) => m,
            None if use_visual => bail!(
                "stage 4/5 FAILED: no premultiplied/postmultiplied alpha mode on {adapter_desc}; \
                 the overlay cannot be transparent"
            ),
            None => {
                println!("  (opaque baseline: only {:?})", caps.alpha_modes);
                wgpu::CompositeAlphaMode::Opaque
            }
        };
        run_loop(
            hwnd,
            surface,
            &adapter,
            device,
            queue,
            rect,
            seconds,
            alpha_mode,
            foreground_before,
            &adapter_desc,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn run_loop(
        hwnd: windows::Win32::Foundation::HWND,
        surface: wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        rect: (i32, i32, i32, i32),
        seconds: f32,
        alpha_mode: wgpu::CompositeAlphaMode,
        foreground_before: windows::Win32::Foundation::HWND,
        adapter_desc: &str,
    ) -> Result<()> {
        let (w, h) = (rect.2 as u32, rect.3 as u32);
        let mut config = surface
            .get_default_config(adapter, w, h)
            .context("surface unsupported")?;
        config.alpha_mode = alpha_mode;
        // Premultiplied output must be written in the encoding the compositor blends in. With an
        // *Srgb format the hardware encodes colour but not alpha, so colour > alpha and edges
        // go over-bright. Use a plain UNORM format and encode in the shader instead.
        let caps = surface.get_capabilities(adapter);
        if alpha_mode != wgpu::CompositeAlphaMode::Opaque
            && let Some(f) = [
                wgpu::TextureFormat::Bgra8Unorm,
                wgpu::TextureFormat::Rgba8Unorm,
            ]
            .into_iter()
            .find(|f| caps.formats.contains(f))
        {
            config.format = f;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);
        println!(
            "stage 5/5 configured: {:?} {}x{} alpha {:?} {:?}",
            config.format, w, h, config.alpha_mode, config.present_mode
        );
        let premultiplied = alpha_mode == wgpu::CompositeAlphaMode::PreMultiplied;
        let mut beam = BeamRenderer::new(&device, config.format, premultiplied);
        beam.resize(&device, w, h);
        beam.params.decay = 0.8;
        beam.params.halo_sigma = 14.0;

        win32::pump();
        let fg = win32::foreground();
        let focus_ok = fg != hwnd;
        let centre = (rect.0 + rect.2 / 2, rect.1 + rect.3 / 2);
        let hit = win32::window_at(centre);
        let click_ok = hit != hwnd;
        println!(
            "  focus: {} (foreground {}; before {})",
            if focus_ok {
                "not stolen (ok)"
            } else {
                "STOLEN"
            },
            win32::window_label(fg),
            win32::window_label(foreground_before)
        );
        println!(
            "  hit-test at screen centre -> {} {}",
            win32::window_label(hit),
            if click_ok {
                "(passes through, ok)"
            } else {
                "(CAUGHT by overlay)"
            }
        );

        let mut points = Vec::new();
        let mut segments = Vec::new();
        let start = Instant::now();
        let mut presented = 0u64;
        let mut errors = 0u64;
        let (fw, fh) = (w as f32, h as f32);
        while start.elapsed().as_secs_f32() < seconds && win32::pump() {
            let t = start.elapsed().as_secs_f32();
            segments.clear();

            // Lissajous 3:2 with drifting phase, in the centre.
            let r = fh.min(fw) * 0.28;
            points.clear();
            let n = 2400;
            for i in 0..=n {
                let u = i as f32 / n as f32 * std::f32::consts::TAU;
                points.push([
                    fw * 0.5 + r * (3.0 * u + t * 0.7).sin(),
                    fh * 0.5 + r * (2.0 * u).sin(),
                ]);
            }
            polyline(&points, 1.6, &mut segments);

            // A scope trace across the lower third.
            points.clear();
            let n = 1600;
            for i in 0..=n {
                let x = i as f32 / n as f32;
                let y = (std::f32::consts::TAU * (4.0 * x - t * 0.8)).sin()
                    * (0.5 + 0.5 * (std::f32::consts::TAU * x * 0.5 + t).sin());
                points.push([x * fw, fh * 0.8 - y * fh * 0.07]);
            }
            polyline(&points, 1.2, &mut segments);

            let frame = match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(f)
                | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    surface.configure(&device, &config);
                    errors += 1;
                    continue;
                }
                other => {
                    errors += 1;
                    if errors < 5 {
                        eprintln!("  frame skipped: {other:?}");
                    }
                    continue;
                }
            };
            let view = frame.texture.create_view(&Default::default());
            let mut encoder = device.create_command_encoder(&Default::default());
            beam.render(&device, &queue, &mut encoder, &view, [0.0, 0.0], &segments);
            queue.submit([encoder.finish()]);
            queue.present(frame);
            presented += 1;
        }
        let elapsed = start.elapsed().as_secs_f32();
        println!(
            "RESULT: presented {presented} frames in {elapsed:.1}s ({:.0} fps), {errors} acquire errors, \
             alpha {:?}, focus {}, click-through {}, adapter {adapter_desc}",
            presented as f32 / elapsed,
            alpha_mode,
            if focus_ok { "ok" } else { "FAILED" },
            if click_ok { "ok" } else { "FAILED" },
        );
        println!(
            "        Whether the desktop showed THROUGH the overlay is a visual check: \
             record it in docs/history/SPIKES.md."
        );
        drop(beam);
        drop(surface);
        win32::destroy(hwnd);
        Ok(())
    }
}
