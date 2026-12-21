//! Phase 0 spike (a): WASAPI loopback capture via cpal, printed as a live 7-band text meter.
//!
//! Opens the default *output* device as an *input* stream, which cpal's WASAPI host turns into
//! loopback capture (AUDCLNT_STREAMFLAGS_LOOPBACK). The audio callback only copies samples into an
//! `rtrb` ring buffer (no allocation, locks, logging or blocking); a normal thread drains it,
//! runs a 2048-point Hann FFT and prints the PLAN §2.2 bands.
//!
//! Run:   cargo run -p osc-app --example loopback --release
//! Flags: --seconds N   stop after N seconds (default: run until Ctrl+C)
//!        --plain       one log line per 0.5 s instead of the redrawn meter
//!
//! Throwaway spike: see docs/history/SPIKES.md.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use realfft::RealFftPlanner;

const FFT_LEN: usize = 2048;
/// PLAN §2.2 log-frequency bands, edges in Hz (never bins).
const BANDS: [(&str, f32, f32); 7] = [
    ("sub", 20.0, 60.0),
    ("bass", 60.0, 150.0),
    ("lowmid", 150.0, 400.0),
    ("mid", 400.0, 2_000.0),
    ("highmid", 2_000.0, 6_000.0),
    ("presence", 6_000.0, 12_000.0),
    ("air", 12_000.0, 20_000.0),
];
const FLOOR_DB: f32 = -72.0;
const BAR_WIDTH: usize = 40;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let plain = args.iter().any(|a| a == "--plain");
    let run_for = args
        .iter()
        .position(|a| a == "--seconds")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.parse::<f64>().map(Duration::from_secs_f64))
        .transpose()
        .context("--seconds expects a number")?;
    #[cfg(windows)]
    if !plain {
        enable_ansi();
    }

    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .context("no default output device")?;
    let name = device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| "<unknown>".into());
    let supported = device
        .default_output_config()
        .context("default_output_config")?;
    let sample_rate = supported.sample_rate();
    let channels = supported.channels() as usize;
    if supported.sample_format() != cpal::SampleFormat::F32 {
        bail!(
            "spike only handles f32 mix formats, device reports {:?}",
            supported.sample_format()
        );
    }
    println!(
        "host: {:?}  device: \"{name}\"  {sample_rate} Hz  {channels} ch  {:?}",
        host.id(),
        supported.sample_format()
    );

    // ~1 s of interleaved samples: plenty of slack for a 30 Hz reader.
    let (mut producer, mut consumer) =
        rtrb::RingBuffer::<f32>::new(sample_rate as usize * channels);
    let callbacks = Arc::new(AtomicU64::new(0));
    let dropped = Arc::new(AtomicU64::new(0));
    let xruns = Arc::new(AtomicU64::new(0));
    let other_errors = Arc::new(AtomicU64::new(0));
    let (cb_count, cb_dropped) = (callbacks.clone(), dropped.clone());
    let (cb_xruns, cb_errors) = (xruns.clone(), other_errors.clone());

    let stream = device
        .build_input_stream::<f32, _, _>(
            supported.config(),
            move |data: &[f32], _info| {
                // Real-time safe: copy into the ring buffer and return.
                match producer.write_chunk_uninit(data.len()) {
                    Ok(chunk) => {
                        chunk.fill_from_iter(data.iter().copied());
                    }
                    Err(_) => {
                        cb_dropped.fetch_add(data.len() as u64, Ordering::Relaxed);
                    }
                }
                cb_count.fetch_add(1, Ordering::Relaxed);
            },
            // Also runs on the audio thread: count, don't print.
            move |err| {
                if err.kind() == cpal::ErrorKind::Xrun {
                    cb_xruns.fetch_add(1, Ordering::Relaxed);
                } else {
                    cb_errors.fetch_add(1, Ordering::Relaxed);
                }
            },
            None,
        )
        .context("build_input_stream on the output device (loopback)")?;
    stream.play().context("stream.play")?;

    // Analysis side (not real-time): mono history, FFT, band powers.
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT_LEN);
    let mut fft_in = fft.make_input_vec();
    let mut fft_out = fft.make_output_vec();
    let window: Vec<f32> = (0..FFT_LEN)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT_LEN as f32).cos())
        .collect();
    let bin_hz = sample_rate as f32 / FFT_LEN as f32;
    // Full-scale sine through a Hann window peaks at N/4 in magnitude: call that 0 dB.
    let ref_power = (FFT_LEN as f32 / 4.0).powi(2);

    let mut history = vec![0.0f32; FFT_LEN]; // circular; `head` is the oldest sample
    let mut head = 0usize;
    let mut frame = vec![0.0f32; channels];
    let mut frame_fill = 0usize;
    let mut display = [FLOOR_DB; 7];
    let mut peak_db = [FLOOR_DB; 7];
    let mut last_packet = Instant::now();
    let mut last_callbacks = 0u64;
    let started = Instant::now();
    let mut last_plain = Instant::now();
    let mut first_draw = true;
    let mut total_frames = 0u64;

    loop {
        std::thread::sleep(Duration::from_millis(33));

        // Drain the ring buffer into mono history.
        let available = consumer.slots();
        if let Ok(chunk) = consumer.read_chunk(available) {
            let (a, b) = chunk.as_slices();
            for &s in a.iter().chain(b) {
                frame[frame_fill] = s;
                frame_fill += 1;
                if frame_fill == channels {
                    frame_fill = 0;
                    total_frames += 1;
                    let mono = frame.iter().sum::<f32>() / channels as f32;
                    history[head] = mono;
                    head = (head + 1) % FFT_LEN;
                }
            }
            chunk.commit_all();
        }

        let cbs = callbacks.load(Ordering::Relaxed);
        if cbs != last_callbacks {
            last_callbacks = cbs;
            last_packet = Instant::now();
        }
        let silent_for = last_packet.elapsed();

        let ordered = history[head..].iter().chain(&history[..head]);
        for (dst, (src, w)) in fft_in.iter_mut().zip(ordered.zip(&window)) {
            *dst = src * w;
        }
        fft.process(&mut fft_in, &mut fft_out)
            .expect("fft sizes match");
        let rms = (history.iter().map(|s| s * s).sum::<f32>() / FFT_LEN as f32).sqrt();

        for (i, (_, lo, hi)) in BANDS.iter().enumerate() {
            let lo_bin = (lo / bin_hz).ceil() as usize;
            let hi_bin = ((hi / bin_hz).floor() as usize).min(fft_out.len() - 1);
            let power: f32 = fft_out[lo_bin.max(1)..=hi_bin]
                .iter()
                .map(|c| c.norm_sqr())
                .sum();
            let db = (10.0 * (power / ref_power + 1e-12).log10()).max(FLOOR_DB);
            // Display ballistics: instant attack, ~300 ms release; slow-falling peak marker.
            display[i] = if db > display[i] {
                db
            } else {
                display[i] - 3.0
            };
            peak_db[i] = if db > peak_db[i] {
                db
            } else {
                peak_db[i] - 0.6
            };
            display[i] = display[i].max(FLOOR_DB);
            peak_db[i] = peak_db[i].max(FLOOR_DB);
        }

        let status = if silent_for > Duration::from_millis(200) {
            format!(
                "NO PACKETS for {:.1}s (WASAPI loopback sends nothing while nothing plays)",
                silent_for.as_secs_f32()
            )
        } else {
            format!(
                "receiving: {} callbacks, {:.1}s audio, dropped {}, discontinuities {}, errors {}",
                cbs,
                total_frames as f64 / sample_rate as f64,
                dropped.load(Ordering::Relaxed),
                xruns.load(Ordering::Relaxed),
                other_errors.load(Ordering::Relaxed)
            )
        };

        if plain {
            if last_plain.elapsed() >= Duration::from_millis(500) {
                last_plain = Instant::now();
                let levels: Vec<String> = BANDS
                    .iter()
                    .zip(display)
                    .map(|((n, ..), d)| format!("{n}={d:.0}"))
                    .collect();
                println!(
                    "t={:5.1}s rms={:.3} [{}] {status}",
                    started.elapsed().as_secs_f32(),
                    rms,
                    levels.join(" ")
                );
            }
        } else {
            let mut out = String::new();
            if !first_draw {
                out.push_str("\x1b[9A");
            }
            first_draw = false;
            for (i, (name, lo, hi)) in BANDS.iter().enumerate() {
                out.push_str(&format!(
                    "\x1b[2K{name:>8} {:>5}-{:<5} {} {:6.1} dB\n",
                    fmt_hz(*lo),
                    fmt_hz(*hi),
                    bar(display[i], peak_db[i]),
                    display[i]
                ));
            }
            out.push_str(&format!("\x1b[2K     rms {rms:.4}\n"));
            out.push_str(&format!("\x1b[2K  {status}\n"));
            print!("{out}");
        }

        if run_for.is_some_and(|d| started.elapsed() >= d) {
            break;
        }
    }
    drop(stream);
    println!(
        "done: {} callbacks, {:.1}s of audio captured, {} samples dropped, \
         {} WASAPI discontinuities, {} other stream errors",
        callbacks.load(Ordering::Relaxed),
        total_frames as f64 / sample_rate as f64,
        dropped.load(Ordering::Relaxed),
        xruns.load(Ordering::Relaxed),
        other_errors.load(Ordering::Relaxed)
    );
    Ok(())
}

fn bar(db: f32, peak: f32) -> String {
    let to_cells = |v: f32| ((v - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0) * BAR_WIDTH as f32;
    let filled = to_cells(db).round() as usize;
    let peak_at = (to_cells(peak).round() as usize).min(BAR_WIDTH - 1);
    (0..BAR_WIDTH)
        .map(|i| {
            if i < filled {
                '█'
            } else if i == peak_at {
                '|'
            } else {
                '·'
            }
        })
        .collect()
}

fn fmt_hz(hz: f32) -> String {
    if hz >= 1000.0 {
        format!("{}k", hz / 1000.0)
    } else {
        format!("{hz}")
    }
}

#[cfg(windows)]
fn enable_ansi() {
    use windows::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_OUTPUT_HANDLE,
        SetConsoleMode,
    };
    // Best effort; Windows Terminal already has VT enabled.
    unsafe {
        if let Ok(h) = GetStdHandle(STD_OUTPUT_HANDLE) {
            let mut mode = Default::default();
            if GetConsoleMode(h, &mut mode).is_ok() {
                let _ = SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
        }
    }
}
