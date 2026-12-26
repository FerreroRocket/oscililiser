//! Tiling 3-D textures the stone shader samples instead of computing noise.
//!
//! - `grain`: rgb = gradient of a fractal noise (bump), a = its value.
//! - `cells`: r = distance to the nearest cell border (cracks), g = a second one, twice as fine,
//!   b = ridged noise (marble veins), a = broad smooth noise.

/// Texels per edge.
pub const SIZE: usize = 64;

fn hash(x: i32, y: i32, z: i32, c: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(0x8DA6_B343)
        .wrapping_add((y as u32).wrapping_mul(0xD816_3841))
        .wrapping_add((z as u32).wrapping_mul(0xCB1A_B31F))
        .wrapping_add(c.wrapping_mul(0x165E_67B1));
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}

/// Value noise with `cells` lattice cells over the tile.
fn value(p: [f32; 3], cells: i32, c: u32) -> f32 {
    let q = p.map(|x| x * cells as f32);
    let i = q.map(|x| x.floor() as i32);
    let f: [f32; 3] = std::array::from_fn(|k| {
        let t = q[k] - i[k] as f32;
        t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
    });
    let mut s = 0.0;
    for corner in 0..8 {
        let o: [i32; 3] = std::array::from_fn(|k| (corner >> k) & 1);
        let w: f32 = (0..3)
            .map(|k| if o[k] == 1 { f[k] } else { 1.0 - f[k] })
            .product();
        let l: [i32; 3] = std::array::from_fn(|k| (i[k] + o[k]).rem_euclid(cells));
        s += w * hash(l[0], l[1], l[2], c);
    }
    s
}

fn fractal(p: [f32; 3], cells: i32, octaves: u32, c: u32) -> f32 {
    let (mut s, mut a, mut n, mut k) = (0.0, 0.5, 0.0, cells);
    for o in 0..octaves {
        s += a * value(p, k, c + o);
        n += a;
        a *= 0.55;
        k *= 2;
    }
    s / n
}

/// Distance to the nearest border of the Voronoi cells, in cells.
fn border(p: [f32; 3], cells: i32, c: u32) -> f32 {
    let q = p.map(|x| x * cells as f32);
    let i = q.map(|x| x.floor() as i32);
    let mut near = [(9.0f32, [0.0f32; 3]); 27];
    let mut n = 0;
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                let l = [i[0] + x, i[1] + y, i[2] + z];
                let w = l.map(|v| v.rem_euclid(cells));
                let at: [f32; 3] = std::array::from_fn(|k| {
                    l[k] as f32 + 0.1 + 0.8 * hash(w[0], w[1], w[2], c + k as u32) - q[k]
                });
                near[n] = (at.iter().map(|v| v * v).sum::<f32>(), at);
                n += 1;
            }
        }
    }
    let first = near
        .iter()
        .copied()
        .fold(near[0], |a, b| if b.0 < a.0 { b } else { a });
    near.iter()
        .filter(|a| a.1 != first.1)
        .map(|a| {
            let d: [f32; 3] = std::array::from_fn(|k| a.1[k] - first.1[k]);
            let l = d.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-5);
            (0..3)
                .map(|k| 0.5 * (a.1[k] + first.1[k]) * d[k] / l)
                .sum::<f32>()
        })
        .fold(9.0, f32::min)
}

fn unorm(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn volume(f: impl Fn([f32; 3]) -> [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(SIZE * SIZE * SIZE * 4);
    let s = SIZE as f32;
    for z in 0..SIZE {
        for y in 0..SIZE {
            for x in 0..SIZE {
                out.extend(f([x as f32 / s, y as f32 / s, z as f32 / s]));
            }
        }
    }
    out
}

fn grain() -> Vec<u8> {
    let f = |p: [f32; 3]| fractal(p, 8, 3, 11);
    let e = 1.0 / SIZE as f32;
    volume(|p| {
        let g: [f32; 3] = std::array::from_fn(|k| {
            let (mut a, mut b) = (p, p);
            a[k] += e;
            b[k] -= e;
            f(a) - f(b)
        });
        let v = unorm((f(p) - 0.5) * 1.6 + 0.5);
        [
            unorm(g[0] * 1.4 + 0.5),
            unorm(g[1] * 1.4 + 0.5),
            unorm(g[2] * 1.4 + 0.5),
            v,
        ]
    })
}

fn cells() -> Vec<u8> {
    volume(|p| {
        let bend: [f32; 3] =
            std::array::from_fn(|k| p[k] + 0.05 * (fractal(p, 4, 2, 60 + 7 * k as u32) - 0.5));
        let ridge = 1.0 - (2.0 * fractal(p, 4, 3, 31) - 1.0).abs() * 3.0;
        [
            unorm(border(bend, 4, 1) * 2.0),
            unorm(border(bend, 9, 5) * 2.0),
            unorm(ridge),
            unorm((fractal(p, 3, 2, 47) - 0.5) * 1.8 + 0.5),
        ]
    })
}

fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    base: Vec<u8>,
) -> wgpu::TextureView {
    let mips = SIZE.ilog2() + 1;
    let extent = |s: usize| wgpu::Extent3d {
        width: s as u32,
        height: s as u32,
        depth_or_array_layers: s as u32,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(SIZE),
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut data = base;
    let mut s = SIZE;
    for level in 0..mips {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(s as u32 * 4),
                rows_per_image: Some(s as u32),
            },
            extent(s),
        );
        if s == 1 {
            break;
        }
        let h = s / 2;
        let mut next = Vec::with_capacity(h * h * h * 4);
        for z in 0..h {
            for y in 0..h {
                for x in 0..h {
                    for c in 0..4 {
                        let sum: u32 = (0..8)
                            .map(|k| {
                                let (dx, dy, dz) = (k & 1, (k >> 1) & 1, k >> 2);
                                let at = ((2 * z + dz) * s + 2 * y + dy) * s + 2 * x + dx;
                                u32::from(data[at * 4 + c])
                            })
                            .sum();
                        next.push(((sum + 4) / 8) as u8);
                    }
                }
            }
        }
        data = next;
        s = h;
    }
    texture.create_view(&Default::default())
}

/// (grain, cells). Tiling; sample with a repeating trilinear sampler.
pub fn textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::TextureView, wgpu::TextureView) {
    (
        upload(device, queue, "stone grain", grain()),
        upload(device, queue, "stone cells", cells()),
    )
}
