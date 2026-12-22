// The camera's part: standing things, and the sky at infinity. After frame.wgsl and motion.wgsl.
@group(1) @binding(0) var depth_t: texture_depth_2d;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return fullscreen(i);
}
@fragment
fn fs_camera(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let z = textureLoad(depth_t, vec2<i32>(at.xy), 0);
    let ndc = at.xy / M.size.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let ray = F.cam_fwd.xyz + F.cam_right.xyz * F.cam_right.w * ndc.x + F.cam_up.xyz * F.cam_up.w * ndc.y;
    // eye + ray * near / z, times z: right at infinity too. Relative to the eye, where numbers are small.
    let q = F_was.view_proj * vec4<f32>(ray * 0.05, 0.0) + F_was.view_proj * vec4<f32>(F.eye.xyz, 1.0) * z;
    if q.w < 1e-6 { return vec4<f32>(0.0); }
    return vec4<f32>(step_px(ndc, q.xy / q.w), 0.0, 0.0);
}
