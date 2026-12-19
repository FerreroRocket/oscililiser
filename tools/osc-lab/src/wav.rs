//! Audio reading (WAV via hound, FLAC via claxon) and WAV writing. Everything becomes
//! stereo-interleaved f32.

use anyhow::{Context, Result, bail};
use std::path::Path;

/// Decoded audio.
pub struct Audio {
    /// Hz.
    pub sample_rate: u32,
    /// Stereo-interleaved samples, nominally −1..1.
    pub samples: Vec<f32>,
}

impl Audio {
    /// Length. Seconds.
    pub fn duration(&self) -> f64 {
        self.samples.len() as f64 / 2.0 / f64::from(self.sample_rate)
    }
}

/// Read a WAV or FLAC file (chosen by extension). Mono is duplicated to both channels; with more
/// than two channels the first two are used.
pub fn read(path: &Path) -> Result<Audio> {
    let is_flac = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("flac"));
    if is_flac {
        read_flac(path)
    } else {
        read_wav(path)
    }
}

/// Length of a WAV or FLAC file from its header, without decoding. Seconds.
pub fn duration(path: &Path) -> Result<f64> {
    let is_flac = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("flac"));
    if is_flac {
        let r = claxon::FlacReader::open(path)
            .with_context(|| format!("opening {}", path.display()))?;
        let info = r.streaminfo();
        let frames = info
            .samples
            .with_context(|| format!("{}: FLAC header has no length", path.display()))?;
        Ok(frames as f64 / f64::from(info.sample_rate))
    } else {
        let r =
            hound::WavReader::open(path).with_context(|| format!("opening {}", path.display()))?;
        Ok(f64::from(r.duration()) / f64::from(r.spec().sample_rate))
    }
}

/// Keep the first two channels of interleaved frames (mono is duplicated).
fn to_stereo(raw: &[f32], ch: usize) -> Vec<f32> {
    raw.chunks_exact(ch)
        .flat_map(|f| [f[0], f[if ch > 1 { 1 } else { 0 }]])
        .collect()
}

/// FLAC of any bit depth.
fn read_flac(path: &Path) -> Result<Audio> {
    let mut r =
        claxon::FlacReader::open(path).with_context(|| format!("opening {}", path.display()))?;
    let info = r.streaminfo();
    let ch = info.channels as usize;
    if ch == 0 {
        bail!("{}: zero channels", path.display());
    }
    let scale = 1.0 / (1u64 << (info.bits_per_sample - 1)) as f32;
    let raw: Vec<f32> = r
        .samples()
        .map(|s| s.map(|x| x as f32 * scale))
        .collect::<Result<_, _>>()
        .with_context(|| format!("decoding {}", path.display()))?;
    Ok(Audio {
        sample_rate: info.sample_rate,
        samples: to_stereo(&raw, ch),
    })
}

/// PCM (8/16/24/32-bit int) or 32-bit float WAV.
fn read_wav(path: &Path) -> Result<Audio> {
    let mut r =
        hound::WavReader::open(path).with_context(|| format!("opening {}", path.display()))?;
    let spec = r.spec();
    let ch = usize::from(spec.channels);
    if ch == 0 {
        bail!("{}: zero channels", path.display());
    }
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|x| x as f32 * scale))
                .collect::<Result<_, _>>()?
        }
    };
    Ok(Audio {
        sample_rate: spec.sample_rate,
        samples: to_stereo(&raw, ch),
    })
}

/// Write stereo-interleaved f32 as a 32-bit float WAV.
pub fn write(path: &Path, sample_rate: u32, samples: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec)
        .with_context(|| format!("creating {}", path.display()))?;
    for &s in samples {
        w.write_sample(s)?;
    }
    w.finalize()?;
    Ok(())
}
