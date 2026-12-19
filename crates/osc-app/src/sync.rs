//! Sync-out mode wiring (Phase 10B; docs/SYNC_OUT.md): device choice with friendly startup checks, the
//! playback stream that feeds the speakers from the delay line, the live delay keys and the status line.
//! The delay line itself (ring, drift correction, resampling, fades) is the portable, unit-tested
//! `osc_audio::sync_out`; this file only talks to cpal.

use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use osc_audio::devices::{self, CaptureKind, DevInfo, PlanError};
use osc_audio::sync_out::{PlaybackSide, SyncHandle};
use osc_core::config::SyncOutConfig;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(crate) fn device_name(d: &cpal::Device) -> String {
    d.description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| "<unknown>".into())
}

fn same_device(a: &cpal::Device, b: &cpal::Device) -> bool {
    match (a.id(), b.id()) {
        (Ok(x), Ok(y)) => x == y,
        _ => device_name(a) == device_name(b),
    }
}

fn all_devices(host: &cpal::Host) -> Vec<(cpal::Device, DevInfo)> {
    host.devices()
        .map(|it| {
            it.map(|d| {
                let info = DevInfo {
                    name: device_name(&d),
                    playback: d.supports_output(),
                    recording: d.supports_input(),
                };
                (d, info)
            })
            .collect()
        })
        .unwrap_or_default()
}

/// `--list-devices`: every endpoint with its direction and default format.
pub fn list_devices() -> Result<()> {
    let host = cpal::default_host();
    let default_out = host.default_output_device();
    let default_in = host.default_input_device();
    let devs = all_devices(&host);
    println!("audio devices ({:?} host):\n", host.id());
    for (heading, playback) in [
        (
            "playback (use with --output, or capture through loopback)",
            true,
        ),
        ("recording", false),
    ] {
        println!("  {heading}:");
        for (d, info) in devs.iter().filter(|(_, i)| {
            if playback {
                i.playback
            } else {
                i.recording && !i.playback
            }
        }) {
            let is_default = if playback {
                default_out.as_ref().is_some_and(|x| same_device(x, d))
            } else {
                default_in.as_ref().is_some_and(|x| same_device(x, d))
            };
            let fmt = if playback {
                d.default_output_config()
            } else {
                d.default_input_config()
            }
            .map(|c| {
                format!(
                    "{} Hz, {} ch, {:?}",
                    c.sample_rate(),
                    c.channels(),
                    c.sample_format()
                )
            })
            .unwrap_or_else(|e| format!("({e})"));
            println!(
                "    {} \"{}\"  [{fmt}]",
                if is_default { "*" } else { " " },
                info.name
            );
        }
        println!();
    }
    println!("  * = Windows default. Names are matched by any part, case-insensitively:");
    println!("    cargo run -p osc-app --release -- --sync-out --output \"Speakers\"");
    Ok(())
}

/// The chosen sync-out devices.
pub struct Devices {
    pub capture: cpal::Device,
    /// The cable's format (input side of the delay line).
    pub capture_config: cpal::SupportedStreamConfig,
    pub loopback: bool,
    pub output: cpal::Device,
    pub output_name: String,
    pub output_config: cpal::SupportedStreamConfig,
}

const INSTALL_HELP: &str = "  Sync-out needs a virtual audio cable, and none was found.
  1. Install VB-Audio Virtual Cable (free): https://vb-audio.com/Cable/ — run
     VBCABLE_Setup_x64.exe as administrator, then reboot.
  2. Windows Settings → System → Sound → Output: choose \"CABLE Input (VB-Audio Virtual Cable)\".
  3. Run: cargo run -p osc-app --release -- --sync-out --output \"<part of your speakers' name>\"
     (--list-devices shows the names.) Full guide: docs/SYNC_OUT.md";

/// Choose the devices, with friendly messages. `Ok(None)`: no cable, fall back to normal loopback.
/// `Err`: refuse to start (e.g. the output is the cable itself).
pub fn choose(cfg: &SyncOutConfig) -> Result<Option<Devices>> {
    let host = cpal::default_host();
    let list = all_devices(&host);
    let infos: Vec<DevInfo> = list.iter().map(|(_, i)| i.clone()).collect();
    let default_out = host.default_output_device();
    let default_idx = default_out
        .as_ref()
        .and_then(|d| list.iter().position(|(x, _)| same_device(x, d)));
    let names = |playback: bool| -> String {
        infos
            .iter()
            .filter(|i| i.playback == playback)
            .map(|i| format!("      \"{}\"", i.name))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let plan = match devices::plan(&infos, default_idx, &cfg.capture_device, &cfg.output_device) {
        Ok(p) => p,
        Err(PlanError::CableMissing) => {
            println!(
                "\n  ⚠  sync-out: no audio device matches \"{}\".\n{INSTALL_HELP}\n  \
                 Falling back to normal loopback mode (no audio delay).\n",
                cfg.capture_device
            );
            return Ok(None);
        }
        Err(PlanError::OutputIsCable { name, from_default }) => {
            if from_default {
                bail!(
                    "sync-out: Windows' default output is the cable (\"{name}\") — that's the right setup, \
                     but oscililiser must play to your REAL speakers, not back into the cable (that would \
                     loop). Tell it which ones with --output \"<part of the name>\" or \
                     [audio.sync_out] output_device. Playback devices:\n{}",
                    names(true)
                );
            }
            bail!(
                "sync-out: the output device \"{name}\" is the virtual cable itself. Playing into it would \
                 feed the audio straight back into the capture (a loop), so oscililiser refuses. Choose your \
                 real speakers or headphones with --output \"<part of the name>\". Playback devices:\n{}",
                names(true)
            );
        }
        Err(PlanError::OutputNotFound { wanted }) => bail!(
            "sync-out: no playback device matches \"{wanted}\". Playback devices:\n{}",
            names(true)
        ),
        Err(PlanError::NoOutput) => bail!(
            "sync-out: there is no default output device; name one with --output. Playback devices:\n{}",
            names(true)
        ),
    };
    let loopback = plan.kind == CaptureKind::Loopback;
    let capture = list[plan.capture].0.clone();
    let output = list[plan.output].0.clone();
    let capture_config = if loopback {
        capture.default_output_config()
    } else {
        capture.default_input_config()
    }
    .context("reading the cable's format")?;
    let output_config = output
        .default_output_config()
        .context("reading the output device's format")?;
    for (what, c) in [("cable", &capture_config), ("output", &output_config)] {
        if c.sample_format() != cpal::SampleFormat::F32 {
            bail!(
                "sync-out: the {what} device's shared-mode format is {:?}; only f32 is handled so far",
                c.sample_format()
            );
        }
    }
    if !plan.default_is_cable {
        println!(
            "\n  ⚠  sync-out: Windows' default output is \"{}\", not the cable. Apps play straight to it, so you \
             hear them undelayed and the visualiser sees nothing. Set \"{}\" as the default output \
             (Settings → System → Sound → Output).\n",
            default_out
                .as_ref()
                .map(device_name)
                .unwrap_or_else(|| "<none>".into()),
            list.iter()
                .find(|(_, i)| i.playback
                    && i.name
                        .to_lowercase()
                        .contains(&cfg.capture_device.to_lowercase()))
                .map(|(_, i)| i.name.as_str())
                .unwrap_or("CABLE Input")
        );
    }
    Ok(Some(Devices {
        output_name: infos[plan.output].name.clone(),
        capture,
        capture_config,
        loopback,
        output,
        output_config,
    }))
}

/// Printed at startup and on exit: the audio is routed through the app.
pub const SILENCE_WARNING: &str =
    "  ⚠  SYNC-OUT: all your sound now goes apps → CABLE → oscililiser → speakers.
     If oscililiser stops or crashes, you will hear NOTHING until you switch back:
     click the speaker icon in the taskbar (or Settings → System → Sound → Output) and choose
     your speakers again. oscililiser never changes the Windows default device itself.";

/// Open the playback stream that drains the delay line. The `PlaybackSide` is handed to the callback
/// through a one-slot ring only after the stream was built, so a refused buffer size can be retried
/// with the same delay line.
pub fn open_playback(
    dev: &Devices,
    buffer_ms: f32,
    play: PlaybackSide,
    epoch: Instant,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    let rate = dev.output_config.sample_rate();
    let mut play = Some(play);
    let frames = (buffer_ms > 0.0).then(|| {
        let f = (f64::from(buffer_ms) / 1000.0 * f64::from(rate))
            .round()
            .max(1.0) as u32;
        match *dev.output_config.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } if min <= max && max > 0 => {
                f.clamp(min, max)
            }
            _ => f,
        }
    });
    let mut attempts: Vec<cpal::StreamConfig> = Vec::new();
    if let Some(f) = frames {
        let mut c = dev.output_config.config();
        c.buffer_size = cpal::BufferSize::Fixed(f);
        attempts.push(c);
    }
    attempts.push(dev.output_config.config());
    let mut last_err = None;
    for cfg in attempts {
        let (mut tx, mut rx) = rtrb::RingBuffer::<PlaybackSide>::new(1);
        let mut side: Option<PlaybackSide> = None;
        let failed = failed.clone();
        let built = dev.output.build_output_stream::<f32, _, _>(
            cfg,
            move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                // Real-time safe: no allocation, locks, logging or blocking.
                if side.is_none() {
                    side = rx.pop().ok();
                }
                match &mut side {
                    Some(s) => {
                        let ts = info.timestamp();
                        if let Some(lat) = ts.playback.checked_duration_since(ts.callback) {
                            s.set_output_latency_s(lat.as_secs_f64());
                        }
                        s.render(data, epoch.elapsed().as_secs_f64());
                    }
                    None => data.fill(0.0),
                }
            },
            move |_err| failed.store(true, Ordering::Relaxed), // audio thread: no printing
            None,
        );
        match built {
            Ok(stream) => {
                if let Some(p) = play.take() {
                    let _ = tx.push(p);
                }
                stream.play().context("starting the output stream")?;
                match cfg.buffer_size {
                    cpal::BufferSize::Fixed(f) => println!(
                        "sync-out: playing to \"{}\": {rate} Hz, {} ch, buffer {f} frames ({:.1} ms)",
                        dev.output_name,
                        cfg.channels,
                        1000.0 * f64::from(f) / f64::from(rate)
                    ),
                    cpal::BufferSize::Default => println!(
                        "sync-out: playing to \"{}\": {rate} Hz, {} ch, default buffer",
                        dev.output_name, cfg.channels
                    ),
                }
                return Ok(stream);
            }
            Err(e) => {
                if matches!(cfg.buffer_size, cpal::BufferSize::Fixed(_)) {
                    println!("sync-out: output buffer request refused ({e}); using the default");
                }
                last_err = Some(e);
            }
        }
    }
    Err(anyhow::anyhow!(
        "opening \"{}\" for playback: {}",
        dev.output_name,
        last_err.map(|e| e.to_string()).unwrap_or_default()
    ))
}

/// Live control of `D`, shared by the window keys and the console.
#[derive(Clone)]
pub struct SyncCtl {
    pub handle: SyncHandle,
    /// Assumed output latency when the driver reports none. Seconds.
    pub fallback_latency_s: f64,
}

impl SyncCtl {
    /// Change `D` by `delta_ms` and print the new state.
    pub fn nudge(&self, delta_ms: f64) {
        self.handle
            .set_delay_s(self.handle.delay_s() + delta_ms / 1000.0);
        self.print();
    }

    pub fn print(&self) {
        let h = &self.handle;
        let (lat, src) = match h.output_latency_s() {
            Some(l) => (l, "reported"),
            None => (self.fallback_latency_s, "assumed"),
        };
        println!(
            "sync-out: D = {:.0} ms (+ {:.0} ms output latency, {src}) → visuals run {:.0} ms behind the analysis",
            h.delay_s() * 1000.0,
            lat * 1000.0,
            (h.delay_s() + lat) * 1000.0
        );
    }

    /// Console control (works in edge mode too, where the overlay takes no keys): a line containing
    /// `[` or `]` changes `D` by −/+10 ms per bracket.
    pub fn spawn_console_keys(&self) {
        let ctl = self.clone();
        let _ = std::thread::Builder::new()
            .name("sync-keys".into())
            .spawn(move || {
                let mut line = String::new();
                while std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0) {
                    let d: f64 = line
                        .chars()
                        .map(|c| match c {
                            '[' => -10.0,
                            ']' => 10.0,
                            _ => 0.0,
                        })
                        .sum();
                    if d != 0.0 {
                        ctl.nudge(d);
                    }
                    line.clear();
                }
            });
    }

    /// Print glitches (underruns, skips, device errors) as they happen, at most every 2 s, plus one
    /// settled reading after start-up.
    pub fn spawn_status(&self, stop: Arc<AtomicBool>, failed: Arc<AtomicBool>) {
        let ctl = self.clone();
        let _ = std::thread::Builder::new()
            .name("sync-status".into())
            .spawn(move || {
                let start = Instant::now();
                let mut last = ctl.handle.stats();
                let mut reported_settled = false;
                let mut reported_failure = false;
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(2));
                    let s = ctl.handle.stats();
                    if !reported_settled && start.elapsed() > Duration::from_secs(20) {
                        reported_settled = true;
                        println!(
                            "sync-out: settled: measured delay {:.1} ms, clock-drift correction {:+.0} ppm",
                            s.delay_s * 1000.0,
                            s.correction_ppm
                        );
                        ctl.print();
                    }
                    if s.underruns > last.underruns {
                        println!(
                            "sync-out: {} underrun(s) (the cable stopped or stuttered; if it crackles, raise D with ] \
                             or [audio.sync_out] output_buffer_ms)",
                            s.underruns - last.underruns
                        );
                    }
                    if s.skips > last.skips {
                        println!(
                            "sync-out: skipped ahead {} time(s) to hold D (the output stalled or D was lowered)",
                            s.skips - last.skips
                        );
                    }
                    if s.dropped_frames > last.dropped_frames {
                        println!("sync-out: the output isn't draining (buffer full); is the device still there?");
                    }
                    if !reported_failure && failed.load(Ordering::Relaxed) {
                        reported_failure = true;
                        println!(
                            "sync-out: an audio device reported an error (unplugged?). Restart oscililiser; \
                             meanwhile switch Windows' output back to your speakers to hear sound."
                        );
                    }
                    last = s;
                }
            });
    }
}
