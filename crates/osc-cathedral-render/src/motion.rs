//! Motion vectors for an [`crate::upscale::Upscaler`]: the camera's part for every pixel, then everything that
//! moves by itself, drawn once more with this frame's and the last one's positions.
//!
//! The shapes come from the same shaders as the picture: [`twice`] writes a vertex shader out a second time with
//! its globals swapped for the last frame's, so the two can't drift apart.

use crate::frame::{DEPTH, FRAME_WGSL, FrameBind, FrameUniform, View};
use crate::post::{attach, fullscreen_pipeline};
use bytemuck::{Pod, Zeroable};
use std::collections::HashSet;

/// Format of the motion image.
pub const MOTION: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const MOTION_WGSL: &str = include_str!("../shaders/motion.wgsl");
const CAMERA_WGSL: &str = include_str!("../shaders/motion_camera.wgsl");

/// Mirrors `struct Moved`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    jitter: [f32; 4],
    size: [f32; 4],
}

/// Layout of a texture for fragment shaders.
pub fn texture_entry(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Group 3 of the motion pass, and the camera's pipeline.
pub struct Motion {
    /// Layout of group 3.
    pub layout: wgpu::BindGroupLayout,
    group: wgpu::BindGroup,
    was: wgpu::Buffer,
    /// `struct Moved`.
    pub uniform: wgpu::Buffer,
    camera: wgpu::RenderPipeline,
    depth_layout: wgpu::BindGroupLayout,
    /// The last frame, its jitter and time.
    last: Option<(FrameUniform, [f32; 2], f32)>,
}

impl Motion {
    /// `poses` = the last frame's poses of the stones.
    pub fn new(
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        poses: &wgpu::Buffer,
    ) -> Motion {
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: both,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let uniform = wgpu::BufferBindingType::Uniform;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("last frame"),
            entries: &[
                entry(0, uniform),
                entry(1, uniform),
                entry(2, wgpu::BufferBindingType::Storage { read_only: true }),
            ],
        });
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("motion depth"),
            entries: &[texture_entry(0, wgpu::TextureSampleType::Depth)],
        });
        let buffer = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let was = buffer("last frame", size_of::<FrameUniform>());
        let uniform = buffer("motion", size_of::<Uniform>());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("last frame"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: was.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: poses.as_entire_binding(),
                },
            ],
        });
        let module = crate::frame::shader(device, "motion", &[MOTION_WGSL, CAMERA_WGSL]);
        let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("motion"),
            bind_group_layouts: &[Some(frame), Some(&depth_layout), None, Some(&layout)],
            immediate_size: 0,
        });
        let camera = fullscreen_pipeline(
            device,
            &pipe_layout,
            &module,
            ("vs_full", "fs_camera"),
            MOTION,
            None,
            &[],
        );
        Motion {
            layout,
            group,
            was,
            uniform,
            camera,
            depth_layout,
            last: None,
        }
    }

    /// The depth image of the scene, for [`Motion::camera`].
    pub fn depth_group(&self, device: &wgpu::Device, depth: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("motion depth"),
            layout: &self.depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            }],
        })
    }

    /// Forget the last frame.
    pub fn forget(&mut self) {
        self.last = None;
    }

    /// Upload what the last frame looked like and remember this one. True = they have nothing to do with each
    /// other: the first frame, a cut, a stall.
    pub fn write(
        &mut self,
        queue: &wgpu::Queue,
        now: &FrameUniform,
        view: &View,
        time: f32,
        size: [u32; 2],
    ) -> bool {
        let near = self
            .last
            .take()
            .filter(|(_, _, at)| (0.0..0.25).contains(&(time - at)));
        let reset = near.is_none();
        let (was, jitter, _) = near.unwrap_or((*now, view.jitter, time));
        let j = view.jitter;
        queue.write_buffer(&self.was, 0, bytemuck::bytes_of(&was));
        let u = Uniform {
            jitter: [j[0], j[1], jitter[0], jitter[1]],
            size: [size[0] as f32, size[1] as f32, 0.0, 0.0],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        self.last = Some((*now, j, time));
        reset
    }

    /// Fill `target` with the camera's part.
    pub fn camera(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        frame: &FrameBind,
        depth: &wgpu::BindGroup,
        writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("motion of the camera"),
            color_attachments: &[attach(target, wgpu::LoadOp::Clear(wgpu::Color::BLACK))],
            timestamp_writes: writes,
            ..Default::default()
        });
        pass.set_pipeline(&self.camera);
        pass.set_bind_group(0, &frame.group, &[]);
        pass.set_bind_group(1, depth, &[]);
        pass.set_bind_group(3, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// A pass over it for what moves by itself; group 3 is set.
    pub fn things<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> wgpu::RenderPass<'e> {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("motion"),
            color_attachments: &[attach(target, wgpu::LoadOp::Load)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                // Only compared with.
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: writes,
            ..Default::default()
        });
        pass.set_bind_group(3, &self.group, &[]);
        pass
    }
}

/// A shader whose vertex entry points (`names`, as `vs_<name>`) became `vs_moved_<name>`.
pub fn module(
    device: &wgpu::Device,
    label: &str,
    parts: &[&str],
    names: &[&str],
) -> wgpu::ShaderModule {
    let src = twice(&format!("{FRAME_WGSL}\n{}", parts.join("\n")), names);
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    })
}

/// What a pipeline of the motion pass needs besides its shader.
pub struct Pipe<'a> {
    /// Name of the vertex shader without `vs_`.
    pub name: &'a str,
    pub module: &'a wgpu::ShaderModule,
    pub layout: &'a wgpu::PipelineLayout,
    pub buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    pub cull: bool,
    /// Its depth comes out bit for bit as in the picture, so only what shows passes (holes too). Otherwise it
    /// passes when it is as near, give or take a rounding.
    pub exact: bool,
}

/// Build one.
pub fn pipeline(device: &wgpu::Device, p: &Pipe<'_>) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("motion"),
        layout: Some(p.layout),
        vertex: wgpu::VertexState {
            module: p.module,
            entry_point: Some(&format!("vs_moved_{}", p.name)),
            compilation_options: Default::default(),
            buffers: p.buffers,
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: p.cull.then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(false),
            depth_compare: Some(if p.exact {
                wgpu::CompareFunction::Equal
            } else {
                wgpu::CompareFunction::GreaterEqual
            }),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: if p.exact { 0 } else { 64 },
                slope_scale: if p.exact { 0.0 } else { 1.0 },
                clamp: 0.0,
            },
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: p.module,
            entry_point: Some("fs_moved"),
            compilation_options: Default::default(),
            targets: &[Some(MOTION.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Globals that have a twin for the last frame.
const TWINS: [&str; 2] = ["F", "poses"];

/// Write `src` out for both frames and add an entry point for each of `names`.
fn twice(src: &str, names: &[&str]) -> String {
    let src: String = src
        .lines()
        .map(|l| l.split("//").next().unwrap_or("").trim_end())
        .collect::<Vec<_>>()
        .join("\n");
    let mut now = String::new();
    let mut funcs: Vec<String> = Vec::new();
    let mut twins: HashSet<String> = TWINS.iter().map(|s| (*s).to_owned()).collect();
    let mut entries = String::new();
    let mut has_poses = false;
    for item in items(&src) {
        let (attrs, body) = attributes(item);
        has_poses |= body.contains(" poses:");
        if attrs.contains("@fragment") || attrs.contains("@compute") {
            continue;
        }
        if let Some(rest) = body.strip_prefix("fn ") {
            let name: String = rest.chars().take_while(|&c| word(c)).collect();
            let open = body.find('{').unwrap_or(body.len());
            let head = &body[..open];
            if let Some(n) = name.strip_prefix("vs_").filter(|n| names.contains(n)) {
                entries.push_str(&entry(&src, n, head));
            }
            twins.insert(name);
            let plain = format!("{}{}\n", strip(head), &body[open..]);
            now.push_str(&plain);
            funcs.push(plain);
        } else if let Some(rest) = body.strip_prefix("var<private>") {
            let name = rest.trim_start().chars().take_while(|&c| word(c)).collect();
            twins.insert(name);
            now.push_str(body);
            now.push('\n');
            funcs.push(body.to_owned());
        } else {
            now.push_str(item);
            now.push('\n');
        }
    }
    let mut out = now;
    for f in &funcs {
        out.push_str(&rename(f, &twins));
        out.push('\n');
    }
    out.push_str(MOTION_WGSL);
    if has_poses {
        out.push_str("\n@group(3) @binding(2) var<storage, read> poses_was: array<Pose>;\n");
    }
    out.push_str(&entries);
    out
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The declarations of a shader, comments gone.
fn items(src: &str) -> Vec<&str> {
    let (mut out, mut from, mut depth) = (Vec::new(), 0, 0u32);
    for (i, c) in src.char_indices() {
        match c {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 && (c == '}' || c == ';') {
            let item = src[from..=i].trim();
            if item != ";" {
                out.push(item);
            }
            from = i + 1;
        }
    }
    out
}

/// Split the leading `@..` attributes off a declaration.
fn attributes(item: &str) -> (&str, &str) {
    let mut at = 0;
    while item[at..].starts_with('@') {
        at += 1 + item[at + 1..].chars().take_while(|&c| word(c)).count();
        if item[at..].starts_with('(') {
            at += item[at..].find(')').map_or(0, |i| i + 1);
        }
        at = item.len() - item[at..].trim_start().len();
    }
    (&item[..at], &item[at..])
}

/// A function's head without attributes.
fn strip(head: &str) -> String {
    let mut out = String::new();
    let mut rest = head;
    while let Some(i) = rest.find('@') {
        out.push_str(&rest[..i]);
        rest = attributes(&rest[i..]).1;
    }
    out + rest
}

/// Add `_was` to every use of the `twins` (but not to members of that name).
fn rename(src: &str, twins: &HashSet<String>) -> String {
    let mut out = String::with_capacity(src.len() * 5 / 4);
    let mut rest = src;
    let mut before = ' ';
    while let Some(c) = rest.chars().next() {
        let n = rest.chars().take_while(|&c| word(c)).count();
        if n == 0 {
            out.push(c);
            if !c.is_whitespace() {
                before = c;
            }
            rest = &rest[c.len_utf8()..];
            continue;
        }
        out.push_str(&rest[..n]);
        if before != '.' && twins.contains(&rest[..n]) {
            out.push_str("_was");
        }
        before = 'a';
        rest = &rest[n..];
    }
    out
}

/// The entry point that runs `vs_<name>` for both frames.
fn entry(src: &str, name: &str, head: &str) -> String {
    let (open, close) = (head.find('('), head.rfind("->"));
    let (Some(open), Some(arrow)) = (open, close) else {
        return String::new();
    };
    let params = head[open + 1..arrow].trim().trim_end_matches(')');
    let gives = head[arrow + 2..].trim();
    // Names of the parameters: the word before each `:`.
    let args: Vec<&str> = params
        .match_indices(':')
        .map(|(i, _)| {
            let t = params[..i].trim_end();
            &t[t.rfind(|c| !word(c)).map_or(0, |j| j + 1)..]
        })
        .collect();
    let args = args.join(", ");
    // The member of the result that is the position.
    let of = src
        .find(&format!("struct {gives} {{"))
        .and_then(|i| src[i..].find("@builtin(position)").map(|j| i + j + 18))
        .map(|i| src[i..].trim_start())
        .and_then(|s| s.split(':').next())
        .unwrap_or("clip")
        .trim();
    format!(
        "\n@vertex\nfn vs_moved_{name}({params}) -> MovedV {{\n    return moved(vs_{name}({args}).{of}, vs_{name}_was({args}).{of});\n}}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shader_is_written_out_for_both_frames() {
        let src = "struct Frame { F: f32, }\n@group(0) @binding(0) var<uniform> F: Frame;\nvar<private> hum: f32;
struct V {\n @builtin(position) pos: vec4<f32>, }
fn wave(x: f32) -> f32 { hum = x; return F.F * x; } // F here
@vertex\nfn vs_a(@builtin(vertex_index) v: u32, @location(1) @interpolate(flat) k: vec2<f32>) -> V { var o: V; o.pos.x = wave(k.x); return o; }
@fragment\nfn fs_a(v: V) -> @location(0) vec4<f32> { return v.pos; }";
        let out = twice(src, &["a"]);
        assert!(
            out.contains("fn wave_was(x: f32) -> f32 { hum_was = x; return F_was.F * x; }"),
            "{out}"
        );
        assert!(
            out.contains("fn vs_a_was(v: u32, k: vec2<f32>) -> V"),
            "{out}"
        );
        assert!(out.contains("fn vs_moved_a(@builtin(vertex_index) v: u32, @location(1) @interpolate(flat) k: vec2<f32>) -> MovedV"));
        assert!(
            out.contains("moved(vs_a(v, k).pos, vs_a_was(v, k).pos)"),
            "{out}"
        );
        assert!(!out.contains("fs_a"));
    }
}
