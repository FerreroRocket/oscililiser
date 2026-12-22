//! Pictures of the worlds outside the church, without the church.
//!
//! `cargo run --release -p osc-cathedral-render --example world_preview -- koi --out koi.png
//!  [--size 640x360] [--view x,y,z,yaw,pitch]... [--phase 0,2,4] [--reveal 1] [--kick 0] [--snare 0]
//!  [--bass 0.4] [--treble 0.3] [--level 1] [--next aurora --mix 0.5] [--strike 3] [--detail 2]
//!  [--samples 4] [--proxy] [--mirror] [--exposure 1]`
//!
//! Every view × every phase gives one tile (angles in degrees). `--proxy` adds a floor and piers for scale.

use osc_cathedral::plan;
use osc_cathedral_render::frame::{self, FrameLayout, FrameUniform, View};
use osc_cathedral_render::{offscreen, world::World};
use osc_core::cathedral::{CathedralState, World as Kind};
use osc_core::{VOICE_WAVE_LEN, VoiceFrame};

struct Args {
    state: CathedralState,
    views: Vec<[f32; 5]>,
    phases: Vec<f32>,
    size: [u32; 2],
    detail: u32,
    samples: u32,
    proxy: bool,
    mirror: bool,
    out: String,
}

fn kind(name: &str) -> Result<Kind, String> {
    Kind::ALL
        .into_iter()
        .find(|k| format!("{k:?}").eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("no world called {name}: {:?}", Kind::ALL))
}

fn numbers(s: &str) -> Result<Vec<f32>, String> {
    s.split(',')
        .map(|x| x.trim().parse().map_err(|_| format!("not a number: {x}")))
        .collect()
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        state: CathedralState::default(),
        views: Vec::new(),
        phases: vec![20.0],
        size: [640, 360],
        detail: 2,
        samples: 4,
        proxy: false,
        mirror: false,
        out: "world.png".into(),
    };
    let w = &mut a.state.world;
    (w.level, w.reveal, w.bass, w.treble) = (1.0, 1.0, 0.4, 0.3);
    w.energy = 0.6;
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut next = || it.next().ok_or(format!("{k} needs a value"));
        let w = &mut a.state.world;
        let one = |s: String| s.parse::<f32>().map_err(|e| format!("{s}: {e}"));
        match k.as_str() {
            "--out" => a.out = next()?,
            "--size" => {
                let s = next()?;
                let (x, y) = s.split_once('x').ok_or("--size WxH")?;
                a.size = [x, y].map(|v| v.parse().unwrap_or(64));
            }
            "--view" => {
                let v = numbers(&next()?)?;
                a.views
                    .push(v.try_into().map_err(|_| "--view x,y,z,yaw,pitch")?);
            }
            "--phase" => a.phases = numbers(&next()?)?,
            "--reveal" => w.reveal = one(next()?)?,
            "--kick" => w.kick = one(next()?)?,
            "--snare" => w.snare = one(next()?)?,
            "--bass" => w.bass = one(next()?)?,
            "--treble" => w.treble = one(next()?)?,
            "--level" => w.level = one(next()?)?,
            "--mix" => w.mix = one(next()?)?,
            "--next" => w.next = kind(&next()?)?,
            "--strike" => w.strike = one(next()?)? as u32,
            "--exposure" => a.state.exposure = one(next()?)?,
            "--detail" => a.detail = one(next()?)? as u32,
            "--samples" => a.samples = one(next()?)? as u32,
            "--proxy" => a.proxy = true,
            "--mirror" => a.mirror = true,
            name => (w.kind, w.next) = (kind(name)?, kind(name)?),
        }
    }
    if a.views.is_empty() {
        a.views.push([0.0, 1.7, -14.0, 0.0, 8.0]);
    }
    Ok(a)
}

/// Seven made-up voices at `t` seconds.
fn voices(t: f32) -> VoiceFrame {
    let mut f = VoiceFrame {
        valid: true,
        ..VoiceFrame::default()
    };
    let cycles = [2.0, 1.5, 9.0, 60.0, 5.0, 7.0, 3.0f32];
    for (i, cycle) in cycles.iter().enumerate() {
        let v = &mut f.voices[i];
        v.level = 0.55 + 0.4 * (t * (0.9 + 0.37 * i as f32) + i as f32).sin();
        v.onset = (1.0 - (t * (0.5 + 0.13 * i as f32)).fract() * 3.0).max(0.0);
        v.presence = 1.0;
        v.brightness = i as f32 / 6.0;
        f.rate[i] = 24_000.0;
        for k in 0..VOICE_WAVE_LEN {
            let x = k as f32 / VOICE_WAVE_LEN as f32 * std::f32::consts::TAU * cycle + t * 3.0;
            let rough = ((k * 7919 + i * 131) % 613) as f32 / 306.0 - 1.0;
            let a = x.sin() * 0.6 + (2.0 * x + 0.8).sin() * 0.25 + (5.0 * x + t).sin() * 0.12;
            let b = (x + 1.1).sin() * 0.6 + (3.0 * x).sin() * 0.2;
            let n = if i == 2 || i == 3 { 0.35 } else { 0.04 };
            f.left[i][k] = (a + rough * n).clamp(-1.0, 1.0);
            f.right[i][k] = (0.6 * a + 0.4 * b - rough * n).clamp(-1.0, 1.0);
        }
    }
    f
}

fn half(b: u16) -> f32 {
    let (s, e, m) = (b >> 15, i32::from((b >> 10) & 31), f32::from(b & 1023));
    let v = match e {
        0 => m * 2f32.powi(-24),
        31 => f32::NAN,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    };
    if s == 1 { -v } else { v }
}

/// Piers and floor of the church, as plain dark boxes.
fn proxy_pipeline(
    device: &wgpu::Device,
    layout: &FrameLayout,
    samples: u32,
) -> (wgpu::RenderPipeline, u32) {
    let mut boxes = vec![([0.0, -0.6, -38.0], [13.0, 0.6, 38.0])];
    for i in 0..=plan::NAVE_BAYS {
        for s in [-1.0, 1.0] {
            boxes.push((
                [s * plan::NAVE_HALF, 5.0, -(i as f32) * plan::BAY],
                [0.8, 5.0, 0.8],
            ));
        }
    }
    let list: Vec<String> = boxes
        .iter()
        .flat_map(|(c, h)| [c, h])
        .map(|v: &[f32; 3]| format!("vec3<f32>({:?}, {:?}, {:?})", v[0], v[1], v[2]))
        .collect();
    let src = format!(
        "const B = array<vec3<f32>, {}>({});\n{}",
        list.len(),
        list.join(","),
        "struct V { @builtin(position) p: vec4<f32>, @location(0) w: vec3<f32> }
@vertex fn vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> V {
    var b = B;
    let f = v / 6u; let k = v % 6u; let q = select(k, 6u - k, k > 2u);
    let uv = vec2<f32>(f32(q & 1u), f32(q >> 1u)) * 2.0 - 1.0;
    let s = select(-1.0, 1.0, f % 2u == 0u);
    var p = vec3<f32>(uv, s);
    if f / 2u == 1u { p = p.zxy; } else if f / 2u == 2u { p = p.yzx; }
    let w = b[i * 2u] + b[i * 2u + 1u] * p;
    return V(F.view_proj * vec4<f32>(w, 1.0), w);
}
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
    let n = normalize(cross(dpdx(v.w), dpdy(v.w)));
    return vec4<f32>(vec3<f32>(0.012, 0.014, 0.02) * (1.0 + 1.5 * abs(n.y) + 0.7 * abs(n.x)), 1.0);
}"
    );
    let module = frame::shader(device, "proxy", &[&src]);
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&layout.layout)],
        immediate_size: 0,
    });
    let p = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("proxy"),
        layout: Some(&pl),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: frame::DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Greater),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(frame::HDR.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    (p, boxes.len() as u32)
}

/// A soft glow, as the real renderer's bloom would add.
fn bloom(px: &mut [[f32; 3]], w: usize, h: usize) {
    let mut level: Vec<[f32; 3]> = px.iter().map(|c| c.map(|v| v.min(12.0))).collect();
    let (mut lw, mut lh) = (w, h);
    for step in 1..=5 {
        let (nw, nh) = ((lw / 2).max(1), (lh / 2).max(1));
        let get = |l: &[[f32; 3]], x: i32, y: i32| {
            l[(y.clamp(0, lh as i32 - 1) as usize) * lw + x.clamp(0, lw as i32 - 1) as usize]
        };
        let mut next = vec![[0.0f32; 3]; nw * nh];
        for (i, o) in next.iter_mut().enumerate() {
            let (x, y) = ((i % nw * 2) as i32, (i / nw * 2) as i32);
            for dy in -1..=2 {
                for dx in -1..=2 {
                    let weight = |d: i32| if (0..=1).contains(&d) { 0.375 } else { 0.125 };
                    let k = weight(dx) * weight(dy);
                    let c = get(&level, x + dx, y + dy);
                    for j in 0..3 {
                        o[j] += c[j] * k;
                    }
                }
            }
        }
        (level, lw, lh) = (next, nw, nh);
        for (i, o) in px.iter_mut().enumerate() {
            let s = (1 << step) as f32;
            let (x, y) = (
                ((i % w) as f32 + 0.5) / s - 0.5,
                ((i / w) as f32 + 0.5) / s - 0.5,
            );
            let (fx, fy) = (x - x.floor(), y - y.floor());
            for (dx, dy, k) in [
                (0, 0, (1.0 - fx) * (1.0 - fy)),
                (1, 0, fx * (1.0 - fy)),
                (0, 1, (1.0 - fx) * fy),
                (1, 1, fx * fy),
            ] {
                let (x, y) = (x.floor() as i32 + dx, y.floor() as i32 + dy);
                let c = level[(y.clamp(0, lh as i32 - 1) as usize) * lw
                    + x.clamp(0, lw as i32 - 1) as usize];
                for j in 0..3 {
                    o[j] += c[j] * k * 0.035;
                }
            }
        }
    }
}

fn display(c: f32) -> u8 {
    let c = c.max(0.0);
    let c = (c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14)).clamp(0.0, 1.0);
    let s = if c < 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

fn main() -> Result<(), String> {
    let mut a = parse()?;
    let (device, queue, info) = offscreen::open()?;
    eprintln!("{} ({:?})", info.name, info.backend);
    let layout = FrameLayout::new(&device);
    let bind = layout.bind(&device);
    let started = std::time::Instant::now();
    let mut world = World::new(&device, &queue, &layout, &[a.samples]);
    eprintln!("built in {:.1?}", started.elapsed());
    let (proxy, boxes) = proxy_pipeline(&device, &layout, a.samples);
    let [w, h] = a.size;
    let texture = |label, format, samples, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let attach = wgpu::TextureUsages::RENDER_ATTACHMENT;
    let color = texture("colour", frame::HDR, a.samples, attach).create_view(&Default::default());
    let depth = texture("depth", frame::DEPTH, a.samples, attach).create_view(&Default::default());
    let plain = texture(
        "resolved",
        frame::HDR,
        1,
        attach | wgpu::TextureUsages::COPY_SRC,
    );
    let plain_view = plain.create_view(&Default::default());
    let row = (w * 8).next_multiple_of(256);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(row) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let tiles = a.views.len() * a.phases.len();
    let columns = if a.phases.len() > 1 && a.views.len() > 1 {
        a.phases.len()
    } else {
        tiles.min(if tiles == 4 { 2 } else { 3 })
    };
    let rows = tiles.div_ceil(columns);
    let (tw, th) = (w as usize, h as usize);
    let sheet_w = tw * columns;
    let mut sheet = vec![0u8; sheet_w * th * rows * 3];
    for i in 0..tiles {
        let (view, t) = (a.views[i / a.phases.len()], a.phases[i % a.phases.len()]);
        let s = &mut a.state;
        (s.time, s.world.phase) = (t, t);
        s.beat_phase = (t * 2.0).fract();
        s.bar_phase = (t * 0.5).fract();
        s.camera.pos = [view[0], view[1], view[2]];
        s.camera.yaw = view[3].to_radians();
        s.camera.pitch = view[4].to_radians();
        let voices = voices(t);
        let mut cam = View::camera(s, w as f32 / h as f32);
        let mut encoder = device.create_command_encoder(&Default::default());
        layout.write_waves(&queue, &voices);
        bind.write(&queue, &FrameUniform::pack(s, &voices, &cam, a.size));
        let started = std::time::Instant::now();
        world.prepare(&device, &mut encoder, &bind, a.size, a.detail, None);
        if a.mirror {
            queue.submit([encoder.finish()]);
            encoder = device.create_command_encoder(&Default::default());
            cam = cam.mirrored();
            bind.write(&queue, &FrameUniform::pack(s, &voices, &cam, a.size));
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: if a.samples > 1 { &color } else { &plain_view },
                    depth_slice: None,
                    resolve_target: (a.samples > 1).then_some(&plain_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if a.proxy {
                pass.set_pipeline(&proxy);
                pass.set_bind_group(0, &bind.group, &[]);
                pass.draw(0..36, 0..boxes);
            }
            world.draw(&mut pass, &bind, a.samples);
        }
        encoder.copy_texture_to_buffer(
            plain.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            plain.size(),
        );
        queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let mut px = Vec::with_capacity(tw * th);
        if let Ok(data) = slice.get_mapped_range() {
            for r in data.chunks(row as usize) {
                for c in r[..tw * 8].chunks(8) {
                    px.push([0, 2, 4].map(|k| half(u16::from_le_bytes([c[k], c[k + 1]]))));
                }
            }
        }
        readback.unmap();
        let bad = px.iter().flatten().filter(|v| !v.is_finite()).count();
        let lum = |c: &[f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let mean = px.iter().map(lum).sum::<f32>() / px.len() as f32;
        let top = px.iter().map(lum).fold(0.0, f32::max);
        eprintln!(
            "{view:?} t={t}: mean {mean:.4} max {top:.2} bad {bad} in {:.1?}",
            started.elapsed()
        );
        bloom(&mut px, tw, th);
        let (ox, oy) = (i % columns * tw, i / columns * th);
        for (k, c) in px.iter().enumerate() {
            let at = ((oy + k / tw) * sheet_w + ox + k % tw) * 3;
            for j in 0..3 {
                sheet[at + j] = display(c[j] * a.state.exposure);
            }
        }
    }
    let file = std::fs::File::create(&a.out).map_err(|e| format!("{}: {e}", a.out))?;
    let mut e = png::Encoder::new(file, sheet_w as u32, (th * rows) as u32);
    e.set_color(png::ColorType::Rgb);
    let mut out = e.write_header().map_err(|e| e.to_string())?;
    out.write_image_data(&sheet).map_err(|e| e.to_string())
}
