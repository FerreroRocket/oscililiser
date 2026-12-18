//! WAV reading/writing (hound). Everything becomes stereo-interleaved f32.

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

/// Read a PCM (8/16/24/32-bit int) or 32-bit float WAV. Mono is duplicated to both channels;
/// with more than two channels the first two are used.
pub fn read(path: &Path) -> Result<Audio> {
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
    let samples = raw
        .chunks_exact(ch)
        .flat_map(|f| [f[0], f[if ch > 1 { 1 } else { 0 }]])
        .collect();
    Ok(Audio {
        sample_rate: spec.sample_rate,
        samples,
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
