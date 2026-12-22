// World 0: a clear night. The Milky Way, a soft moon, and a moonlit sea of cloud far below.

@fragment
fn fs_sky(v: SkyV) -> @location(0) vec4<f32> {
    // What drifts moves with the land; air, moon and horizon stay.
    let own = sky_ray(v);
    let rd = sky_warp(own, 1.0);
    let moon = vec3<f32>(0.4153, 0.4742, -0.7763);
    let band = vec3<f32>(0.6810, 0.5676, 0.4627);
    let t = phase();
    // Air.
    let y = own.y;
    var c = mix(vec3<f32>(0.0035, 0.0065, 0.018), vec3<f32>(0.018, 0.040, 0.085), exp(-max(y, 0.0) * 4.5));
    // Milky Way: a bright core towards the altar, clumps, and dust along the middle.
    let b = dot(rd, band);
    let core_dir = normalize(vec3<f32>(-0.45, 0.10, -0.89) - band * dot(vec3<f32>(-0.45, 0.10, -0.89), band));
    let core = pow(clamp(dot(rd, core_dir) * 0.5 + 0.5, 0.0, 1.0), 6.0);
    let w = n3(rd * 0.55 + vec3<f32>(0.2, 0.0, 0.7));
    let q = rd * 1.3 + (w.rgb - 0.5) * 0.35;
    let s = n3(q);
    let f = n3(q * 3.1 + 0.37);
    let clumps = s.r * 0.65 + f.r * 0.35;
    let width = 0.13 + 0.12 * core;
    let glow = exp(-sq(b / width)) * (0.25 + 1.5 * smoothstep(0.35, 0.72, clumps));
    let lane = exp(-sq((b + (w.b - 0.5) * 0.22) / (0.045 + 0.05 * core)));
    let dust = smoothstep(0.38, 0.66, f.b * 0.45 + s.b * 0.55) * exp(-sq(b / 0.16)) + lane * smoothstep(0.32, 0.60, s.a * 0.5 + f.b * 0.4);
    let hue = mix(vec3<f32>(0.26, 0.40, 0.85), vec3<f32>(0.98, 0.66, 0.52), clamp(core * 0.75 + (s.g - 0.45) * 1.2, 0.0, 1.0));
    c += tint(hue, F.colors[0].rgb, 0.18) * glow * smoothstep(-0.01, 0.14, y) * (0.045 + 0.20 * core) * exp(-1.9 * dust);
    c += vec3<f32>(0.75, 0.16, 0.34) * sq(smoothstep(0.58, 0.80, f.g * 0.5 + s.r * 0.6)) * exp(-sq(b / 0.10)) * 0.08;
    // Moon glow.
    let m = clamp(dot(own, moon), -1.0, 1.0);
    let a = acos(m);
    c += vec3<f32>(0.55, 0.68, 0.95) * (0.10 * exp(-max(a - 0.135, 0.0) * 9.0) + 0.030 * exp(-a * 2.2));
    var clear = exp(-1.2 * dust * 0.7) * smoothstep(0.0, 0.12, y);
    // The sea of cloud.
    let sea = cloud_sea(rd, 420.0, 260.0, 1900.0, 0.10, moon, vec2<f32>(t * 6.0, t * 2.5), jitter(v.pos.xy));
    if y < 0.0 {
        let haze = select(0.0, exp(-sea.w / 9000.0), sea.w < 9e5);
        let lit = vec3<f32>(0.42, 0.56, 0.88) * sq(sea.x) * 0.62 + vec3<f32>(0.010, 0.018, 0.042) * sea.z;
        let glint = pow(clamp(dot(normalize(vec3<f32>(rd.x, -rd.y, rd.z)), moon), 0.0, 1.0), 10.0);
        let cloud = lit * (0.55 + 1.7 * glint);
        let air = vec3<f32>(0.018, 0.040, 0.085) + vec3<f32>(0.55, 0.68, 0.95) * 0.030 * exp(-a * 2.2);
        c = vec3<f32>(0.003, 0.006, 0.018) * (1.0 - sea.z) + cloud;
        c = mix(air, c, haze);
    }
    return sky_out(NIGHT, sky_answer(c, own, rd, 0.16, 0.45 * smoothstep(0.0, 0.2, y)), clear);
}
