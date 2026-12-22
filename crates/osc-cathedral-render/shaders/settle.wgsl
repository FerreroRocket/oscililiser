// End of the new look's scene pass. Joins the samples of each pixel so that bright edges stay smooth, and
// steadies standing stone over time (alpha 2 marks it, see look_mark): noise and glitter average out, and
// anything the last picture shows that this one doesn't is thrown away.

struct Settle {
    prev: mat4x4<f32>, // world to the last picture's clip space
    tune: vec4<f32>,   // share of the last picture, exposure, 0, 0
}
@group(1) @binding(0) var<uniform> P: Settle;
@group(1) @binding(1) var color_tex: COLOR_TEXTURE;
@group(1) @binding(2) var depth_tex: DEPTH_TEXTURE;
@group(1) @binding(3) var last_tex: texture_2d<f32>;
@group(1) @binding(4) var last_samp: sampler;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return fullscreen(i);
}
// Compressed for averaging: one bright sample shouldn't drown the others.
fn pack(c: vec3<f32>) -> vec3<f32> {
    let e = c * P.tune.y;
    return e / (1.0 + max(e.r, max(e.g, e.b)));
}
fn unpack(c: vec3<f32>) -> vec3<f32> {
    return c / (max(1.0 - max(c.r, max(c.g, c.b)), 1e-3) * P.tune.y);
}
fn finite(c: vec4<f32>) -> vec4<f32> {
    let ok = (bitcast<vec4<u32>>(c) & vec4<u32>(0x7f800000u)) != vec4<u32>(0x7f800000u);
    return select(vec4<f32>(0.0), clamp(c, vec4<f32>(0.0), vec4<f32>(1000.0)), ok);
}
fn pixel(px: vec2<i32>) -> vec4<f32> {
    let q = clamp(px, vec2<i32>(0), vec2<i32>(textureDimensions(color_tex)) - 1);
    var s = vec4<f32>(0.0);
    for (var i = 0; i < SAMPLES; i++) {
        let c = finite(textureLoad(color_tex, q, i));
        s += vec4<f32>(pack(c.rgb), c.a);
    }
    return s / f32(SAMPLES);
}
struct Out {
    @location(0) color: vec4<f32>,
    @location(1) keep: vec4<f32>,
}
@fragment
fn fs_settle(@builtin(position) at: vec4<f32>) -> Out {
    let px = vec2<i32>(at.xy);
    let here = pixel(px);
    var c = here.rgb;
    let still = clamp(here.a - 1.0, 0.0, 1.0) * P.tune.x;
    if still > 0.01 {
        let size = vec2<f32>(textureDimensions(depth_tex));
        let ndc = at.xy / size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
        let d = 0.05 / max(textureLoad(depth_tex, px, 0), 0.0002);
        let p = F.eye.xyz + (F.cam_fwd.xyz + F.cam_right.xyz * F.cam_right.w * ndc.x + F.cam_up.xyz * F.cam_up.w * ndc.y) * d;
        let q = P.prev * vec4<f32>(p, 1.0);
        let uv = q.xy / max(q.w, 1e-3) * vec2<f32>(0.5, -0.5) + 0.5;
        if q.w > 0.0 && all(uv > vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0)) {
            // The neighbours' range.
            var m1 = c;
            var m2 = c * c;
            for (var i = 0; i < 4; i++) {
                var o = vec2<i32>(0);
                o[i / 2] = select(-1, 1, i % 2 == 0);
                let t = pixel(px + o).rgb;
                m1 += t;
                m2 += t * t;
            }
            m1 /= 5.0;
            let dev = sqrt(max(m2 / 5.0 - m1 * m1, vec3<f32>(0.0))) * 1.25 + 0.002;
            // Sharp resampling (Catmull-Rom in five taps): the picture must not go soft as you walk.
            let sp = uv * size;
            let tc = floor(sp - 0.5) + 0.5;
            let f = sp - tc;
            let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
            let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
            let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
            let w3 = f * f * (-0.5 + 0.5 * f);
            let w12 = w1 + w2;
            let t0 = (tc - 1.0) / size;
            let t3 = (tc + 2.0) / size;
            let t12 = (tc + w2 / w12) / size;
            var l = textureSampleLevel(last_tex, last_samp, vec2<f32>(t12.x, t0.y), 0.0).rgb * (w12.x * w0.y);
            l += textureSampleLevel(last_tex, last_samp, vec2<f32>(t0.x, t12.y), 0.0).rgb * (w0.x * w12.y);
            l += textureSampleLevel(last_tex, last_samp, t12, 0.0).rgb * (w12.x * w12.y);
            l += textureSampleLevel(last_tex, last_samp, vec2<f32>(t3.x, t12.y), 0.0).rgb * (w3.x * w12.y);
            l += textureSampleLevel(last_tex, last_samp, vec2<f32>(t12.x, t3.y), 0.0).rgb * (w12.x * w3.y);
            l /= w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
            c = mix(c, clamp(l, m1 - dev, m1 + dev), still);
        }
    }
    return Out(vec4<f32>(unpack(c), 1.0), vec4<f32>(c, 1.0));
}
