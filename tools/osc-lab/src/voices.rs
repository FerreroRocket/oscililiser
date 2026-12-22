//! `osc-lab voices`: Phase 15's voice split over a track. voices.csv (~50 Hz), one WAV per voice of
//! the chosen range (what its orb traces, at the voice's own rate), energy shares, presence and cost.

use crate::wav;
use anyhow::{Context, Result};
use osc_analysis::Analyzer;
use osc_core::{Config, NUM_VOICES, VOICE_WAVE_LEN, VoiceKind};
use std::io::{BufWriter, Write};
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

pub fn run(path: &Path, config: &Config, range: Option<Range<f64>>, out: &Path) -> Result<()> {
    let audio = wav::read(path)?;
    let range = range.unwrap_or(0.0..audio.duration());
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let sr = f64::from(audio.sample_rate);
    let end = ((range.end * sr) as usize * 2).min(audio.samples.len());
    let samples = &audio.samples[..end];

    let timed = |on: bool| {
        let mut a = Analyzer::new(audio.sample_rate, config);
        a.set_voices_enabled(on);
        let t = Instant::now();
        for chunk in samples.chunks(2 * a.hop_size()) {
            std::hint::black_box(a.process(chunk));
        }
        t.elapsed().as_secs_f64()
    };
    let (off, on) = (timed(false), timed(true));

    let mut a = Analyzer::new(audio.sample_rate, config);
    a.set_voices_enabled(true);
    let csv_path = out.join("voices.csv");
    let mut csv = BufWriter::new(std::fs::File::create(&csv_path)?);
    write!(csv, "time,harmony,kick_onset,snare_onset,hat_onset,silent")?;
    for k in VoiceKind::ALL {
        let n = k.name();
        for f in [
            "level",
            "presence",
            "onset",
            "pitch_hz",
            "pitch_conf",
            "brightness",
            "pan",
            "width",
            "share",
        ] {
            write!(csv, ",{n}.{f}")?;
        }
    }
    writeln!(csv)?;

    let mut waves: [Vec<f32>; NUM_VOICES] = Default::default();
    let mut rates = [0.0f32; NUM_VOICES];
    let (mut share, mut presence, mut on_frames) = ([0.0f64; 7], [0.0f64; 7], [0usize; NUM_VOICES]);
    let (mut lo, mut hi) = ([1.0f32; NUM_VOICES], [0.0f32; NUM_VOICES]);
    let (mut weight, mut frames, mut harmony) = (0.0f64, 0usize, 0.0f64);
    let (mut time, mut next_row) = (0.0f64, range.start);
    let mut onsets = [0.0f32; 3];
    for chunk in samples.chunks(2 * a.hop_size()) {
        let (state, _) = a.process(chunk);
        onsets = [
            onsets[0].max(state.onsets.kick),
            onsets[1].max(state.onsets.snare),
            onsets[2].max(state.onsets.hat),
        ];
        let f = a.voices();
        if f.time <= time {
            continue;
        }
        let fresh = f.time - time;
        time = f.time;
        if time < range.start {
            onsets = [0.0; 3];
            continue;
        }
        let energy = a.voice_energy();
        let w: f64 = chunk.iter().map(|&x| f64::from(x * x)).sum();
        for v in 0..NUM_VOICES {
            let n = ((fresh * f64::from(f.rate[v])).round() as usize).min(VOICE_WAVE_LEN);
            for i in VOICE_WAVE_LEN - n..VOICE_WAVE_LEN {
                waves[v].extend([f.left[v][i], f.right[v][i]]);
            }
            rates[v] = f.rate[v];
            share[v] += w * f64::from(energy[v]);
            let p = f.voices[v].presence;
            presence[v] += f64::from(p);
            on_frames[v] += usize::from(p > 0.5);
            lo[v] = lo[v].min(p);
            hi[v] = hi[v].max(p);
        }
        weight += w;
        frames += 1;
        harmony += f64::from(f.harmony);
        if time >= next_row {
            next_row += 0.02;
            write!(
                csv,
                "{time:.3},{:.3},{:.2},{:.2},{:.2},{}",
                f.harmony,
                onsets[0],
                onsets[1],
                onsets[2],
                u8::from(state.silent)
            )?;
            for (v, e) in f.voices.iter().zip(energy) {
                write!(
                    csv,
                    ",{:.3},{:.3},{:.3},{:.1},{:.2},{:.3},{:.3},{:.3},{e:.4}",
                    v.level,
                    v.presence,
                    v.onset,
                    v.pitch_hz,
                    v.pitch_conf,
                    v.brightness,
                    v.pan,
                    v.width
                )?;
            }
            writeln!(csv)?;
            onsets = [0.0; 3];
        }
    }
    csv.flush()?;
    for (v, k) in VoiceKind::ALL.into_iter().enumerate() {
        let p = out.join(format!("{}.wav", k.name()));
        wav::write(&p, rates[v].round() as u32, &waves[v])?;
    }

    let n = frames.max(1) as f64;
    println!(
        "{} {:.0}..{:.0} s",
        path.display(),
        range.start,
        range.end.min(audio.duration())
    );
    println!("voice   energy%  presence% (on >0.5)  presence min..max");
    for (v, k) in VoiceKind::ALL.into_iter().enumerate() {
        println!(
            "{:6}  {:6.1}  {:6.0} ({:3.0})          {:.2}..{:.2}",
            k.name(),
            100.0 * share[v] / weight.max(1e-9),
            100.0 * presence[v] / n,
            100.0 * on_frames[v] as f64 / n,
            lo[v],
            hi[v]
        );
    }
    let secs = samples.len() as f64 / 2.0 / sr;
    println!("harmony mean {:.2}", harmony / n);
    println!(
        "CPU: voices {:.2} % of one core (analyser {:.2} % without, {:.2} % with)",
        100.0 * (on - off) / secs,
        100.0 * off / secs,
        100.0 * on / secs
    );
    println!("wrote {}", out.display());
    Ok(())
}
