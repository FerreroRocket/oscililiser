//! Phase 0 spike (c): four always-on-top, click-through, no-activate, toolwindow strip windows
//! around the primary monitor, animating one continuous beam that travels around the perimeter.
//!
//! Each strip is an opaque raw Win32 popup (WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_LAYERED |
//! WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) with its own wgpu surface. All four render the same
//! screen-space trace, each offset by its own origin, so the beam crosses corners seamlessly
//! (the "perimeter canvas" idea from PLAN §3.4).
//!
//! Run:   cargo run -p osc-app --example edge_strips --release
//!        Keep working in other windows: the strips must not take focus or catch clicks.
//!        Stops after --seconds (default 30) or Ctrl+C in the terminal.
//! Flags: --thickness PX            strip thickness in physical pixels (default 24)
//!        --seconds N               run time (default 30)
//!        --backend dx12|vulkan|gl  (default dx12)
//!        --visual                  DX12 DxgiFromVisual swapchains instead of DxgiFromHwnd
//!        --no-click-through        drop WS_EX_TRANSPARENT|WS_EX_LAYERED (diagnostic)
//!
//! Throwaway spike: see docs/history/SPIKES.md.

mod common;

#[cfg(not(windows))]
fn main() {
    eprintln!("edge_strips is Windows-only");
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    imp::run()
}

#[cfg(windows)]
mod imp {
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result};

    use crate::common::beam::{BeamRenderer, Segment};
    use crate::common::{self, win32};

    struct Strip {
        name: &'static str,
        hwnd: windows::Win32::Foundation::HWND,
        rect: (i32, i32, i32, i32),
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
        beam: Option<BeamRenderer>,
    }

    pub fn run() -> Result<()> {
        let args = common::Args::from_env();
        let t = args.value::<i32>("--thickness", 24).max(2);
        let seconds = args.value::<f32>("--seconds", 30.0);
        let click_through = !args.flag("--no-click-through");
        let visual = args.flag("--visual");
        let backends = match args.string("--backend", "dx12").as_str() {
            "vulkan" => wgpu::Backends::VULKAN,
            "gl" => wgpu::Backends::GL,
            _ => wgpu::Backends::DX12,
        };

        win32::set_dpi_aware();
        let (sx, sy, sw, sh) = win32::primary_monitor();
        println!("primary monitor: {sw}x{sh} physical px, strip thickness {t}px");
        let foreground_before = win32::foreground();

        let rects = [
            ("top", (sx, sy, sw, t)),
            ("bottom", (sx, sy + sh - t, sw, t)),
            ("left", (sx, sy + t, t, sh - 2 * t)),
            ("right", (sx + sw - t, sy + t, t, sh - 2 * t)),
        ];
        let opts = win32::OverlayOptions {
            click_through,
            no_redirection_bitmap: visual,
        };

        let mut backend_options = wgpu::BackendOptions::default();
        if visual {
            backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            backend_options,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let mut strips = Vec::new();
        for (name, rect) in rects {
            let hwnd = win32::create_overlay(&format!("oscililiser strip {name}"), rect, &opts)?;
            // SAFETY: the window lives until the end of run(), after the surface is dropped.
            let surface = unsafe { instance.create_surface_unsafe(win32::surface_target(hwnd)) }
                .with_context(|| format!("create surface for {name} strip"))?;
            strips.push(Strip {
                name,
                hwnd,
                rect,
                surface,
                config: placeholder_config(),
                beam: None,
            });
        }
        win32::pump();

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&strips[0].surface),
            ..Default::default()
        }))
        .context("no adapter compatible with the strip surfaces")?;
        println!("adapter: {}", common::describe_adapter(&adapter));
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;

        for s in &mut strips {
            let caps = s.surface.get_capabilities(&adapter);
            let (w, h) = (s.rect.2 as u32, s.rect.3 as u32);
            let mut config = s
                .surface
                .get_default_config(&adapter, w, h)
                .with_context(|| format!("{} strip surface unsupported", s.name))?;
            // Four swapchains in one loop: don't let each present block on vblank; we pace ourselves.
            config.present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else {
                wgpu::PresentMode::AutoNoVsync
            };
            config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
            s.surface.configure(&device, &config);
            let mut beam = BeamRenderer::new(&device, config.format, false);
            beam.resize(&device, w, h);
            beam.params.halo_sigma = (t as f32 * 0.3).max(3.0);
            beam.params.decay = 0.86;
            println!(
                "  {:>6} strip {:?}: {:?} {:?} alpha {:?}  ex-style {}",
                s.name,
                s.rect,
                config.format,
                config.present_mode,
                caps.alpha_modes,
                win32::ex_style_report(s.hwnd)
            );
            s.config = config;
            s.beam = Some(beam);
        }

        // Self-checks: focus not stolen, clicks pass through.
        win32::pump();
        let foreground_after = win32::foreground();
        let focus_ok = foreground_after == foreground_before
            || !strips.iter().any(|s| s.hwnd == foreground_after);
        println!(
            "focus: {} (foreground is {})",
            if focus_ok {
                "NOT stolen (ok)"
            } else {
                "STOLEN by a strip"
            },
            win32::window_label(foreground_after)
        );
        let mut click_through_ok = true;
        for s in &strips {
            let centre = (s.rect.0 + s.rect.2 / 2, s.rect.1 + s.rect.3 / 2);
            let hit = win32::window_at(centre);
            let ours = strips.iter().any(|o| o.hwnd == hit);
            click_through_ok &= !ours;
            println!(
                "  hit-test at {:>6} centre {centre:?} -> {}{}",
                s.name,
                win32::window_label(hit),
                if ours {
                    "  (CAUGHT by strip)"
                } else {
                    "  (passes through, ok)"
                }
            );
        }

        // Animate.
        let perimeter = Perimeter::new(sx as f32, sy as f32, sw as f32, sh as f32, t as f32);
        let mut segments = Vec::new();
        let start = Instant::now();
        let mut frames = 0u64;
        let mut last_report = Instant::now();
        let frame_budget = Duration::from_secs_f32(1.0 / 60.0);
        while start.elapsed().as_secs_f32() < seconds && win32::pump() {
            let frame_start = Instant::now();
            let time = start.elapsed().as_secs_f32();
            perimeter.trace(time, t as f32, &mut segments);

            // One renderer (own buffers) per strip, so one encoder and one submit suffice.
            let mut encoder = device.create_command_encoder(&Default::default());
            let mut frames_out = Vec::new();
            for s in &mut strips {
                let frame = match s.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(f)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
                    wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                        s.surface.configure(&device, &s.config);
                        continue;
                    }
                    _ => continue,
                };
                let view = frame.texture.create_view(&Default::default());
                s.beam.as_mut().expect("configured").render(
                    &device,
                    &queue,
                    &mut encoder,
                    &view,
                    [s.rect.0 as f32, s.rect.1 as f32],
                    &segments,
                );
                frames_out.push(frame);
            }
            queue.submit([encoder.finish()]);
            for f in frames_out {
                queue.present(f);
            }
            frames += 1;
            if last_report.elapsed().as_secs_f32() >= 5.0 {
                println!(
                    "t={time:5.1}s {:.0} fps, {} segments/strip",
                    frames as f32 / last_report.elapsed().as_secs_f32(),
                    segments.len()
                );
                frames = 0;
                last_report = Instant::now();
            }
            if let Some(rest) = frame_budget.checked_sub(frame_start.elapsed()) {
                std::thread::sleep(rest);
            }
        }

        println!(
            "RESULT: 4 strips ran {:.1}s on {}; focus {}; click-through {}",
            start.elapsed().as_secs_f32(),
            adapter.get_info().name,
            if focus_ok { "ok" } else { "FAILED" },
            if click_through_ok { "ok" } else { "FAILED" }
        );
        for s in strips {
            let hwnd = s.hwnd;
            drop(s);
            win32::destroy(hwnd);
        }
        Ok(())
    }

    fn placeholder_config() -> wgpu::SurfaceConfiguration {
        wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Bgra8Unorm,
            color_space: Default::default(),
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
        }
    }

    /// The strip centre-line, clockwise from the top-left corner, as one continuous path.
    struct Perimeter {
        corners: [[f32; 2]; 4],
        lengths: [f32; 4],
        total: f32,
    }

    impl Perimeter {
        fn new(x: f32, y: f32, w: f32, h: f32, t: f32) -> Self {
            let (l, r, top, bot) = (x + t * 0.5, x + w - t * 0.5, y + t * 0.5, y + h - t * 0.5);
            let corners = [[l, top], [r, top], [r, bot], [l, bot]];
            let lengths = [r - l, bot - top, r - l, bot - top];
            Self {
                corners,
                lengths,
                total: lengths.iter().sum(),
            }
        }

        /// Position and inward normal at arc length `s`.
        fn at(&self, s: f32) -> ([f32; 2], [f32; 2]) {
            let mut s = s.rem_euclid(self.total);
            for i in 0..4 {
                if s <= self.lengths[i] {
                    let a = self.corners[i];
                    let b = self.corners[(i + 1) % 4];
                    let f = s / self.lengths[i];
                    let p = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
                    let normal = [[0.0, 1.0], [-1.0, 0.0], [0.0, -1.0], [1.0, 0.0]][i];
                    return (p, normal);
                }
                s -= self.lengths[i];
            }
            (self.corners[0], [0.0, 1.0])
        }

        /// A zigzag/sine hybrid running all the way round, with three bright packets travelling
        /// clockwise. Segments are equal steps of "time" along the path.
        fn trace(&self, time: f32, t: f32, out: &mut Vec<Segment>) {
            out.clear();
            let step = 2.0;
            let n = (self.total / step) as usize;
            let amp = t * 0.32;
            let wavelength = 70.0;
            let speed = 700.0;
            let sharpness = 0.5 + 0.5 * (time * 0.7).sin(); // 0 = sine, 1 = zigzag
            let heads: Vec<f32> = (0..3)
                .map(|k| (time * speed + k as f32 * self.total / 3.0).rem_euclid(self.total))
                .collect();
            let mut prev: Option<[f32; 2]> = None;
            for i in 0..=n {
                let s = i as f32 * step;
                let (p, nrm) = self.at(s);
                let ph = s / wavelength - time * 2.0;
                let sine = (ph * std::f32::consts::TAU).sin();
                let tri = 4.0 * (ph - (ph + 0.5).floor()).abs() - 1.0;
                let d = amp * (sine + (tri - sine) * sharpness);
                let q = [p[0] + nrm[0] * d, p[1] + nrm[1] * d];
                let mut energy = 0.12;
                for &h in &heads {
                    // distance behind the head, wrapping round the loop
                    let behind = (h - s).rem_euclid(self.total);
                    if behind < 600.0 {
                        energy += 2.2 * (-behind / 160.0).exp();
                    }
                }
                if let Some(a) = prev {
                    out.push(Segment { a, b: q, energy });
                }
                prev = Some(q);
            }
        }
    }
}
