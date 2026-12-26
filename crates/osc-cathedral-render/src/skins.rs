//! Scanned materials of the new look: two texture arrays, one layer per material.
//!
//! `skin` holds the colour divided by its average (so the show keeps choosing the colours), `form` the
//! normal's x and y, the roughness and the height. Sources and licence: assets/materials/README.md.

/// Edge of a texture. Pixels.
const SIZE: usize = 1024;
/// Layers, in the order look_new.wgsl counts them.
const LAYERS: usize = 5;

macro_rules! layer {
    ($name:literal) => {
        [
            include_bytes!(concat!("../assets/materials/", $name, "_skin.jpg")).as_slice(),
            include_bytes!(concat!("../assets/materials/", $name, "_form.jpg")).as_slice(),
            include_bytes!(concat!("../assets/materials/", $name, "_height.jpg")).as_slice(),
        ]
    };
}
const FILES: [[&[u8]; 3]; LAYERS] = [
    layer!("stone"),
    layer!("rubble"),
    layer!("marble"),
    layer!("gold"),
    layer!("wood"),
];

fn decode(jpg: &[u8], channels: usize) -> Result<Vec<u8>, String> {
    use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
    let space = if channels == 1 {
        ColorSpace::Luma
    } else {
        ColorSpace::RGB
    };
    let options = DecoderOptions::default().jpeg_set_out_colorspace(space);
    let out = zune_jpeg::JpegDecoder::new_with_options(jpg, options)
        .decode()
        .map_err(|e| format!("material: {e:?}"))?;
    if out.len() != SIZE * SIZE * channels {
        return Err(format!("material: {} bytes", out.len()));
    }
    Ok(out)
}

/// Every mip level of one layer's `skin` and `form`, RGBA.
fn load(files: &[&[u8]; 3]) -> Result<[Vec<Vec<u8>>; 2], String> {
    let skin = decode(files[0], 3)?;
    let form = decode(files[1], 3)?;
    let height = decode(files[2], 1)?;
    let mut a = Vec::with_capacity(SIZE * SIZE * 4);
    let mut b = Vec::with_capacity(SIZE * SIZE * 4);
    for ((s, f), h) in skin.chunks_exact(3).zip(form.chunks_exact(3)).zip(&height) {
        a.extend([s[0], s[1], s[2], 255]);
        b.extend([f[0], f[1], f[2], *h]);
    }
    Ok([mips(a), mips(b)])
}

fn mips(first: Vec<u8>) -> Vec<Vec<u8>> {
    let mut out = vec![first];
    let mut n = SIZE;
    while n > 1 {
        let big = &out[out.len() - 1];
        let m = n / 2;
        let mut small = Vec::with_capacity(m * m * 4);
        for y in 0..m {
            for x in 0..m {
                for c in 0..4 {
                    let at = |dx: usize, dy: usize| {
                        u32::from(big[((y * 2 + dy) * n + x * 2 + dx) * 4 + c])
                    };
                    small.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
                }
            }
        }
        out.push(small);
        n = m;
    }
    out
}

/// Decode and upload: `skin`, `form`.
pub fn textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> Result<[wgpu::TextureView; 2], String> {
    let layers: Vec<_> = std::thread::scope(|s| {
        let jobs: Vec<_> = FILES.iter().map(|f| s.spawn(|| load(f))).collect();
        jobs.into_iter()
            .map(|j| j.join().map_err(|_| "material: a thread died".to_owned())?)
            .collect::<Result<_, String>>()
    })?;
    let levels = SIZE.ilog2() + 1;
    let make = |which: usize, label, format| {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: SIZE as u32,
                height: SIZE as u32,
                depth_or_array_layers: LAYERS as u32,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (z, l) in layers.iter().enumerate() {
            for (mip, data) in l[which].iter().enumerate() {
                let n = (SIZE >> mip) as u32;
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture,
                        mip_level: mip as u32,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: z as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(n * 4),
                        rows_per_image: Some(n),
                    },
                    wgpu::Extent3d {
                        width: n,
                        height: n,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    };
    Ok([
        make(0, "skins", wgpu::TextureFormat::Rgba8UnormSrgb),
        make(1, "forms", wgpu::TextureFormat::Rgba8Unorm),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_material_decodes_and_averages_to_the_middle() {
        for f in &FILES {
            let [skin, form] = load(f).unwrap();
            assert_eq!(skin.len(), 11);
            // The smallest level is the average: linear 0.5 is about 188 in sRGB.
            let m = &skin[10];
            assert!(m[..3].iter().all(|&v| (165..=205).contains(&v)), "{m:?}");
            let n = &form[10];
            assert!(
                (118..=138).contains(&n[0]) && (118..=138).contains(&n[1]),
                "{n:?}"
            );
        }
    }
}
