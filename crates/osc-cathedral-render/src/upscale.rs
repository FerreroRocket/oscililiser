//! Drawing small and rebuilding the full size from several frames (DLSS, `cathedral.dlss`).
//!
//! While an [`Upscaler`] is set the main view has one sample per pixel, moved by a fraction of a pixel every
//! frame ([`jitter`]), and a pass that writes how far everything moved (`motion.wgsl`). The upscaler gets
//! the picture with its haze but before bloom and tone mapping, so the photosensitivity guard still measures
//! what is shown.

/// What an upscaler reads and writes. Every input is `render` pixels, the output `size` pixels.
pub struct Frame<'a> {
    /// Linear light, `Rgba16Float`.
    pub color: &'a wgpu::TextureView,
    /// Reversed: 1 near, 0 at infinity. `Depth32Float`, one sample.
    pub depth: &'a wgpu::TextureView,
    /// `Rg16Float`: from a pixel to where the same thing was in the last frame. Pixels of the input, x right,
    /// y down, without the jitter.
    pub motion: &'a wgpu::TextureView,
    /// `Rgba16Float`, with storage usage.
    pub output: &'a wgpu::TextureView,
    /// Size of the inputs.
    pub render: [u32; 2],
    /// Size of the output.
    pub size: [u32; 2],
    /// How far the picture was moved this frame: pixels of the input, x right, y down, -0.5..0.5.
    pub jitter: [f32; 2],
    /// The last frame has nothing to do with this one.
    pub reset: bool,
}

/// Something that rebuilds a full picture from small ones.
pub trait Upscaler: Send {
    /// For the log and the fps overlay.
    fn name(&self) -> &'static str;

    /// Another one with a past of its own, for the second eye of a 3D picture.
    fn another(&self) -> Box<dyn Upscaler>;

    /// Get ready for an output of `size` pixels: the smallest and largest input it takes. Cheap when nothing
    /// changed.
    fn ready(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
    ) -> Result<([u32; 2], [u32; 2]), String>;

    /// Record the work. An upscaler that needs command buffers of its own may submit what `encoder` holds and
    /// put a fresh one in its place.
    fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame<'_>,
    ) -> Result<(), String>;
}

/// The move of frame `n`, in pixels: a Halton sequence, long enough to cover every pixel of the output about
/// eight times.
pub fn jitter(n: u32, render: [u32; 2], size: [u32; 2]) -> [f32; 2] {
    let ratio = size[1] as f32 / render[1].max(1) as f32;
    let phases = (8.0 * ratio * ratio).ceil().clamp(8.0, 128.0) as u32;
    let i = n % phases + 1;
    [halton(i, 2) - 0.5, halton(i, 3) - 0.5]
}

fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_stays_inside_the_pixel_and_averages_out() {
        for render in [[1000, 500], [667, 334], [500, 250]] {
            let mut sum = [0.0f32; 2];
            for n in 0..288 {
                let j = jitter(n, render, [1000, 500]);
                assert!(j.iter().all(|v| (-0.5..=0.5).contains(v)), "{j:?}");
                sum = [sum[0] + j[0], sum[1] + j[1]];
            }
            assert!(sum.iter().all(|s| (s / 288.0).abs() < 0.07), "{sum:?}");
        }
    }
}
