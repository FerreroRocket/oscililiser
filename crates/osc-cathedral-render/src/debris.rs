//! What comes off the stone when it breaks: bricks, grit and dust (new look only).
//!
//! Every stone that lets go sheds a few chunks and perhaps a puff of dust from its own surface, and stone
//! that is only crumbling trickles. They go into two rings of instances with a birth time; the shaders
//! (debris.wgsl, dust.wgsl) do the flying. Deterministic for the same sequence of states.

use crate::flight::{EYE_CLEAR, Pose};
use bytemuck::{Pod, Zeroable};
use osc_cathedral::Model;
use osc_core::cathedral::{Break, CathedralState};

/// One chunk or puff, 48 bytes.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Bit {
    pos: [f32; 3],
    born: f32,
    vel: [f32; 3],
    size: f32,
    seed: f32,
    life: f32,
    thick: f32,
    pad: f32,
}

/// Points kept of each module's surface.
const SPOTS: usize = 24;

/// How many of one kind may be about, and may still come.
struct Ring {
    bits: Vec<Bit>,
    next: usize,
    /// Tokens: a burst may use up a good part of the ring at once, then it trickles.
    ready: f32,
    buffer: wgpu::Buffer,
    dirty: bool,
}

impl Ring {
    fn new(device: &wgpu::Device, label: &str, n: usize) -> Ring {
        Ring {
            bits: vec![Bit::default(); n],
            next: 0,
            ready: 0.0,
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (n * size_of::<Bit>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            dirty: true,
        }
    }

    fn refill(&mut self, dt: f32, life: f32) {
        let n = self.bits.len() as f32;
        self.ready = (self.ready + dt * n / life).min(n * 0.55);
    }

    fn push(&mut self, b: Bit) {
        if self.ready < 1.0 {
            return;
        }
        self.ready -= 1.0;
        self.bits[self.next] = b;
        self.next = (self.next + 1) % self.bits.len();
        self.dirty = true;
    }

    fn clear(&mut self) {
        self.bits.fill(Bit::default());
        self.dirty = true;
    }

    fn live(&self, t: f32) -> bool {
        self.bits
            .iter()
            .any(|b| b.size > 0.0 && t - b.born <= b.life)
    }

    fn upload(&mut self, queue: &wgpu::Queue) {
        if self.dirty {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.bits));
            self.dirty = false;
        }
    }
}

/// What it needs to know of the church.
#[derive(Clone)]
pub struct Shape {
    /// By module.
    spots: Vec<[[f32; 3]; SPOTS]>,
    /// By stone: module, scale, bounding radius.
    stones: Vec<(u32, [f32; 3], f32)>,
}

/// See the module.
pub struct Debris {
    chunks: Ring,
    puffs: Ring,
    shape: Shape,
    was: Vec<f32>,
    time: Option<f32>,
    rng: u32,
    /// Something is in the air.
    pub live: [bool; 2],
}

/// Instances for both pipelines.
pub const BUFFERS: [Option<wgpu::VertexBufferLayout<'static>>; 1] =
    [Some(wgpu::VertexBufferLayout {
        array_stride: size_of::<Bit>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
    })];

fn turn(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let t = [
        2.0 * (y * v[2] - z * v[1]),
        2.0 * (z * v[0] - x * v[2]),
        2.0 * (x * v[1] - y * v[0]),
    ];
    [
        v[0] + w * t[0] + y * t[2] - z * t[1],
        v[1] + w * t[1] + z * t[0] - x * t[2],
        v[2] + w * t[2] + x * t[1] - y * t[0],
    ]
}

impl Shape {
    /// Pick the spots.
    pub fn new(model: &Model) -> Shape {
        let mut stones = vec![(0, [1.0; 3], 0.0); model.pieces.len()];
        let mut spots = Vec::with_capacity(model.modules.len());
        for (m, module) in model.modules.iter().enumerate() {
            let n = module.index_count as usize;
            spots.push(std::array::from_fn(|k| {
                // Middles of triangles spread over the mesh.
                let tri = (n / 3 * k / SPOTS) * 3 + module.first_index as usize;
                let mut mid = [0.0; 3];
                if n >= 3 {
                    for i in &model.indices[tri..tri + 3] {
                        let p = model.vertices[*i as usize].pos;
                        (0..3).for_each(|c| mid[c] += p[c] / 3.0);
                    }
                }
                mid
            }));
            let first = module.first_piece as usize;
            for i in first..first + module.piece_count as usize {
                let p = &model.pieces[i];
                let big = p.scale.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                stones[i] = (m as u32, p.scale, module.radius * big);
            }
        }
        Shape { spots, stones }
    }
}

impl Debris {
    /// `chunks` and `puffs` = most of each at a time.
    pub fn new(device: &wgpu::Device, shape: Shape, [chunks, puffs]: [usize; 2]) -> Debris {
        Debris {
            chunks: Ring::new(device, "chunks", chunks),
            puffs: Ring::new(device, "dust", puffs),
            was: vec![0.0; shape.stones.len()],
            shape,
            time: None,
            rng: 0x9E37_79B9,
            live: [false; 2],
        }
    }

    fn rnd(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / 16_777_216.0
    }

    /// Shed what the new `poses` break loose.
    pub fn update(&mut self, queue: &wgpu::Queue, s: &CathedralState, poses: &[Pose]) {
        let t = s.time;
        let dt = t - self.time.unwrap_or(f32::NEG_INFINITY);
        self.time = Some(t);
        if !(0.0..0.5).contains(&dt) {
            // A cut: nothing breaks, what flew is gone.
            self.chunks.clear();
            self.puffs.clear();
            (self.chunks.ready, self.puffs.ready) = (1e3, 1e2);
            for (w, p) in self.was.iter_mut().zip(poses) {
                *w = p.loose;
            }
        } else if dt > 0.0 && s.broken.heavy && s.skeleton < 0.5 {
            self.chunks.refill(dt, 4.0);
            self.puffs.refill(dt, 6.0);
            let n = poses.len();
            // Start anywhere, so that no part of the church uses up the budget first.
            let first = (self.rnd() * n as f32) as usize;
            for k in 0..n {
                let i = (first + k * 7) % n;
                self.stone(i, &poses[i], &s.broken, s.camera.pos, t, dt);
            }
        } else {
            for (w, p) in self.was.iter_mut().zip(poses) {
                *w = p.loose;
            }
        }
        self.chunks.upload(queue);
        self.puffs.upload(queue);
        self.live = [self.chunks.live(t), self.puffs.live(t)];
    }

    fn stone(&mut self, i: usize, p: &Pose, b: &Break, eye: [f32; 3], t: f32, dt: f32) {
        let was = std::mem::replace(&mut self.was[i], p.loose);
        let (module, scale, radius) = self.shape.stones[i];
        let parted = was < 0.02 && p.loose >= 0.02;
        let crumbling = p.worn > 0.0 && p.loose < 0.35;
        // Pews and the floor (role 0) are no masonry: they only move.
        if !parted && !crumbling || p.shrink < 0.3 || p.role < 0.5 {
            return;
        }
        let far = (0..3)
            .map(|c| (p.pos[c] - eye[c]).powi(2))
            .sum::<f32>()
            .sqrt();
        // Nothing pops up in the visitor's face either.
        if !(EYE_CLEAR..70.0).contains(&far) {
            return;
        }
        let near = (22.0 / far.max(1.0)).min(1.0);
        let (chunks, puff) = if parted {
            ((1.5 + 3.5 * radius).min(11.0) * near, 0.9 * near)
        } else {
            // Grit running out of the cracks.
            (1.3 * dt * near, 0.22 * dt * near)
        };
        let mut count = chunks as u32 + u32::from(self.rnd() < chunks.fract());
        let blast = if parted { b.blast } else { 0.0 };
        while count > 0 {
            count -= 1;
            let at = self.spot(module, scale, p);
            let vel = self.throw(at, b, 7.0 * blast, 0.7);
            // Mostly grit, now and then a whole brick.
            let r = self.rnd();
            let size = if parted && r > 0.80 {
                0.22 + 1.6 * (r - 0.80)
            } else {
                0.035 + 0.13 * r * r
            };
            let bit = Bit {
                pos: at,
                born: t,
                vel,
                size,
                seed: self.rnd(),
                life: 3.0 + 2.5 * self.rnd(),
                ..Bit::default()
            };
            self.chunks.push(bit);
        }
        if self.rnd() < puff {
            let at = self.spot(module, scale, p);
            let bit = Bit {
                pos: at,
                born: t,
                vel: self.throw(at, b, 9.0 * blast, 0.5),
                size: (1.6 + 0.8 * radius.min(4.0))
                    * (0.7 + 0.8 * self.rnd())
                    * (1.0 + 0.5 * blast),
                seed: self.rnd(),
                life: 4.5 + 4.0 * self.rnd(),
                thick: if parted { 0.55 } else { 0.35 },
                ..Bit::default()
            };
            self.puffs.push(bit);
        }
    }

    /// Somewhere on the stone's surface.
    fn spot(&mut self, module: u32, scale: [f32; 3], p: &Pose) -> [f32; 3] {
        let k = (self.rnd() * SPOTS as f32) as usize % SPOTS;
        let v = self.shape.spots[module as usize][k];
        let v = turn(p.quat, std::array::from_fn(|c| v[c] * scale[c] * p.shrink));
        std::array::from_fn(|c| p.pos[c] + v[c])
    }

    /// Away from the blast at up to `speed`, plus a little of anything.
    fn throw(&mut self, at: [f32; 3], b: &Break, speed: f32, any: f32) -> [f32; 3] {
        let d: [f32; 3] = std::array::from_fn(|c| at[c] - b.epicentre[c]);
        let l = d.iter().map(|x| x * x).sum::<f32>().sqrt().max(1.0);
        let k = speed * (0.35 + 0.65 * self.rnd());
        std::array::from_fn(|c| d[c] / l * k + (self.rnd() - 0.5) * 2.0 * (any + 0.35 * k))
    }

    /// Draw the chunks (0) or the dust (1); pipeline and groups are set.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, which: usize) {
        let (ring, vertices) = if which == 0 {
            (&self.chunks, 36)
        } else {
            (&self.puffs, 4)
        };
        pass.set_vertex_buffer(0, ring.buffer.slice(..));
        pass.draw(0..vertices, 0..ring.bits.len() as u32);
    }
}
