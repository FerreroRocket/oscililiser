//! The panel's own winit window with egui-winit + egui-wgpu. Repaints on input, plus a slow tick for
//! host status, the cursor blink and the debounced save.

use crate::app::Panel;
use anyhow::{Context as _, Result};
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: egui_wgpu::Renderer,
    state: egui_winit::State,
}

struct WinApp {
    panel: Panel,
    ctx: egui::Context,
    gfx: Option<Gfx>,
    error: Option<anyhow::Error>,
    next_tick: Instant,
}

pub fn run(panel: Panel) -> Result<()> {
    let event_loop = EventLoop::new().context("create event loop")?;
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    let mut app = WinApp {
        panel,
        ctx,
        gfx: None,
        error: None,
        next_tick: Instant::now(),
    };
    event_loop.run_app(&mut app).context("event loop")?;
    app.panel.flush(true);
    match app.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl WinApp {
    fn init(&mut self, el: &ActiveEventLoop) -> Result<Gfx> {
        let window = Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_title("oscililiser — Control Panel")
                    .with_inner_size(LogicalSize::new(900.0, 700.0))
                    .with_min_inner_size(LogicalSize::new(820.0, 600.0)),
            )?,
        );
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .context("no GPU adapter for the control panel")?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("surface unsupported")?;
        let caps = surface.get_capabilities(&adapter);
        if let Some(f) = caps.formats.iter().find(|f| !f.is_srgb()) {
            config.format = *f;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);
        let renderer = egui_wgpu::Renderer::new(&device, config.format, Default::default());
        let state = egui_winit::State::new(
            self.ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(device.limits().max_texture_dimension_2d as usize),
        );
        Ok(Gfx {
            window,
            surface,
            device,
            queue,
            config,
            renderer,
            state,
        })
    }

    fn redraw(&mut self, el: &ActiveEventLoop) {
        let Some(g) = self.gfx.as_mut() else {
            return;
        };
        let raw = g.state.take_egui_input(&g.window);
        let panel = &mut self.panel;
        let out = self.ctx.run_ui(raw, |ui| panel.ui(ui));
        let delay = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay);
        g.state
            .handle_platform_output(&g.window, out.platform_output.clone());
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                g.surface.configure(&g.device, &g.config);
                g.window.request_redraw();
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        crate::gpu::paint(
            &g.device,
            &g.queue,
            &mut g.renderer,
            &view,
            [g.config.width, g.config.height],
            out,
            &self.ctx,
        );
        g.queue.present(frame);

        let req = std::mem::take(&mut self.panel.window);
        if req.close {
            self.panel.end_light_test();
            self.panel.flush(true);
            el.exit();
        }
        if req.minimize {
            g.window.set_minimized(true);
        }
        if req.maximize {
            g.window.set_maximized(!g.window.is_maximized());
        }
        if req.drag {
            let _ = g.window.drag_window();
        }
        let wake = self.panel.next_wake();
        let wake = delay.map_or(wake, |d| d.min(wake));
        if wake.is_zero() {
            g.window.request_redraw();
        }
        self.next_tick = Instant::now() + wake.max(std::time::Duration::from_millis(16));
    }
}

impl ApplicationHandler for WinApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match self.init(el) {
            Ok(g) => {
                g.window.request_redraw();
                self.gfx = Some(g);
            }
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(g) = self.gfx.as_mut() else {
            return;
        };
        let resp = g.state.on_window_event(&g.window, &event);
        match event {
            WindowEvent::CloseRequested => {
                self.panel.end_light_test();
                self.panel.flush(true);
                el.exit();
                return;
            }
            WindowEvent::Resized(size) => {
                g.config.width = size.width.max(1);
                g.config.height = size.height.max(1);
                g.surface.configure(&g.device, &g.config);
                g.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                self.redraw(el);
                return;
            }
            _ => {}
        }
        if resp.repaint {
            g.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if Instant::now() >= self.next_tick {
            if let Some(g) = &self.gfx {
                g.window.request_redraw();
            }
            self.next_tick = Instant::now() + self.panel.next_wake();
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.next_tick));
    }
}
