// Beam: each segment is an analytic Gaussian spot swept at constant speed from a to b.
// Every segment carries the energy of one equal time slice, and the light is spread over the
// segment's length, so intensity = energy / max(len, eps): fast swings are faint, slow parts blaze.
// Light goes additively into two phosphor accumulators (MRT): fast (tinted flash) and slow (trail).

// Near halo: the visible fringe right around the beam. The wide glow comes from the bloom chain.
const HALO_SIGMA: f32 = 3.0;      // x beam sigma
const HALO_GAIN: f32 = 0.10;
// How much the fast component shifts toward the palette's flash tint (P7-style blue-white flash).
const FLASH_TINT: f32 = 0.3;

struct SegIn {
    @location(0) ab: vec4<f32>,            // a.xy, b.xy in target px
    @location(1) color_width: vec4<f32>,   // rgb = colour * energy, a = width multiplier
};

struct BeamVary {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,            // (along, across) relative to a, px
    @location(1) len_sigma: vec2<f32>,
    @location(2) color: vec3<f32>,
};

@vertex
fn vs_beam(@builtin(vertex_index) vi: u32, s: SegIn) -> BeamVary {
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
    let sigma = F.beam_sigma * s.color_width.a;
    let r = 3.0 * HALO_SIGMA * sigma;
    let k = corners[vi];
    let u = select(-r, len + r, k.x > 0.0);
    let v = k.y * r;
    let p = a + dir * u + n * v;
    var out: BeamVary;
    out.clip = vec4(p.x * F.inv_size.x * 2.0 - 1.0, 1.0 - p.y * F.inv_size.y * 2.0, 0.0, 1.0);
    out.uv = vec2(u, v);
    out.len_sigma = vec2(len, sigma);
    out.color = s.color_width.rgb;
    return out;
}

// Abramowitz & Stegun 7.1.26, |error| < 1.5e-7.
fn erf_approx(x: f32) -> f32 {
    let ax = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let poly = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;
    return sign(x) * (1.0 - poly * exp(-ax * ax));
}

// Gaussian spot (peak 1) swept along [0, len]: integral along the path, Gaussian across.
// Divided by max(len, eps): a segment's light is spread over its length (k / max(seg_len, eps)).
fn swept(uv: vec2<f32>, len: f32, sigma: f32) -> f32 {
    let k = 0.70710678 / sigma;
    let along = 0.5 * (erf_approx((len - uv.x) * k) + erf_approx(uv.x * k));
    let across = exp(-0.5 * uv.y * uv.y / (sigma * sigma));
    return across * along / max(len, F.min_seg);
}

struct Phosphors {
    @location(0) fast: vec4<f32>,
    @location(1) slow: vec4<f32>,
};

@fragment
fn fs_beam(in: BeamVary) -> Phosphors {
    let len = in.len_sigma.x;
    let sigma = in.len_sigma.y;
    let e = swept(in.uv, len, sigma) + HALO_GAIN * swept(in.uv, len, sigma * HALO_SIGMA);
    let light = in.color * e;
    let tinted = mix(light, F.flash_tint.rgb * max3(light), FLASH_TINT);
    // Deposits are scaled by (1 - decay) so a steady trace settles at the same brightness whatever
    // the time constants: tau only changes how long trails last.
    var out: Phosphors;
    out.fast = vec4(tinted * (1.0 - F.slow_mix) * (1.0 - F.decay_fast), 0.0);
    out.slow = vec4(light * F.slow_mix * (1.0 - F.decay_slow), 0.0);
    return out;
}
