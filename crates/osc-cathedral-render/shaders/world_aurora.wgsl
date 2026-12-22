@fragment
fn fs_sky(v: SkyV) -> @location(0) vec4<f32> {
    return sky_out(AURORA, vec3<f32>(0.1), 0.0);
}
