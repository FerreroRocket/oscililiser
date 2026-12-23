// The floor's reflections over an upscaled picture. They move differently from the floor they are in, and an
// upscaler can follow only one of the two. After stone.wgsl and over.wgsl.
@fragment
fn fs_floor_over(i: VsOut) -> @location(0) vec4<f32> {
    let zx = dpdx(i.clip.z);
    let zy = dpdy(i.clip.z);
    let r = mirrored_light(i);
    if i.ids.z != 1u || pieces[i.ids.x].zone != ZONE_FLOOR { discard; }
    // Only where the floor is what shows: around this spot its depth goes on as a plane.
    let at = small_px(i.clip.xy);
    let to_full = F.size.xy / M.size.xy;
    var seen = 0.0;
    for (var k = 0; k < 4; k++) {
        let n = near_depth(at, k);
        let d = n.off * to_full;
        seen += n.w * step(abs(n.z - (i.clip.z + zx * d.x + zy * d.y)), i.clip.z * 0.01);
    }
    return vec4<f32>(clamp(r * seen * through(haze_at(at)), vec3<f32>(0.0), vec3<f32>(24.0)), 0.0);
}
