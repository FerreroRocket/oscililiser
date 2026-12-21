//! Phase 0 spike (b): a wgpu window drawing an additive-blended glowing beam that follows a sine.
//!
//! The trace is a time-sampled sine (slowly drifting frequency, a little FM wobble) drawn as
//! analytic Gaussian segments into an Rgba16Float buffer with additive blending and phosphor
//! decay, then tonemapped. Brightness follows 1/beam-speed, so peaks glow and slopes are faint.
//!
//! Run:   cargo run -p osc-app --example beam --release
//! Keys:  Esc quits.
//! Flags: --backend dx12|vulkan|gl   (default: wgpu's choice)
//!        --seconds N                quit after N seconds
//!
//! Throwaway spike: see docs/history/SPIKES.md.

mod common;

use std::sync::Arc;
use std::time::Instant;

use common::beam::{BeamRenderer, Segment, polyline};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

struct Gpu {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    beam: BeamRenderer,
}

struct App {
    backends: wgpu::Backends,
    gpu: Option<Gpu>,
    start: Instant,
    quit_after: Option<f32>,
    frames: u64,
    last_report: Instant,
    points: Vec<[f32; 2]>,
    segments: Vec<Segment>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_title("oscililiser spike: beam")
                        .with_inner_size(PhysicalSize::new(1280, 720)),
                )
                .expect("create window"),
        );
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: self.backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance
            .create_surface(window.clone())
            .expect("create surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .expect("no compatible adapter");
        println!("adapter: {}", common::describe_adapter(&adapter));
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .expect("request device");
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("surface unsupported by adapter");
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);
        println!(
            "surface: {:?} {}x{} {:?}",
            config.format, config.width, config.height, config.present_mode
        );
        let mut beam = BeamRenderer::new(&device, config.format, false);
        beam.resize(&device, config.width, config.height);
        self.gpu = Some(Gpu {
            window,
            surface,
            device,
            queue,
            config,
            beam,
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested
            | WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(gpu) = &mut self.gpu
                    && size.width > 0
                    && size.height > 0
                {
                    gpu.config.width = size.width;
                    gpu.config.height = size.height;
                    gpu.surface.configure(&gpu.device, &gpu.config);
                    gpu.beam.resize(&gpu.device, size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => self.draw(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(gpu) = &self.gpu {
            gpu.window.request_redraw();
        }
    }
}

impl App {
    fn draw(&mut self, event_loop: &ActiveEventLoop) {
        let t = self.start.elapsed().as_secs_f32();
        if self.quit_after.is_some_and(|q| t >= q) {
            event_loop.exit();
        }
        let Some(gpu) = &mut self.gpu else { return };
        let (w, h) = (gpu.config.width as f32, gpu.config.height as f32);

        // A sweep across the screen, sampled at equal time steps. Frequency drifts like a reese
        // glide; a small FM term makes the turning points move.
        let n = 1400;
        let cycles = 3.0 + 1.5 * (t * 0.35).sin();
        self.points.clear();
        for i in 0..=n {
            let x = i as f32 / n as f32;
            let phase = std::f32::consts::TAU * (cycles * x - t * 0.6);
            let fm = 0.35 * (std::f32::consts::TAU * x * 0.5 + t * 1.3).sin();
            let y = (phase + fm).sin() * (0.32 + 0.05 * (t * 2.1).sin());
            self.points.push([x * w, h * 0.5 - y * h]);
        }
        self.segments.clear();
        polyline(&self.points, 2.2, &mut self.segments);

        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                gpu.surface.configure(&gpu.device, &gpu.config);
                return;
            }
            other => {
                eprintln!("skipping frame: {other:?}");
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        gpu.beam.render(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &view,
            [0.0, 0.0],
            &self.segments,
        );
        gpu.queue.submit([encoder.finish()]);
        gpu.window.pre_present_notify();
        gpu.queue.present(frame);

        self.frames += 1;
        if self.last_report.elapsed().as_secs_f32() >= 2.0 {
            println!(
                "{:.0} fps, {} segments",
                self.frames as f32 / self.last_report.elapsed().as_secs_f32(),
                self.segments.len()
            );
            self.frames = 0;
            self.last_report = Instant::now();
        }
    }
}

fn main() -> anyhow::Result<()> {
    let args = common::Args::from_env();
    let backends = match args.string("--backend", "").as_str() {
        "dx12" => wgpu::Backends::DX12,
        "vulkan" => wgpu::Backends::VULKAN,
        "gl" => wgpu::Backends::GL,
        _ => wgpu::Backends::all(),
    };
    let quit_after = args.value::<f32>("--seconds", 0.0);
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        backends,
        gpu: None,
        start: Instant::now(),
        quit_after: (quit_after > 0.0).then_some(quit_after),
        frames: 0,
        last_report: Instant::now(),
        points: Vec::new(),
        segments: Vec::new(),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
