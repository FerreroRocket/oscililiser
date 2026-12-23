//! The per-view uniform every Cathedral shader sees at `@group(0)` (`shaders/frame.wgsl`).

use bytemuck::{Pod, Zeroable};
use osc_cathedral::plan;
use osc_core::cathedral::{
    CathedralState, KeyLight, LAND_SHOCKS, NUM_ALCOVES, NUM_KEYS, NUM_PULSES, NUM_ZONES,
};
use osc_core::{NUM_VOICES, VOICE_WAVE_LEN, VoiceFrame};

/// Colour target of the scene passes.
pub const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Depth of the scene passes: reversed, infinite (compare `Greater`, clear 0).
pub const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Near plane. Metres.
pub const NEAR: f32 = 0.05;
/// Shared WGSL, prepended to every shader.
pub const FRAME_WGSL: &str = include_str!("../shaders/frame.wgsl");

type V3 = [f32; 3];
type M4 = [[f32; 4]; 4];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-6 {
        a.map(|x| x / l)
    } else {
        [0.0, 0.0, -1.0]
    }
}
fn with(a: V3, w: f32) -> [f32; 4] {
    [a[0], a[1], a[2], w]
}

/// Orthonormal view axes and eye, with the projection's half-extents.
#[derive(Debug, Clone, Copy)]
pub struct View {
    /// Eye.
    pub eye: V3,
    /// What decides how finely things are drawn: the eye, or the middle between two, which must see the same.
    pub head: V3,
    /// Unit axes: right, up, forward.
    pub right: V3,
    /// See `right`.
    pub up: V3,
    /// See `right`.
    pub fwd: V3,
    /// tan(half horizontal fov), tan(half vertical fov).
    pub tan: [f32; 2],
    /// Mirrored in the floor (flips triangle winding).
    pub mirror: bool,
    /// Moves the picture (clip space), for an upscaler.
    pub jitter: [f32; 2],
    /// The same sideways, for one eye of a 3D picture (see [`View::for_eye`]).
    pub shift: f32,
}

impl View {
    /// The state's camera.
    pub fn camera(s: &CathedralState, aspect: f32) -> View {
        let c = &s.camera;
        let (sy, cy) = c.yaw.sin_cos();
        let (sp, cp) = c.pitch.sin_cos();
        let (sr, cr) = c.roll.sin_cos();
        let fwd = [-sy * cp, sp, -cy * cp];
        let r0 = [cy, 0.0, -sy];
        let u0 = cross(r0, fwd);
        let mixv =
            |a: V3, x: f32, b: V3, y: f32| -> V3 { std::array::from_fn(|i| a[i] * x + b[i] * y) };
        let t = (c.fov_deg.clamp(20.0, 130.0).to_radians() / 2.0).tan();
        View {
            eye: c.pos,
            head: c.pos,
            right: mixv(r0, cr, u0, sr),
            up: mixv(u0, cr, r0, -sr),
            fwd,
            tan: [t * aspect, t],
            mirror: false,
            jitter: [0.0; 2],
            shift: 0.0,
        }
    }

    /// One eye's view, `half` metres to the right (< 0: left) of this one. Both look the same way, and
    /// their pictures are shifted so that they agree at `screen` metres.
    pub fn for_eye(mut self, half: f32, screen: f32) -> View {
        for (e, r) in self.eye.iter_mut().zip(self.right) {
            *e += r * half;
        }
        self.shift = half / (screen * self.tan[0]);
        self
    }

    /// Everything the picture is moved by.
    fn moved(&self) -> [f32; 2] {
        [self.jitter[0] + self.shift, self.jitter[1]]
    }

    /// The same view reflected in the plane y = 0.
    pub fn mirrored(mut self) -> View {
        for v in [
            &mut self.eye,
            &mut self.head,
            &mut self.right,
            &mut self.up,
            &mut self.fwd,
        ] {
            v[1] = -v[1];
        }
        self.mirror = !self.mirror;
        self.jitter = [0.0; 2];
        self
    }

    /// A key light's shadow camera.
    pub fn key(k: &KeyLight) -> View {
        let fwd = unit(sub(k.target, k.pos));
        let hint = if fwd[1].abs() > 0.95 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let right = unit(cross(fwd, hint));
        let t = k.cone.clamp(0.2, 1.2).tan();
        View {
            eye: k.pos,
            head: k.pos,
            right,
            up: cross(right, fwd),
            fwd,
            tan: [t, t],
            mirror: false,
            jitter: [0.0; 2],
            shift: 0.0,
        }
    }

    /// World → clip (column major). Reversed infinite depth: z/w = near / distance along `fwd`.
    pub fn view_proj(&self) -> M4 {
        let (r, u, f) = (self.right, self.up, self.fwd);
        let (x, y) = (1.0 / self.tan[0], 1.0 / self.tan[1]);
        let e = self.eye;
        let mut m = std::array::from_fn(|c| {
            if c < 3 {
                [r[c] * x, u[c] * y, 0.0, f[c]]
            } else {
                [-dot(r, e) * x, -dot(u, e) * y, NEAR, -dot(f, e)]
            }
        });
        let by = self.moved();
        if by != [0.0; 2] {
            for c in &mut m {
                c[0] += by[0] * c[3];
                c[1] += by[1] * c[3];
            }
        }
        m
    }

    /// The ray through the middle of the picture, 1 long along `fwd`: moved, it isn't quite `fwd`.
    fn middle(&self) -> V3 {
        let by = self.moved();
        if by == [0.0; 2] {
            return self.fwd;
        }
        let [x, y] = [0, 1].map(|i| by[i] * self.tan[i]);
        std::array::from_fn(|i| self.fwd[i] - self.right[i] * x - self.up[i] * y)
    }

    /// Clip → world: exact inverse of [`View::view_proj`].
    pub fn inv_view_proj(&self) -> M4 {
        // world = eye + r·(cx·tx) + u·(cy·ty) + f·cw, with cz = NEAR·w_world.
        let e = self.eye;
        [
            with(self.right.map(|v| v * self.tan[0]), 0.0),
            with(self.up.map(|v| v * self.tan[1]), 0.0),
            [e[0] / NEAR, e[1] / NEAR, e[2] / NEAR, 1.0 / NEAR],
            with(self.middle(), 0.0),
        ]
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PulseU {
    shape: [f32; 4],
    color: [f32; 4],
    flags: [u32; 4],
}

/// Mirrors `struct Frame` in frame.wgsl: only 16-byte aligned members.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct FrameUniform {
    view_proj: M4,
    inv_view_proj: M4,
    eye: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    cam_fwd: [f32; 4],
    size: [f32; 4],
    clock: [f32; 4],
    colors: [[f32; 4]; 4],
    ambient: [f32; 4],
    key_vp: [M4; NUM_KEYS],
    key_pos: [[f32; 4]; NUM_KEYS],
    key_dir: [[f32; 4]; NUM_KEYS],
    key_color: [[f32; 4]; NUM_KEYS],
    alcove_color: [[f32; 4]; NUM_ALCOVES],
    alcove_pos: [[f32; 4]; NUM_ALCOVES],
    alcove_facing: [[f32; 4]; NUM_ALCOVES],
    pulses: [PulseU; NUM_PULSES],
    skin: [f32; 4],
    skin2: [f32; 4],
    stone: [f32; 4],
    epicentre: [f32; 4],
    formation: [f32; 4],
    floor: [f32; 4],
    zones: [[f32; 4]; NUM_ZONES],
    world: [f32; 4],
    world2: [f32; 4],
    world3: [f32; 4],
    land: [f32; 4],
    land2: [f32; 4],
    land3: [f32; 4],
    bands: [[f32; 4]; 2],
    shocks: [[f32; 4]; LAND_SHOCKS],
    voices: [[f32; 4]; NUM_VOICES],
}

impl FrameUniform {
    /// Pack a state for `view`, drawn into a `size` (px) target.
    pub fn pack(s: &CathedralState, v: &VoiceFrame, view: &View, size: [u32; 2]) -> FrameUniform {
        let mut u = FrameUniform::zeroed();
        let (w, h) = (size[0].max(1) as f32, size[1].max(1) as f32);
        u.view_proj = view.view_proj();
        u.inv_view_proj = view.inv_view_proj();
        u.eye = with(view.eye, s.time);
        u.cam_right = with(view.right, view.tan[0]);
        u.cam_up = with(view.up, view.tan[1]);
        u.cam_fwd = with(view.middle(), f32::from(u8::from(view.mirror)));
        u.size = [w, h, 1.0 / w, 1.0 / h];
        u.clock = [s.beat_phase, s.bar_phase, s.exposure, s.haze];
        u.colors = s.colors.map(|c| with(c, 0.0));
        u.ambient = with(s.ambient, s.windows);
        for (i, k) in s.keys.iter().enumerate() {
            let kv = View::key(k);
            let cone = k.cone.clamp(0.2, 1.2);
            u.key_vp[i] = kv.view_proj();
            u.key_pos[i] = with(k.pos, cone.cos());
            u.key_dir[i] = with(kv.fwd, cone.tan());
            let on = k.color.iter().any(|&c| c > 1e-4);
            u.key_color[i] = with(k.color, f32::from(u8::from(on)));
        }
        for (i, a) in plan::alcoves().iter().enumerate() {
            let l = s.alcoves[i];
            u.alcove_color[i] = with(l.color.map(|c| c * l.level), l.level);
            u.alcove_pos[i] = with(a.lamp, a.radius);
            u.alcove_facing[i] = with(a.facing, 0.0);
        }
        for (o, p) in u.pulses.iter_mut().zip(&s.pulses) {
            o.shape = [p.head, p.width.max(0.01), p.level, p.lag];
            o.color = with(p.color, p.origin_z);
            o.flags = [p.zones, u32::from(p.down), 0, 0];
        }
        let k = &s.skin;
        u.skin = [k.a as u32 as f32, k.b as u32 as f32, k.mix, k.level];
        u.skin2 = [k.phase, k.hit, s.skeleton, s.lines];
        let b = &s.broken;
        u.stone = [s.veins, b.crack, b.jolt, b.drift];
        u.epicentre = with(b.epicentre, b.shock);
        let aside = view.shift * view.tan[0];
        u.formation = [b.formation as u32 as f32, b.turn, aside, 0.0];
        let f = &s.floor;
        u.floor = [f.sink, f.neon, f.dance, s.overlay];
        u.zones = b.zones.map(|z| [z.out, z.fall, z.float, z.gather]);
        let o = &s.world;
        u.world = [o.kind as u32 as f32, o.next as u32 as f32, o.mix, o.level];
        u.world2 = [o.reveal, o.phase, o.energy, o.bass];
        u.world3 = [o.treble, o.kick, o.snare, (o.strike % 4096) as f32];
        let l = &s.land;
        u.land = [l.a as u32 as f32, l.b as u32 as f32, l.mix, l.amount];
        u.land2 = [l.height, l.travel, l.hue, l.glow];
        u.land3 = [l.waves, l.wobble, 1.0, 1.0];
        u.bands = [0, 4].map(|k| std::array::from_fn(|i| l.bands[k + i]));
        u.shocks = l.shocks.map(|x| [x.radius, x.level, x.width, x.hue]);
        u.voices = v
            .voices
            .map(|x| [x.level, x.onset, x.presence, x.brightness]);
        u
    }
}

impl FrameUniform {
    /// The picture will be upscaled; `ratio` = its size to the finished one's. Finer versions of the materials:
    /// as fine as the full size deserves, and one step more, because the upscaler gathers detail over time.
    /// Points and thin beams as thin as they would be there.
    pub fn sharpen(&mut self, ratio: f32) {
        self.land3[2] = 0.5 * ratio;
        self.land3[3] = ratio;
    }
}

/// The `@group(0)` layout, and the buffers behind it for one view.
pub struct FrameLayout {
    /// Use this as group 0 of every pipeline.
    pub layout: wgpu::BindGroupLayout,
    waves: wgpu::Buffer,
}

/// One view's bind group.
pub struct FrameBind {
    /// Set as group 0.
    pub group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
}

impl FrameLayout {
    /// Create the layout and the shared voice buffer.
    pub fn new(device: &wgpu::Device) -> FrameLayout {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::all(),
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        FrameLayout {
            layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("cathedral frame"),
                entries: &[
                    entry(0, wgpu::BufferBindingType::Uniform),
                    entry(1, wgpu::BufferBindingType::Storage { read_only: true }),
                ],
            }),
            waves: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("voice waves"),
                size: (NUM_VOICES * VOICE_WAVE_LEN * 8) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        }
    }

    /// Buffers for one view.
    pub fn bind(&self, device: &wgpu::Device) -> FrameBind {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame uniform"),
            size: size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        FrameBind {
            group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("frame"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.waves.as_entire_binding(),
                    },
                ],
            }),
            buffer,
        }
    }

    /// Upload the voices' waves (once per frame, for every view).
    pub fn write_waves(&self, queue: &wgpu::Queue, v: &VoiceFrame) {
        let mut data = Vec::with_capacity(NUM_VOICES * VOICE_WAVE_LEN);
        for (l, r) in v.left.iter().zip(&v.right) {
            data.extend(l.iter().zip(r).map(|(&l, &r)| [l, r]));
        }
        queue.write_buffer(&self.waves, 0, bytemuck::cast_slice(&data));
    }
}

impl FrameBind {
    /// Upload this view's uniform.
    pub fn write(&self, queue: &wgpu::Queue, u: &FrameUniform) {
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(u));
    }
}

/// Compile `frame.wgsl` + `parts` into one module.
pub fn shader(device: &wgpu::Device, label: &str, parts: &[&str]) -> wgpu::ShaderModule {
    let mut src = String::from(FRAME_WGSL);
    for p in parts {
        src.push('\n');
        src.push_str(p);
    }
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mul(m: &M4, v: [f32; 4]) -> [f32; 4] {
        std::array::from_fn(|r| (0..4).map(|c| m[c][r] * v[c]).sum())
    }

    #[test]
    fn projection_round_trips_and_faces_the_altar() {
        let mut s = CathedralState::default();
        let c = View::camera(&s, 1.5);
        assert!(c.fwd[2] < -0.9 && c.right[0] > 0.99 && c.up[1] > 0.9);
        s.camera.yaw = 0.7;
        s.camera.pitch = -0.4;
        s.camera.roll = 0.2;
        let moved = View {
            jitter: [0.01, -0.02],
            ..View::camera(&s, 1.5)
        };
        let still = View::camera(&s, 1.5);
        let p = [
            still.eye[0] + still.fwd[0],
            still.eye[1] + still.fwd[1],
            still.eye[2] + still.fwd[2],
            1.0,
        ];
        let (a, b) = (mul(&still.view_proj(), p), mul(&moved.view_proj(), p));
        assert!((b[0] / b[3] - a[0] / a[3] - 0.01).abs() < 1e-5);
        assert!((b[1] / b[3] - a[1] / a[3] + 0.02).abs() < 1e-5);
        for v in [still, still.mirrored(), moved] {
            let p = [
                v.eye[0] + v.fwd[0] * 9.0 + v.up[0],
                v.eye[1] + v.fwd[1] * 9.0 + v.up[1],
                v.eye[2] + v.fwd[2] * 9.0 + v.up[2],
                1.0,
            ];
            let c = mul(&v.view_proj(), p);
            assert!(
                c[1] > 0.0 && (c[0] / c[3] - v.jitter[0]).abs() < 1e-3,
                "above the centre"
            );
            assert!((c[2] / c[3] - NEAR / 9.0).abs() < 1e-5);
            let q = mul(&v.inv_view_proj(), c);
            for i in 0..3 {
                assert!((q[i] / q[3] - p[i]).abs() < 1e-2, "{q:?} {p:?}");
            }
        }
    }
}
