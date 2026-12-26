// Shared by every Cathedral shader (prepended in Rust, see src/frame.rs: `FrameUniform` must match).
// Metres, linear RGB, +Y up, altar towards -Z. Depth is reversed and infinite: 1 at the near plane, 0 at
// infinity (compare Greater, clear 0).

const PI: f32 = 3.14159265;
const TAU: f32 = 6.2831853;
const NUM_ALCOVES: u32 = 36u;
const NUM_PULSES: u32 = 24u;
const VOICE_LEN: u32 = 512u;

struct Pulse {
    shape: vec4<f32>, // head (m), tail width (m), level, lag (m per m of z)
    color: vec4<f32>, // rgb, origin z
    flags: vec4<u32>, // zone bits, 1 = runs down, 0, 0
}

struct Frame {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,       // xyz, time (s)
    cam_right: vec4<f32>, // unit, tan(half horizontal fov)
    cam_up: vec4<f32>,    // unit, tan(half vertical fov)
    cam_fwd: vec4<f32>,   // unit, 1 = this is the mirrored (floor reflection) view
    size: vec4<f32>,      // target width, height (px), 1/width, 1/height
    clock: vec4<f32>,     // beat phase, bar phase, exposure, haze
    colors: array<vec4<f32>, 4>, // theme: main, accent, deep, spark
    ambient: vec4<f32>,   // rgb, windows level
    key_vp: array<mat4x4<f32>, 2>, // shadow map projections (reversed z too)
    key_pos: array<vec4<f32>, 2>,  // xyz, cos(cone)
    key_dir: array<vec4<f32>, 2>,  // unit, towards the target; w = tan(cone)
    key_color: array<vec4<f32>, 2>, // rgb x intensity; w = 1 when on
    alcove_color: array<vec4<f32>, 36>, // rgb x level, level
    alcove_pos: array<vec4<f32>, 36>,   // lamp xyz, reach (m)
    alcove_facing: array<vec4<f32>, 36>, // unit out of the alcove, 0
    pulses: array<Pulse, 24>,
    skin: vec4<f32>,      // kind a, kind b, mix, level  (osc_core::cathedral::Skin)
    skin2: vec4<f32>,     // phase, hit, skeleton, lines
    stone: vec4<f32>,     // veins, crack, jolt, drift (s)
    epicentre: vec4<f32>, // xyz, shock radius (m)
    formation: vec4<f32>, // kind, turn, how far cam_fwd is off to the left (one eye of a 3D picture), 0
    floor: vec4<f32>,     // sink, neon, dance (osc_core::cathedral::FloorShow), neon over the stone
    zones: array<vec4<f32>, 12>, // out, fall, float, gather
    world: vec4<f32>,     // kind, next, mix, level  (osc_core::cathedral::World)
    world2: vec4<f32>,    // reveal, phase (s), energy, bass
    world3: vec4<f32>,    // treble, kick, snare, strike count
    land: vec4<f32>,      // shape, next, mix, amount (osc_core::cathedral::LandShow)
    land2: vec4<f32>,     // height, travel (s), hue (turns), glow
    land3: vec4<f32>,     // the user's share of the hills' height, of the buildings' movement, gradients of the materials x this,
                          // a pixel of the finished picture in pixels of this one (< 1 when it is upscaled)
    bands: array<vec4<f32>, 2>, // the music, low to high
    shocks: array<vec4<f32>, 4>, // radius (m), level, width (m), hue
    voices: array<vec4<f32>, 7>, // level, onset, presence, brightness (order: osc_core::VoiceKind)
}

@group(0) @binding(0) var<uniform> F: Frame;
// Each voice's stereo wave, oldest first, about -1..1: waves[voice * VOICE_LEN + i].
@group(0) @binding(1) var<storage, read> waves: array<vec2<f32>>;

fn hash11(p: f32) -> f32 {
    var x = fract(p * 0.1031);
    x *= x + 33.33;
    x *= x + x;
    return fract(x);
}
fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
fn hash31(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.1031);
    q += dot(q, q.zyx + 31.32);
    return fract((q.x + q.y) * q.z);
}
fn hash33(p: vec3<f32>) -> vec3<f32> {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.xxy + q.yxx) * q.zyx);
}
fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash31(i), hash31(i + vec3<f32>(1.0, 0.0, 0.0)), u.x);
    let b = mix(hash31(i + vec3<f32>(0.0, 1.0, 0.0)), hash31(i + vec3<f32>(1.0, 1.0, 0.0)), u.x);
    let c = mix(hash31(i + vec3<f32>(0.0, 0.0, 1.0)), hash31(i + vec3<f32>(1.0, 0.0, 1.0)), u.x);
    let d = mix(hash31(i + vec3<f32>(0.0, 1.0, 1.0)), hash31(i + vec3<f32>(1.0, 1.0, 1.0)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}
fn fbm3(p: vec3<f32>, octaves: i32) -> f32 {
    var s = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < octaves; i++) {
        s += a * noise3(q);
        q = q * 2.03 + vec3<f32>(17.1, 9.2, 5.7);
        a *= 0.5;
    }
    return s;
}
fn quat_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}
fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Full-screen triangle: position for vertex_index 0..3 (z = 0: the far plane), and its uv (0,0 top left).
fn fullscreen(i: u32) -> vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
// World-space view ray (unit) through a clip-space xy.
fn view_ray(ndc: vec2<f32>) -> vec3<f32> {
    return normalize(F.cam_fwd.xyz + F.cam_right.xyz * F.cam_right.w * ndc.x + F.cam_up.xyz * F.cam_up.w * ndc.y);
}

// (1 - x)^k for a falloff such as a rim light. `x` is often a dot product that rounding took just past 1,
// and the power of a negative number is undefined (NaN on some GPUs).
fn falloff(x: f32, k: f32) -> f32 {
    return pow(clamp(1.0 - x, 0.0, 1.0), k);
}
// 0..1 wave, safe as the base of a power for the same reason.
fn unit(x: f32) -> f32 {
    return clamp(0.5 + 0.5 * x, 0.0, 1.0);
}
