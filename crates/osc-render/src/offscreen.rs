//! Headless rendering (no window): for `osc-lab render` and tests.

use crate::gpu::Renderer;
use osc_core::config::RenderConfig;
use osc_core::{SceneParams, Waveform};

/// Output format: 8-bit sRGB, so the read-back bytes are ready for a PNG / video encoder.
const OUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// A device, a renderer and an offscreen target with CPU read-back.
pub struct Offscreen {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// The renderer (public so callers can e.g. clear the phosphor).
    pub renderer: Renderer,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_row: u32,
    adapter_info: String,
    info: wgpu::AdapterInfo,
}

impl Offscreen {
    /// Create a headless GPU context and a `width` × `height` target. `Err` if there is no
    /// usable adapter (e.g. CI without a GPU) or the shaders don't compile.
    pub fn new(width: u32, height: u32, config: &RenderConfig) -> Result<Offscreen, String> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let info = adapter.get_info();
        let adapter_info = format!("{} ({:?})", info.name, info.backend);
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| format!("request_device: {e}"))?;
        let mut renderer = Renderer::new(&device, OUT_FORMAT, config)?;
        renderer.set_stage_quality(osc_core::config::ShowQuality::Auto, &info);
        renderer.resize(&device, width, height);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OUT_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let padded_row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Ok(Offscreen {
            device,
            queue,
            renderer,
            target,
            view,
            readback,
            width,
            height,
            padded_row,
            adapter_info,
            info,
        })
    }

    /// Edge-overlay mode (see [`Renderer::set_edge_overlay`]).
    pub fn set_edge_overlay(&mut self, on: bool) {
        self.renderer.set_edge_overlay(on);
    }

    /// Phase 14 stage-light quality (`Auto` picks from this adapter).
    pub fn set_stage_quality(&mut self, quality: osc_core::config::ShowQuality) {
        self.renderer.set_stage_quality(quality, &self.info);
    }

    /// The latest stage-light luminance report. Waits for the GPU first, so after a few frames it is
    /// at most a frame or two old.
    pub fn stage_luminance(&mut self) -> crate::stage::StageLuminance {
        // Map whatever was copied, wait, read.
        self.renderer.collect_stage_luminance();
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.renderer.collect_stage_luminance();
        self.renderer.stage_luminance()
    }

    /// Adapter name and backend.
    pub fn adapter(&self) -> &str {
        &self.adapter_info
    }

    /// Render a frame without reading it back (to build up phosphor history quickly).
    pub fn step(&mut self, scene: &SceneParams, wave: &Waveform) {
        if let Some(Err(e)) = self.renderer.reload_shaders_if_changed(&self.device) {
            eprintln!("shader reload failed, keeping the old shaders:\n{e}");
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.renderer
            .render(&self.device, &self.queue, &mut enc, &self.view, scene, wave);
        self.queue.submit([enc.finish()]);
    }

    /// Render a frame and return it as tightly packed RGBA8 (sRGB), top row first.
    pub fn frame(&mut self, scene: &SceneParams, wave: &Waveform) -> Vec<u8> {
        self.step(scene, wave);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map readback"));
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("device poll");
        let mut out = Vec::with_capacity((self.width * self.height * 4) as usize);
        {
            let data = slice.get_mapped_range().expect("mapped readback");
            for row in data.chunks(self.padded_row as usize) {
                out.extend_from_slice(&row[..(self.width * 4) as usize]);
            }
        }
        self.readback.unmap();
        out
    }

    /// Wait for all submitted work (for timing).
    pub fn wait(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }
}
