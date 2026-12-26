// For what is drawn over an upscaled picture, at its full size and without the jitter. The church's depth and
// haze are the small picture's.

struct Moved {
    jitter: vec4<f32>, // clip space: this frame's, the last one's
    size: vec4<f32>,   // pixels of the small picture
}
@group(3) @binding(0) var<uniform> M: Moved;
@group(3) @binding(1) var depth_t: texture_depth_2d;
@group(3) @binding(2) var haze_t: texture_2d<f32>; // half as wide; a = distance
@group(3) @binding(3) var haze_samp: sampler;

// Where a spot of the full picture is in the small one, pixels.
fn small_px(clip: vec2<f32>) -> vec2<f32> {
    return clip * F.size.zw * M.size.xy + M.jitter.xy * vec2<f32>(0.5, -0.5) * M.size.xy;
}
// The four depths around it: position, weight, depth.
struct Near {
    off: vec2<f32>, // from the spot, pixels of the small picture
    w: f32,
    z: f32,
}
fn near_depth(at: vec2<f32>, k: i32) -> Near {
    let base = floor(at - 0.5);
    let f = at - 0.5 - base;
    let o = vec2<f32>(vec2<i32>(k & 1, k >> 1u));
    let w = mix(1.0 - f, f, o);
    let q = clamp(base + o, vec2<f32>(0.0), M.size.xy - 1.0);
    return Near(o - f, w.x * w.y, textureLoad(depth_t, vec2<i32>(q), 0));
}
fn haze_at(at: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(haze_t, haze_samp, at / M.size.xy, 0.0);
}
// What gets through it, as in hazed (post.wgsl).
fn through(haze: vec4<f32>) -> f32 {
    return exp(-haze.a * 0.0035 * F.clock.w);
}
