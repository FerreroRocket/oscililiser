// Phase 0 spike shader: analytic Gaussian beam segments accumulated additively in HDR,
// exponential phosphor decay, then a tonemap to the swapchain. Throwaway; Phase 5 replaces it.

struct Globals {
    viewport: vec2<f32>,   // render target size, px
    origin: vec2<f32>,     // where this target's top-left sits in segment space, px
    color: vec4<f32>,      // beam colour, linear
    core_sigma: f32,       // px
    halo_sigma: f32,       // px
    halo_gain: f32,
    decay: f32,            // fraction of last frame's light kept (phosphor persistence)
    premul: f32,           // 1 = premultiplied-alpha output (transparent overlay), 0 = opaque
    encode_srgb: f32,      // 1 = target is a non-sRGB format, encode in shader
    exposure: f32,
    _pad: f32,
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var hdr: texture_2d<f32>;

// ---------------------------------------------------------------- beam segments
struct SegIn {
    @location(0) ab: vec4<f32>,   // a.xy, b.xy in segment space (px)
    @location(1) energy: f32,     // light deposited by this segment
};

struct BeamOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,         // (along, across) relative to a, px
    @location(1) len_energy: vec2<f32>,
};

@vertex
fn vs_beam(@builtin(vertex_index) vi: u32, s: SegIn) -> BeamOut {
    var corners = array<vec2<f32>, 6>(
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0),
    );
    let a = s.ab.xy;
    let b = s.ab.zw;
    let d = b - a;
    let len = length(d);
    let dir = select(vec2(1.0, 0.0), d / len, len > 1e-4);
    let n = vec2(-dir.y, dir.x);
    let r = 3.0 * max(g.halo_sigma, g.core_sigma);
    let k = corners[vi];
    let u = select(-r, len + r, k.x > 0.0);
    let v = k.y * r;
    let p = a + dir * u + n * v - g.origin;
    var out: BeamOut;
    out.clip = vec4(p.x / g.viewport.x * 2.0 - 1.0, 1.0 - p.y / g.viewport.y * 2.0, 0.0, 1.0);
    out.uv = vec2(u, v);
    out.len_energy = vec2(len, s.energy);
    return out;
}

// Abramowitz & Stegun 7.1.26, |error| < 1.5e-7.
fn erf_approx(x: f32) -> f32 {
    let ax = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let poly = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;
    return sign(x) * (1.0 - poly * exp(-ax * ax));
}

// A Gaussian spot swept at constant speed from a to b, per unit energy. Adjacent segments
// tile seamlessly (no beads at joints), and since every segment carries the same energy,
// brightness ends up proportional to 1/speed: fast swings are faint, turning points blaze.
fn swept(uv: vec2<f32>, len: f32, sigma: f32) -> f32 {
    let k = 0.70710678 / sigma;
    let along = 0.5 * (erf_approx((len - uv.x) * k) + erf_approx(uv.x * k));
    let across = exp(-0.5 * uv.y * uv.y / (sigma * sigma));
    return across * along / max(len, 0.01);
}

@fragment
fn fs_beam(in: BeamOut) -> @location(0) vec4<f32> {
    let len = in.len_energy.x;
    let e = in.len_energy.y * (swept(in.uv, len, g.core_sigma) + g.halo_gain * swept(in.uv, len, g.halo_sigma));
    return vec4(g.color.rgb * e, e);
}

// ---------------------------------------------------------------- fullscreen passes
struct FsOut {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> FsOut {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    var out: FsOut;
    out.clip = vec4(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

// Blend state is (src: Zero, dst: OneMinusSrcAlpha), so this scales the HDR buffer by `decay`.
@fragment
fn fs_decay() -> @location(0) vec4<f32> {
    return vec4(0.0, 0.0, 0.0, 1.0 - g.decay);
}

fn srgb_encode(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3(0.0031308));
}

@fragment
fn fs_tonemap(in: FsOut) -> @location(0) vec4<f32> {
    let light = textureLoad(hdr, vec2<i32>(in.clip.xy), 0).rgb * g.exposure;
    // Very hot spots bleed toward white, like an overdriven phosphor.
    let hot = max(max(light.r, light.g), light.b);
    let boosted = light + vec3(max(hot - 1.0, 0.0) * 0.5);
    var c = vec3(1.0) - exp(-boosted);
    if (g.encode_srgb > 0.5) {
        c = srgb_encode(c);
    }
    // Premultiplied: light over a transparent background is its own coverage, so alpha is
    // the brightest channel (colour never exceeds alpha). Opaque: alpha 1 over black.
    let alpha = select(1.0, clamp(max(max(c.r, c.g), c.b), 0.0, 1.0), g.premul > 0.5);
    return vec4(c, alpha);
}
