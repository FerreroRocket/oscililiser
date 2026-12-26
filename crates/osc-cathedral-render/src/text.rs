//! A few lines of small text on top of the finished picture (the frame-rate display). Steady and small, so it
//! needs no flash guard.

use crate::stereo::Place;
use bytemuck::{Pod, Zeroable};

const SOURCE: &str = include_str!("../shaders/text.wgsl");
const MAX_RECTS: usize = 2048;
/// Glyph cell in font pixels.
const CELL: [f32; 2] = [6.0, 10.0];

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct Rect {
    /// Corners in clip space.
    rect: [f32; 4],
    color: [f32; 4],
}

/// Rows of a 5 × 7 letter, top first, the leftmost pixel in bit 4. Unknown characters are blank.
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [31, 2, 4, 2, 1, 17, 14],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [28, 18, 17, 17, 17, 18, 28],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 17, 25, 21, 19, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 17, 10, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '%' => [24, 25, 2, 4, 8, 19, 3],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        '/' => [0, 1, 2, 4, 8, 16, 0],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        _ => [0; 7],
    }
}

/// The backing and one rectangle per run of lit pixels.
fn rects(text: &str, size: [u32; 2]) -> Vec<Rect> {
    let [w, h] = size.map(|v| v.max(1) as f32);
    // Whole pixels, about 1/50 of the height for a letter.
    let k = (h / 480.0).round().max(1.0);
    let wide = text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
    let tall = text.lines().count() as f32;
    if wide == 0.0 {
        return Vec::new();
    }
    let at = |x0: f32, y0: f32, x1: f32, y1: f32, color| Rect {
        rect: [
            x0 / w * 2.0 - 1.0,
            1.0 - y0 / h * 2.0,
            x1 / w * 2.0 - 1.0,
            1.0 - y1 / h * 2.0,
        ],
        color,
    };
    let edge = 8.0 * k;
    let pad = 4.0 * k;
    let mut out = vec![at(
        edge,
        edge,
        edge + 2.0 * pad + (wide * CELL[0] - 1.0) * k,
        edge + 2.0 * pad + (tall * CELL[1] - 3.0) * k,
        [0.0, 0.0, 0.0, 0.55],
    )];
    for (row, line) in text.lines().enumerate() {
        for (col, c) in line.chars().enumerate() {
            let x = edge + pad + col as f32 * CELL[0] * k;
            let y = edge + pad + row as f32 * CELL[1] * k;
            for (j, bits) in glyph(c).into_iter().enumerate() {
                let mut i = 0;
                while i < 5 {
                    let start = i;
                    while i < 5 && bits & (16 >> i) != 0 {
                        i += 1;
                    }
                    if i > start {
                        let y = y + j as f32 * k;
                        let (a, b) = (x + start as f32 * k, x + i as f32 * k);
                        out.push(at(a, y, b, y + k, [0.75, 1.0, 0.85, 0.95]));
                    }
                    i += 1;
                }
            }
        }
    }
    out.truncate(MAX_RECTS);
    out
}

/// Draws text in the top left corner.
pub struct Text {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
}

impl Text {
    /// `format` is that of the views it draws to.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Text {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("text"),
            source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("text"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_text"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Rect>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_text"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("text"),
            size: (MAX_RECTS * size_of::<Rect>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Text { pipeline, buffer }
    }

    /// Over what `view` (of `size` pixels) already shows. Once per submission.
    pub fn draw(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        places: &[Place],
        text: &str,
    ) {
        let Some(&[_, _, w, h]) = places.first() else {
            return;
        };
        let rects = rects(text, [w, h]);
        if rects.is_empty() {
            return;
        }
        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&rects));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("text"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        // The same in every picture: at the depth of the screen.
        for p in places {
            let [x, y, w, h] = p.map(|v| v as f32);
            pass.set_viewport(x, y, w, h, 0.0, 1.0);
            pass.draw(0..4, 0..rects.len() as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_fits_the_corner() {
        assert!(rects("", [1920, 1080]).is_empty());
        for size in [[640, 360], [1920, 1080], [3840, 2160]] {
            let r = rects("144 FPS\n6.9 MS / WORST 12.4\n100% 3840X2160 HIGH", size);
            assert!(r.len() > 100 && r.len() < MAX_RECTS);
            let back = r[0].rect;
            assert!(back[0] > -1.0 && back[2] < 0.0 && back[1] < 1.0 && back[3] > 0.5);
            for x in &r[1..] {
                assert!(x.rect[0] >= back[0] && x.rect[2] <= back[2]);
                assert!(x.rect[1] <= back[1] && x.rect[3] >= back[3]);
            }
        }
    }

    #[test]
    fn every_letter_shown_has_a_shape() {
        for c in "0123456789FPSMWORTLOWMEDIUMHIGHX%./".chars() {
            assert_ne!(glyph(c), [0; 7], "{c}");
        }
    }
}
