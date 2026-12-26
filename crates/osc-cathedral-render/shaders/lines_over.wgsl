// The neon lines over an upscaled picture: thin distant lines survive no upscaler. After lines.wgsl and over.wgsl.
@fragment
fn fs_line_over(i: LineOut) -> @location(0) vec4<f32> {
    var c = line_light(i).rgb;
    // Hidden where all of the church around this spot is nearer.
    let at = small_px(i.clip.xy);
    var seen = 0.0;
    for (var k = 0; k < 4; k++) {
        let n = near_depth(at, k);
        seen += n.w * step(n.z, i.clip.z);
    }
    c *= smoothstep(0.0, 0.5, seen);
    let much = max(c.r, max(c.g, c.b));
    if much < 1e-4 { discard; }
    // Everything hazed does, as they replace what is behind them.
    let haze = haze_at(at);
    c = c * through(haze) + haze.rgb * min(much * 8.0, 1.0);
    let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let punch = clamp(pow(max(l, 1e-4) / 0.30, 0.38), 0.25, 1.35);
    c *= mix(1.0, punch, smoothstep(80.0, 118.0, haze.a));
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1000.0)), 1.0);
}
