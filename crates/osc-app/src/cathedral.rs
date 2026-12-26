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

use crate::pad::{self, Legs, Pad, Pads};
use crate::start::{Starts, Way};
use crate::{Args, Feed, Snapshot, host, low_latency_present, reload, start_audio, sync};
use anyhow::{Context, Result};
use osc_cathedral::{Conductor, Controls, Input, Model, WalkInput, WalkMode, Walker};
use osc_cathedral_render::CathedralRenderer;
use osc_cathedral_render::stereo::Stereo;
use osc_cathedral_render::text::Text;
use osc_core::cathedral::{CathedralState, World};
use osc_core::config::{CathedralConfig, CathedralLook, PresentPreference, ShowQuality};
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
  F11 or F fullscreen · G look new / classic · R reactive worlds on / off · F1 control panel · [ ] sync delay (sync-out) · I debug line · H this help
  F3 or P frames per second on / off · U NVIDIA DLSS on / off
  X 3D: off / cross-eye / parallel / side by side / top-bottom · - and + 3D strength";

/// Longest time step the walker takes (after a stall it must not jump through a wall).
const MAX_DT: f32 = 0.1;
/// Mouse counts in one frame that count as "moving" (ends a tour).
const LOOK_WAKES: f32 = 3.0;

/// A key command (movement is separate, see [`walk_input`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Command {
    Escape,
    Fullscreen,
    Panel,
    Help,
    Debug,
    Fps,
    Tour,
    Fly,
    World(usize),
    /// Hold the world this many further on; before the first and after the last the music decides.
    NextWorld(i32),
    Whole,
    Skeleton,
    Strobe,
    /// The new look or the classic one.
    Look,
    /// Reactive environments on / off.
    Reactive,
    /// DLSS upscaling on / off.
    Dlss,
    /// The next way to show 3D.
    Stereo,
    /// 3D strength, steps.
    Depth(i32),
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

fn refresh_hz(window: &Window) -> Option<f64> {
    window
        .current_monitor()
        .and_then(|m| m.refresh_rate_millihertz())
        .map(|mhz| f64::from(mhz) / 1000.0)
}

/// What the loop can show at most: its own pace, else the display's refresh rate (0 = unknown).
fn cap_fps(pace: Option<Duration>, refresh_hz: Option<f64>) -> f32 {
    match pace {
        Some(p) => (1.0 / p.as_secs_f64()) as f32,
        None => refresh_hz.filter(|h| *h >= 24.0).unwrap_or(0.0) as f32,
    }
}

/// The frame rate to hold: a target the display can't show would read as "too slow" for ever, and shrink
/// the picture for nothing.
fn reachable(target_fps: f32, cap_fps: f32) -> f32 {
    if cap_fps > 0.0 {
        target_fps.min(cap_fps)
    } else {
        target_fps
    }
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
        turn: [0.0; 2],
        drone: None,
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
        Key::Named(NamedKey::F3) => Some(Command::Fps),
        Key::Character(s) => match s.to_ascii_lowercase().as_str() {
            "f" => Some(Command::Fullscreen),
            "h" => Some(Command::Help),
            "i" => Some(Command::Debug),
            "p" => Some(Command::Fps),
            "t" => Some(Command::Tour),
            "v" => Some(Command::Fly),
            "b" => Some(Command::Whole),
            "n" => Some(Command::Skeleton),
            "l" => Some(Command::Strobe),
            "g" => Some(Command::Look),
            "r" => Some(Command::Reactive),
            "u" => Some(Command::Dlss),
            "x" => Some(Command::Stereo),
            "-" => Some(Command::Depth(-1)),
            "+" | "=" => Some(Command::Depth(1)),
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

fn world_line(held: Option<World>) -> String {
    match held {
        Some(w) => format!("world held: {w:?}"),
        None => "world: the music decides".into(),
    }
}

/// Change `c` for the commands that only hold the show; returns the line to print.
fn hold(c: &mut Controls, cmd: Command) -> Option<String> {
    match cmd {
        Command::World(i) => {
            let w = *World::ALL.get(i)?;
            c.world = (c.world != Some(w)).then_some(w);
            Some(world_line(c.world))
        }
        Command::NextWorld(by) => {
            let n = World::ALL.len() as i32 + 1;
            let at = World::ALL.iter().position(|w| c.world == Some(*w));
            let to = (at.map_or(0, |i| i as i32 + 1) + by).rem_euclid(n);
            c.world = (to > 0).then(|| World::ALL[to as usize - 1]);
            Some(world_line(c.world))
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

/// The other look (`G`).
fn other(look: CathedralLook) -> CathedralLook {
    match look {
        CathedralLook::New => CathedralLook::Classic,
        CathedralLook::Classic => CathedralLook::New,
    }
}

fn look_name(look: CathedralLook) -> &'static str {
    match look {
        CathedralLook::New => "NEW",
        CathedralLook::Classic => "CLASSIC",
    }
}

/// The settings' 3D.
fn stereo(c: &CathedralConfig) -> Stereo {
    Stereo {
        mode: c.stereo,
        strength: c.stereo_strength,
        screen: c.stereo_screen_m,
    }
}

/// The frame-rate display (`F3`).
#[derive(Default)]
struct Fps {
    shown: bool,
    /// Since the last reading: seconds, frames, longest frame.
    sum: f32,
    frames: u32,
    worst: f32,
    text: String,
}

impl Fps {
    /// How often the numbers change, seconds.
    const EVERY: f32 = 0.5;

    /// A frame took `seconds`; `size` is what it was rendered at, `output` what it is shown at, `upscaler`
    /// what rebuilds the one from the other.
    fn frame(
        &mut self,
        seconds: f32,
        size: [u32; 2],
        output: [u32; 2],
        quality: &str,
        look: CathedralLook,
        upscaler: Option<&str>,
    ) {
        self.sum += seconds;
        self.frames += 1;
        self.worst = self.worst.max(seconds);
        if self.sum < Self::EVERY {
            return;
        }
        let mean = self.sum / self.frames as f32;
        let [w, h] = size;
        let upscaler = upscaler.map_or(String::new(), |u| format!(" {u}"));
        self.text = format!(
            "{:.0} FPS\n{:.1} MS / WORST {:.1}\n{:.0}% {w}X{h}{upscaler} {quality} {}",
            1.0 / mean,
            mean * 1000.0,
            self.worst * 1000.0,
            100.0 * w as f32 / output[0].max(1) as f32,
            look_name(look),
        );
        (self.sum, self.frames, self.worst) = (0.0, 0, 0.0);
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
    /// The most frames per second the loop can show (display or pace), 0 = unknown.
    cap_fps: f32,
    last_draw: Instant,
    text: Text,
    /// `None` until the church is built.
    scene: Option<(Model, CathedralRenderer)>,
    /// DLSS, if the device was made for it. After `scene`: the renderer's upscaler is dropped first.
    dlss: Option<osc_dlss::Session>,
}

/// What the window is drawn with.
struct Graphics {
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    dlss: Option<osc_dlss::Session>,
}

fn adapter_for(instance: &wgpu::Instance, surface: &wgpu::Surface<'_>) -> Result<wgpu::Adapter> {
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: Some(surface),
        ..Default::default()
    }))
    .context("no compatible GPU adapter")
}

fn print_gpu(adapter: &wgpu::Adapter) {
    let info = adapter.get_info();
    outln!("GPU: {} ({:?})", info.name, info.backend);
}

fn plain_graphics(window: &Arc<Window>, way: Way) -> Result<Graphics> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    if way == Way::Dx12 {
        desc.backends = wgpu::Backends::DX12;
    }
    let instance = wgpu::Instance::new(desc);
    let surface = instance.create_surface(window.clone())?;
    let adapter = adapter_for(&instance, &surface)?;
    print_gpu(&adapter);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    Ok(Graphics {
        surface,
        adapter,
        device,
        queue,
        dlss: None,
    })
}

/// The same with DLSS's extensions, on Vulkan. On an error nothing of it stays behind.
fn dlss_graphics(window: &Arc<Window>) -> Result<Graphics, String> {
    let mut graphics = osc_dlss::instance()?;
    let surface = graphics
        .instance
        .create_surface(window.clone())
        .map_err(|e| e.to_string())?;
    let adapter = adapter_for(&graphics.instance, &surface).map_err(|e| e.to_string())?;
    let (device, queue, session) = graphics.device(&adapter, &Default::default())?;
    print_gpu(&adapter);
    Ok(Graphics {
        surface,
        adapter,
        device,
        queue,
        dlss: Some(session),
    })
}

/// What asking for DLSS (or for no DLSS) takes.
#[derive(Debug, PartialEq)]
enum DlssStep {
    Off,
    /// Hand the renderer an upscaler.
    On,
    /// Make the graphics again, with DLSS's extensions.
    Rebuild,
    /// It was tried: say why not.
    Unavailable,
}

fn dlss_step(on: bool, session: bool, unavailable: bool) -> DlssStep {
    match (on, session, unavailable) {
        (false, _, _) => DlssStep::Off,
        (true, true, _) => DlssStep::On,
        (true, false, true) => DlssStep::Unavailable,
        (true, false, false) => DlssStep::Rebuild,
    }
}

fn unavailable_line(why: &str) -> String {
    format!("DLSS isn't available: {why}; drawing without it")
}

/// Build the church and everything the GPU needs for it on a thread of its own: it takes seconds (shaders
/// too), and the window must keep answering.
fn build_scene(
    gpu: &Gpu,
    quality: ShowQuality,
) -> Result<mpsc::Receiver<Result<(Model, CathedralRenderer)>>> {
    let (tx, rx) = mpsc::channel();
    let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
    let (format, adapter) = (gpu.config.format, gpu.adapter.clone());
    std::thread::Builder::new()
        .name("cathedral-build".into())
        .spawn(move || {
            let model = osc_cathedral::build();
            let renderer =
                CathedralRenderer::new(&device, &queue, format, &model, quality, &adapter)
                    .map_err(|e| anyhow::anyhow!(e));
            let _ = tx.send(renderer.map(|r| (model, r)));
        })
        .context("spawning the builder thread")?;
    Ok(rx)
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
    scene: Option<mpsc::Receiver<Result<(Model, CathedralRenderer)>>>,
    gpu: Option<Gpu>,
    held: HashSet<KeyCode>,
    look: [f32; 2],
    captured: bool,
    pads: Pads,
    legs: Legs,
    /// The window is in front: a controller belongs to it.
    focused: bool,
    tour: Tour,
    fps: Fps,
    /// The look asked for: the settings', until `G` changes it for this session.
    style: CathedralLook,
    /// Reactive environments: the settings', until `R` changes it for this session.
    reactive: bool,
    /// 3D: the settings', until `X`, `-` or `+` changes it for this session.
    stereo: Stereo,
    /// DLSS asked for: the settings', until `U` changes it for this session.
    dlss: bool,
    /// Why DLSS can't be had here, once that is known.
    no_dlss: Option<String>,
    /// DLSS was switched on with graphics made without it: make them again before the next frame.
    rebuild: bool,
    /// Start the new graphics from black: their flash guard lets the first frame pass, and only the rest rise
    /// slowly.
    dark: bool,
    /// The last frame couldn't be drawn: don't spin.
    stalled: bool,
    error: Option<anyhow::Error>,
    /// What to draw with, if the graphics driver has crashed before.
    starts: Starts,
    stop: Arc<AtomicBool>,
}

impl App {
    fn create_window(&self, event_loop: &ActiveEventLoop) -> Result<Arc<Window>> {
        let monitor = event_loop
            .available_monitors()
            .nth(self.config.display.monitor)
            .or_else(|| event_loop.primary_monitor());
        let fullscreen = self
            .config
            .cathedral
            .fullscreen
            .then_some(Fullscreen::Borderless(monitor));
        Ok(Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title(format!("{TITLE} — loading"))
                    .with_inner_size(PhysicalSize::new(1600, 900))
                    .with_fullscreen(fullscreen),
            )?,
        ))
    }

    fn create_gpu(&mut self, window: Arc<Window>) -> Result<Gpu> {
        if self.dlss && self.starts.crashed(Way::Dlss) {
            let why = "the graphics driver crashed with it last time";
            outln!("{}", unavailable_line(why));
            self.no_dlss = Some(why.to_owned());
            self.dlss = false;
        }
        let with_dlss = if self.dlss {
            self.starts.trying(Way::Dlss);
            dlss_graphics(&window)
                .inspect_err(|why| {
                    outln!("{}", unavailable_line(why));
                    self.no_dlss = Some(why.clone());
                    self.dlss = false;
                })
                .ok()
        } else {
            None
        };
        let Graphics {
            surface,
            adapter,
            device,
            queue,
            dlss,
        } = match with_dlss {
            Some(g) => g,
            None => {
                let way = self.starts.plain();
                if way == Way::Dx12 {
                    outln!("the graphics driver crashed last time: using DirectX 12 instead");
                }
                self.starts.trying(way);
                plain_graphics(&window, way)?
            }
        };
        let info = adapter.get_info();
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("surface not supported by the adapter")?;
        // Smooth motion matters most here: every frame gets one refresh of the display. A frame limit in the
        // settings keeps the visualiser's way (unpaced present, own timer).
        let mut present = self.config.clone();
        if present.display.max_fps <= 0.0 {
            present.display.present_mode = PresentPreference::Vsync;
        }
        let refresh_hz = refresh_hz(&window);
        let pace = low_latency_present(
            &present,
            &surface.get_capabilities(&adapter),
            &mut config,
            refresh_hz,
        );
        let cap_fps = cap_fps(pace, refresh_hz);
        surface.configure(&device, &config);
        let text = Text::new(&device, config.format);
        Ok(Gpu {
            text,
            window,
            surface,
            device,
            queue,
            config,
            adapter: info,
            pace,
            cap_fps,
            last_draw: Instant::now(),
            scene: None,
            dlss,
        })
    }

    /// Make the window's graphics and start building the church for them.
    fn start(&mut self, window: Arc<Window>) -> Result<()> {
        let gpu = self
            .create_gpu(window)
            .context("can't start the renderer")?;
        self.scene = Some(build_scene(&gpu, self.config.cathedral.quality)?);
        self.gpu = Some(gpu);
        Ok(())
    }

    /// The same window with new graphics (DLSS needs other ones). Not while a frame is held, and not while
    /// the church is still being built.
    fn restart(&mut self) -> Result<()> {
        self.rebuild = false;
        let Some(gpu) = self.gpu.take() else {
            return Ok(());
        };
        let window = gpu.window.clone();
        window.set_title(&format!("{TITLE} — loading"));
        // The window takes one surface at a time: all of the old goes first.
        drop(gpu);
        self.scene = None;
        self.start(window)?;
        self.dark = true;
        if self.dlss {
            outln!("DLSS ON");
        }
        Ok(())
    }

    /// DLSS on or off.
    fn set_dlss(&mut self, on: bool) {
        self.dlss = on;
        self.rebuild = false;
        let session = self.gpu.as_ref().is_some_and(|g| g.dlss.is_some());
        match dlss_step(on, session, self.no_dlss.is_some()) {
            DlssStep::Off => {
                if let Some((_, r)) = self.gpu.as_mut().and_then(|g| g.scene.as_mut()) {
                    r.set_upscaler(None);
                }
                outln!("DLSS off");
            }
            DlssStep::On => {
                if let Some(gpu) = &mut self.gpu
                    && let (Some(dlss), Some((_, r))) = (&gpu.dlss, &mut gpu.scene)
                {
                    r.set_upscaler(Some(dlss.upscaler()));
                }
                outln!("DLSS ON");
            }
            DlssStep::Rebuild => {
                self.rebuild = true;
                outln!("DLSS: restarting the graphics for it");
            }
            DlssStep::Unavailable => {
                self.dlss = false;
                let why = self.no_dlss.as_deref().unwrap_or_default();
                outln!("{}", unavailable_line(why));
            }
        }
    }

    /// The 3D changed.
    fn show_stereo(&mut self) {
        if let Some((_, r)) = self.gpu.as_mut().and_then(|g| g.scene.as_mut()) {
            r.set_stereo(self.stereo);
        }
        outln!("{}", self.stereo.describe());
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
            Command::Help => outln!("\n{KEYS}\n{}\n", pad::HELP),
            Command::Debug => self.debug_line(),
            Command::Fps => self.fps.shown = !self.fps.shown,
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
            Command::Look => {
                let renderer = self.gpu.as_mut().and_then(|g| g.scene.as_mut());
                // The renderer may have fallen back to classic by itself.
                self.style = other(renderer.as_ref().map_or(self.style, |(_, r)| r.look()));
                if let Some((_, r)) = renderer {
                    r.set_look(self.style);
                }
                self.conductor.set_look(self.style);
                outln!("look: {}", look_name(self.style).to_lowercase());
            }
            Command::Reactive => {
                self.reactive = !self.reactive;
                self.conductor.set_reactive(self.reactive);
                outln!(
                    "reactive worlds {}",
                    if self.reactive { "ON" } else { "off" }
                );
            }
            Command::Dlss => self.set_dlss(!self.dlss),
            Command::Stereo => {
                self.stereo.mode = self.stereo.mode.next();
                self.show_stereo();
            }
            Command::Depth(steps) => {
                self.stereo = self.stereo.deeper(steps);
                self.show_stereo();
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
        let gpu = self.gpu.as_ref().map_or("?", |g| g.adapter.name.as_str());
        outln!(
            "t {:.1}s  {:.1} BPM (conf {:.2})  section {}  world {:?}  {:?} at {:.1},{:.1},{:.1}  on {gpu}",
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
        if r.has("cathedral.look") {
            self.style = r.config.cathedral.look;
            if let Some((_, renderer)) = self.gpu.as_mut().and_then(|g| g.scene.as_mut()) {
                renderer.set_look(self.style);
            }
        }
        // `G` holds for the session whatever else is saved.
        self.conductor.set_look(self.style);
        // So does `R`.
        if r.has("cathedral.reactive_world") {
            self.reactive = r.config.cathedral.reactive_world;
        }
        self.conductor.set_reactive(self.reactive);
        // `X`, `-` and `+` too.
        let was = self.stereo;
        let new = stereo(&r.config.cathedral);
        if r.has("cathedral.stereo") {
            self.stereo.mode = new.mode;
        }
        if r.has("cathedral.stereo_strength") {
            self.stereo.strength = new.strength;
        }
        self.stereo.screen = new.screen;
        if self.stereo != was {
            self.show_stereo();
        }
        // And `U`.
        if r.has("cathedral.dlss") {
            self.set_dlss(r.config.cathedral.dlss);
        }
        r.print();
        self.config = r.config;
    }

    /// Take the church and its renderer once they are built.
    fn load(&mut self) -> Result<()> {
        let Some(gpu) = &mut self.gpu else {
            return Ok(());
        };
        if gpu.scene.is_some() {
            return Ok(());
        }
        let Some(coming) = &self.scene else {
            return Ok(());
        };
        let (model, mut renderer) = match coming.try_recv() {
            Ok(r) => r?,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("building the church failed"),
        };
        // The settings may have changed meanwhile.
        renderer.set_quality(self.config.cathedral.quality);
        renderer.set_look(self.style);
        renderer.set_stereo(self.stereo);
        if self.dlss
            && let Some(dlss) = &gpu.dlss
        {
            renderer.set_upscaler(Some(dlss.upscaler()));
        }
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
        if self.rebuild
            && self.gpu.as_ref().is_some_and(|g| g.scene.is_some())
            && let Err(e) = self.restart()
        {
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
        let mut pad = self.pads.poll(&self.config.cathedral);
        if !self.focused {
            pad = Pad::default();
        }
        for cmd in pad.pressed.iter().filter_map(|b| pad::command(*b)) {
            self.key(event_loop, cmd);
        }
        if self.legs.takes_off(&pad, self.walker.mode()) {
            self.tour.last_input = now;
            self.walker.set_mode(WalkMode::Fly);
            outln!("Fly");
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
                let mode = self.walker.mode();
                let walk_pad = self.legs.step(&pad, &self.config.cathedral, mode, dt);
                walk = pad::both(walk, walk_pad);
                let moving = walk.forward != 0.0
                    || walk.right != 0.0
                    || walk.up != 0.0
                    || walk.turn != [0.0; 2]
                    || walk.drone.is_some_and(|s| s.awake)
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
                // The snapshot `tick` took the time from, not a newer one.
                let snap = self.feed.snaps.output_buffer();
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
                if std::mem::take(&mut self.dark) {
                    state.exposure = 0.0;
                    state.strobe = 0.0;
                }
                renderer.render(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    &view,
                    &state,
                    &snap.voices,
                );
                if let Some(why) = renderer.take_upscale_error() {
                    self.dlss = false;
                    outln!("DLSS was switched off: {why}");
                }
                let output = renderer.picture();
                let quality = renderer.tier().name();
                let look = renderer.look();
                let upscaler = renderer.upscaling();
                self.fps.frame(
                    frame_s,
                    renderer.internal(),
                    output,
                    quality,
                    look,
                    upscaler,
                );
                if self.fps.shown {
                    gpu.text.draw(
                        &gpu.queue,
                        &mut encoder,
                        &view,
                        &renderer.places(),
                        &self.fps.text,
                    );
                }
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
        if gpu.scene.is_some() {
            self.starts.frame();
        }
        // A long gap (loading, minimised, dragged) says nothing about the GPU.
        if frame_s < 0.5
            && let Some((_, renderer)) = &mut gpu.scene
            && let Some(line) = renderer.report_frame_time(
                frame_s,
                reachable(self.config.cathedral.target_fps, gpu.cap_fps),
            )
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
        let started = self
            .create_window(event_loop)
            .context("can't start the renderer")
            .and_then(|window| self.start(window));
        if let Err(e) = started {
            self.fail(event_loop, e);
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
            WindowEvent::Focused(true) => {
                // What was pressed meanwhile was meant for something else.
                self.pads.poll(&self.config.cathedral);
                self.focused = true;
            }
            WindowEvent::Focused(false) => {
                self.focused = false;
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
                    gpu.cap_fps = cap_fps(gpu.pace, refresh_hz(&gpu.window));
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
            // Perhaps onto another display.
            WindowEvent::Moved(_) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.cap_fps = cap_fps(gpu.pace, refresh_hz(&gpu.window));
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
        self.starts.ended();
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
    if !crate::alone(&settings_path, "visualiser.lock", "the visualiser") {
        return Ok(());
    }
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
        scene: None,
        gpu: None,
        held: HashSet::new(),
        look: [0.0; 2],
        captured: false,
        pads: Pads::new(),
        legs: Legs::default(),
        focused: true,
        tour: Tour::new(Instant::now()),
        fps: Fps::default(),
        style: config.cathedral.look,
        reactive: config.cathedral.reactive_world,
        stereo: stereo(&config.cathedral),
        dlss: config.cathedral.dlss,
        no_dlss: None,
        rebuild: false,
        dark: false,
        stalled: false,
        error: None,
        starts: Starts::open(&settings_path),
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
    use osc_core::config::StereoMode;

    fn ch(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn the_frame_rate_to_hold_is_one_the_display_can_show() {
        assert_eq!(reachable(90.0, cap_fps(None, Some(60.0))), 60.0);
        assert_eq!(reachable(60.0, cap_fps(None, Some(144.0))), 60.0);
        assert_eq!(reachable(90.0, cap_fps(None, None)), 90.0);
        let pace = Some(Duration::from_millis(20));
        assert!((reachable(90.0, cap_fps(pace, Some(144.0))) - 50.0).abs() < 0.01);
        // 0 = the picture always at full size.
        assert_eq!(reachable(0.0, 60.0), 0.0);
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
        assert_eq!(command(Some(KeyCode::KeyP), &ch("p")), Some(Command::Fps));
        assert_eq!(command(Some(KeyCode::KeyG), &ch("g")), Some(Command::Look));
        assert_eq!(
            command(Some(KeyCode::KeyR), &ch("R")),
            Some(Command::Reactive)
        );
        assert!(KEYS.contains("R reactive worlds"));
        assert_eq!(command(Some(KeyCode::KeyU), &ch("u")), Some(Command::Dlss));
        assert!(KEYS.contains("U NVIDIA DLSS"));
        assert_eq!(
            command(Some(KeyCode::KeyX), &ch("x")),
            Some(Command::Stereo)
        );
        assert!(KEYS.contains("X 3D"));
        assert_eq!(
            command(Some(KeyCode::Minus), &ch("-")),
            Some(Command::Depth(-1))
        );
        // With and without Shift, and on the number pad.
        for key in ["=", "+"] {
            assert_eq!(command(None, &ch(key)), Some(Command::Depth(1)));
        }
        let f3 = Key::Named(NamedKey::F3);
        assert_eq!(command(Some(KeyCode::F3), &f3), Some(Command::Fps));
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
    fn the_3d_goes_round_and_stays_in_range() {
        let mut mode = StereoMode::Off;
        let mut seen = Vec::new();
        for _ in 0..5 {
            mode = mode.next();
            assert!(!seen.contains(&mode));
            seen.push(mode);
        }
        assert_eq!(mode, StereoMode::Off);
        let mut k = Stereo::default();
        for _ in 0..40 {
            k = k.deeper(1);
        }
        assert_eq!(k.strength, 5.0);
        for _ in 0..40 {
            k = k.deeper(-1);
        }
        assert_eq!(k.strength, 0.05);
        assert_eq!(Stereo::default().deeper(2).strength, 1.5625);
    }

    #[test]
    fn the_worlds_go_round_past_the_music() {
        let mut c =
            Conductor::new(&toml::from_str(osc_core::config::DEFAULT_TOML).unwrap()).controls();
        assert_eq!(c.world, None);
        let mut seen = Vec::new();
        for _ in 0..World::ALL.len() {
            hold(&mut c, Command::NextWorld(1)).unwrap();
            seen.extend(c.world);
        }
        assert_eq!(seen, World::ALL);
        hold(&mut c, Command::NextWorld(1)).unwrap();
        assert_eq!(c.world, None);
        hold(&mut c, Command::NextWorld(-1)).unwrap();
        assert_eq!(c.world, World::ALL.last().copied());
    }

    #[test]
    fn frame_rate_reading() {
        let mut f = Fps::default();
        for i in 0..100 {
            let s = if i == 50 { 0.02 } else { 0.01 };
            f.frame(
                s,
                [1440, 810],
                [1920, 1080],
                "High",
                CathedralLook::New,
                None,
            );
        }
        assert!(f.text.starts_with("9"), "{}", f.text);
        assert!(f.text.ends_with("75% 1440X810 High NEW"), "{}", f.text);
        assert!(!f.shown);
        for _ in 0..100 {
            f.frame(
                0.01,
                [1280, 720],
                [1920, 1080],
                "High",
                CathedralLook::New,
                Some("DLSS"),
            );
        }
        assert!(f.text.ends_with("67% 1280X720 DLSS High NEW"), "{}", f.text);
    }

    #[test]
    fn dlss_rebuilds_once_at_most() {
        // Graphics made with it: an upscaler is all it takes, on or off.
        assert_eq!(dlss_step(true, true, false), DlssStep::On);
        assert_eq!(dlss_step(false, true, false), DlssStep::Off);
        // Made without: make them again, unless that has already failed.
        assert_eq!(dlss_step(true, false, false), DlssStep::Rebuild);
        assert_eq!(dlss_step(true, false, true), DlssStep::Unavailable);
        assert_eq!(dlss_step(false, false, true), DlssStep::Off);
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
