//! Edge mode (Windows): one transparent, click-through, always-on-top overlay over the primary monitor
//! that draws only a frame band around the screen (PLAN §3.4, the "single overlay" backend proven by
//! the Phase 0 `dcomp_overlay` spike: wgpu DX12 with `DxgiFromVisual` and a premultiplied surface).
//!
//! Raw Win32 rather than winit: winit 0.30 rewrites the extended style when window state changes and
//! would drop `WS_EX_NOACTIVATE` / `WS_EX_TOOLWINDOW` (see docs/history/SPIKES.md).

use crate::Live;
use anyhow::{Context, Result, bail};
use osc_core::Config;
use osc_render::Renderer;
use std::num::NonZeroIsize;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("oscililiser_edge");

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // Click-through even if hit-testing reaches us.
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Borderless, topmost, no-activate, toolwindow, click-through popup with no redirection bitmap.
fn create_overlay(x: i32, y: i32, w: i32, h: i32) -> Result<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassExW(&wc); // a second registration fails harmlessly
        let ex = WS_EX_TOPMOST
            | WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW
            | WS_EX_TRANSPARENT
            | WS_EX_LAYERED
            | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(
            ex,
            CLASS,
            w!("oscililiser edge"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .context("CreateWindowExW")?;
        // A layered window with no attributes is never drawn.
        SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA)
            .context("SetLayeredWindowAttributes")?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )?;
        Ok(hwnd)
    }
}

/// Pump pending messages without blocking. False once WM_QUIT arrives.
fn pump() -> bool {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

/// Run edge mode until the console is closed / Ctrl+C.
pub fn run(config: &Config, live: &mut Live) -> Result<()> {
    // DPI awareness first, so the screen size below is in physical pixels (the whole screen on a
    // scaled laptop display, not the top-left part of it).
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let hwnd = create_overlay(0, 0, w, h)?;
    pump();

    let mut backend_options = wgpu::BackendOptions::default();
    backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12,
        backend_options,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(wgpu::rwh::RawDisplayHandle::Windows(
            wgpu::rwh::WindowsDisplayHandle::new(),
        )),
        raw_window_handle: wgpu::rwh::RawWindowHandle::Win32(wgpu::rwh::Win32WindowHandle::new(
            NonZeroIsize::new(hwnd.0 as isize).context("null HWND")?,
        )),
    };
    // SAFETY: the window lives until the end of this function, after the surface is dropped.
    let surface = unsafe { instance.create_surface_unsafe(target) }
        .context("create_surface on DX12 (DirectComposition)")?;
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: Some(&surface),
        ..Default::default()
    }))
    .context("no DX12 adapter for the overlay")?;
    let info = adapter.get_info();
    outln!(
        "edge overlay on {} ({:?}), {w}x{h}",
        info.name,
        info.backend
    );
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let caps = surface.get_capabilities(&adapter);
    if !caps
        .alpha_modes
        .contains(&wgpu::CompositeAlphaMode::PreMultiplied)
    {
        bail!(
            "this GPU can't present a premultiplied transparent surface ({:?}); edge mode needs it",
            caps.alpha_modes
        );
    }
    let mut cfg = surface
        .get_default_config(&adapter, w as u32, h as u32)
        .context("surface unsupported")?;
    cfg.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied;
    // Premultiplied output must be in the compositor's encoding: a plain UNORM format, encoded in the shader.
    if let Some(f) = [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
    ]
    .into_iter()
    .find(|f| caps.formats.contains(f))
    {
        cfg.format = f;
    }
    let pace = crate::low_latency_present(config, &caps, &mut cfg, None);
    surface.configure(&device, &cfg);
    let mut renderer =
        Renderer::new(&device, cfg.format, &config.render).map_err(|e| anyhow::anyhow!(e))?;
    renderer.resize(&device, cfg.width, cfg.height);
    renderer.set_edge_overlay(true);
    renderer.set_stage_quality(config.show.quality, &info);
    let mut c = live.director.controls();
    c.edge_mode = true;
    c.edge_area = 0.25; // matches the band and edge-strobe mask in crt.wgsl
    live.director.set_controls(c);
    // Phase 14D: the light show in edge mode (show.edge_intensity, beams steered out to the edges).
    live.director
        .set_view(cfg.width as f32 / cfg.height.max(1) as f32, true);
    outln!("edge mode running: work normally underneath; Ctrl+C here to quit.");

    let mut last_draw = std::time::Instant::now();
    let mut last_present = std::time::Instant::now();
    while pump() {
        if let Some(period) = pace {
            // Mailbox doesn't block in present: pace the loop ourselves.
            let next = last_draw + period;
            let now = std::time::Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            }
            last_draw = std::time::Instant::now();
        }
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&device, &cfg);
                std::thread::sleep(std::time::Duration::from_millis(16));
                continue;
            }
            // Occluded / timeout (screen locked, display off): don't spin.
            _ => {
                std::thread::sleep(std::time::Duration::from_millis(16));
                continue;
            }
        };
        // Sample the stream clock after the (possibly blocking) acquire, so the scene is fresh.
        let now = std::time::Instant::now();
        let frame_s = now.duration_since(last_present).as_secs_f32();
        last_present = now;
        crate::stage_frame(&mut renderer, &info, live, frame_s);
        let (scene, wave) = live.next();
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&device, &queue, &mut encoder, &view, &scene, wave);
        queue.submit([encoder.finish()]);
        queue.present(frame);
    }
    drop(surface);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}
