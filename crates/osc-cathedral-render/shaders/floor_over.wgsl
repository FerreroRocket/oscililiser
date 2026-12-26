// The floor's reflections over an upscaled picture. They move differently from the floor they are in, and an
// upscaler can follow only one of the two. After stone.wgsl and over.wgsl.
@fragment
fn fs_floor_over(i: VsOut) -> @location(0) vec4<f32> {
    let zx = dpdx(i.clip.z);
    let zy = dpdy(i.clip.z);
    let r = mirrored_light(i);
    // The brass mirrors nothing. But where the small picture can't show a strip (the upscaler spreads its light
    // out), cutting it out of the reflection would leave a black line.
    let turn = f32(i.ids.y & 1023u) * 3.14159265 / 1024.0;
    let across = dot(i.local.xz, vec2<f32>(cos(turn), sin(turn)));
    let width = f32(i.ids.y >> 10u) * 1e-4 / max(length(vec2<f32>(dpdx(across), dpdy(across))), 1e-6);
    let brass = i.ids.z == 2u;
    if !(brass || i.ids.z == 1u) || pieces[i.ids.x].zone != ZONE_FLOOR { discard; }
    let shown = select(1.0, 1.0 - smoothstep(0.7, 1.6, width * M.size.x * F.size.z), brass);
    // Only where the floor is what shows: around this spot its depth goes on as a plane.
    let at = small_px(i.clip.xy);
    let to_full = F.size.xy / M.size.xy;
    var seen = 0.0;
    for (var k = 0; k < 4; k++) {
        let n = near_depth(at, k);
        let d = n.off * to_full;
        seen += n.w * step(abs(n.z - (i.clip.z + zx * d.x + zy * d.y)), i.clip.z * 0.01);
    }
    // 2 = it stands still and may be steadied (settle.wgsl).
    let still = poses[i.ids.x].pos.w <= 0.0 && F.floor.z <= 0.0;
    let c = clamp(r * seen * shown * through(haze_at(at)), vec3<f32>(0.0), vec3<f32>(24.0));
    return vec4<f32>(c, select(1.0, 2.0, still));
}
