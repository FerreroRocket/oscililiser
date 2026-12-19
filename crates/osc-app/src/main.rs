//! oscililiser desktop app, first live version (Phase 6c): system audio → analysis → Director → renderer.
//!
//! Threads (PLAN §1):
//! - **audio** (cpal callback): WASAPI loopback of the default output device; copies samples into an
//!   `rtrb` ring and returns. No allocation, locks, logging or blocking (CLAUDE.md rule 1).
//! - **analysis**: drains the ring, converts to stereo, runs `osc_analysis::Analyzer`, publishes the
//!   latest `MusicState` + `Waveform` through a triple buffer and pushes events into a second ring.
//!   Loopback delivers no packets during digital silence, so after 50 ms without data it feeds
//!   silence to keep stream time (and silence detection) moving.
//! - **render** (main thread, winit + wgpu): reads the latest snapshot without waiting
//!   (CLAUDE.md rule 3), extrapolates stream time to the frame, runs the Director and the renderer.
//!
//! `--edge`: edge mode (Windows): a transparent, click-through, always-on-top overlay that draws only a
//! frame band around the primary monitor, so you can keep working underneath. Ctrl+C in the console quits.
//!
//! Keys (window focused): Esc quit · F11/F fullscreen · S strobe on/off · P next palette ·
//! ↑/↓ latency offset ±10 ms · D one-line debug readout.
//! Not yet: edge mode, tray icon, global hotkeys, settings UI, device-change handling (Phase 7).

use anyhow::{Context, Result, bail};

#[cfg(windows)]
mod edge;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use osc_analysis::Analyzer;
use osc_core::{Config, Event, MusicState, Waveform};
use osc_director::Director;
use osc_render::Renderer;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

/// What the analysis thread publishes for the renderer.
#[derive(Clone)]
struct Snapshot {
    state: MusicState,
    wave: Waveform,
    /// When it was published (to extrapolate stream time to the frame).
    at: Instant,
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot {
            state: MusicState::default(),
            wave: Waveform::default(),
            at: Instant::now(),
        }
    }
}

/// User config: `oscililiser.toml` beside the executable or in the working directory, else the built-in default.
fn load_config() -> Result<Config> {
    let candidates = [
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("oscililiser.toml"))),
        Some(std::path::PathBuf::from("oscililiser.toml")),
    ];
    let (text, name) = match candidates.into_iter().flatten().find(|p| p.is_file()) {
        Some(p) => (
            std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?,
            p.display().to_string(),
        ),
        None => (
            osc_core::config::DEFAULT_TOML.to_string(),
            "built-in default.toml".into(),
        ),
    };
    let config: Config = toml::from_str(&text).with_context(|| format!("parsing {name}"))?;
    config
        .validate()
        .map_err(|e| anyhow::anyhow!("invalid config {name}:\n{e}"))?;
    println!("config: {name}");
    Ok(config)
}

/// Open the loopback stream with `cfg`; each attempt gets its own ring (the callback owns the producer).
fn open_capture(
    device: &cpal::Device,
    cfg: &cpal::StreamConfig,
    channels: usize,
    ring_len: usize,
) -> Result<(cpal::Stream, rtrb::Consumer<f32>)> {
    let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(ring_len);
    let stream = device
        .build_input_stream::<f32, _, _>(
            *cfg,
            move |data: &[f32], _info| {
                // Real-time safe: copy and return. Overflow drops samples rather than blocking, and
                // always whole frames so the channels stay aligned.
                let n = data.len().min(producer.slots());
                let n = n - n % channels;
                if let Ok(chunk) = producer.write_chunk_uninit(n) {
                    chunk.fill_from_iter(data.iter().copied());
                }
            },
            |_err| {}, // audio thread: no printing
            None,
        )
        .context("build_input_stream on the output device (loopback)")?;
    stream.play().context("stream.play")?;
    Ok((stream, consumer))
}

/// Phase 10A: the capture buffer to request, in frames, clamped to the device's range. `None` = default.
fn capture_frames(
    config: &Config,
    sample_rate: u32,
    supported: &cpal::SupportedBufferSize,
) -> Option<u32> {
    let ms = config.audio.capture_buffer_ms;
    if ms <= 0.0 {
        return None;
    }
    let frames = (f64::from(ms) / 1000.0 * f64::from(sample_rate))
        .round()
        .max(1.0) as u32;
    Some(match *supported {
        cpal::SupportedBufferSize::Range { min, max } if min <= max && max > 0 => {
            frames.clamp(min, max)
        }
        _ => frames,
    })
}

/// Start loopback capture and the analysis thread. Returns the stream (keep it alive), the snapshot
/// reader and the event ring.
fn start_audio(
    config: &Config,
    stop: Arc<AtomicBool>,
) -> Result<(
    cpal::Stream,
    triple_buffer::Output<Snapshot>,
    rtrb::Consumer<Event>,
)> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .context("no default output device")?;
    let supported = device
        .default_output_config()
        .context("default_output_config")?;
    let sample_rate = supported.sample_rate();
    let channels = supported.channels() as usize;
    if supported.sample_format() != cpal::SampleFormat::F32 {
        bail!(
            "only f32 mix formats are handled so far; the device reports {:?}",
            supported.sample_format()
        );
    }
    let name = device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| "<unknown>".into());
    println!("capturing \"{name}\" (loopback): {sample_rate} Hz, {channels} ch");

    // ~1 s of slack.
    let ring_len = sample_rate as usize * channels;
    // Phase 10A: ask for a small capture buffer. In shared mode WASAPI still delivers one packet per
    // device period (usually 10 ms); the request only trims the engine-side buffering.
    let small = capture_frames(config, sample_rate, supported.buffer_size()).and_then(|frames| {
        let mut cfg = supported.config();
        cfg.buffer_size = cpal::BufferSize::Fixed(frames);
        match open_capture(&device, &cfg, channels, ring_len) {
            Ok(x) => {
                println!(
                    "capture buffer: {frames} frames ({:.1} ms) requested",
                    1000.0 * f64::from(frames) / f64::from(sample_rate)
                );
                Some(x)
            }
            Err(e) => {
                println!("capture buffer of {frames} frames refused ({e:#}); using the default");
                None
            }
        }
    });
    let (stream, mut consumer) = match small {
        Some(x) => x,
        None => open_capture(&device, &supported.config(), channels, ring_len)?,
    };

    let (snap_in, snap_out) = triple_buffer::triple_buffer(&Snapshot::default());
    let (mut ev_in, ev_out) = rtrb::RingBuffer::<Event>::new(4096);
    let cfg = config.clone();
    std::thread::Builder::new()
        .name("analysis".into())
        .spawn(move || {
            let mut snap_in = snap_in;
            let mut analyzer = Analyzer::new(sample_rate, &cfg);
            let mut stereo: Vec<f32> = Vec::with_capacity(sample_rate as usize);
            let mut last_data = Instant::now();
            // Zeros fed during a gap, repaid by dropping that many real frames when data returns, so
            // a late packet can't push stream time ahead for good. A gap over 1 s is real silence.
            let mut zero_debt = 0usize;
            // Frames handed to the analyser so far: its stream time of the newest sample.
            let mut fed_frames = 0u64;
            let sr = f64::from(sample_rate);
            let hop = analyzer.hop_size() as u64;
            while !stop.load(Ordering::Relaxed) {
                let n = consumer.slots();
                let arrived = Instant::now();
                stereo.clear();
                if n >= channels {
                    let take = n - n % channels;
                    if let Ok(chunk) = consumer.read_chunk(take) {
                        let (a, b) = chunk.as_slices();
                        let mut frame_pos = 0usize;
                        let mut l = 0.0f32;
                        for &x in a.iter().chain(b) {
                            match frame_pos {
                                0 => l = x,
                                1 => {
                                    stereo.push(l);
                                    stereo.push(x);
                                }
                                _ => {}
                            }
                            frame_pos += 1;
                            if frame_pos == channels {
                                if channels == 1 {
                                    stereo.push(l);
                                    stereo.push(l);
                                }
                                frame_pos = 0;
                            }
                        }
                        chunk.commit_all();
                    }
                    if zero_debt > 0 {
                        let frames = (stereo.len() / 2).min(zero_debt);
                        stereo.drain(..frames * 2);
                        zero_debt -= frames;
                    }
                    last_data = Instant::now();
                } else if last_data.elapsed() > Duration::from_millis(200) {
                    // Digital silence: loopback sends nothing. Feed zeros for the time that passed.
                    let gap = last_data.elapsed().as_secs_f64();
                    let frames = (gap.min(0.1) * f64::from(sample_rate)) as usize;
                    stereo.resize(frames * 2, 0.0);
                    zero_debt = if gap > 1.0 { 0 } else { zero_debt + frames };
                    last_data = Instant::now();
                }
                if stereo.is_empty() {
                    // Poll often: a WASAPI packet (one device period) is analysed within ~1 ms.
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                fed_frames += (stereo.len() / 2) as u64;
                let (state, events) = analyzer.process(&stereo);
                for e in events {
                    let _ = ev_in.push(e); // render thread behind: drop rather than block
                }
                // `at` is the instant at which stream time `state.time` was "now". The newest sample
                // (stream time fed_frames / sr) arrived at `arrived`; the analyser's state lags it by the
                // leftover sub-hop samples, so back-date `at` by exactly that. The renderer's
                // extrapolation `state.time + at.elapsed()` then lands on the newest sample's time, and
                // only moves forward as more samples are fed.
                let leftover = fed_frames.saturating_sub(state.frame * hop) as f64 / sr;
                let at = arrived
                    .checked_sub(Duration::from_secs_f64(leftover))
                    .unwrap_or(arrived);
                snap_in.write(Snapshot {
                    state,
                    wave: analyzer.waveform().clone(),
                    at,
                });
            }
        })
        .context("spawning the analysis thread")?;
    Ok((stream, snap_out, ev_out))
}

/// Phase 10A: low-latency presentation. Picks the present mode from `display.present_mode` and what the
/// surface supports, sets `desired_maximum_frame_latency`, and returns the frame period the app must
/// pace itself at when the mode doesn't wait for vsync (mailbox / immediate), else `None`.
pub(crate) fn low_latency_present(
    config: &Config,
    caps: &wgpu::SurfaceCapabilities,
    surface_config: &mut wgpu::SurfaceConfiguration,
    refresh_hz: Option<f64>,
) -> Option<Duration> {
    use osc_core::config::PresentPreference;
    use wgpu::PresentMode;
    let d = &config.display;
    let mode = match d.present_mode {
        PresentPreference::Vsync => PresentMode::AutoVsync,
        PresentPreference::LowLatency => [PresentMode::Mailbox, PresentMode::FifoRelaxed]
            .into_iter()
            .find(|m| caps.present_modes.contains(m))
            .unwrap_or(PresentMode::AutoVsync),
    };
    surface_config.present_mode = mode;
    surface_config.desired_maximum_frame_latency = d.frame_latency.clamp(1, 3);
    let paced = matches!(mode, PresentMode::Mailbox | PresentMode::Immediate);
    let fps = if d.max_fps > 0.0 {
        f64::from(d.max_fps)
    } else {
        2.0 * refresh_hz.filter(|h| *h >= 24.0).unwrap_or(60.0)
    };
    println!(
        "present: {mode:?}, frame latency {}{}",
        surface_config.desired_maximum_frame_latency,
        if paced {
            format!(", paced at {fps:.0} fps")
        } else {
            String::new()
        }
    );
    paced.then(|| Duration::from_secs_f64(1.0 / fps.clamp(10.0, 1000.0)))
}

struct Gpu {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    /// Frame period when the present mode doesn't pace the loop (mailbox), else `None` (vsync).
    pace: Option<Duration>,
    last_draw: Instant,
}

/// Analysis output → Director, one frame at a time. Shared by the window and the edge overlay.
pub(crate) struct Live {
    pub director: Director,
    snaps: triple_buffer::Output<Snapshot>,
    events_in: rtrb::Consumer<Event>,
    events: Vec<Event>,
    last_frame: Instant,
    last_time: f64,
    pub latency_offset_s: f64,
}

impl Live {
    /// This frame's scene and the waveform to draw it with.
    pub fn next(&mut self) -> (osc_core::SceneParams, &Waveform) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.25);
        self.last_frame = now;
        self.events.clear();
        while let Ok(e) = self.events_in.pop() {
            self.events.push(e);
        }
        let snap = self.snaps.read();
        // Stream time of this frame: the latest analysed time, moved on by the wall time since it was
        // published (at most 0.25 s, so a stalled analysis doesn't run away), minus the latency offset.
        let ahead = snap.at.elapsed().as_secs_f64().min(0.25);
        let time = (snap.state.time + ahead - self.latency_offset_s).max(self.last_time);
        self.last_time = time;
        let scene = self.director.direct(&snap.state, &self.events, time, dt);
        (scene, &snap.wave)
    }

    /// The latest analyser state (debug readout).
    pub fn state(&mut self) -> MusicState {
        self.snaps.read().state
    }
}

struct App {
    config: Config,
    gpu: Option<Gpu>,
    live: Live,
    stop: Arc<AtomicBool>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        match self.create_gpu(event_loop) {
            Ok(g) => self.gpu = Some(g),
            Err(e) => {
                eprintln!("can't start the renderer: {e:#}");
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => self.key(event_loop, logical_key),
            WindowEvent::Resized(size) => {
                if let Some(gpu) = &mut self.gpu
                    && size.width > 0
                    && size.height > 0
                {
                    gpu.config.width = size.width;
                    gpu.config.height = size.height;
                    gpu.surface.configure(&gpu.device, &gpu.config);
                    gpu.renderer.resize(&gpu.device, size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(gpu) = &self.gpu {
            if gpu.window.is_minimized() == Some(true) {
                // Nothing to show: check back a few times a second instead of spinning.
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(100),
                ));
            } else if let Some(period) = gpu.pace {
                // Mailbox doesn't block in present: pace the loop ourselves (newest frame wins at vblank).
                let next = gpu.last_draw + period;
                if Instant::now() >= next {
                    event_loop.set_control_flow(ControlFlow::Wait);
                    gpu.window.request_redraw();
                } else {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(next));
                }
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
                gpu.window.request_redraw(); // paced by vsync in present
            }
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl App {
    fn create_gpu(&self, event_loop: &ActiveEventLoop) -> Result<Gpu> {
        let window = Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title("oscililiser")
                    .with_inner_size(PhysicalSize::new(1280, 720)),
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
        println!("GPU: {} ({:?})", info.name, info.backend);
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
        let mut renderer = Renderer::new(&device, config.format, &self.config.render)
            .map_err(|e| anyhow::anyhow!(e))?;
        renderer.resize(&device, config.width, config.height);
        Ok(Gpu {
            window,
            surface,
            device,
            queue,
            config,
            renderer,
            pace,
            last_draw: Instant::now(),
        })
    }

    fn key(&mut self, event_loop: &ActiveEventLoop, key: Key) {
        let mut c = self.live.director.controls();
        match key {
            Key::Named(NamedKey::Escape) => event_loop.exit(),
            Key::Named(NamedKey::F11) => self.toggle_fullscreen(),
            Key::Named(NamedKey::ArrowUp) => {
                self.live.latency_offset_s += 0.010;
                println!(
                    "latency offset {:+.0} ms",
                    self.live.latency_offset_s * 1000.0
                );
            }
            Key::Named(NamedKey::ArrowDown) => {
                self.live.latency_offset_s -= 0.010;
                println!(
                    "latency offset {:+.0} ms",
                    self.live.latency_offset_s * 1000.0
                );
            }
            Key::Character(ref s) => match s.to_ascii_lowercase().as_str() {
                "f" => self.toggle_fullscreen(),
                "s" => {
                    c.strobe_enabled = !c.strobe_enabled;
                    println!("strobe {}", if c.strobe_enabled { "ON" } else { "off" });
                }
                "p" => {
                    c.palette = c.palette.next();
                    println!("palette {:?}", c.palette);
                }
                "d" => {
                    let s = &self.live.state();
                    println!(
                        "t {:.1}s  {:.1} BPM (conf {:.2})  section {}  jitter {:.2} flow {:.2} harsh {:.2} tension {:.2}",
                        s.time,
                        s.tempo_bpm,
                        s.tempo_conf,
                        s.section.name(),
                        s.jitter.slow,
                        s.flow.slow,
                        s.harshness.slow,
                        s.tension.slow
                    );
                }
                _ => {}
            },
            _ => {}
        }
        self.live.director.set_controls(c);
    }

    fn toggle_fullscreen(&self) {
        if let Some(gpu) = &self.gpu {
            let fs = if gpu.window.fullscreen().is_some() {
                None
            } else {
                Some(Fullscreen::Borderless(None))
            };
            gpu.window.set_fullscreen(fs);
        }
    }

    fn draw(&mut self) {
        let Some(gpu) = &mut self.gpu else { return };
        gpu.last_draw = Instant::now();
        // Acquire the swapchain image *before* sampling the stream clock: with vsync the acquire is
        // where the loop waits, and a scene computed before that wait would be stale when shown.
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                gpu.surface.configure(&gpu.device, &gpu.config);
                return;
            }
            _ => return,
        };
        let (scene, wave) = self.live.next();
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        gpu.renderer
            .render(&gpu.device, &gpu.queue, &mut encoder, &view, &scene, wave);
        gpu.queue.submit([encoder.finish()]);
        gpu.window.pre_present_notify();
        gpu.queue.present(frame);
    }
}

fn main() -> Result<()> {
    println!("oscililiser {}", osc_core::VERSION);
    let config = load_config()?;
    if config.flash.strobe_enabled {
        println!(
            "\n  ⚠  PHOTOSENSITIVITY WARNING: this visualiser flashes (at most {} flashes per second).\n     \
             Press S to turn strobes off, or set [flash] strobe_enabled = false in oscililiser.toml.\n",
            config.flash.max_per_second.floor()
        );
    }
    println!(
        "  keys: F11/F fullscreen · S strobe · P palette · ↑/↓ latency ±10 ms · D debug · Esc quit\n"
    );
    let stop = Arc::new(AtomicBool::new(false));
    let (_stream, snaps, events_in) = start_audio(&config, stop.clone())?;
    let edge = std::env::args().any(|a| a == "--edge");
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut live = Live {
        latency_offset_s: f64::from(config.audio.latency_offset_ms) / 1000.0,
        director: Director::new(&config),
        snaps,
        events_in,
        events: Vec::with_capacity(256),
        last_frame: Instant::now(),
        last_time: 0.0,
    };
    if edge {
        #[cfg(windows)]
        {
            let r = edge::run(&config, &mut live);
            stop.store(true, Ordering::Relaxed);
            return r;
        }
        #[cfg(not(windows))]
        bail!("--edge needs Windows (DirectComposition overlay)");
    }
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App {
        config,
        gpu: None,
        live,
        stop,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
