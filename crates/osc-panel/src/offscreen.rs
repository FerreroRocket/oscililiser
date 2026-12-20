//! Headless rendering of the panel to RGBA, for screenshots and visual checks.
//! Without a GPU: `WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless`.

use crate::app::Panel;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Offscreen {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
    pub ctx: egui::Context,
    start: std::time::Instant,
}

impl Offscreen {
    pub fn new() -> Result<Offscreen, String> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| format!("request_device: {e}"))?;
        let renderer = egui_wgpu::Renderer::new(&device, FORMAT, Default::default());
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        // Stills: no fade-ins.
        ctx.global_style_mut(|s| s.animation_time = 0.0);
        Ok(Offscreen {
            device,
            queue,
            renderer,
            ctx,
            start: std::time::Instant::now(),
        })
    }

    /// Run the panel for `frames` frames (layout settles after a couple) with the given extra events on
    /// the first frame, and return the last one as tightly packed RGBA8, top row first.
    pub fn render(
        &mut self,
        panel: &mut Panel,
        size: [u32; 2],
        frames: usize,
        events: Vec<egui::Event>,
        time: Option<f64>,
    ) -> Vec<u8> {
        let [w, h] = size;
        let mut last = None;
        let mut events = Some(events);
        let frames = frames.max(1);
        let end = time.unwrap_or_else(|| self.start.elapsed().as_secs_f64());
        for f in 0..frames {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w as f32, h as f32),
                )),
                time: Some(end - (frames - 1 - f) as f64 / 60.0),
                events: events.take().unwrap_or_default(),
                ..Default::default()
            };
            let out = self.ctx.run_ui(raw, |ui| panel.ui(ui));
            if let Some(prev) = last.replace(out) {
                // Upload textures from frames we don't draw.
                let prev: egui::FullOutput = prev;
                for (id, delta) in &prev.textures_delta.set {
                    for d in delta {
                        self.renderer
                            .update_texture(&self.device, &self.queue, *id, d);
                    }
                }
            }
        }
        let out = last.expect("at least one frame");
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("panel offscreen"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        crate::gpu::paint(
            &self.device,
            &self.queue,
            &mut self.renderer,
            &view,
            size,
            out,
            &self.ctx,
        );
        let padded = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(padded) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map readback"));
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("device poll");
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = slice.get_mapped_range().expect("mapped readback");
            for row in data.chunks(padded as usize) {
                px.extend_from_slice(&row[..(w * 4) as usize]);
            }
        }
        px
    }
}
