// Bloom, tone mapping and output.

struct Post {
    strobe: vec4<f32>, // rgb, level
    guard: vec4<f32>,  // max rise per second, dt, 1 = off, 0
    out: vec4<f32>,    // 1 = encode sRGB here, bloom strength, internal scale, frame number
    place: vec4<f32>,  // left, top of the picture in the window (px), 0, 0
}
@group(1) @binding(0) var<uniform> P: Post;
@group(1) @binding(1) var samp: sampler;
@group(1) @binding(2) var a_tex: texture_2d<f32>;
@group(1) @binding(3) var b_tex: texture_2d<f32>;
@group(1) @binding(4) var c_tex: texture_2d<f32>;

struct Uv {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}
@vertex
fn vs_uv(@builtin(vertex_index) i: u32) -> Uv {
    let p = fullscreen(i);
    return Uv(p, vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5));
}

fn a(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(a_tex, samp, uv, 0.0).rgb;
}

// One bad pixel (infinity, not-a-number) must not reach the bloom, which would spread it over the picture.
// Tested on the bits: compilers may assume such numbers away in ordinary comparisons.
fn sane(c: vec3<f32>) -> vec3<f32> {
    let ok = (bitcast<vec3<u32>>(c) & vec3<u32>(0x7f800000u)) != vec3<u32>(0x7f800000u);
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(1000.0)), ok);
}

// 13 taps in overlapping boxes: steady, no flicker from single bright pixels.
fn down(uv: vec2<f32>) -> vec3<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(a_tex));
    let inner = a(uv + vec2<f32>(-t.x, -t.y)) + a(uv + vec2<f32>(t.x, -t.y)) + a(uv + vec2<f32>(-t.x, t.y)) + a(uv + t);
    let cross_ = a(uv + vec2<f32>(0.0, -2.0 * t.y)) + a(uv + vec2<f32>(0.0, 2.0 * t.y)) + a(uv + vec2<f32>(-2.0 * t.x, 0.0)) + a(uv + vec2<f32>(2.0 * t.x, 0.0));
    let corners = a(uv - 2.0 * t) + a(uv + 2.0 * t) + a(uv + vec2<f32>(2.0, -2.0) * t) + a(uv + vec2<f32>(-2.0, 2.0) * t);
    return inner * 0.125 + cross_ * 0.0625 + corners * 0.03125 + a(uv) * 0.125;
}
@fragment
fn fs_first(i: Uv) -> @location(0) vec4<f32> {
    let c = sane(down(i.uv));
    // Dim surfaces shouldn't blur the picture: only what shines blooms fully.
    let m = max(c.r, max(c.g, c.b));
    return vec4<f32>(c * smoothstep(0.05, 0.9, m), 1.0);
}
@fragment
fn fs_down(i: Uv) -> @location(0) vec4<f32> {
    return vec4<f32>(down(i.uv), 1.0);
}
// Tent-filtered smaller level, added to this one by the blender.
@fragment
fn fs_up(i: Uv) -> @location(0) vec4<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(a_tex));
    var c = a(i.uv) * 4.0;
    c += (a(i.uv + vec2<f32>(t.x, 0.0)) + a(i.uv - vec2<f32>(t.x, 0.0)) + a(i.uv + vec2<f32>(0.0, t.y)) + a(i.uv - vec2<f32>(0.0, t.y))) * 2.0;
    c += a(i.uv + t) + a(i.uv - t) + a(i.uv + vec2<f32>(t.x, -t.y)) + a(i.uv + vec2<f32>(-t.x, t.y));
    return vec4<f32>(c / 16.0, 1.0);
}

// Compress the brightest channel and keep the ratios, so neon keeps its colour; only cores far beyond
// white burn out.
fn tone(c: vec3<f32>) -> vec3<f32> {
    let m = max(c.r, max(c.g, c.b));
    if m < 1e-5 { return vec3<f32>(0.0); }
    let x = pow(m * 1.35, 1.16);
    // Filmic: a little toe for deep blacks, long shoulder.
    let y = clamp((x * (x + 0.035)) / (x * (x + 0.62) + 0.085), 0.0, 1.0);
    let burn = smoothstep(4.0, 26.0, m) * 0.8;
    return mix(c / m * y, vec3<f32>(y), burn);
}

// The new look: halfway between keeping the hue and letting each colour saturate by itself, as film does.
// Bright coloured light rolls off towards white, and the darks keep their detail.
override FILM: bool = false;
fn curve(x: vec3<f32>) -> vec3<f32> {
    let y = pow(max(x, vec3<f32>(0.0)) * 1.78, vec3<f32>(1.24));
    return clamp((y * (y + 0.040)) / (y * (y + 0.66) + 0.085), vec3<f32>(0.0), vec3<f32>(1.0));
}
fn film(c: vec3<f32>) -> vec3<f32> {
    let m = max(c.r, max(c.g, c.b));
    if m < 1e-5 { return vec3<f32>(0.0); }
    let hue = c / m * curve(vec3<f32>(m)).x;
    var o = mix(hue, curve(c), 0.25);
    let burn = smoothstep(3.0, 22.0, m) * 0.8;
    o = mix(o, curve(vec3<f32>(m)), burn);
    // Cool shadows, warm lights: barely there.
    let l = luminance(o);
    return clamp(o * mix(vec3<f32>(0.97, 1.0, 1.05), vec3<f32>(1.02, 1.0, 0.97), smoothstep(0.02, 0.5, l)), vec3<f32>(0.0), vec3<f32>(1.0));
}

// The scene (a) seen through its haze (b: half size, a = distance).
fn hazed(px: vec2<i32>, uv: vec2<f32>) -> vec3<f32> {
    var c = sane(textureLoad(a_tex, px, 0).rgb);

    // Depth-aware upsampling: weigh the four nearest haze texels by how alike their distances are.
    let hs = vec2<f32>(textureDimensions(b_tex));
    let hp = uv * hs - 0.5;
    let base = floor(hp);
    let f = hp - base;
    let lim = vec2<i32>(hs) - 1;
    let h00 = textureLoad(b_tex, clamp(vec2<i32>(base), vec2<i32>(0), lim), 0);
    let h10 = textureLoad(b_tex, clamp(vec2<i32>(base) + vec2<i32>(1, 0), vec2<i32>(0), lim), 0);
    let h01 = textureLoad(b_tex, clamp(vec2<i32>(base) + vec2<i32>(0, 1), vec2<i32>(0), lim), 0);
    let h11 = textureLoad(b_tex, clamp(vec2<i32>(base) + vec2<i32>(1, 1), vec2<i32>(0), lim), 0);
    let here = textureLoad(b_tex, clamp(px / 2, vec2<i32>(0), lim), 0).a;
    let dd = abs(vec4<f32>(h00.a, h10.a, h01.a, h11.a) - here) / (here * 0.06 + 0.1);
    var w = vec4<f32>((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y) + 0.02;
    w /= 1.0 + dd * dd;
    let haze = sane((h00.rgb * w.x + h10.rgb * w.y + h01.rgb * w.z + h11.rgb * w.w) / (w.x + w.y + w.z + w.w));
    c = c * exp(-here * 0.0035 * F.clock.w) + haze;

    // The worlds outside get more punch: deeper darks, brighter lights.
    let l = luminance(c);
    let punch = clamp(pow(max(l, 1e-4) / 0.30, 0.38), 0.25, 1.35);
    c *= mix(1.0, punch, smoothstep(80.0, 118.0, here));
    return c;
}
// The same for an upscaler, which gets the picture before anything else happens to it.
@fragment
fn fs_join(i: Uv) -> @location(0) vec4<f32> {
    return vec4<f32>(clamp(hazed(vec2<i32>(i.clip.xy), i.uv), vec3<f32>(0.0), vec3<f32>(1000.0)), 1.0);
}

// a = scene, b = haze, c = bloom.
override JOINED: bool = false; // a has its haze already
@fragment
fn fs_tone(i: Uv) -> @location(0) vec4<f32> {
    let px = vec2<i32>(i.clip.xy);
    var c: vec3<f32>;
    if JOINED { c = sane(textureLoad(a_tex, px, 0).rgb); } else { c = hazed(px, i.uv); }

    let bloom = textureSampleLevel(c_tex, samp, i.uv, 0.0).rgb;
    c += bloom * P.out.y;

    let q = (i.uv - 0.5) * vec2<f32>(1.0, 0.85);
    c *= 1.0 - 0.55 * dot(q, q);
    // A little extra saturation: this is a light show.
    c = max(mix(vec3<f32>(luminance(c)), c, select(1.2, 1.24, FILM)), vec3<f32>(0.0));
    c = min(c, vec3<f32>(1000.0)) * F.clock.z;
    if FILM { c = film(c); } else { c = tone(c); }
    // Film grain, strongest in the mid tones.
    let g = hash31(vec3<f32>(i.clip.xy, P.out.w % 64.0 * 7.0)) - 0.5;
    let s = sqrt(c);
    return vec4<f32>(s + g * select(0.018, 0.010, FILM) * s * (1.3 - s), 1.0); // stored as square roots
}

@group(2) @binding(0) var<storage, read> guard: array<f32, 20>;

fn shown(p: vec2<i32>) -> vec3<f32> {
    let lim = vec2<i32>(textureDimensions(a_tex)) - 1;
    let c = textureLoad(a_tex, clamp(p, vec2<i32>(0), lim), 0).rgb;
    return c * c;
}

// Upscale, guard, strobe, encode.
@fragment
fn fs_out(i: Uv) -> @location(0) vec4<f32> {
    let px = i.clip.xy - P.place.xy;
    var c: vec3<f32>;
    if P.out.z > 0.999 {
        c = shown(vec2<i32>(px));
    } else {
        // Bilinear, sharpened a little within the neighbours' range.
        let s = a(i.uv);
        let t = 1.0 / vec2<f32>(textureDimensions(a_tex));
        let n1 = a(i.uv + vec2<f32>(t.x, 0.0));
        let n2 = a(i.uv - vec2<f32>(t.x, 0.0));
        let n3 = a(i.uv + vec2<f32>(0.0, t.y));
        let n4 = a(i.uv - vec2<f32>(0.0, t.y));
        let lo = min(s, min(min(n1, n2), min(n3, n4)));
        let hi = max(s, max(max(n1, n2), max(n3, n4)));
        let k = clamp(s + (s * 4.0 - n1 - n2 - n3 - n4) * 0.18, lo, hi);
        c = k * k;
    }
    c *= clamp(guard[16], 0.0, 1.0);
    c = clamp(c + P.strobe.rgb * P.strobe.w, vec3<f32>(0.0), vec3<f32>(1.0));
    let enc = select(1.055 * pow(max(c, vec3<f32>(1e-6)), vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
    // Dither in the encoded domain, so 8-bit gradients don't band.
    let d = hash31(vec3<f32>(px + 0.5, P.out.w % 61.0 * 3.0)) + hash31(vec3<f32>(px.yx + 17.5, P.out.w % 53.0 * 5.0)) - 1.0;
    let e = clamp(enc + d / 255.0 * step(vec3<f32>(0.002), enc), vec3<f32>(0.0), vec3<f32>(1.0));
    let lin = select(pow((e + 0.055) / 1.055, vec3<f32>(2.4)), e / 12.92, e <= vec3<f32>(0.04045));
    return vec4<f32>(select(lin, e, P.out.x > 0.5), 1.0);
}
