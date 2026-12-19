// Beam: each segment is an analytic Gaussian spot swept at constant speed from a to b.
// Every segment carries the energy of one equal time slice, and the light is spread over the
// segment's length, so intensity = energy / max(len, eps): fast swings are faint, slow parts blaze.
// Light goes additively into two phosphor accumulators (MRT): fast (tinted flash) and slow (trail).
//
// Pool mode (width < 0): a soft round pool of stage light (spotlights). Then `a` is the centre,
// `b.x` the pool radius in px, `b.y` the vertical squash (1 = round), and the colour is the *peak*
// light (no length division). Same phosphor path, so pools glow, persist and bloom like beams.

// Near halo: the visible fringe right around the beam. The wide glow comes from the bloom chain.
const HALO_SIGMA: f32 = 3.0;      // x beam sigma
const HALO_GAIN: f32 = 0.10;
// How much the fast component shifts toward the palette's flash tint (P7-style blue-white flash).
const FLASH_TINT: f32 = 0.3;
// Pool profile, in units of the pool radius R: flat-topped core, a slightly brighter lens rim,
// a hot centre and a wide scattered halo (light in haze / on the glass).
const POOL_EXTENT: f32 = 3.2;     // quad half-size, x R
const POOL_RIM: f32 = 0.30;
const POOL_HOT: f32 = 0.8;
const POOL_HALO: f32 = 0.07;
const POOL_HALO_SIGMA: f32 = 1.4;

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
    var out: BeamVary;
    let k = corners[vi];
    if (s.color_width.a < 0.0) {
        // pool: a = centre, b = (radius px, squash)
        let r = max(s.ab.z, 0.5);
        let squash = clamp(s.ab.w, 0.2, 5.0);
        let p = s.ab.xy + k * POOL_EXTENT * r * vec2(1.0, squash);
        out.clip = vec4(p.x * F.inv_size.x * 2.0 - 1.0, 1.0 - p.y * F.inv_size.y * 2.0, 0.0, 1.0);
        out.uv = k * POOL_EXTENT;
        out.len_sigma = vec2(r, -1.0);
        out.color = s.color_width.rgb;
        return out;
    }
    let a = s.ab.xy;
    let b = s.ab.zw;
    let d = b - a;
    let len = length(d);
    let dir = select(vec2(1.0, 0.0), d / len, len > 1e-4);
    let n = vec2(-dir.y, dir.x);
    let sigma = F.beam_sigma * s.color_width.a;
    let r = 3.0 * HALO_SIGMA * sigma;
    let u = select(-r, len + r, k.x > 0.0);
    let v = k.y * r;
    let p = a + dir * u + n * v;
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

// Radial pool profile, d in units of the radius. Peak ≈ 1 + POOL_HOT at the centre; fades to 0 at the quad edge.
fn pool(d: f32) -> f32 {
    let d2 = d * d;
    let d4 = d2 * d2;
    let core = 0.75 * exp(-d4 * d4 * 0.7);                // flat top, soft penumbra around d = 1
    let rim = POOL_RIM * exp(-pow((d - 0.93) / 0.09, 2.0));
    let hot = POOL_HOT * exp(-d2 / (2.0 * 0.3 * 0.3));
    let halo = POOL_HALO * exp(-d2 / (2.0 * POOL_HALO_SIGMA * POOL_HALO_SIGMA));
    let edge = 1.0 - smoothstep(0.75 * POOL_EXTENT, POOL_EXTENT, d);
    return (core + rim + hot + halo) * edge;
}

struct Phosphors {
    @location(0) fast: vec4<f32>,
    @location(1) slow: vec4<f32>,
};

@fragment
fn fs_beam(in: BeamVary) -> Phosphors {
    let len = in.len_sigma.x;
    let sigma = in.len_sigma.y;
    var e: f32;
    if (sigma < 0.0) {
        e = pool(length(in.uv));
    } else {
        e = swept(in.uv, len, sigma) + HALO_GAIN * swept(in.uv, len, sigma * HALO_SIGMA);
    }
    let light = in.color * e;
    let tinted = mix(light, F.flash_tint.rgb * max3(light), FLASH_TINT);
    // Deposits are scaled by (1 - decay) so a steady trace settles at the same brightness whatever
    // the time constants: tau only changes how long trails last.
    var out: Phosphors;
    out.fast = vec4(tinted * (1.0 - F.slow_mix) * (1.0 - F.decay_fast), 0.0);
    out.slow = vec4(light * F.slow_mix * (1.0 - F.decay_slow), 0.0);
    return out;
}
