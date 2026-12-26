// Shared by the worlds' shaders (after frame.wgsl).

struct Params {
    detail: u32, // 0..2
    around: u32, // 1 = drawing the all-round map
    a: u32,
    b: u32,
}
@group(1) @binding(0) var noise_t: texture_3d<f32>;
@group(1) @binding(1) var noise_s: sampler;
@group(1) @binding(2) var<uniform> P: Params;
// Only while drawing the scene: this frame's skies (rgb = light, a = how clear it is: stars show through).
@group(2) @binding(0) var sky_t: texture_2d<f32>;
@group(2) @binding(1) var around_t: texture_2d<f32>;
@group(2) @binding(2) var around_s: sampler;

const NIGHT: f32 = 0.0;
const NEBULA: f32 = 1.0;
const KOI: f32 = 2.0;
const AURORA: f32 = 3.0;
const CITY: f32 = 4.0;
const ARMADA: f32 = 5.0;
// Middle of the church.
const CHURCH: vec3<f32> = vec3<f32>(0.0, 14.0, -38.0);

// This world's share of the cross-fade, without and with the overall level.
fn share(kind: f32) -> f32 {
    return select(0.0, 1.0 - F.world.z, F.world.x == kind) + select(0.0, F.world.z, F.world.y == kind);
}
fn shown(kind: f32) -> f32 {
    return share(kind) * F.world.w;
}
fn phase() -> f32 {
    return F.world2.y;
}
fn reveal() -> f32 {
    return smoothstep(0.0, 1.0, F.world2.x);
}
fn mirrored() -> bool {
    return F.cam_fwd.w > 0.5;
}
fn n3(p: vec3<f32>) -> vec4<f32> {
    return textureSampleLevel(noise_t, noise_s, p, 0.0);
}
// Seeds: a well mixed hash of an integer.
fn seed(i: u32, k: u32) -> f32 {
    var x = i * 747796405u + k * 2891336453u + 1u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    x = (x >> 22u) ^ x;
    x = x * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return f32(((x >> 22u) ^ x) >> 8u) / 16777216.0;
}
fn seed3(i: u32, k: u32) -> vec3<f32> {
    return vec3<f32>(seed(i, k), seed(i, k + 1u), seed(i, k + 2u));
}
fn sphere_dir(a: f32, b: f32) -> vec3<f32> {
    let y = a * 2.0 - 1.0;
    let r = sqrt(max(1.0 - y * y, 0.0));
    return vec3<f32>(r * cos(b * TAU), y, r * sin(b * TAU));
}
fn rot2(p: vec2<f32>, a: f32) -> vec2<f32> {
    let s = sin(a);
    let c = cos(a);
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}
fn sq(x: f32) -> f32 {
    return x * x;
}
// A little of the show's colour in a natural one, at the same brightness.
fn tint(c: vec3<f32>, theme: vec3<f32>, k: f32) -> vec3<f32> {
    let t = theme / max(max(theme.r, max(theme.g, theme.b)), 1e-3);
    return mix(c, t * max(c.r, max(c.g, c.b)), k);
}

// --- the all-round map: x = bearing (altar in the middle), y = height ---
fn around_uv(d: vec3<f32>) -> vec2<f32> {
    return vec2<f32>(atan2(d.x, -d.z) / TAU + 0.5, 0.5 - asin(clamp(d.y, -1.0, 1.0)) / PI);
}
fn around(d: vec3<f32>) -> vec4<f32> {
    return textureSampleLevel(around_t, around_s, around_uv(d), 0.0);
}
// The sky behind a pixel, softly upsampled.
fn sky_at(px: vec2<f32>) -> vec4<f32> {
    if mirrored() {
        let at = px * F.size.zw;
        let ndc = vec2<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
        return around(view_ray(ndc));
    }
    let o = 0.5 / vec2<f32>(textureDimensions(sky_t));
    // The sampler repeats sideways (for the panorama): keep the four taps inside the picture.
    let uv = clamp(px * F.size.zw, 2.0 * o, 1.0 - 2.0 * o);
    return 0.25 * (textureSampleLevel(sky_t, around_s, uv + vec2<f32>(o.x, o.y), 0.0)
        + textureSampleLevel(sky_t, around_s, uv + vec2<f32>(-o.x, o.y), 0.0)
        + textureSampleLevel(sky_t, around_s, uv + vec2<f32>(o.x, -o.y), 0.0)
        + textureSampleLevel(sky_t, around_s, uv + vec2<f32>(-o.x, -o.y), 0.0));
}

// --- drawing a sky ---
struct SkyV {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
}
@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> SkyV {
    let p = fullscreen(i);
    return SkyV(p, p.xy);
}
fn sky_ray(v: SkyV) -> vec3<f32> {
    if P.around == 1u {
        let a = v.ndc.x * PI;
        let e = v.ndc.y * PI * 0.5;
        return vec3<f32>(sin(a) * cos(e), sin(e), -cos(a) * cos(e));
    }
    return view_ray(v.ndc);
}
// Ordered-looking jitter for marches, 0..1.
fn jitter(px: vec2<f32>) -> f32 {
    if P.around == 1u {
        return 0.5;
    }
    return fract(52.9829189 * fract(dot(px, vec2<f32>(0.06711056, 0.00583715))));
}
// Pack a sky: rgb light, `clear` 0..1 = stars show.
fn sky_out(kind: f32, c: vec3<f32>, clear: f32) -> vec4<f32> {
    let k = shown(kind) * (1.0 + 0.06 * F.world3.y);
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(30.0)) * k, clamp(clear, 0.0, 1.0) * share(kind));
}

// A sea of cloud below, lit from `sun`: (light 0..1, glow through thin parts, cover, distance m).
fn cloud_sea(rd: vec3<f32>, top: f32, thick: f32, tile: f32, cover: f32, sun: vec3<f32>, drift: vec2<f32>, dither: f32) -> vec4<f32> {
    if rd.y > -0.004 {
        return vec4<f32>(0.0, 0.0, 0.0, 1e6);
    }
    let t0 = top / -rd.y;
    let t1 = min((top + thick) / -rd.y, t0 + thick * 7.0);
    let n = select(14, 7, P.around == 1u);
    let dt = (t1 - t0) / f32(n);
    var through = 1.0;
    var light = 0.0;
    var thin = 0.0;
    // Too far to see detail: an even field.
    let far = smoothstep(tile * 3.0, tile * 14.0, t0);
    for (var i = 0; i < n; i++) {
        let t = t0 + dt * (f32(i) + dither);
        let p = rd * t;
        let h = clamp((-top - p.y) / thick, 0.0, 1.0); // 0 at the top
        let q = vec3<f32>(p.x + drift.x, p.y * 1.4, p.z + drift.y) / tile;
        let big = n3(q * 0.37 + vec3<f32>(0.0, 0.31, 0.0)).r;
        let s = n3(q);
        let fine = (n3(q * 3.3).g - 0.45) * 0.20 * (1.0 - smoothstep(tile * 1.0, tile * 5.0, t0));
        let shape = big * 0.75 + s.g * 0.5 + s.r * 0.25 - 0.62 + cover + fine;
        let d = mix(clamp((shape - (1.0 - h) * 0.42) * 5.0, 0.0, 1.0), 0.35 * h + 0.1, far);
        if d > 0.01 {
            let s2 = n3(q + sun * (thick * 0.16) / tile);
            let shape2 = big * 0.75 + s2.g * 0.5 + s2.r * 0.25 - 0.62 + cover + fine * 0.3;
            let shade = clamp(0.5 + (shape - shape2) * 3.2, 0.05, 1.0) * (1.0 - 0.65 * h);
            let a = through * (1.0 - exp(-d * dt * 14.0 / thick));
            light += a * mix(shade, 0.42, far);
            thin += a * (1.0 - d);
            through *= exp(-d * dt * 14.0 / thick);
        }
    }
    let seen = 1.0 - through;
    return vec4<f32>(light, thin, seen, t0 + dt * 3.0);
}

// --- geometry ---
fn clip(p: vec3<f32>) -> vec4<f32> {
    return F.view_proj * vec4<f32>(p, 1.0);
}
const NOWHERE: vec4<f32> = vec4<f32>(3.0, 3.0, 0.0, 1.0);
fn corner(v: u32) -> vec2<f32> {
    let i = v % 6u;
    let q = select(i, 6u - i, i > 2u); // 0 1 2 3 2 1
    return vec2<f32>(f32(q & 1u), f32(q >> 1u)) * 2.0 - 1.0;
}
// Pixels per metre at clip depth w.
fn px_per_m(w: f32) -> f32 {
    return F.size.y * 0.5 / (F.cam_up.w * max(w, 0.05));
}

// (`min_px` here and below: pixels of the finished picture.)
// A glowing beam from a to b. `q` = across, along (both in sigmas), length in sigmas; all x w, and w, so that
// they interpolate evenly on the screen.
struct Beam {
    pos: vec4<f32>,
    q: vec4<f32>,
    gain: f32,
}
const BEAM_REACH: f32 = 4.5;
fn beam(a0: vec3<f32>, b0: vec3<f32>, sigma: f32, min_px: f32, v: u32) -> Beam {
    var a = clip(a0);
    var b = clip(b0);
    let near = 0.08;
    if a.w < near && b.w < near {
        return Beam(NOWHERE, vec4<f32>(9.0), 0.0);
    }
    // Keep to a box somewhat larger than the screen (and in front of the eye): each plane is a distance >= 0.
    let da = array<f32, 5>(a.w - near, 3.0 * a.w - a.x, 3.0 * a.w + a.x, 3.0 * a.w - a.y, 3.0 * a.w + a.y);
    let db = array<f32, 5>(b.w - near, 3.0 * b.w - b.x, 3.0 * b.w + b.x, 3.0 * b.w - b.y, 3.0 * b.w + b.y);
    var t0 = 0.0;
    var t1 = 1.0;
    for (var i = 0; i < 5; i++) {
        let x = da[i];
        let y = db[i];
        if x < 0.0 && y < 0.0 {
            return Beam(NOWHERE, vec4<f32>(9.0), 0.0);
        }
        if x < 0.0 {
            t0 = max(t0, x / (x - y));
        } else if y < 0.0 {
            t1 = min(t1, x / (x - y));
        }
    }
    if t0 >= t1 {
        return Beam(NOWHERE, vec4<f32>(9.0), 0.0);
    }
    let whole = a;
    a = mix(whole, b, t0);
    b = mix(whole, b, t1);
    let half = F.size.xy * 0.5;
    let pa = a.xy / a.w * half;
    let pb = b.xy / b.w * half;
    let c = corner(v);
    let at_b = c.x > 0.0;
    let w = select(a.w, b.w, at_b);
    let want = sigma * px_per_m(w);
    let s = max(want, min_px * F.land3.w);
    let d = pb - pa;
    let l = length(d);
    let dir = select(vec2<f32>(1.0, 0.0), d / max(l, 1e-4), l > 1e-3);
    let side = vec2<f32>(-dir.y, dir.x);
    let p = select(pa, pb, at_b) + (dir * c.x + side * c.y) * s * BEAM_REACH;
    let z = select(a.z, b.z, at_b);
    return Beam(
        vec4<f32>(p / half * w, z, w),
        vec4<f32>(c.y * BEAM_REACH, select(-BEAM_REACH, l / s + BEAM_REACH, at_b), l / s, 1.0) * w,
        min(want / s, 1.0),
    );
}
fn erf_ish(x0: f32) -> f32 {
    let x = clamp(x0, -4.0, 4.0);
    return tanh(x * (1.1283 + 0.1 * x * x) / (1.0 + 0.05 * x * x));
}
// Brightness of a beam: joints of a polyline add up evenly.
fn beam_light(qw: vec4<f32>) -> f32 {
    let q = qw.xyz / qw.w;
    let along = 0.5 * (erf_ish(q.y * 0.7071) - erf_ish((q.y - q.z) * 0.7071));
    let e = max(1.0 - sq(q.x / BEAM_REACH), 0.0);
    return along * (exp(-0.5 * q.x * q.x) + 0.10 * exp(-0.13 * q.x * q.x) * e);
}
// A camera-facing square: q.xy = -1..1.
fn sprite(p: vec3<f32>, r: f32, min_px: f32, v: u32) -> Beam {
    var c = clip(p);
    if c.w < 0.1 {
        return Beam(NOWHERE, vec4<f32>(9.0), 0.0);
    }
    let want = r * px_per_m(c.w);
    let s = max(want, min_px * F.land3.w);
    let k = corner(v);
    c = vec4<f32>(c.xy + k * s / (F.size.xy * 0.5) * c.w, c.zw);
    return Beam(c, vec4<f32>(k, 0.0, 1.0), min(sq(want / s), 1.0));
}
// The floor's mirror only shows what is above the floor.
fn under(p: vec3<f32>) -> bool {
    return mirrored() && p.y < 0.0;
}
// How solid a world's big objects are: they gather out of grains as the world arrives, by cross-fade or `reveal`.
fn solid(kind: f32) -> f32 {
    return share(kind) * smoothstep(0.0, 0.6, F.world2.x);
}
// More than one sample per pixel: alpha of an opaque part = how many of them it covers.
override MSAA: bool = false;
// How much of a gathering object is there at p, 0..1: patches fill in, thinly at first. Give it as alpha.
// 0 = discard.
fn there(p: vec3<f32>, px: vec2<f32>, amount: f32, grain: f32) -> f32 {
    if amount > 0.999 {
        return 1.0;
    }
    let late = smoothstep(0.30, 0.70, n3(p / (grain * 60.0)).r);
    let a = clamp(amount * 1.6 - late * 0.6, 0.0, 1.0);
    let dots = fract(52.9829189 * fract(dot(floor(px), vec2<f32>(0.06711056, 0.00583715))));
    if MSAA {
        return clamp((floor(a * 4.0 + dots) + 0.02) / 4.0, 0.0, 1.0) * step(0.02, a);
    }
    return step(dots + 0.01, a);
}
