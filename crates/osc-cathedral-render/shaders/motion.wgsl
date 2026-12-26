// How far everything moved since the last frame, for an upscaler: pixels, x right, y down, from here to where it
// was, without the jitter. First the camera's part for every pixel, then whatever moves by itself on top.
// src/motion.rs puts this after a shader that it has written out twice: `name` for now and `name_was` for the
// last frame (which reads F_was and poses_was).

struct Moved {
    jitter: vec4<f32>, // clip space: this frame's, the last one's
    size: vec4<f32>,   // pixels
}
@group(3) @binding(0) var<uniform> F_was: Frame;
@group(3) @binding(1) var<uniform> M: Moved;

struct MovedV {
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) now: vec3<f32>, // clip x, y, w
    @location(1) was: vec3<f32>,
}
fn moved(now: vec4<f32>, was: vec4<f32>) -> MovedV {
    return MovedV(now, now.xyw, was.xyw);
}
fn step_px(now: vec2<f32>, was: vec2<f32>) -> vec2<f32> {
    return ((was - M.jitter.zw) - (now - M.jitter.xy)) * vec2<f32>(0.5, -0.5) * M.size.xy;
}

@fragment
fn fs_moved(v: MovedV) -> @location(0) vec4<f32> {
    // It wasn't there, or was behind the eye: leave the camera's part.
    if v.was.z < 0.01 { discard; }
    let d = step_px(v.now.xy / v.now.z, v.was.xy / v.was.z);
    if dot(d, d) > 0.09 * dot(M.size.xy, M.size.xy) { discard; }
    return vec4<f32>(d, 0.0, 0.0);
}
