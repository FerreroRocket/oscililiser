//! The worlds outside: sky, orbs, koi, city, ships. Drawn into the scene pass behind the church.

use crate::frame::{FrameBind, FrameLayout};

/// Pipelines and buffers of every world.
pub struct World {}

impl World {
    /// Build pipelines for scene passes with each of `samples` samples per pixel (targets: `frame::HDR`
    /// colour, `frame::DEPTH` depth).
    pub fn new(
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        _frame: &FrameLayout,
        _samples: &[u32],
    ) -> World {
        World {}
    }

    /// Work before the scene passes (offscreen textures), once per frame.
    /// `size` = pixels of the main view; `detail` = 0 low, 1 medium, 2 high quality.
    pub fn prepare(
        &mut self,
        _device: &wgpu::Device,
        _encoder: &mut wgpu::CommandEncoder,
        _frame: &FrameBind,
        _size: [u32; 2],
        _detail: u32,
    ) {
    }

    /// Draw into a scene pass after the opaque stone: objects first (depth-tested), then the sky behind
    /// everything (at the far plane, depth 0, compare `GreaterEqual`), then glowing additive parts.
    pub fn draw(&self, _pass: &mut wgpu::RenderPass<'_>, _frame: &FrameBind, _samples: u32) {}
}
