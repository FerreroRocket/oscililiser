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
//! `--sync-out` (Phase 10B, docs/SYNC_OUT.md): capture a virtual cable that Windows plays into, analyse
//! it at once, and play it on to the real speakers (`--output "<name part>"`) `D` ms later through the
//! `osc_audio::sync_out` delay line. Snapshots are held back by `D` + the output latency, so the frame
//! clock is the *heard* stream time, while events arrive `D` early and the Director fires each one at
//! its `time`. `--list-devices` prints the audio endpoints.
//!
//! Keys (window focused): Esc quit · F11/F fullscreen · S strobe on/off · P next palette ·
//! ↑/↓ latency offset ±10 ms · [/] sync-out delay ±10 ms · D one-line debug readout.
//! In sync-out mode, typing `[` or `]` + Enter in the console also works (edge mode takes no keys).
//! F1 opens the control panel.
//!
//! Phase 11 process model: `osc-app` with no mode flags opens the control panel (osc-panel), which runs
//! the visualiser as a child process (`osc-app --visualise`, see `host.rs`). Both read the settings file
//! (`osc_settings`, `--settings <file>` for another one); the visualiser watches it and applies changes
//! live (`reload.rs`), printing which keys need a restart. The old flags (`--edge`, `--sync-out`, …) run
//! the visualiser directly, overriding the settings for that run.
//! Phase 16: `--cathedral` runs the second app, a walk-in church (`cathedral.rs`), on the same plumbing.
//!
//! Not yet: tray icon, global hotkeys, device-change handling.

// Release builds on Windows are GUI-subsystem: launching from Explorer opens no console window. From a
// terminal, `attach_parent_console` reattaches to it so `--list-devices` and the messages still print.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use anyhow::{Context, Result, bail};

/// A `println!` that never panics: with no console (GUI subsystem) or a closed pipe, output is dropped.
/// Defined before the `mod`s so every module of the binary can use it.
macro_rules! outln {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}

/// An `eprintln!` that never panics (see `outln!`).
macro_rules! errln {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($t)*);
    }};
}

mod cathedral;
mod dmx;
#[cfg(windows)]
mod edge;
mod host;
mod pad;
mod reload;
mod start;
mod sync;
mod tree;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use osc_analysis::Analyzer;
use osc_audio::sync_out::{self, CaptureSide, StateDelay, SyncParams};
use osc_core::stereo::Stereo;
use osc_core::{Config, Event, MusicState, VoiceFrame, Waveform};
use osc_director::Director;
use osc_render::Renderer;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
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
    /// Phase 15: voices for the Oscilliscape (`valid = false` in other styles).
    voices: VoiceFrame,
    /// When it was published (to extrapolate stream time to the frame).
    at: Instant,
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot {
            state: MusicState::default(),
            wave: Waveform::default(),
            voices: VoiceFrame::default(),
            at: Instant::now(),
        }
    }
}

/// Open the capture stream with `cfg`; each attempt gets its own ring (the callback owns the producer).
/// In sync-out mode the callback also feeds the delay line; its `CaptureSide` is handed over through a
/// one-slot ring only once the stream was built, so a refused attempt leaves it in `sync` for the next.
fn open_capture(
    device: &cpal::Device,
    cfg: &cpal::StreamConfig,
    channels: usize,
    ring_len: usize,
    sync: &mut Option<CaptureSide>,
    epoch: Instant,
    failed: Arc<AtomicBool>,
) -> Result<(cpal::Stream, rtrb::Consumer<f32>)> {
    let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(ring_len);
    let (mut hand_tx, mut hand_rx) = rtrb::RingBuffer::<CaptureSide>::new(1);
    let mut delay_in: Option<CaptureSide> = None;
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
                // Sync-out: the same samples into the delay line (also copy-only, no allocation).
                if delay_in.is_none() {
                    delay_in = hand_rx.pop().ok();
                }
                if let Some(d) = &mut delay_in {
                    d.push(data, epoch.elapsed().as_secs_f64());
                }
            },
            move |_err| failed.store(true, Ordering::Relaxed), // audio thread: no printing
            None,
        )
        .context("build_input_stream (capture / loopback)")?;
    if let Some(side) = sync.take() {
        let _ = hand_tx.push(side);
    }
    stream.play().context("stream.play")?;
    Ok((stream, consumer))
}

/// The device to loop back: `audio.device` (any part of the name, case-insensitive), else the default output.
fn output_device(host: &cpal::Host, name: &str) -> Result<cpal::Device> {
    let name = name.trim().to_lowercase();
    if !name.is_empty() {
        if let Some(d) = host
            .output_devices()
            .ok()
            .and_then(|mut it| it.find(|d| sync::device_name(d).to_lowercase().contains(&name)))
        {
            return Ok(d);
        }
        outln!("audio.device \"{name}\" not found; using the default output (see --list-devices)");
    }
    host.default_output_device()
        .context("no default output device")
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

/// The running audio side: keep `streams` alive.
struct Audio {
    streams: Vec<cpal::Stream>,
    snaps: triple_buffer::Output<Snapshot>,
    events: rtrb::Consumer<Event>,
    sync: Option<sync::SyncCtl>,
}

/// Start capture (loopback of the default output, or in sync-out mode the cable, plus playback to the
/// speakers) and the analysis thread.
fn start_audio(
    config: &Config,
    stop: Arc<AtomicBool>,
    sync_devs: Option<sync::Devices>,
    reconfigure: mpsc::Receiver<Config>,
    voices_wanted: Arc<AtomicBool>,
) -> Result<Audio> {
    let epoch = Instant::now();
    let failed = Arc::new(AtomicBool::new(false));
    let (device, supported, loopback) = match &sync_devs {
        Some(d) => (d.capture.clone(), d.capture_config, d.loopback),
        None => {
            let host = cpal::default_host();
            let device = output_device(&host, &config.audio.device)?;
            let supported = device
                .default_output_config()
                .context("default_output_config")?;
            (device, supported, true)
        }
    };
    let sample_rate = supported.sample_rate();
    let channels = supported.channels() as usize;
    if supported.sample_format() != cpal::SampleFormat::F32 {
        bail!(
            "only f32 mix formats are handled so far; the device reports {:?}",
            supported.sample_format()
        );
    }
    let name = sync::device_name(&device);
    outln!(
        "capturing \"{name}\" ({}): {sample_rate} Hz, {channels} ch",
        if loopback { "loopback" } else { "recording" }
    );

    // Sync-out: the delay line between the capture and the playback callbacks.
    let so = &config.audio.sync_out;
    let (mut delay_in, delay_out, sync_ctl) = match &sync_devs {
        Some(d) => {
            let (cap, play, handle) = sync_out::delay_line(SyncParams {
                in_rate: sample_rate,
                in_channels: channels,
                out_rate: d.output_config.sample_rate(),
                out_channels: d.output_config.channels() as usize,
                delay_s: f64::from(so.delay_ms) / 1000.0,
                max_delay_s: 1.0,
                resync_s: f64::from(so.resync_ms) / 1000.0,
                max_correction: f64::from(so.max_correction_ppm) * 1e-6,
            });
            let ctl = sync::SyncCtl {
                handle,
                fallback_latency_s: f64::from(so.output_latency_ms) / 1000.0,
            };
            (Some(cap), Some(play), Some(ctl))
        }
        None => (None, None, None),
    };

    // ~1 s of slack.
    let ring_len = sample_rate as usize * channels;
    // Phase 10A: ask for a small capture buffer. In shared mode WASAPI still delivers one packet per
    // device period (usually 10 ms); the request only trims the engine-side buffering.
    let small = capture_frames(config, sample_rate, supported.buffer_size()).and_then(|frames| {
        let mut cfg = supported.config();
        cfg.buffer_size = cpal::BufferSize::Fixed(frames);
        match open_capture(
            &device,
            &cfg,
            channels,
            ring_len,
            &mut delay_in,
            epoch,
            failed.clone(),
        ) {
            Ok(x) => {
                outln!(
                    "capture buffer: {frames} frames ({:.1} ms) requested",
                    1000.0 * f64::from(frames) / f64::from(sample_rate)
                );
                Some(x)
            }
            Err(e) => {
                outln!("capture buffer of {frames} frames refused ({e:#}); using the default");
                None
            }
        }
    });
    let (stream, mut consumer) = match small {
        Some(x) => x,
        None => open_capture(
            &device,
            &supported.config(),
            channels,
            ring_len,
            &mut delay_in,
            epoch,
            failed.clone(),
        )?,
    };
    let mut streams = vec![stream];
    if let (Some(d), Some(play), Some(ctl)) = (&sync_devs, delay_out, &sync_ctl) {
        streams.push(sync::open_playback(
            d,
            so.output_buffer_ms,
            play,
            epoch,
            failed.clone(),
        )?);
        ctl.print();
        ctl.spawn_status(stop.clone(), failed);
    }
    let delayed = sync_ctl.clone();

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
            // Phase 11: a live settings change rebuilds the analyser (fresh state). Its stream time then
            // restarts at 0, so its outputs are shifted to continue where the old one stopped.
            let mut base_frames = 0u64; // input frames fed before the current analyser
            let mut base_hops = 0u64;
            let mut last_hops = 0u64;
            // Sync-out: snapshots wait here until they are heard. At most one per 4 ms, 512 of them:
            // covers 2 s (D ≤ 1 s + output latency), ~8 MB of waveforms.
            let mut held: Option<(StateDelay<Snapshot>, sync::SyncCtl)> =
                delayed.map(|c| (StateDelay::new(512, 0.004), c));
            let mut published = f64::NAN;
            let wall = |i: Instant| i.saturating_duration_since(epoch).as_secs_f64();
            while !stop.load(Ordering::Relaxed) {
                if let Some(cfg) = reconfigure.try_iter().last() {
                    analyzer = Analyzer::new(sample_rate, &cfg);
                    base_frames = fed_frames;
                    base_hops = last_hops;
                }
                analyzer.set_voices_enabled(voices_wanted.load(Ordering::Relaxed));
                if let Some((hist, ctl)) = &mut held {
                    let delay = ctl.handle.heard_delay_s(ctl.fallback_latency_s);
                    if let Some((snap, t, heard_at)) = hist.pick(wall(Instant::now()), delay)
                        && t != published
                    {
                        published = t;
                        snap_in.write(Snapshot {
                            at: epoch + Duration::from_secs_f64(heard_at.max(0.0)),
                            ..snap.clone()
                        });
                    }
                }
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
                let (mut state, events) = analyzer.process(&stereo);
                let base_time = base_frames as f64 / sr;
                let leftover_frames = (fed_frames - base_frames).saturating_sub(state.frame * hop);
                if base_frames > 0 {
                    state.time += base_time;
                    state.frame += base_hops;
                    if state.next_beat_at > 0.0 {
                        state.next_beat_at += base_time;
                    }
                }
                last_hops = state.frame;
                for mut e in events {
                    e.time += base_time;
                    let _ = ev_in.push(e); // render thread behind: drop rather than block
                }
                // `at` is the instant at which stream time `state.time` was "now". The newest sample
                // (stream time fed_frames / sr) arrived at `arrived`; the analyser's state lags it by the
                // leftover sub-hop samples, so back-date `at` by exactly that. The renderer's
                // extrapolation `state.time + at.elapsed()` then lands on the newest sample's time, and
                // only moves forward as more samples are fed.
                let leftover = leftover_frames as f64 / sr;
                let at = arrived
                    .checked_sub(Duration::from_secs_f64(leftover))
                    .unwrap_or(arrived);
                let snap = Snapshot {
                    state,
                    wave: analyzer.waveform().clone(),
                    voices: analyzer.voices().clone(),
                    at,
                };
                match &mut held {
                    Some((hist, _)) => hist.push(state.time, wall(at), snap),
                    None => snap_in.write(snap),
                }
            }
        })
        .context("spawning the analysis thread")?;
    Ok(Audio {
        streams,
        snaps: snap_out,
        events: ev_out,
        sync: sync_ctl,
    })
}

/// One app at a time: wait for `other` (the lock file of the other app, which the panel may just have
/// stopped) to be let go. `false`, with a message, when it keeps running.
pub(crate) fn alone(settings: &std::path::Path, other: &str, name: &str) -> bool {
    let lock = host::beside(settings, other);
    for _ in 0..20 {
        if host::InstanceLock::holder(&lock).is_none() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    outln!(
        "{name} is running: close it first (or start this one from the control panel, which does so)"
    );
    false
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
    outln!(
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

/// The settings' 3D.
fn stereo(c: &osc_core::config::RenderConfig) -> Stereo {
    Stereo {
        mode: c.stereo,
        strength: c.stereo_strength,
        screen: c.stereo_screen,
    }
}

struct Gpu {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    /// The adapter (for the stage light's `auto` quality).
    adapter: wgpu::AdapterInfo,
    /// Frame period when the present mode doesn't pace the loop (mailbox), else `None` (vsync).
    pace: Option<Duration>,
    last_draw: Instant,
}

/// The analysis side as a frame loop sees it: the latest snapshot, the new events, the frame's stream
/// time and the live settings. Shared by the visualiser (window and edge overlay) and the Cathedral.
pub(crate) struct Feed {
    snaps: triple_buffer::Output<Snapshot>,
    events_in: rtrb::Consumer<Event>,
    /// Events since the last [`Feed::tick`].
    events: Vec<Event>,
    last_frame: Instant,
    last_time: f64,
    pub latency_offset_s: f64,
    /// Sync-out delay control (`[` / `]`), if running.
    pub sync: Option<sync::SyncCtl>,
    /// Phase 11: the config in effect (restart-only keys at their start-up values).
    config: Config,
    /// New configs from the settings-file watcher.
    settings: Option<mpsc::Receiver<Config>>,
    /// Rebuild the analyser with a new config.
    reconfigure: mpsc::Sender<Config>,
    /// Restart-only keys whose saved value differs from the running one (printed once per change).
    pending_restart: Vec<String>,
}

/// Phase 11: a settings change [`Feed::reload`] has taken in.
struct Reloaded {
    /// The config now in effect.
    config: Config,
    /// What differs from before.
    changed: Vec<&'static osc_settings::Setting>,
    /// The analyser was rebuilt.
    analysis: bool,
}

impl Reloaded {
    fn has(&self, path: &str) -> bool {
        self.changed.iter().any(|s| s.path == path)
    }

    fn print(&self) {
        let names: Vec<&str> = self.changed.iter().map(|s| s.path.as_str()).collect();
        outln!(
            "settings: applied {}{}",
            names.join(", "),
            if self.analysis {
                " (analysis restarted: tempo and sections relearn for a few seconds)"
            } else {
                ""
            }
        );
    }
}

impl Feed {
    fn new(
        config: &Config,
        snaps: triple_buffer::Output<Snapshot>,
        events_in: rtrb::Consumer<Event>,
        sync: Option<sync::SyncCtl>,
        settings: Option<mpsc::Receiver<Config>>,
        reconfigure: mpsc::Sender<Config>,
    ) -> Feed {
        Feed {
            latency_offset_s: f64::from(config.audio.latency_offset_ms) / 1000.0,
            snaps,
            events_in,
            events: Vec::with_capacity(256),
            last_frame: Instant::now(),
            last_time: 0.0,
            sync,
            config: config.clone(),
            settings,
            reconfigure,
            pending_restart: Vec::new(),
        }
    }

    /// Take in a saved settings change, if there is one: report what needs a restart, apply the shared
    /// parts (latency, sync delay, analyser) and hand the rest to the caller.
    fn reload(&mut self) -> Option<Reloaded> {
        let saved = self.settings.as_ref()?.try_iter().last()?;
        let new = reload::effective(&self.config, &saved);
        let changed = osc_settings::changed(&self.config, &new);
        let restart: Vec<String> = osc_settings::changed(&new, &saved)
            .iter()
            .map(|s| s.path.clone())
            .collect();
        if restart != self.pending_restart {
            if !restart.is_empty() {
                outln!(
                    "settings: restart needed for {} (Restart in the panel)",
                    restart.join(", ")
                );
            }
            self.pending_restart = restart;
        }
        if changed.is_empty() {
            return None;
        }
        let analysis = reload::analysis_changed(&changed);
        let r = Reloaded {
            config: new.clone(),
            changed,
            analysis,
        };
        if r.has("audio.latency_offset_ms") {
            self.latency_offset_s = f64::from(new.audio.latency_offset_ms) / 1000.0;
        }
        if r.has("audio.sync_out.delay_ms")
            && let Some(ctl) = &self.sync
        {
            ctl.handle
                .set_delay_s(f64::from(new.audio.sync_out.delay_ms.clamp(20.0, 1000.0)) / 1000.0);
            ctl.print();
        }
        if analysis {
            let _ = self.reconfigure.send(new.clone());
        }
        self.config = new;
        Some(r)
    }

    /// Start a frame: collect the new events and return (stream time of this frame, seconds since the
    /// last one). Never waits.
    fn tick(&mut self) -> (f64, f32) {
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
        (time, dt)
    }

    /// The latest analyser state (debug readout).
    pub fn state(&mut self) -> MusicState {
        self.snaps.read().state
    }
}

/// Analysis output → Director, one frame at a time. Shared by the window and the edge overlay.
pub(crate) struct Live {
    pub director: Director,
    pub feed: Feed,
    /// Phase 15: whether the analysis thread should split voices (the Oscilliscape style).
    voices_wanted: Arc<AtomicBool>,
    /// Phase 14D: `show.quality` / `render.stage` changed; the renderer picks it up (`take_stage_update`).
    stage_update: bool,
    /// 3D: the settings', until `X`, `-` or `+` changes it for this session.
    stereo: Stereo,
    /// It changed; the renderer doesn't know yet.
    stereo_update: bool,
    /// The Twinkly tree, if `tree.enabled`.
    tree: Option<tree::Tree>,
    /// Real stage lights, once `dmx.enabled` was on.
    dmx: Option<dmx::Dmx>,
}

/// Phase 14D: the renderer's stage-light luminance report, for the Director's rule-6 cap.
pub(crate) fn stage_report(r: osc_render::stage::StageLuminance) -> osc_director::StageReport {
    osc_director::StageReport {
        mean: r.mean,
        bright_area: r.bright_area,
        master: r.master,
        age: r.age,
    }
}

/// Phase 14D: the per-frame renderer ↔ Director handshake for the light show, before `Live::next`.
/// Feeds the present-to-present time to the `auto` stage quality, hands the stage-light luminance report
/// to the Director (rule 6), and applies a changed `show.quality` / `render.stage`.
pub(crate) fn stage_frame(
    renderer: &mut Renderer,
    adapter: &wgpu::AdapterInfo,
    live: &mut Live,
    frame_s: f32,
) {
    if let Some(cfg) = live.take_stage_update() {
        renderer.set_stage_quality(cfg.show.quality, adapter);
        renderer.set_stage_look(&cfg.render.stage);
    }
    if let Some(tier) = renderer.report_frame_time(frame_s) {
        outln!("stage light: {tier:?} quality");
    }
    live.director
        .set_stage_luminance(stage_report(renderer.stage_luminance()));
}

/// Only the Oscilliscape needs the voice split.
fn wants_voices(c: &Config) -> bool {
    c.show.style == osc_core::ShowStyle::Oscilliscape
}

impl Live {
    /// This frame's scene and the waveform to draw it with.
    pub fn next(&mut self) -> (osc_core::SceneParams, &Waveform) {
        if let Some(r) = self.feed.reload() {
            self.apply(&r);
        }
        let (time, dt) = self.feed.tick();
        // The snapshot `tick` took the time from, not a newer one.
        let snap = self.feed.snaps.output_buffer();
        self.director.set_voices(&snap.voices);
        let scene = self
            .director
            .direct(&snap.state, &self.feed.events, time, dt);
        if let Some(tree) = &mut self.tree {
            tree.show(&scene, &self.feed.config.tree);
        }
        if let Some(dmx) = &mut self.dmx {
            let strobes =
                self.feed.config.flash.strobe_enabled && self.director.controls().strobe_enabled;
            dmx.show(&scene, &self.feed.config, strobes);
        }
        (scene, &snap.wave)
    }

    /// Phase 11: apply a reloaded config to the visualiser's own parts.
    fn apply(&mut self, r: &Reloaded) {
        let new = &r.config;
        // Director: director/flash/palettes/render values (the renderer's post, palette and beam values
        // come in the SceneParams) and the edge cap. Flashes stay behind the FlashLimiter.
        // Phase 14D: `show.*` (style, layout, movement, energy, fog, edge_intensity, desk) reach the
        // lighting desk through here too; quality and the stage look go to the renderer.
        self.director.set_config(new);
        if r.changed
            .iter()
            .any(|s| s.path == "show.quality" || s.path.starts_with("render.stage."))
        {
            self.stage_update = true;
        }
        // `X`, `-` and `+` change these too: only what was changed in the settings counts.
        let was = self.stereo;
        let want = stereo(&new.render);
        if r.has("render.stereo") {
            self.stereo.mode = want.mode;
        }
        if r.has("render.stereo_strength") {
            self.stereo.strength = want.strength;
        }
        self.stereo.screen = want.screen;
        self.stereo_update |= self.stereo != was;
        let mut c = self.director.controls();
        if r.has("director.palette") {
            c.palette = new.director.palette;
        }
        if r.has("flash.strobe_enabled") {
            c.strobe_enabled = new.flash.strobe_enabled;
        }
        self.director.set_controls(c);
        if r.has("tree.enabled") || r.has("tree.host") {
            self.tree = tree::Tree::start(&new.tree);
        }
        // Once started, the sender follows the settings by itself, also when switched off.
        if self.dmx.is_none() {
            self.dmx = dmx::Dmx::start(&new.dmx);
        }
        self.voices_wanted
            .store(wants_voices(new), Ordering::Relaxed);
        r.print();
    }

    /// The config in effect, if `show.quality` or `render.stage` changed since the last call.
    pub fn take_stage_update(&mut self) -> Option<&Config> {
        std::mem::take(&mut self.stage_update).then_some(&self.feed.config)
    }
}

struct App {
    config: Config,
    gpu: Option<Gpu>,
    live: Live,
    stop: Arc<AtomicBool>,
    /// The settings file (F1 opens the panel on it).
    settings: std::path::PathBuf,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        match self.create_gpu(event_loop) {
            Ok(g) => {
                // The Director hears of the picture's shape with the first frame.
                self.live.stereo_update = true;
                self.gpu = Some(g);
            }
            Err(e) => {
                errln!("can't start the renderer: {e:#}");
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
                    // Phase 14D: the rig follows the window's shape (also on a fullscreen toggle).
                    self.live.stereo_update = true;
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(gpu) = &self.gpu {
            if gpu.window.is_minimized() == Some(true) {
                // Nothing to show: check back a few times a second instead of spinning. Real lights
                // play on, though.
                let wait = if self.live.feed.config.dmx.enabled {
                    let _ = self.live.next();
                    25
                } else {
                    100
                };
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(wait),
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
        // display.mode / display.monitor: borderless fullscreen on the chosen monitor (0 = primary).
        let monitor = event_loop
            .available_monitors()
            .nth(self.config.display.monitor)
            .or_else(|| event_loop.primary_monitor());
        let fullscreen = (self.config.display.mode == osc_core::config::DisplayMode::Fullscreen)
            .then_some(Fullscreen::Borderless(monitor));
        let window = Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title("oscililiser")
                    .with_inner_size(PhysicalSize::new(1280, 720))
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
        let mut renderer = Renderer::new(&device, config.format, &self.config.render)
            .map_err(|e| anyhow::anyhow!(e))?;
        renderer.resize(&device, config.width, config.height);
        renderer.set_stage_quality(self.config.show.quality, &info);
        Ok(Gpu {
            window,
            surface,
            device,
            queue,
            config,
            renderer,
            adapter: info,
            pace,
            last_draw: Instant::now(),
        })
    }

    fn key(&mut self, event_loop: &ActiveEventLoop, key: Key) {
        let mut c = self.live.director.controls();
        match key {
            Key::Named(NamedKey::Escape) => event_loop.exit(),
            Key::Named(NamedKey::F11) => self.toggle_fullscreen(),
            Key::Named(NamedKey::F1) => host::open_panel(&self.settings),
            Key::Named(NamedKey::ArrowUp) => {
                self.live.feed.latency_offset_s += 0.010;
                outln!(
                    "latency offset {:+.0} ms",
                    self.live.feed.latency_offset_s * 1000.0
                );
            }
            Key::Named(NamedKey::ArrowDown) => {
                self.live.feed.latency_offset_s -= 0.010;
                outln!(
                    "latency offset {:+.0} ms",
                    self.live.feed.latency_offset_s * 1000.0
                );
            }
            Key::Character(ref s) => match s.to_ascii_lowercase().as_str() {
                "f" => self.toggle_fullscreen(),
                "[" | "]" => match &self.live.feed.sync {
                    Some(ctl) => ctl.nudge(if s.as_str() == "[" { -10.0 } else { 10.0 }),
                    None => outln!("[ / ] change the audio delay in --sync-out mode only"),
                },
                "x" => {
                    self.live.stereo.mode = self.live.stereo.mode.next();
                    self.live.stereo_update = true;
                }
                "-" | "+" | "=" => {
                    let steps = if s.as_str() == "-" { -1 } else { 1 };
                    self.live.stereo = self.live.stereo.deeper(steps);
                    self.live.stereo_update = true;
                }
                "s" => {
                    c.strobe_enabled = !c.strobe_enabled;
                    outln!("strobe {}", if c.strobe_enabled { "ON" } else { "off" });
                }
                "p" => {
                    c.palette = c.palette.next();
                    outln!("palette {:?}", c.palette);
                }
                "d" => {
                    let s = &self.live.feed.state();
                    outln!(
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
        let now = Instant::now();
        let frame_s = now.duration_since(gpu.last_draw).as_secs_f32();
        gpu.last_draw = now;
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
        if std::mem::take(&mut self.live.stereo_update) {
            let stereo = self.live.stereo;
            if stereo != gpu.renderer.stereo() {
                outln!("{}", stereo.describe());
                gpu.renderer.set_stereo(stereo);
            }
            let view = stereo.view([gpu.config.width, gpu.config.height]);
            self.live.director.set_view(view, false);
        }
        stage_frame(&mut gpu.renderer, &gpu.adapter, &mut self.live, frame_s);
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

/// Command line. Everything else lives in the settings file.
#[derive(Default)]
struct Args {
    visualise: bool,
    cathedral: bool,
    edge: bool,
    fullscreen: bool,
    windowed: bool,
    sync_out: bool,
    list_devices: bool,
    output: Option<String>,
    capture: Option<String>,
    delay_ms: Option<f32>,
    settings: Option<std::path::PathBuf>,
}

impl Args {
    /// Any flag that runs the visualiser directly (rather than the control panel).
    fn runs_visualiser(&self) -> bool {
        self.visualise
            || self.edge
            || self.fullscreen
            || self.windowed
            || self.sync_out
            || self.output.is_some()
            || self.capture.is_some()
            || self.delay_ms.is_some()
    }

    fn overrides(&self) -> reload::Overrides {
        use osc_core::config::DisplayMode;
        reload::Overrides {
            sync_out: self.sync_out,
            output: self.output.clone(),
            capture: self.capture.clone(),
            delay_ms: self.delay_ms,
            mode: if self.edge {
                Some(DisplayMode::Edge)
            } else if self.fullscreen {
                Some(DisplayMode::Fullscreen)
            } else if self.windowed {
                Some(DisplayMode::Windowed)
            } else {
                None
            },
        }
    }
}

const USAGE: &str = "\
usage: osc-app [--settings <file>]                  control panel (starts and configures the visualiser)
       osc-app --visualise [--settings <file>]      the visualiser, as the settings say
       osc-app --cathedral [--fullscreen | --windowed] [--settings <file>]   the Cathedral (walk-in 3D church)
       osc-app [--edge | --fullscreen | --windowed] [--sync-out [--output <name part>] [--capture <name part>] [--delay <ms>]]
       osc-app --list-devices
  --settings <file> settings file to use (default: %APPDATA%\\oscililiser\\settings.toml)
  --visualise       run the visualiser (display.mode and audio.sync_out.enabled from the settings)
  --cathedral       run the Cathedral (also takes --fullscreen/--windowed and the sync-out flags)
  --edge            frame-band overlay around the screen (Windows)
  --fullscreen      borderless fullscreen on display.monitor
  --windowed        a window
  --sync-out        delay the audio through a virtual cable so the visuals land on the sound (docs/SYNC_OUT.md)
  --output <name>   speakers/headphones for --sync-out (any part of the name, see --list-devices)
  --capture <name>  the cable to capture (default \"CABLE\")
  --delay <ms>      audio delay D for --sync-out (default 120; [ and ] change it live)
  --list-devices    print the audio devices and exit
Mode and sync-out flags override the settings for that run.";

fn parse_args() -> Result<Args> {
    let mut a = Args::default();
    let mut it = std::env::args_os().skip(1);
    while let Some(arg) = it.next() {
        let arg = arg
            .into_string()
            .map_err(|a| anyhow::anyhow!("argument {a:?} isn't valid Unicode"))?;
        let (key, inline) = match arg.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k.to_owned(), Some(v.to_owned())),
            _ => (arg.clone(), None),
        };
        let mut value = |name: &str| -> Result<String> {
            inline
                .clone()
                .or_else(|| it.next().and_then(|v| v.into_string().ok()))
                .with_context(|| format!("{name} needs a value\n{USAGE}"))
        };
        match key.as_str() {
            "--visualise" | "--visualize" => a.visualise = true,
            "--cathedral" => a.cathedral = true,
            "--edge" => a.edge = true,
            "--fullscreen" => a.fullscreen = true,
            "--windowed" => a.windowed = true,
            "--sync-out" => a.sync_out = true,
            "--list-devices" => a.list_devices = true,
            "--settings" => a.settings = Some(value("--settings")?.into()),
            "--output" => a.output = Some(value("--output")?),
            "--capture" => a.capture = Some(value("--capture")?),
            "--delay" => {
                let v = value("--delay")?;
                a.delay_ms = Some(
                    v.trim_end_matches("ms")
                        .parse()
                        .with_context(|| format!("--delay {v}: not a number of milliseconds"))?,
                );
            }
            "-h" | "--help" => {
                outln!("{USAGE}");
                std::process::exit(0);
            }
            other => bail!("unknown argument {other}\n{USAGE}"),
        }
    }
    Ok(a)
}

fn open_store(args: &Args) -> Result<osc_settings::Store> {
    match &args.settings {
        Some(p) => osc_settings::Store::open(p),
        None => osc_settings::Store::open_default(),
    }
    .map_err(|e| anyhow::anyhow!("settings: {e}"))
}

/// Printed at start-up by anything that flashes; `how` says how to turn the strobe off.
fn photosensitivity_warning(config: &Config, what: &str, how: &str) {
    if !config.flash.strobe_enabled {
        return;
    }
    let rate = if config.flash.limit_rate {
        format!(
            "at most {} flashes per second",
            config.flash.max_per_second.floor()
        )
    } else {
        "flashes-per-second limit OFF".to_string()
    };
    outln!("\n  ⚠  PHOTOSENSITIVITY WARNING: this {what} flashes ({rate}).\n     {how}\n");
    if !(config.flash.limit_brightness && config.flash.limit_rate) {
        outln!(
            "  ⚠  FLASH LIMIT OFF (not recommended): flashes can trigger seizures in people with \
             photosensitive epilepsy.\n"
        );
    }
}

/// Printed when sync-out stops.
fn sync_farewell() {
    outln!(
        "\n  sync-out stopped. Your sound is still routed to the cable: switch Windows' output back \
         to your speakers\n  (speaker icon in the taskbar, or Settings → System → Sound → Output).\n"
    );
}

/// No mode flags: the control panel. One panel at a time; the visualiser it starts outlives it.
fn run_panel(args: &Args) -> Result<()> {
    let store = open_store(args)?;
    let _lock = match host::InstanceLock::acquire(&host::beside(store.path(), "panel.lock")) {
        Ok(l) => l,
        Err(pid) => {
            outln!("the control panel is already open (pid {pid})");
            return Ok(());
        }
    };
    let child = host::ChildHost::new().with_settings(store.path());
    osc_panel::run(store, Box::new(child))
}

/// Started from a terminal: write to it (a GUI-subsystem exe gets no console of its own). Started from
/// Explorer, or with output already redirected to a file or pipe, this changes nothing.
#[cfg(windows)]
fn attach_parent_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: plain Win32 call with a constant argument; failure (no parent console) is expected and ignored.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn main() -> Result<()> {
    #[cfg(windows)]
    attach_parent_console();
    let args = parse_args()?;
    if args.list_devices {
        return sync::list_devices();
    }
    if args.cathedral {
        return cathedral::run(&args);
    }
    if !args.runs_visualiser() {
        return run_panel(&args);
    }
    outln!("oscililiser {}", osc_core::VERSION);
    let store = open_store(&args)?;
    let settings_path = store.path().to_owned();
    // One visualiser at a time (the panel's Start reuses a running one).
    let _instance =
        match host::InstanceLock::acquire(&host::beside(&settings_path, "visualiser.lock")) {
            Ok(l) => l,
            Err(pid) => {
                outln!("the visualiser is already running (pid {pid})");
                return Ok(());
            }
        };
    if !alone(&settings_path, "cathedral.lock", "the cathedral") {
        return Ok(());
    }
    host::watch_stop(&settings_path);
    let overrides = args.overrides();
    let config = overrides.apply(store.config());
    photosensitivity_warning(
        &config,
        "visualiser",
        "Press S to turn strobes off, or turn the strobe off in the control panel (F1).",
    );
    let sync_devs = if config.audio.sync_out.enabled {
        sync::choose(&config.audio.sync_out)?
    } else {
        None
    };
    if sync_devs.is_some() {
        outln!("\n{}\n", sync::SILENCE_WARNING);
        outln!(
            "  keys: F1 panel · F11/F fullscreen · S strobe · P palette · ↑/↓ latency ±10 ms · [/] audio delay ±10 ms \
             (or type [ or ] + Enter here) · D debug · Esc quit\n"
        );
    } else {
        outln!(
            "  keys: F1 panel · F11/F fullscreen · S strobe · P palette · ↑/↓ latency ±10 ms · D debug · Esc quit\n"
        );
    }
    let settings_rx = reload::watch(store, overrides);
    let stop = Arc::new(AtomicBool::new(false));
    let (reconfigure_tx, reconfigure_rx) = mpsc::channel();
    let voices_wanted = Arc::new(AtomicBool::new(wants_voices(&config)));
    let audio = start_audio(
        &config,
        stop.clone(),
        sync_devs,
        reconfigure_rx,
        voices_wanted.clone(),
    )?;
    let _streams = audio.streams;
    if let Some(ctl) = &audio.sync {
        ctl.spawn_console_keys();
    }
    let sync_running = audio.sync.is_some();
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut live = Live {
        director: Director::new(&config),
        feed: Feed::new(
            &config,
            audio.snaps,
            audio.events,
            audio.sync,
            settings_rx,
            reconfigure_tx,
        ),
        voices_wanted,
        stage_update: false,
        stereo: stereo(&config.render),
        stereo_update: true,
        tree: tree::Tree::start(&config.tree),
        dmx: dmx::Dmx::start(&config.dmx),
    };
    if !config.flash.strobe_enabled {
        let mut c = live.director.controls();
        c.strobe_enabled = false;
        live.director.set_controls(c);
    }
    let farewell = || {
        if sync_running {
            sync_farewell();
        }
    };
    if config.display.mode == osc_core::config::DisplayMode::Edge {
        #[cfg(windows)]
        {
            let r = edge::run(&config, &mut live);
            stop.store(true, Ordering::Relaxed);
            farewell();
            return r;
        }
        #[cfg(not(windows))]
        bail!("edge mode needs Windows (DirectComposition overlay)");
    }
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App {
        config,
        gpu: None,
        live,
        stop,
        settings: settings_path,
    };
    let r = event_loop.run_app(&mut app);
    farewell();
    r?;
    Ok(())
}
