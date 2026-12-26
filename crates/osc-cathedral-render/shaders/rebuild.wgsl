// A plain temporal upscaler, to check what DLSS is given (jitter, motion, depth, reset) on any graphics card:
// if this comes out sharp and steady, the inputs are right.

struct Rebuild {
    render: vec4<f32>, // input size, 1 / it
    size: vec4<f32>,   // output size, 1 / it
    jitter: vec4<f32>, // pixels of the input; w: 1 = forget the last picture
}
@group(0) @binding(0) var<uniform> R: Rebuild;
@group(0) @binding(1) var color_t: texture_2d<f32>;
@group(0) @binding(2) var depth_t: texture_depth_2d;
@group(0) @binding(3) var motion_t: texture_2d<f32>;
@group(0) @binding(4) var last_t: texture_2d<f32>;
@group(0) @binding(5) var samp: sampler;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
fn pack(c: vec3<f32>) -> vec3<f32> {
    return c / (1.0 + max(c.r, max(c.g, c.b)));
}
fn unpack(c: vec3<f32>) -> vec3<f32> {
    return c / max(1.0 - max(c.r, max(c.g, c.b)), 1e-3);
}
// Catmull-Rom in nine taps.
fn last(uv: vec2<f32>) -> vec4<f32> {
    let sp = uv * R.size.xy;
    let tc = floor(sp - 0.5) + 0.5;
    let f = sp - tc;
    let w = array<vec2<f32>, 4>(
        f * (-0.5 + f * (1.0 - 0.5 * f)),
        1.0 + f * f * (-2.5 + 1.5 * f),
        f * (0.5 + f * (2.0 - 1.5 * f)),
        f * f * (-0.5 + 0.5 * f));
    let mid = w[1] + w[2];
    let at = array<vec2<f32>, 3>((tc - 1.0) * R.size.zw, (tc + w[2] / mid) * R.size.zw, (tc + 2.0) * R.size.zw);
    let k = array<vec2<f32>, 3>(w[0], mid, w[3]);
    var s = vec4<f32>(0.0);
    for (var y = 0; y < 3; y++) {
        for (var x = 0; x < 3; x++) {
            s += textureSampleLevel(last_t, samp, vec2<f32>(at[x].x, at[y].y), 0.0) * k[x].x * k[y].y;
        }
    }
    return max(s, vec4<f32>(0.0));
}
struct Out {
    @location(0) color: vec4<f32>,
    @location(1) keep: vec4<f32>, // packed; a = how much has gathered
}
@fragment
fn fs_rebuild(@builtin(position) at: vec4<f32>) -> Out {
    let uv = at.xy * R.size.zw;
    // Where this spot is in the moved picture.
    let p = uv * R.render.xy + R.jitter.xy;
    let mid = vec2<i32>(floor(p));
    let lim = vec2<i32>(R.render.xy) - 1;
    let ratio = R.size.x * R.render.z;
    var sum = vec3<f32>(0.0);
    var total = 0.0;
    var m1 = vec3<f32>(0.0);
    var m2 = vec3<f32>(0.0);
    var best = -1.0;
    var from_ = mid;
    var close = 0.0;
    for (var i = 0; i < 9; i++) {
        let q = clamp(mid + vec2<i32>(i % 3 - 1, i / 3 - 1), vec2<i32>(0), lim);
        let c = pack(max(textureLoad(color_t, q, 0).rgb, vec3<f32>(0.0)));
        // Distance in pixels of the output: the farther, the less this frame says about this one.
        let d = (vec2<f32>(q) + 0.5 - p) * ratio;
        let w = exp(-dot(d, d) * 1.1);
        sum += c * w;
        total += w;
        close = max(close, w);
        m1 += c;
        m2 += c * c;
        let z = textureLoad(depth_t, q, 0);
        if z > best { best = z; from_ = q; }
    }
    m1 /= 9.0;
    let dev = sqrt(max(m2 / 9.0 - m1 * m1, vec3<f32>(0.0))) * 1.5;
    let now = sum / max(total, 1e-6);
    let was = uv + textureLoad(motion_t, from_, 0).xy * R.render.zw;
    var c = now;
    var gathered = close;
    if R.jitter.w < 0.5 && all(was > vec2<f32>(0.0)) && all(was < vec2<f32>(1.0)) {
        let l = last(was);
        let old = clamp(l.rgb, m1 - dev, m1 + dev);
        let much = min(l.a, 12.0);
        c = (old * much + now * close) / (much + close);
        gathered = much + close;
    }
    return Out(vec4<f32>(unpack(c), 1.0), vec4<f32>(c, gathered));
}
