//! Phase 16: draws a [`CathedralState`] with wgpu.
//!
//! - [`frame`]: the uniform every shader shares.
//! - [`world`]: what lies outside the church.
//! - [`offscreen`]: headless frames for the lab and tests.

pub mod frame;
pub mod offscreen;
pub mod world;

use osc_cathedral::Model;
use osc_core::VoiceFrame;
use osc_core::cathedral::CathedralState;
use osc_core::config::ShowQuality;

/// The renderer: owns the church's GPU buffers and every pass.
pub struct CathedralRenderer {}

impl CathedralRenderer {
    /// Upload the church and build the pipelines. `format` is the output's (sRGB formats get linear
    /// values, others get encoded ones). `ShowQuality::Auto` picks a tier from the adapter.
    pub fn new(
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        _format: wgpu::TextureFormat,
        _model: &Model,
        _quality: ShowQuality,
        _adapter: &wgpu::AdapterInfo,
    ) -> Result<CathedralRenderer, String> {
        Ok(CathedralRenderer {})
    }

    /// Change the tier (rebuilds targets on the next frame).
    pub fn set_quality(&mut self, _quality: ShowQuality) {}

    /// Output size in pixels.
    pub fn resize(&mut self, _device: &wgpu::Device, _width: u32, _height: u32) {}

    /// Tell the renderer how long the last frame took, so it can change its internal resolution to hold
    /// `target_fps` (0 = never). Returns a line for the log when it changes.
    pub fn report_frame_time(&mut self, _seconds: f32, _target_fps: f32) -> Option<String> {
        None
    }

    /// Draw one frame into `view`.
    pub fn render(
        &mut self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        _encoder: &mut wgpu::CommandEncoder,
        _view: &wgpu::TextureView,
        _state: &CathedralState,
        _voices: &VoiceFrame,
    ) {
    }
}
