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
    shrink: vec4<f32>, // size, how much has crumbled (< 0 = nothing), role (osc_cathedral::crumble::Role)
}
struct Seg {
    a: vec4<f32>, // module space, flow
    b: vec4<f32>,
}
struct Scene {
    eye: vec4<f32>,         // the walker's eye, 1 = the mirror texture is live
    world_light: vec4<f32>, // rgb, how open the building is
    counts: vec4<u32>,      // pulses in use, detail 0..2, 1 = stone breaks along its joints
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

// When this spot crumbles as its zone breaks up, 0 first .. 1 last: `crumble::field` in osc-cathedral plus
// the grain of the break. Gone where crumble_at < poses[].shrink.y.
fn crumble_at(rest: vec3<f32>, zone: u32, role: f32) -> f32 {
    let n = 0.5 + 0.25 * sin(rest.x * 0.61 + 1.7 * sin(rest.z * 0.23 + 0.5))
        + 0.25 * sin(rest.z * 0.53 + rest.y * 0.41 + 1.3 * sin(rest.x * 0.37));
    var f: f32;
    if role > 1.5 {
        f = 0.08 + 0.84 * (0.35 * n + 0.65 * (1.0 - clamp(rest.y / 26.0, 0.0, 1.0)));
    } else {
        let from_z = select(0.0, -55.0, zone == 7u);
        let v = abs(2.0 * fract((from_z - rest.z) / 7.0) - 1.0);
        let u = min(abs(rest.x) / 6.5, 1.0);
        var middle = 0.5;
        if zone == 0u || (zone == 7u && rest.y > 20.0 && rest.z > -69.0) {
            middle = min(min(abs(u - v), 1.0 - max(u, v)) * 2.5, 1.0);
        } else if zone == 1u || zone == 2u {
            middle = min((1.0 - v) * 1.3, 1.0);
        }
        f = 0.10 + 0.80 * (0.5 * n + 0.5 * (1.0 - middle));
    }
    // Lumps the size of a hand and of a head, and a crack running here and there.
    let broad = textureSampleLevel(cells_tex, repeat_samp, rest * 0.11, 0.0);
    let grain = textureSampleLevel(grain_tex, repeat_samp, rest * 0.55, 0.0).a;
    f += (broad.a - 0.5) * 0.30 + (grain - 0.5) * 0.12 - 0.10 * (1.0 - smoothstep(0.0, 0.12, broad.r));
    if S.counts.z == 1u {
        // It breaks brick by brick: each holds on for its own time, and splits unevenly.
        let row = floor(rest.y / 0.62);
        let shift = 0.31 * (row - 2.0 * floor(row * 0.5));
        let brick = vec3<f32>(floor((rest.x + shift) / 0.62), row, floor((rest.z + shift) / 0.62));
        f += (hash31(brick + 61.0) - 0.5) * 0.26 + (grain - 0.5) * 0.10;
        // Never quite gone at 1, never open at 0.
        return clamp(f, 0.012, 0.99);
    }
    return clamp(f, 0.0, 1.0);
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
