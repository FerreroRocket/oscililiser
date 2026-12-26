//! Looks at the church's model, without the real renderer.
//!
//! `model_preview <out.png> <mode> <width> <height> <view>...` tiles the views two or three across.
//! Modes: stone, show (lamps and veins), vein, flow, edge, ao, zones, stones, lod, neon.
//! A view is a name (`-l` lists them) or `x,y,z,yaw°,pitch°,fov°`, optionally `@lx,ly,lz` for the light.

use bytemuck::{Pod, Zeroable};
use osc_cathedral::model::Model;
use osc_cathedral::plan;
use osc_cathedral_render::frame::{DEPTH, View};
use osc_cathedral_render::offscreen::{Target, open};
use osc_core::cathedral::{CathedralState, KeyLight};
use wgpu::util::DeviceExt;

const VIEWS: &[(&str, [f32; 6], [f32; 3])] = &[
    (
        "entrance",
        [0.0, 1.7, -4.0, 0.0, 12.0, 75.0],
        [4.0, 9.0, -6.0],
    ),
    (
        "altar",
        [0.0, 1.7, -50.0, 0.0, 18.0, 70.0],
        [4.5, 9.0, -53.0],
    ),
    (
        "vault",
        [0.0, 1.7, -14.0, 0.0, 70.0, 80.0],
        [4.0, 12.0, -10.0],
    ),
    (
        "star",
        [0.0, 1.7, -46.0, 0.0, 75.0, 85.0],
        [4.0, 14.0, -44.0],
    ),
    (
        "capital",
        [3.2, 5.6, -12.2, -52.0, 8.0, 40.0],
        [1.0, 9.0, -9.0],
    ),
    (
        "tracery",
        [-1.0, 19.0, -17.5, -90.0, 12.0, 60.0],
        [-1.0, 25.0, -11.0],
    ),
    (
        "wall",
        [-4.0, 9.0, -17.5, -90.0, 15.0, 85.0],
        [-3.0, 20.0, -8.0],
    ),
    (
        "statue",
        [2.4, 8.4, -11.9, -56.0, 8.0, 45.0],
        [1.0, 12.0, -16.0],
    ),
    (
        "chapel",
        [10.5, 1.7, -10.5, -90.0, 14.0, 80.0],
        [10.0, 5.5, -8.0],
    ),
    (
        "aisle",
        [10.0, 1.7, -3.0, 0.0, 10.0, 80.0],
        [8.0, 5.0, -5.0],
    ),
    (
        "rose",
        [0.0, 1.7, -34.0, 180.0, 18.0, 60.0],
        [-4.0, 9.0, -24.0],
    ),
    (
        "organ",
        [1.0, 9.0, -15.0, 176.0, 10.0, 70.0],
        [-4.0, 16.0, -14.0],
    ),
    (
        "ciborium",
        [2.6, 3.0, -58.5, 18.0, 14.0, 70.0],
        [4.4, 8.0, -59.0],
    ),
    (
        "reredos",
        [0.3, 3.0, -63.2, 5.0, 2.0, 60.0],
        [1.5, 4.8, -64.0],
    ),
    (
        "spire",
        [2.5, 11.0, -57.5, 16.0, 6.0, 60.0],
        [4.0, 14.0, -60.0],
    ),
    (
        "apse",
        [0.0, 8.0, -58.0, 0.0, 30.0, 85.0],
        [3.0, 15.0, -60.0],
    ),
    (
        "transept",
        [-6.0, 1.7, -48.5, -90.0, 18.0, 75.0],
        [4.0, 12.0, -46.0],
    ),
    (
        "choir",
        [2.0, 1.7, -58.5, -90.0, 14.0, 85.0],
        [3.0, 6.0, -57.0],
    ),
    (
        "side",
        [-3.5, 1.7, -8.0, -28.0, 14.0, 80.0],
        [-4.5, 9.0, -14.0],
    ),
    (
        "above",
        [0.0, 60.0, 30.0, 0.0, -42.0, 60.0],
        [30.0, 70.0, 10.0],
    ),
];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    vp: [[f32; 4]; 4],
    key_vp: [[f32; 4]; 4],
    eye: [f32; 4],
    key: [f32; 4],
    mode: [u32; 4],
    lamps: [[f32; 4]; 36],
}

const SHADER: &str = r#"
struct G { vp: mat4x4<f32>, kvp: mat4x4<f32>, eye: vec4<f32>, key: vec4<f32>, mode: vec4<u32>, lamps: array<vec4<f32>, 36> }
struct P { pos: vec3<f32>, seed: f32, q: vec4<f32>, scale: vec3<f32>, base: f32, fs: f32, zone: u32, l0: u32, l1: u32 }
@group(0) @binding(0) var<uniform> g: G;
@group(0) @binding(1) var<storage, read> ps: array<P>;
@group(1) @binding(0) var smap: texture_depth_2d;
@group(1) @binding(1) var ssam: sampler_comparison;
fn rot(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> { let t = 2.0 * cross(q.xyz, v); return v + q.w * t + cross(q.xyz, t); }
struct V { @builtin(position) c: vec4<f32>, @location(0) w: vec3<f32>, @location(1) n: vec3<f32>, @location(2) flow: f32,
  @location(3) a: vec4<f32>, @location(4) @interpolate(flat) id: vec4<u32>, @location(5) @interpolate(flat) l: vec2<u32> }
@vertex fn vs(@builtin(instance_index) i: u32, @location(0) pos: vec3<f32>, @location(1) n: vec4<f32>, @location(2) flow: f32,
  @location(3) a: vec4<f32>, @location(4) cell: u32) -> V {
  let p = ps[i];
  var o: V;
  o.w = p.pos + rot(p.q, pos * p.scale);
  o.n = rot(p.q, n.xyz / p.scale);
  o.c = g.vp * vec4(o.w, 1.0);
  o.flow = p.base + p.fs * flow;
  o.a = a;
  o.id = vec4(p.zone, cell, i, 0u);
  o.l = vec2(p.l0, p.l1);
  return o;
}
@vertex fn vshadow(@builtin(instance_index) i: u32, @location(0) pos: vec3<f32>) -> @builtin(position) vec4<f32> {
  let p = ps[i];
  return g.kvp * vec4(p.pos + rot(p.q, pos * p.scale), 1.0);
}
fn pal(i: u32) -> vec3<f32> { let h = f32(i) * 2.3999; return 0.55 + 0.45 * cos(h + vec3(0.0, 2.1, 4.2)); }
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
  let n = normalize(v.n);
  let mat = u32(v.a.w * 255.0 + 0.5);
  var base = vec3(0.62, 0.56, 0.47);
  if (mat == 1u) { base = vec3(0.12, 0.12, 0.14); }
  if (mat == 2u) { base = vec3(0.85, 0.58, 0.20); }
  if (mat == 3u) { base = pal(v.id.y * 7u + v.id.z) * 0.8; }
  if (mat == 4u) { base = vec3(0.20, 0.11, 0.06); }
  let hemi = mix(vec3(0.10, 0.09, 0.09), vec3(0.20, 0.23, 0.30), n.y * 0.5 + 0.5) * v.a.y * v.a.y;
  let tk = g.key.xyz - v.w;
  let l = normalize(tk);
  let s = g.kvp * vec4(v.w + n * 0.05, 1.0);
  let q = s.xyz / s.w;
  var lit = 0.0;
  if (s.w > 0.0 && all(abs(q.xy) < vec2(1.0))) {
    lit = textureSampleCompareLevel(smap, ssam, q.xy * vec2(0.5, -0.5) + 0.5, q.z + 0.00003);
    lit *= smoothstep(1.0, 0.7, length(q.xy));
  }
  var c = base * (hemi * 1.3 + vec3(1.0, 0.88, 0.70) * max(dot(n, l), 0.0) * lit * 60.0 / (20.0 + dot(tk, tk)) * (0.3 + 0.7 * v.a.y));
  if (mat == 3u) { c = base * 0.7 + vec3(0.0); if (v.a.z > 0.6) { c *= 0.15; } }
  if (mat == 5u) { c = vec3(3.0, 1.8, 0.7); }
  switch g.mode.x {
    case 1u: {
      var glow = vec3(0.0);
      for (var k = 0u; k < 8u; k++) {
        let w = select(v.l.y, v.l.x, k < 4u);
        let id = (w >> ((k % 4u) * 8u)) & 255u;
        if (id == 255u) { break; }
        let d = g.lamps[id].xyz - v.w;
        let r = length(d);
        let f = max(1.0 - r / g.lamps[id].w, 0.0);
        glow += pal(id) * f * f * 5.0 * max(dot(n, d / r) * 0.8 + 0.2, 0.0) * v.a.y;
      }
      c = c * 0.35 + base * glow;
      let band = 0.35 + 0.65 * pow(0.5 + 0.5 * cos(v.flow * 1.2), 4.0);
      c += vec3(0.1, 0.8, 1.0) * v.a.x * band * 1.5;
    }
    case 2u: { c = vec3(v.a.x) + c * 0.2; }
    case 3u: { c = pal(0u) * 0.0 + (0.5 + 0.5 * cos(v.flow * 0.7 + vec3(0.0, 2.1, 4.2))) * (0.3 + 0.7 * v.a.y); }
    case 4u: { c = vec3(v.a.z) + c * 0.1; }
    case 5u: { c = vec3(v.a.y); }
    case 6u: { c = pal(v.id.x) * (0.3 + 0.7 * v.a.y) * (0.6 + 0.4 * n.y); }
    case 7u: { c = pal(v.id.z * 5u + 3u) * (0.4 + 0.6 * v.a.y) * (0.7 + 0.3 * n.y); }
    default: {}
  }
  return vec4(c / (1.0 + c * 0.35), 1.0);
}
struct L { @builtin(position) c: vec4<f32>, @location(0) flow: f32 }
struct S { a: vec4<f32>, b: vec4<f32> }
@group(1) @binding(0) var<storage, read> ss: array<S>;
@vertex fn vl(@builtin(instance_index) i: u32, @builtin(vertex_index) k: u32) -> L {
  let p = ps[i];
  let s = ss[k / 2u];
  let e = select(s.a, s.b, k % 2u == 1u);
  var o: L;
  o.c = g.vp * vec4(p.pos + rot(p.q, e.xyz * p.scale), 1.0);
  o.flow = p.base + p.fs * e.w;
  return o;
}
@fragment fn fl(v: L) -> @location(0) vec4<f32> {
  return vec4((0.35 + 0.65 * cos(v.flow * 0.35 + vec3(3.5, 1.5, 0.0))) * 0.55, 1.0);
}
"#;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 5 {
        for v in VIEWS {
            println!("{} {:?}", v.0, v.1);
        }
        return Err("usage: model_preview out.png mode w h view...".into());
    }
    let mode = [
        "stone", "show", "vein", "flow", "edge", "ao", "zones", "stones", "lod", "neon",
    ]
    .iter()
    .position(|m| *m == args[1])
    .ok_or("unknown mode")? as u32;
    let (w, h): (u32, u32) = (
        args[2].parse().map_err(|_| "width")?,
        args[3].parse().map_err(|_| "height")?,
    );
    let t = std::time::Instant::now();
    let model = osc_cathedral::build();
    println!(
        "built in {:.2?}: {:?} triangles, {} vertices, {} stones, {} modules, {} segments",
        t.elapsed(),
        model.triangles(),
        model.vertices.len(),
        model.pieces.len(),
        model.modules.len(),
        model
            .modules
            .iter()
            .map(|m| u64::from(m.seg_count) * u64::from(m.piece_count))
            .sum::<u64>()
    );
    model.check()?;
    if std::env::var_os("STATS").is_some() {
        stats(&model);
    }
    let views: Vec<(View, [f32; 3], KeyLight)> = args[4..]
        .iter()
        .map(|a| parse(a, w as f32 / h as f32))
        .collect::<Result<_, _>>()?;
    let (device, queue, _) = open()?;
    let shots = draw(&device, &queue, &model, &views, mode, [w, h]);
    let cols = if shots.len() == 1 {
        1
    } else if shots.len() <= 4 {
        2
    } else {
        3
    };
    let rows = shots.len().div_ceil(cols);
    let mut sheet = vec![0u8; (w * h * 4) as usize * cols * rows];
    let stride = (w * 4) as usize;
    for (i, s) in shots.iter().enumerate() {
        let (cx, cy) = (i % cols, i / cols);
        for y in 0..h as usize {
            let to = ((cy * h as usize + y) * cols + cx) * stride;
            sheet[to..to + stride].copy_from_slice(&s[y * stride..][..stride]);
        }
    }
    let file = std::fs::File::create(&args[0]).map_err(|e| e.to_string())?;
    let mut e = png::Encoder::new(file, w * cols as u32, h * rows as u32);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()
        .and_then(|mut x| x.write_image_data(&sheet))
        .map_err(|e| e.to_string())
}

/// Triangles by module name, largest first (`STATS=1`).
fn stats(model: &Model) {
    let mut by: std::collections::BTreeMap<&str, [u64; 5]> = Default::default();
    for m in &model.modules {
        let e = by.entry(m.name).or_default();
        let n = u64::from(m.piece_count);
        e[0] += n * u64::from(m.index_count / 3);
        e[1] += n * u64::from(m.lod_index_count / 3);
        e[2] += n;
        e[3] += 1;
        e[4] += u64::from(m.index_count / 3);
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1[0]));
    for (name, [f, l, n, k, u]) in v {
        println!("{name:24} {f:8} {l:8} lod {n:5} stones {k:4} modules {u:7} unique");
    }
}

fn parse(a: &str, aspect: f32) -> Result<(View, [f32; 3], KeyLight), String> {
    let nums = |s: &str| -> Vec<f32> { s.split(',').filter_map(|x| x.parse().ok()).collect() };
    let (cam, light) = if let Some(v) = VIEWS.iter().find(|v| v.0 == a) {
        (v.1, v.2)
    } else {
        let mut p = a.split('@');
        let c = nums(p.next().unwrap_or_default());
        let c: [f32; 6] = c.try_into().map_err(|_| format!("bad view {a}"))?;
        let l = nums(p.next().unwrap_or_default());
        (
            c,
            l.try_into().unwrap_or([c[0] + 2.0, c[1] + 3.0, c[2] + 1.0]),
        )
    };
    let mut s = CathedralState::default();
    s.camera.pos = [cam[0], cam[1], cam[2]];
    s.camera.yaw = cam[3].to_radians();
    s.camera.pitch = cam[4].to_radians();
    s.camera.fov_deg = cam[5];
    let view = View::camera(&s, aspect);
    let far = 14.0;
    let target = std::array::from_fn(|i| view.eye[i] + view.fwd[i] * far);
    let key = KeyLight {
        pos: light,
        target,
        cone: 1.1,
        ..s.keys[0]
    };
    Ok((view, view.eye, key))
}

fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    model: &Model,
    views: &[(View, [f32; 3], KeyLight)],
    mode: u32,
    [w, h]: [u32; 2],
) -> Vec<Vec<u8>> {
    let buf = |data: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: data,
            usage,
        })
    };
    let vb = buf(
        bytemuck::cast_slice(&model.vertices),
        wgpu::BufferUsages::VERTEX,
    );
    let ib = buf(
        bytemuck::cast_slice(&model.indices),
        wgpu::BufferUsages::INDEX,
    );
    let pb = buf(
        bytemuck::cast_slice(&model.pieces),
        wgpu::BufferUsages::STORAGE,
    );
    let sb = buf(
        bytemuck::cast_slice(&model.segs),
        wgpu::BufferUsages::STORAGE,
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            SHADER
                .replace(
                    "@group(1) @binding(0) var<storage",
                    "@group(2) @binding(0) var<storage",
                )
                .into(),
        ),
    });
    let depth_tex = |w, h, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
            view_formats: &[],
        })
    };
    let shadow = depth_tex(2048, 2048, wgpu::TextureUsages::TEXTURE_BINDING)
        .create_view(&Default::default());
    // Twice the size, averaged down: cheap antialiasing.
    let ss = 2;
    let depth =
        depth_tex(w * ss, h * ss, wgpu::TextureUsages::empty()).create_view(&Default::default());
    let all = wgpu::ShaderStages::VERTEX_FRAGMENT;
    let store = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: all,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let layout = |e: &[wgpu::BindGroupLayoutEntry]| {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: e,
        })
    };
    let ro = wgpu::BufferBindingType::Storage { read_only: true };
    let l0 = layout(&[store(0, wgpu::BufferBindingType::Uniform), store(1, ro)]);
    let l1 = layout(&[
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: all,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: all,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            count: None,
        },
    ]);
    let l2 = layout(&[store(0, ro)]);
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::GreaterEqual),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let b1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &l1,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&shadow),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    let b2 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &l2,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: sb.as_entire_binding(),
        }],
    });
    let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Float32, 3 => Unorm8x4, 4 => Uint32];
    let vbl = wgpu::VertexBufferLayout {
        array_stride: 28,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attrs,
    };
    let targets = [Some(wgpu::TextureFormat::Rgba8UnormSrgb.into())];
    let pipe = |vs: &str, fs: Option<&str>, lines: bool| {
        let layouts = [Some(&l0), Some(&l1), Some(&l2)];
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: if lines {
                &layouts
            } else if fs.is_some() {
                &layouts[..2]
            } else {
                &layouts[..1]
            },
            immediate_size: 0,
        });
        let vbls = [Some(vbl.clone())];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: if lines { &[] } else { &vbls },
            },
            primitive: wgpu::PrimitiveState {
                topology: if lines {
                    wgpu::PrimitiveTopology::LineList
                } else {
                    wgpu::PrimitiveTopology::TriangleList
                },
                cull_mode: (!lines).then_some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: fs.map(|f| wgpu::FragmentState {
                module: &module,
                entry_point: Some(f),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let main = pipe("vs", Some("fs"), false);
    let shade = pipe("vshadow", None, false);
    let neon = pipe("vl", Some("fl"), true);
    let target = Target::new(device, w * ss, h * ss);
    let mut out = vec![];
    for (view, eye, key) in views {
        let kv = View::key(key);
        let mut g = Globals::zeroed();
        g.vp = view.view_proj();
        g.key_vp = kv.view_proj();
        g.eye = [eye[0], eye[1], eye[2], 0.0];
        g.key = [key.pos[0], key.pos[1], key.pos[2], 0.0];
        g.mode = [mode, 0, 0, 0];
        for a in plan::alcoves() {
            g.lamps[a.index] = [a.lamp[0], a.lamp[1], a.lamp[2], a.radius];
        }
        let ub = buf(bytemuck::bytes_of(&g), wgpu::BufferUsages::UNIFORM);
        let b0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &l0,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ub.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: pb.as_entire_binding(),
                },
            ],
        });
        let mut enc = device.create_command_encoder(&Default::default());
        for pass in 0..2 {
            let color = [Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(if mode == 9 {
                        wgpu::Color::BLACK
                    } else {
                        // Holes show up.
                        wgpu::Color {
                            r: 1.0,
                            g: 0.0,
                            b: 1.0,
                            a: 1.0,
                        }
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })];
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: if pass == 0 { &[] } else { &color },
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: if pass == 0 { &shadow } else { &depth },
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            rp.set_bind_group(0, &b0, &[]);
            rp.set_vertex_buffer(0, vb.slice(..));
            rp.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            if pass == 0 {
                rp.set_pipeline(&shade);
            } else if mode == 9 {
                rp.set_pipeline(&neon);
                rp.set_bind_group(1, &b1, &[]);
                rp.set_bind_group(2, &b2, &[]);
                for m in &model.modules {
                    rp.draw(
                        m.first_seg * 2..(m.first_seg + m.seg_count) * 2,
                        m.first_piece..m.first_piece + m.piece_count,
                    );
                }
                continue;
            } else {
                rp.set_pipeline(&main);
                rp.set_bind_group(1, &b1, &[]);
            }
            for m in &model.modules {
                if pass == 0 && !m.casts_shadow {
                    continue;
                }
                let (f, n) = if pass == 0 || mode == 8 {
                    (m.lod_first_index, m.lod_index_count)
                } else {
                    (m.first_index, m.index_count)
                };
                rp.draw_indexed(f..f + n, 0, m.first_piece..m.first_piece + m.piece_count);
            }
        }
        let big = target.read(device, queue, enc);
        let mut small = vec![255u8; (w * h * 4) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                for c in 0..3 {
                    let mut s = 0u32;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        s +=
                            u32::from(big[((y * 2 + dy) * (w * ss) as usize + x * 2 + dx) * 4 + c]);
                    }
                    small[(y * w as usize + x) * 4 + c] = (s / 4) as u8;
                }
            }
        }
        out.push(small);
    }
    out
}
