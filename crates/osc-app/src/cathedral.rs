//! Phase 16: the Cathedral app (`osc-app --cathedral`): a window you walk around a church in.
//!
//! Audio, events, latency, sync-out and live settings are the visualiser's own ([`crate::Feed`]), with the
//! voice split always on. Each frame: stream time → `Walker::step` → `Conductor::update` →
//! `Walker::camera` → `CathedralRenderer::render`. The church is built on its own thread while the window
//! shows "loading", and the render thread never waits on analysis. Without audio it runs on in silence.
//!
//! Keys: see [`KEYS`]. Movement uses physical key positions (so AZERTY works); the other commands use the
//! letters on the keys. After `cathedral.tour_after_s` without input the camera tours by itself; moving
//! gives control back.

use crate::{Args, Feed, Snapshot, host, low_latency_present, reload, start_audio, sync};
use anyhow::{Context, Result};
use osc_cathedral::{Conductor, Controls, Input, Model, WalkInput, WalkMode, Walker};
use osc_cathedral_render::CathedralRenderer;
use osc_core::cathedral::{CathedralState, World};
use osc_core::{Config, MusicState};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

const TITLE: &str = "oscililiser cathedral";

/// The key help (`H`).
const KEYS: &str = "\
  click: look with the mouse · Esc: release the mouse, again: quit
  WASD / arrows walk · Space jump (up) · Ctrl or C down (flying) · Shift run
  V walk / fly · T tour on / off · 1-6 hold a world (again: let go)
  B building whole / broken / auto · N neon skeleton on / off / auto · L strobe on / off
  F11 or F fullscreen · F1 control panel · [ ] sync delay (sync-out) · I debug line · H this help";

/// Longest time step the walker takes (after a stall it must not jump through a wall).
const MAX_DT: f32 = 0.1;
/// Mouse counts in one frame that count as "moving" (ends a tour).
const LOOK_WAKES: f32 = 3.0;

/// A key command (movement is separate, see [`walk_input`]).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Command {
    Escape,
    Fullscreen,
    Panel,
    Help,
    Debug,
    Tour,
    Fly,
    World(usize),
    Whole,
    Skeleton,
    Strobe,
    /// Sync-out delay, ms.
    Delay(f64),
}

/// The physical keys that move.
fn is_movement(code: KeyCode) -> bool {
    use KeyCode::*;
    matches!(
        code,
        KeyW | KeyA
            | KeyS
            | KeyD
            | ArrowUp
            | ArrowDown
            | ArrowLeft
            | ArrowRight
            | Space
            | KeyC
            | ControlLeft
            | ControlRight
            | ShiftLeft
            | ShiftRight
    )
}

/// The movement the held keys ask for (no mouse).
fn walk_input(held: &HashSet<KeyCode>) -> WalkInput {
    use KeyCode::*;
    let any = |keys: &[KeyCode]| keys.iter().any(|k| held.contains(k));
    let axis =
        |plus: &[KeyCode], minus: &[KeyCode]| f32::from(i8::from(any(plus)) - i8::from(any(minus)));
    WalkInput {
        forward: axis(&[KeyW, ArrowUp], &[KeyS, ArrowDown]),
        right: axis(&[KeyD, ArrowRight], &[KeyA, ArrowLeft]),
        up: axis(&[Space], &[KeyC, ControlLeft, ControlRight]),
        look: [0.0; 2],
        run: any(&[ShiftLeft, ShiftRight]),
    }
}

/// The command for a key press. Digits and brackets also go by position (AZERTY, German layouts).
fn command(code: Option<KeyCode>, logical: &Key) -> Option<Command> {
    use KeyCode::*;
    if code.is_some_and(is_movement) {
        return None;
    }
    let world = match code {
        Some(Digit1 | Numpad1) => Some(0),
        Some(Digit2 | Numpad2) => Some(1),
        Some(Digit3 | Numpad3) => Some(2),
        Some(Digit4 | Numpad4) => Some(3),
        Some(Digit5 | Numpad5) => Some(4),
        Some(Digit6 | Numpad6) => Some(5),
        _ => None,
    };
    if let Some(w) = world {
        return Some(Command::World(w));
    }
    match logical {
        Key::Named(NamedKey::Escape) => Some(Command::Escape),
        Key::Named(NamedKey::F11) => Some(Command::Fullscreen),
        Key::Named(NamedKey::F1) => Some(Command::Panel),
        Key::Character(s) => match s.to_ascii_lowercase().as_str() {
            "f" => Some(Command::Fullscreen),
            "h" => Some(Command::Help),
            "i" => Some(Command::Debug),
            "t" => Some(Command::Tour),
            "v" => Some(Command::Fly),
            "b" => Some(Command::Whole),
            "n" => Some(Command::Skeleton),
            "l" => Some(Command::Strobe),
            "[" => Some(Command::Delay(-10.0)),
            "]" => Some(Command::Delay(10.0)),
            _ => None,
        },
        _ => match code {
            Some(BracketLeft) => Some(Command::Delay(-10.0)),
            Some(BracketRight) => Some(Command::Delay(10.0)),
            _ => None,
        },
    }
}

/// auto → on → off → auto.
fn cycle(x: Option<bool>) -> Option<bool> {
    match x {
        None => Some(true),
        Some(true) => Some(false),
        Some(false) => None,
    }
}

fn word(x: Option<bool>, on: &'static str, off: &'static str) -> &'static str {
    match x {
        None => "auto",
        Some(true) => on,
        Some(false) => off,
    }
}

/// Change `c` for the commands that only hold the show; returns the line to print.
fn hold(c: &mut Controls, cmd: Command) -> Option<String> {
    match cmd {
        Command::World(i) => {
            let w = *World::ALL.get(i)?;
            c.world = (c.world != Some(w)).then_some(w);
            Some(match c.world {
                Some(w) => format!("world held: {w:?}"),
                None => "world: the music decides".into(),
            })
        }
        Command::Whole => {
            c.whole = cycle(c.whole);
            Some(format!("building: {}", word(c.whole, "whole", "broken")))
        }
        Command::Skeleton => {
            c.skeleton = cycle(c.skeleton);
            Some(format!("neon skeleton: {}", word(c.skeleton, "on", "off")))
        }
        Command::Strobe => {
            c.strobe_enabled = !c.strobe_enabled;
            Some(format!(
                "strobe {}",
                if c.strobe_enabled { "ON" } else { "off" }
            ))
        }
        _ => None,
    }
}

/// Switches to the tour when nobody touches the controls, and back.
struct Tour {
    /// The mode to go back to.
    back: WalkMode,
    last_input: Instant,
}

impl Tour {
    fn new(now: Instant) -> Tour {
        Tour {
            back: WalkMode::Walk,
            last_input: now,
        }
    }

    /// The mode to switch to, if any. `moving` = movement keys or the mouse this frame.
    fn update(
        &mut self,
        mode: WalkMode,
        moving: bool,
        after_s: f32,
        now: Instant,
    ) -> Option<WalkMode> {
        if moving {
            self.last_input = now;
            return (mode == WalkMode::Tour).then_some(self.back);
        }
        let idle = now.saturating_duration_since(self.last_input).as_secs_f32();
        if mode != WalkMode::Tour && after_s > 0.0 && idle >= after_s {
            self.back = mode;
            return Some(WalkMode::Tour);
        }
        None
    }

    /// `T`: the tour on or off.
    fn toggle(&mut self, mode: WalkMode, now: Instant) -> WalkMode {
        self.last_input = now;
        if mode == WalkMode::Tour {
            self.back
        } else {
            self.back = mode;
            WalkMode::Tour
        }
    }

    /// `V`: walk ↔ fly (also leaves the tour).
    fn walk_or_fly(&mut self, mode: WalkMode, now: Instant) -> WalkMode {
        self.last_input = now;
        let from = if mode == WalkMode::Tour {
            self.back
        } else {
            mode
        };
        if from == WalkMode::Fly {
            WalkMode::Walk
        } else {
            WalkMode::Fly
        }
    }
}

struct Gpu {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    adapter: wgpu::AdapterInfo,
    /// Frame period when the present mode doesn't pace the loop.
    pace: Option<Duration>,
    last_draw: Instant,
    /// `None` until the church is built.
    scene: Option<(Model, CathedralRenderer)>,
}

/// Without audio: snapshots of silence, so stream time still runs.
struct Silence {
    snaps: triple_buffer::Input<Snapshot>,
    epoch: Instant,
}

impl Silence {
    fn feed(&mut self) {
        self.snaps.write(Snapshot {
            state: MusicState {
                time: self.epoch.elapsed().as_secs_f64(),
                silent: true,
                ..MusicState::default()
            },
            at: Instant::now(),
            ..Snapshot::default()
        });
    }
}

struct App {
    config: Config,
    settings: std::path::PathBuf,
    feed: Feed,
    silence: Option<Silence>,
    conductor: Conductor,
    walker: Walker,
    /// The last frame's show (the tour follows the music through it).
    show: CathedralState,
    model: mpsc::Receiver<Model>,
    gpu: Option<Gpu>,
    held: HashSet<KeyCode>,
    look: [f32; 2],
    captured: bool,
    tour: Tour,
    /// The last frame couldn't be drawn: don't spin.
    stalled: bool,
    error: Option<anyhow::Error>,
    stop: Arc<AtomicBool>,
}

impl App {
    fn create_gpu(&self, event_loop: &ActiveEventLoop) -> Result<Gpu> {
        let monitor = event_loop
            .available_monitors()
            .nth(self.config.display.monitor)
            .or_else(|| event_loop.primary_monitor());
        let fullscreen = self
            .config
            .cathedral
            .fullscreen
            .then_some(Fullscreen::Borderless(monitor));
        let window = Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title(format!("{TITLE} — loading"))
                    .with_inner_size(PhysicalSize::new(1600, 900))
                    .with_fullscreen(fullscreen),
            )?,
        );
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .context("no compatible GPU adapter")?;
        let info = adapter.get_info();
        outln!("GPU: {} ({:?})", info.name, info.backend);
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("surface not supported by the adapter")?;
        let refresh_hz = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .map(|mhz| f64::from(mhz) / 1000.0);
        let pace = low_latency_present(
            &self.config,
            &surface.get_capabilities(&adapter),
            &mut config,
            refresh_hz,
        );
        surface.configure(&device, &config);
        Ok(Gpu {
            window,
            surface,
            device,
            queue,
            config,
            adapter: info,
            pace,
            last_draw: Instant::now(),
            scene: None,
        })
    }

    /// Give up (printed, and the exit code says so).
    fn fail(&mut self, event_loop: &ActiveEventLoop, e: anyhow::Error) {
        self.error = Some(e);
        event_loop.exit();
    }

    fn capture(&mut self, on: bool) {
        let Some(gpu) = &self.gpu else { return };
        let w = &gpu.window;
        if on {
            // Windows has no "locked" grab: confine instead (the look comes from raw device motion).
            if let Err(e) = w
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| w.set_cursor_grab(CursorGrabMode::Confined))
            {
                outln!("can't capture the mouse: {e}");
            }
            w.set_cursor_visible(false);
        } else {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_cursor_visible(true);
            self.look = [0.0; 2];
        }
        self.captured = on;
    }

    fn key(&mut self, event_loop: &ActiveEventLoop, cmd: Command) {
        let now = Instant::now();
        self.tour.last_input = now;
        match cmd {
            Command::Escape => {
                if self.captured {
                    self.capture(false);
                } else {
                    event_loop.exit();
                }
            }
            Command::Fullscreen => {
                if let Some(gpu) = &self.gpu {
                    let fs = match gpu.window.fullscreen() {
                        Some(_) => None,
                        None => Some(Fullscreen::Borderless(None)),
                    };
                    gpu.window.set_fullscreen(fs);
                }
            }
            Command::Panel => {
                self.capture(false);
                host::open_panel(&self.settings);
            }
            Command::Help => outln!("\n{KEYS}\n"),
            Command::Debug => self.debug_line(),
            Command::Tour => {
                let m = self.tour.toggle(self.walker.mode(), now);
                self.walker.set_mode(m);
                outln!("{m:?}");
            }
            Command::Fly => {
                let m = self.tour.walk_or_fly(self.walker.mode(), now);
                self.walker.set_mode(m);
                outln!("{m:?}");
            }
            Command::Delay(ms) => match &self.feed.sync {
                Some(ctl) => ctl.nudge(ms),
                None => outln!("[ / ] change the audio delay in sync-out mode only"),
            },
            cmd => {
                let mut c = self.conductor.controls();
                if let Some(line) = hold(&mut c, cmd) {
                    if cmd == Command::Strobe && !self.config.flash.strobe_enabled {
                        outln!("the strobe is switched off in the settings (control panel)");
                    } else {
                        self.conductor.set_controls(c);
                        outln!("{line}");
                    }
                }
            }
        }
    }

    fn debug_line(&mut self) {
        let s = self.feed.state();
        let p = self.walker.eye();
        let tier = self.gpu.as_ref().map_or("?", |g| g.adapter.name.as_str());
        outln!(
            "t {:.1}s  {:.1} BPM (conf {:.2})  section {}  world {:?}  {:?} at {:.1},{:.1},{:.1}  on {tier}",
            s.time,
            s.tempo_bpm,
            s.tempo_conf,
            s.section.name(),
            self.show.world.kind,
            self.walker.mode(),
            p[0],
            p[1],
            p[2],
        );
    }

    /// Settings saved while we run.
    fn reload(&mut self) {
        let Some(r) = self.feed.reload() else { return };
        self.conductor.set_config(&r.config);
        self.walker.set_config(&r.config.cathedral);
        if r.has("cathedral.quality")
            && let Some((_, renderer)) = self.gpu.as_mut().and_then(|g| g.scene.as_mut())
        {
            renderer.set_quality(r.config.cathedral.quality);
        }
        r.print();
        self.config = r.config;
    }

    /// The church has arrived: build its renderer.
    fn load(&mut self) -> Result<()> {
        let Some(gpu) = &mut self.gpu else {
            return Ok(());
        };
        if gpu.scene.is_some() {
            return Ok(());
        }
        let model = match self.model.try_recv() {
            Ok(m) => m,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("building the church failed"),
        };
        let mut renderer = CathedralRenderer::new(
            &gpu.device,
            &gpu.queue,
            gpu.config.format,
            &model,
            self.config.cathedral.quality,
            &gpu.adapter,
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        renderer.resize(&gpu.device, gpu.config.width, gpu.config.height);
        let (full, _) = model.triangles();
        outln!(
            "church built: {} stones, {:.2} M triangles",
            model.pieces.len(),
            full as f64 / 1e6
        );
        gpu.window.set_title(TITLE);
        gpu.scene = Some((model, renderer));
        // The tour's countdown starts when there is something to see.
        self.tour.last_input = Instant::now();
        Ok(())
    }

    fn draw(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(e) = self.load() {
            self.fail(event_loop, e);
            return;
        }
        let Some(gpu) = &mut self.gpu else { return };
        if gpu.window.is_minimized() == Some(true) {
            return;
        }
        // Acquire before reading the clock: with vsync this is where the loop waits.
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                gpu.surface.configure(&gpu.device, &gpu.config);
                self.stalled = true;
                return;
            }
            _ => {
                self.stalled = true;
                return;
            }
        };
        self.stalled = false;
        let now = Instant::now();
        let frame_s = now.duration_since(gpu.last_draw).as_secs_f32();
        gpu.last_draw = now;
        self.reload();
        if let Some(s) = &mut self.silence {
            s.feed();
        }
        let (time, dt) = self.feed.tick();
        let Some(gpu) = &mut self.gpu else { return };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        match &mut gpu.scene {
            Some((model, renderer)) => {
                let dt = dt.min(MAX_DT);
                let mut walk = walk_input(&self.held);
                walk.look = std::mem::take(&mut self.look);
                let moving = walk.forward != 0.0
                    || walk.right != 0.0
                    || walk.up != 0.0
                    || walk.look[0].abs() + walk.look[1].abs() >= LOOK_WAKES;
                let after = self.config.cathedral.tour_after_s;
                if let Some(m) = self.tour.update(self.walker.mode(), moving, after, now) {
                    self.walker.set_mode(m);
                    outln!("{m:?}");
                }
                if self.walker.mode() == WalkMode::Tour {
                    walk = WalkInput::default();
                }
                self.walker.step(&walk, &model.colliders, &self.show, dt);
                let snap = self.feed.snaps.read();
                self.show = self.conductor.update(&Input {
                    time,
                    dt,
                    state: &snap.state,
                    events: &self.feed.events,
                    voices: &snap.voices,
                    eye: self.walker.eye(),
                });
                let mut state = self.show;
                state.camera = self.walker.camera(&self.show);
                renderer.render(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    &view,
                    &state,
                    &snap.voices,
                );
            }
            None => {
                // Loading: black.
                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
            }
        }
        gpu.queue.submit([encoder.finish()]);
        gpu.window.pre_present_notify();
        gpu.queue.present(frame);
        // A long gap (loading, minimised, dragged) says nothing about the GPU.
        if frame_s < 0.5
            && let Some((_, renderer)) = &mut gpu.scene
            && let Some(line) =
                renderer.report_frame_time(frame_s, self.config.cathedral.target_fps)
        {
            outln!("{line}");
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        match self.create_gpu(event_loop) {
            Ok(g) => self.gpu = Some(g),
            Err(e) => self.fail(event_loop, e.context("can't start the renderer")),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key,
                        logical_key,
                        state,
                        repeat,
                        ..
                    },
                is_synthetic,
                ..
            } => {
                let code = match physical_key {
                    PhysicalKey::Code(c) => Some(c),
                    PhysicalKey::Unidentified(_) => None,
                };
                if state == ElementState::Released {
                    if let Some(c) = code {
                        self.held.remove(&c);
                    }
                } else if !is_synthetic {
                    match code.filter(|c| is_movement(*c)) {
                        Some(c) => {
                            self.held.insert(c);
                        }
                        None if !repeat => {
                            if let Some(cmd) = command(code, &logical_key) {
                                self.key(event_loop, cmd);
                            }
                        }
                        None => {}
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.tour.last_input = Instant::now();
                if !self.captured {
                    self.capture(true);
                }
            }
            WindowEvent::Focused(false) => {
                self.held.clear();
                if self.captured {
                    self.capture(false);
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(gpu) = &mut self.gpu
                    && size.width > 0
                    && size.height > 0
                {
                    gpu.config.width = size.width;
                    gpu.config.height = size.height;
                    gpu.surface.configure(&gpu.device, &gpu.config);
                    if let Some((_, renderer)) = &mut gpu.scene {
                        renderer.resize(&gpu.device, size.width, size.height);
                    }
                    // Windows drops the confinement when the window changes.
                    if self.captured {
                        self.capture(true);
                    }
                }
            }
            WindowEvent::RedrawRequested => self.draw(event_loop),
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if self.captured
            && let DeviceEvent::MouseMotion { delta } = event
        {
            self.look[0] += delta.0 as f32;
            self.look[1] += delta.1 as f32;
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(gpu) = &self.gpu else { return };
        let later = |ms| ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(ms));
        if gpu.window.is_minimized() == Some(true) {
            event_loop.set_control_flow(later(100));
        } else if self.stalled {
            // Occluded or timed out: try again shortly instead of spinning.
            event_loop.set_control_flow(later(20));
            self.stalled = false;
        } else if let Some(period) = gpu.pace {
            let next = gpu.last_draw + period;
            if Instant::now() >= next {
                event_loop.set_control_flow(ControlFlow::Wait);
                gpu.window.request_redraw();
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(next));
            }
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
            gpu.window.request_redraw();
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.stop.store(true, Ordering::Relaxed);
        // The surface must go before the event loop does.
        self.gpu = None;
    }
}

/// Run the Cathedral until its window is closed.
pub(crate) fn run(args: &Args) -> Result<()> {
    outln!("oscililiser cathedral {}", osc_core::VERSION);
    let store = crate::open_store(args)?;
    let settings_path = store.path().to_owned();
    let _instance =
        match host::InstanceLock::acquire(&host::beside(&settings_path, "cathedral.lock")) {
            Ok(l) => l,
            Err(pid) => {
                outln!("the cathedral is already running (pid {pid})");
                return Ok(());
            }
        };
    let overrides = args.overrides();
    let mut config = overrides.apply(store.config());
    if args.fullscreen {
        config.cathedral.fullscreen = true;
    } else if args.windowed {
        config.cathedral.fullscreen = false;
    }
    crate::photosensitivity_warning(
        &config,
        "cathedral",
        "Press L to turn strobes off, or turn the strobe off in the control panel (F1).",
    );
    outln!("{KEYS}\n");

    let (model_tx, model_rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("cathedral-build".into())
        .spawn(move || {
            let _ = model_tx.send(osc_cathedral::build());
        })
        .context("spawning the builder thread")?;

    let settings_rx = reload::watch(store, overrides);
    let stop = Arc::new(AtomicBool::new(false));
    let (reconfigure_tx, reconfigure_rx) = mpsc::channel();
    // The show always wants the voices.
    let voices = Arc::new(AtomicBool::new(true));
    let audio = (|| {
        let sync_devs = if config.audio.sync_out.enabled {
            sync::choose(&config.audio.sync_out)?
        } else {
            None
        };
        if sync_devs.is_some() {
            outln!("\n{}\n", sync::SILENCE_WARNING);
        }
        start_audio(&config, stop.clone(), sync_devs, reconfigure_rx, voices)
    })();
    let mut streams = Vec::new();
    let (feed, silence) = match audio {
        Ok(a) => {
            streams = a.streams;
            if let Some(ctl) = &a.sync {
                ctl.spawn_console_keys();
            }
            let feed = Feed::new(
                &config,
                a.snaps,
                a.events,
                a.sync,
                settings_rx,
                reconfigure_tx,
            );
            (feed, None)
        }
        Err(e) => {
            outln!("no audio ({e:#}); running in silence");
            let (snaps_in, snaps_out) = triple_buffer::triple_buffer(&Snapshot::default());
            let (_, events) = rtrb::RingBuffer::new(1);
            let feed = Feed::new(
                &config,
                snaps_out,
                events,
                None,
                settings_rx,
                reconfigure_tx,
            );
            let silence = Silence {
                snaps: snaps_in,
                epoch: Instant::now(),
            };
            (feed, Some(silence))
        }
    };
    let sync_running = feed.sync.is_some();

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App {
        conductor: Conductor::new(&config),
        walker: Walker::new(&config.cathedral),
        show: CathedralState::default(),
        model: model_rx,
        gpu: None,
        held: HashSet::new(),
        look: [0.0; 2],
        captured: false,
        tour: Tour::new(Instant::now()),
        stalled: false,
        error: None,
        stop,
        feed,
        silence,
        settings: settings_path,
        config,
    };
    let r = event_loop.run_app(&mut app);
    drop(streams);
    if sync_running {
        crate::sync_farewell();
    }
    r?;
    match app.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn movement_keys_go_by_position() {
        let held: HashSet<KeyCode> = [KeyCode::KeyW, KeyCode::ArrowRight, KeyCode::ShiftLeft]
            .into_iter()
            .collect();
        let w = walk_input(&held);
        assert_eq!((w.forward, w.right, w.up, w.run), (1.0, 1.0, 0.0, true));
        let held: HashSet<KeyCode> = [KeyCode::KeyS, KeyCode::ArrowUp, KeyCode::KeyC]
            .into_iter()
            .collect();
        let w = walk_input(&held);
        assert_eq!((w.forward, w.right, w.up, w.run), (0.0, 0.0, -1.0, false));
        // AZERTY: the key at the W position types "z". It walks and is no command.
        assert_eq!(command(Some(KeyCode::KeyW), &ch("z")), None);
        // ... and D walks, so it can't be the debug key.
        assert_eq!(command(Some(KeyCode::KeyD), &ch("d")), None);
    }

    #[test]
    fn commands() {
        assert_eq!(command(Some(KeyCode::KeyT), &ch("T")), Some(Command::Tour));
        assert_eq!(command(Some(KeyCode::KeyI), &ch("i")), Some(Command::Debug));
        // AZERTY's digit row types punctuation.
        assert_eq!(
            command(Some(KeyCode::Digit1), &ch("&")),
            Some(Command::World(0))
        );
        assert_eq!(
            command(Some(KeyCode::Numpad6), &ch("6")),
            Some(Command::World(5))
        );
        assert_eq!(
            command(Some(KeyCode::BracketLeft), &ch("[")),
            Some(Command::Delay(-10.0))
        );
        assert_eq!(
            command(Some(KeyCode::Digit8), &ch("]")),
            Some(Command::Delay(10.0))
        );
        assert_eq!(
            command(Some(KeyCode::Escape), &Key::Named(NamedKey::Escape)),
            Some(Command::Escape)
        );
        assert_eq!(command(Some(KeyCode::KeyQ), &ch("q")), None);
    }

    #[test]
    fn holding_the_show() {
        let mut c = Controls::default();
        hold(&mut c, Command::World(2));
        assert_eq!(c.world, Some(World::ALL[2]));
        hold(&mut c, Command::World(3));
        assert_eq!(c.world, Some(World::ALL[3]));
        hold(&mut c, Command::World(3));
        assert_eq!(c.world, None);
        for want in [Some(true), Some(false), None] {
            hold(&mut c, Command::Whole);
            hold(&mut c, Command::Skeleton);
            assert_eq!((c.whole, c.skeleton), (want, want));
        }
        hold(&mut c, Command::Strobe);
        assert!(!c.strobe_enabled);
    }

    #[test]
    fn tour_after_idle_and_back() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut t = Tour::new(t0);
        assert_eq!(t.update(WalkMode::Fly, false, 45.0, at(44)), None);
        assert_eq!(
            t.update(WalkMode::Fly, false, 45.0, at(46)),
            Some(WalkMode::Tour)
        );
        assert_eq!(t.update(WalkMode::Tour, false, 45.0, at(60)), None);
        // Moving gives control back, to the mode we left.
        assert_eq!(
            t.update(WalkMode::Tour, true, 45.0, at(61)),
            Some(WalkMode::Fly)
        );
        // 0 = never.
        assert_eq!(t.update(WalkMode::Walk, false, 0.0, at(1000)), None);
        assert_eq!(t.toggle(WalkMode::Walk, at(1001)), WalkMode::Tour);
        assert_eq!(t.toggle(WalkMode::Tour, at(1002)), WalkMode::Walk);
        assert_eq!(t.walk_or_fly(WalkMode::Walk, at(1003)), WalkMode::Fly);
        assert_eq!(t.walk_or_fly(WalkMode::Fly, at(1004)), WalkMode::Walk);
        // From a tour, V toggles the mode we came from.
        t.toggle(WalkMode::Walk, at(1005));
        assert_eq!(t.walk_or_fly(WalkMode::Tour, at(1006)), WalkMode::Fly);
    }
}
