//! Shared egui → wgpu painting for the window and the offscreen screenshot renderer.

use egui_wgpu::{Renderer, ScreenDescriptor};

/// Upload texture deltas, paint the primitives into `view` (cleared to the Win98 face colour), free textures.
pub fn paint(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
    view: &wgpu::TextureView,
    size: [u32; 2],
    out: egui::FullOutput,
    ctx: &egui::Context,
) {
    let ppp = out.pixels_per_point;
    let prims = ctx.tessellate(out.shapes, ppp);
    for (id, delta) in &out.textures_delta.set {
        for d in delta {
            renderer.update_texture(device, queue, *id, d);
        }
    }
    let screen = ScreenDescriptor {
        size_in_pixels: size,
        pixels_per_point: ppp,
    };
    let mut enc = device.create_command_encoder(&Default::default());
    let mut cmds = renderer.update_buffers(device, queue, &mut enc, &prims, &screen);
    {
        let mut pass = enc
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("panel"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.75,
                            g: 0.75,
                            b: 0.75,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime();
        renderer.render(&mut pass, &prims, &screen);
    }
    cmds.push(enc.finish());
    queue.submit(cmds);
    for id in &out.textures_delta.free {
        renderer.free_texture(id);
    }
}
