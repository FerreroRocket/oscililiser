// Mip-chain bloom (Jimenez 2014 style): 13-tap downsample, then 3x3 tent upsample added back up
// the chain. Level 1 ends up holding the sum of every level: a wide, soft halo with a bright core.

@group(1) @binding(0) var t0: texture_2d<f32>;
@group(1) @binding(1) var t1: texture_2d<f32>;
@group(1) @binding(2) var t2: texture_2d<f32>;
@group(1) @binding(3) var t3: texture_2d<f32>;
@group(1) @binding(4) var smp: sampler;
@group(1) @binding(5) var t5: texture_2d<f32>;

// Source = t0 + t1 + t5 (the first pass sums the fast and slow phosphors and the Phase 14 stage light,
// so bloom takes the beams; later passes bind black to t1 and t5).
fn src(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(t0, smp, uv, 0.0).rgb + textureSampleLevel(t1, smp, uv, 0.0).rgb
        + stage_glow(textureSampleLevel(t5, smp, unwarp(uv), 0.0));
}

// Only the hot parts of the stage light (lenses, laser cores, beams near the lens) feed the bloom: dim
// haze glow spread over the wide halation levels would lay a grey veil over the whole scope. The stage
// target's alpha is the share of each pixel allowed to bloom (Phase 14G: the blinders' fog glow is not).
fn stage_glow(s: vec4<f32>) -> vec3<f32> {
    let c = s.rgb * clamp(s.a, 0.0, 1.0);
    return c * F.stage_bloom * smoothstep(0.6, 2.5, max3(c));
}

// crt.wgsl samples the bloom through the glass curvature, but draws the stage light flat (it is in front
// of the glass). So the stage light enters the bloom at the inverse of that warp, and its glow lines up.
fn unwarp(uv: vec2<f32>) -> vec2<f32> {
    if (F.curvature <= 0.0) {
        return uv;
    }
    let w = uv * 2.0 - 1.0;
    let aspect = F.size.x * F.inv_size.y;
    var p = w;
    for (var i = 0; i < 4; i++) {
        let q = p * vec2(1.0, 1.0 / aspect);
        p = w / (1.0 + F.curvature * dot(q, q) * vec2(1.0, aspect * 0.5 + 0.5));
    }
    return p * 0.5 + 0.5;
}

@fragment
fn fs_down(in: FsIn) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(t0));
    let uv = in.uv;
    let a = src(uv + px * vec2(-2.0, -2.0));
    let b = src(uv + px * vec2(0.0, -2.0));
    let c = src(uv + px * vec2(2.0, -2.0));
    let d = src(uv + px * vec2(-2.0, 0.0));
    let e = src(uv);
    let f = src(uv + px * vec2(2.0, 0.0));
    let g = src(uv + px * vec2(-2.0, 2.0));
    let h = src(uv + px * vec2(0.0, 2.0));
    let i = src(uv + px * vec2(2.0, 2.0));
    let j = src(uv + px * vec2(-1.0, -1.0));
    let k = src(uv + px * vec2(1.0, -1.0));
    let l = src(uv + px * vec2(-1.0, 1.0));
    let m = src(uv + px * vec2(1.0, 1.0));
    var o = e * 0.125;
    o += (a + c + g + i) * 0.03125;
    o += (b + d + f + h) * 0.0625;
    o += (j + k + l + m) * 0.125;
    return vec4(o, 1.0);
}

// Added (blend One/One) onto the next-larger level. bloom_radius sets how much each deeper,
// wider level contributes: 0 = tight glow, 1 = wide soft haze.
@fragment
fn fs_up(in: FsIn) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(t0));
    let uv = in.uv;
    var o = textureSampleLevel(t0, smp, uv, 0.0).rgb * 4.0;
    o += textureSampleLevel(t0, smp, uv + px * vec2(-1.0, 0.0), 0.0).rgb * 2.0;
    o += textureSampleLevel(t0, smp, uv + px * vec2(1.0, 0.0), 0.0).rgb * 2.0;
    o += textureSampleLevel(t0, smp, uv + px * vec2(0.0, -1.0), 0.0).rgb * 2.0;
    o += textureSampleLevel(t0, smp, uv + px * vec2(0.0, 1.0), 0.0).rgb * 2.0;
    o += textureSampleLevel(t0, smp, uv + px * vec2(-1.0, -1.0), 0.0).rgb;
    o += textureSampleLevel(t0, smp, uv + px * vec2(1.0, -1.0), 0.0).rgb;
    o += textureSampleLevel(t0, smp, uv + px * vec2(-1.0, 1.0), 0.0).rgb;
    o += textureSampleLevel(t0, smp, uv + px * vec2(1.0, 1.0), 0.0).rgb;
    let w = mix(0.35, 1.0, clamp(F.bloom_radius, 0.0, 1.0));
    return vec4(o / 16.0 * w, 0.0);
}
