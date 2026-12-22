// Group 1: the church. Stones fly on the CPU (src/flight.rs); every pass reads the same poses.

struct Piece {
    pos: vec4<f32>,   // rest place, seed
    quat: vec4<f32>,
    scale: vec4<f32>, // xyz, flow base
    flow_scale: f32,
    zone: u32,
    lamps0: u32,      // 8 lamp indices, one byte each, 255 = none
    lamps1: u32,
}
struct Pose {
    pos: vec4<f32>,  // xyz, how loose (0 home .. 1)
    quat: vec4<f32>,
    shrink: vec4<f32>, // x
}
struct Seg {
    a: vec4<f32>, // module space, flow
    b: vec4<f32>,
}
struct Scene {
    eye: vec4<f32>,         // the walker's eye, 1 = the mirror texture is live
    world_light: vec4<f32>, // rgb, how open the building is
    counts: vec4<u32>,      // pulses in use, detail 0..2
    pulses: array<vec4<u32>, 6>,
    niche: array<vec4<f32>, 9>, // by alcove: 1 = its walls still stand
}
@group(1) @binding(0) var<storage, read> pieces: array<Piece>;
@group(1) @binding(1) var<storage, read> poses: array<Pose>;
@group(1) @binding(2) var<storage, read> segs: array<Seg>;
@group(1) @binding(3) var<uniform> S: Scene;
@group(1) @binding(4) var grain_tex: texture_3d<f32>; // gradient, value
@group(1) @binding(5) var cells_tex: texture_3d<f32>; // border distance (coarse, fine), ridges, broad noise
@group(1) @binding(6) var repeat_samp: sampler;

const ZONE_FLOOR: u32 = 10u;

struct Placed {
    now: vec3<f32>,
    rest: vec3<f32>,
}
fn place(i: u32, local: vec3<f32>) -> Placed {
    let v = pieces[i].scale.xyz * local;
    var o: Placed;
    o.now = poses[i].pos.xyz + quat_rotate(poses[i].quat, v * poses[i].shrink.x);
    o.rest = pieces[i].pos.xyz + quat_rotate(pieces[i].quat, v);
    return o;
}

// When this spot dissolves as `skeleton` goes 0 -> 1: a noisy front creeping in from the west and down
// from the vault. Gone where dissolve_at < skeleton.
fn dissolve_at(rest: vec3<f32>) -> f32 {
    let broad = textureSampleLevel(cells_tex, repeat_samp, rest * 0.021, 0.0).a;
    let fine = textureSampleLevel(grain_tex, repeat_samp, rest * 0.16, 0.0).a;
    let sweep = clamp((-rest.z * 0.6 + (28.0 - rest.y)) / 75.0, 0.0, 1.0);
    return 0.03 + 0.94 * clamp(broad * 0.70 + fine * 0.10 + 0.08 + (sweep - 0.5) * 0.8, 0.0, 1.0);
}

// The travelling pulses at a spot: comets with a sharp head. `soften` widens the head (m).
fn pulse_light(flow: f32, z: f32, zone: u32, soften: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < S.counts.x; k++) {
        let i = S.pulses[k / 4u][k % 4u];
        let p = F.pulses[i];
        if ((p.flags.x >> zone) & 1u) == 0u { continue; }
        let late = p.shape.w * abs(z - p.color.w);
        var behind = p.shape.x - late - flow;
        if p.flags.y == 1u { behind = flow - p.shape.x - late; }
        let w = max(p.shape.y, 0.1);
        let head = smoothstep(-soften, 0.0, behind);
        let tail = exp(-max(behind, 0.0) * 2.2 / w);
        // The very front burns hotter.
        let tip = exp(-max(behind, 0.0) * 9.0 / w) * 1.2;
        sum += p.color.rgb * (p.shape.z * head * (tail + tip));
    }
    return sum;
}
