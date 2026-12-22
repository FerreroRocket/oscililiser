//! Headless rendering.

use crate::CathedralRenderer;
use osc_cathedral::Model;
use osc_core::VoiceFrame;
use osc_core::cathedral::CathedralState;
use osc_core::config::ShowQuality;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// A headless GPU context with a render target.
pub struct Offscreen {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: CathedralRenderer,
    target: Target,
    adapter: String,
}

/// A texture that can be read back.
pub struct Target {
    /// Draw into this (`Rgba8UnormSrgb`).
    pub view: wgpu::TextureView,
    texture: wgpu::Texture,
    readback: wgpu::Buffer,
    size: [u32; 2],
    row: u32,
}

/// Open a headless device: (device, queue, adapter).
pub fn open() -> Result<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo), String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .map_err(|e| format!("no GPU adapter: {e}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("offscreen"),
        // For pass times, where there are any.
        required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
        ..Default::default()
    }))
        .map_err(|e| format!("request_device: {e}"))?;
    Ok((device, queue, adapter.get_info()))
}

impl Target {
    /// Create a `width` × `height` target.
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Target {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let row = (width * 4).div_ceil(align) * align;
        Target {
            view: texture.create_view(&Default::default()),
            readback: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: u64::from(row) * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            texture,
            size: [width, height],
            row,
        }
    }

    /// Submit `encoder` and read the target: tightly packed sRGB RGBA8, top row first.
    pub fn read(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut encoder: wgpu::CommandEncoder,
    ) -> Vec<u8> {
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: self.size[0],
                height: self.size[1],
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let mut out = Vec::with_capacity((self.size[0] * self.size[1] * 4) as usize);
        if let Ok(data) = slice.get_mapped_range() {
            for r in data.chunks(self.row as usize) {
                out.extend_from_slice(&r[..self.size[0] as usize * 4]);
            }
        }
        self.readback.unmap();
        out
    }
}

impl Offscreen {
    /// `Err` without a usable adapter.
    pub fn new(
        width: u32,
        height: u32,
        model: &Model,
        quality: ShowQuality,
    ) -> Result<Offscreen, String> {
        let (device, queue, info) = open()?;
        let mut renderer = CathedralRenderer::new(&device, &queue, FORMAT, model, quality, &info)?;
        renderer.resize(&device, width, height);
        Ok(Offscreen {
            target: Target::new(&device, width, height),
            adapter: format!("{} ({:?})", info.name, info.backend),
            device,
            queue,
            renderer,
        })
    }

    /// Adapter name and backend.
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    /// The renderer, for its settings and statistics.
    pub fn renderer(&mut self) -> &mut CathedralRenderer {
        &mut self.renderer
    }

    /// GPU time of each pass of the last frame (ms).
    pub fn timings(&self) -> Vec<(&'static str, f32)> {
        self.renderer.timings(&self.device, &self.queue)
    }

    /// Render one frame: tightly packed sRGB RGBA8.
    pub fn frame(&mut self, state: &CathedralState, voices: &VoiceFrame) -> Vec<u8> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.renderer.render(
            &self.device,
            &self.queue,
            &mut encoder,
            &self.target.view,
            state,
            voices,
        );
        self.target.read(&self.device, &self.queue, encoder)
    }
}
