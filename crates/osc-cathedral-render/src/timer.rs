//! GPU time per pass, where the device has timestamp queries. For the lab.

const MAX: u32 = 64;

/// Timestamps around each pass.
pub struct Timer {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    names: Vec<&'static str>,
}

impl Timer {
    /// `None` without `TIMESTAMP_QUERY`.
    pub fn new(device: &wgpu::Device) -> Option<Timer> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("pass times"),
                size: u64::from(MAX) * 8,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Timer {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("pass times"),
                ty: wgpu::QueryType::Timestamp,
                count: MAX,
            }),
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            read: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
            names: Vec::new(),
        })
    }

    /// Start a frame.
    pub fn begin(&mut self) {
        self.names.clear();
    }

    fn slot(&mut self, name: &'static str) -> Option<u32> {
        let i = self.names.len() as u32 * 2;
        (i + 1 < MAX).then(|| {
            self.names.push(name);
            i
        })
    }

    /// For a render pass.
    pub fn render(&mut self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let i = self.slot(name)?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(i),
            end_of_pass_write_index: Some(i + 1),
        })
    }

    /// For a compute pass.
    pub fn compute(&mut self, name: &'static str) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let i = self.slot(name)?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(i),
            end_of_pass_write_index: Some(i + 1),
        })
    }

    /// Copy the times out.
    pub fn end(&self, encoder: &mut wgpu::CommandEncoder) {
        let n = self.names.len() as u32 * 2;
        if n > 0 {
            encoder.resolve_query_set(&self.set, 0..n, &self.resolve, 0);
            encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, u64::from(MAX) * 8);
        }
    }

    /// Wait for the last submitted frame and return (pass, ms).
    pub fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<(&'static str, f32)> {
        let slice = self.read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let period = queue.get_timestamp_period();
        let mut out = Vec::new();
        if let Ok(data) = slice.get_mapped_range() {
            let t: &[u64] = bytemuck::cast_slice(&data);
            for (i, name) in self.names.iter().enumerate() {
                let ns = t[i * 2 + 1].saturating_sub(t[i * 2]) as f32 * period;
                out.push((*name, ns / 1e6));
            }
        }
        self.read.unmap();
        out
    }
}
