// Full-size parts every world shares: the upsampled sky, the moon and the stars.

@vertex
fn vs_backdrop(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return fullscreen(i);
}
@fragment
fn fs_backdrop(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(sky_at(pos.xy).rgb, 1.0);
}

// --- moon ---
const NIGHT_MOON: vec3<f32> = vec3<f32>(0.4153, 0.4742, -0.7763);
const RED_MOON: vec3<f32> = vec3<f32>(-0.2690, 0.3363, -0.9025);

struct MoonV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
}
@vertex
fn vs_moon(@builtin(vertex_index) v: u32) -> MoonV {
    let red = share(KOI) > share(NIGHT);
    let d = select(NIGHT_MOON, RED_MOON, red);
    let r = select(0.135, 0.30, red);
    let right = normalize(cross(d, vec3<f32>(0.0, 1.0, 0.0)));
    let up = cross(right, d);
    let c = corner(v) * 1.03;
    let p = F.view_proj * vec4<f32>(d + (right * c.x + up * c.y) * r, 0.0);
    return MoonV(p, c);
}
@fragment
fn fs_moon(v: MoonV) -> @location(0) vec4<f32> {
    let red = share(KOI) > share(NIGHT);
    let r = length(v.q);
    let edge = fwidth(r);
    let cover = clamp((1.0 - r) / max(edge, 1e-4) + 0.5, 0.0, 1.0);
    let n = vec3<f32>(v.q, sqrt(max(1.0 - r * r, 0.0)));
    // Seas and craters.
    let s = n * 0.21 + vec3<f32>(0.13, 0.41, 0.07);
    let a = n3(s);
    let b = n3(s * 2.7);
    let b2 = n3(s * 2.7 + vec3<f32>(0.012, 0.012, 0.0));
    let c = n3(s * 6.1);
    let c2 = n3(s * 6.1 + vec3<f32>(0.012, 0.012, 0.0));
    let sea = smoothstep(0.44, 0.60, a.r + (b.b - 0.5) * 0.35);
    let relief = (b.g - b2.g) * 1.6 + (c.g - c2.g) * 0.9;
    let sun = normalize(vec3<f32>(-0.62, 0.42, 0.62));
    let lit = smoothstep(-0.12, 0.75, dot(n, sun) + relief);
    var col = vec3<f32>(0.0);
    var clear = sky_at(v.pos.xy).a;
    if red {
        let rim = falloff(n.z, 2.2);
        let face = (0.66 + 0.9 * (b.r - 0.5) + relief * 1.5) * (1.0 - 0.55 * sea);
        col = mix(vec3<f32>(0.80, 0.006, 0.030), vec3<f32>(1.0, 0.050, 0.085), clamp(face, 0.0, 1.0)) * (0.25 + 0.85 * face);
        col += vec3<f32>(1.0, 0.10, 0.16) * rim * 0.7;
        col *= 0.95 * (0.85 + 0.15 * F.world2.w) * shown(KOI);
        col = shifted(col, one_way(0.08));
        clear /= max(share(KOI), 1e-3);
    } else {
        let base = mix(vec3<f32>(1.0, 0.97, 0.90), vec3<f32>(0.42, 0.45, 0.52), sea * 0.85);
        col = base * (lit * (0.45 + 1.1 * c.r) * 0.62 + 0.010) * shown(NIGHT);
        clear /= max(share(NIGHT), 1e-3);
    }
    return vec4<f32>(col * cover * clear, cover * clear * max(share(NIGHT), share(KOI)));
}

// --- stars ---
struct StarV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
}
const BAND: vec3<f32> = vec3<f32>(0.6810, 0.5676, 0.4627); // across the Milky Way

@vertex
fn vs_stars(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> StarV {
    var d = sphere_dir(seed(i, 0u), seed(i, 1u));
    let in_band = seed(i, 2u) < 0.55;
    if in_band {
        d = normalize(d - BAND * dot(d, BAND) * (1.0 - 0.22 * seed(i, 3u)));
    }
    if react() > 0.0 {
        // The stars go with their sky, half as far: all the way they would bunch up along its folds.
        d = normalize(1.5 * d - 0.5 * sky_warp(d, 1.0 - share(NEBULA)));
    }
    let clip_d = F.view_proj * vec4<f32>(d, 0.0);
    if clip_d.w < 0.05 {
        return StarV(NOWHERE, vec2<f32>(0.0), vec3<f32>(0.0));
    }
    let h = seed(i, 4u);
    let flux = 0.07 + 0.55 * pow(h, 7.0) + 4.5 * pow(h, 160.0) * select(1.0, 0.3, in_band);
    // Sharp points: sized in pixels, a little larger on big screens.
    let px = (0.52 + 0.55 * smoothstep(0.4, 4.0, flux)) * clamp(F.size.y / 1080.0, 1.0, 1.6);
    let temp = seed(i, 5u);
    var c = mix(vec3<f32>(1.0, 0.72, 0.48), vec3<f32>(0.62, 0.78, 1.0), smoothstep(0.1, 0.75, temp));
    c = mix(c, vec3<f32>(1.0), 0.35);
    // Quiet twinkling, livelier with the treble.
    let tw = sin(phase() * (1.5 + 3.0 * seed(i, 6u)) + TAU * seed(i, 7u));
    var level = 1.0 + (0.12 + 0.35 * F.world3.x) * tw;
    // Worlds with a bright sky show fewer.
    let dim = share(NIGHT) + share(NEBULA) * 0.8 + share(KOI) * 0.45 + share(AURORA) * 0.35 + share(ARMADA) * 0.9;
    if (share(NIGHT) > 0.5 && dot(d, NIGHT_MOON) > 0.9907) || (share(KOI) > 0.5 && dot(d, RED_MOON) > 0.956) {
        level = 0.0;
    }
    let k = corner(v);
    let pos = vec4<f32>(clip_d.xy + k * px * 3.2 * 2.0 * F.size.zw * clip_d.w, 0.0, clip_d.w);
    return StarV(pos, k * 3.2, c * flux * level * dim * F.world.w * 1.25);
}
@fragment
fn fs_stars(v: StarV) -> @location(0) vec4<f32> {
    let g = exp(-0.5 * dot(v.q, v.q)) - 0.006;
    // The sky's clearness already carries each world's share.
    let clear = sky_at(v.pos.xy).a;
    return vec4<f32>(v.c * max(g, 0.0) * clear * clear, 0.0);
}
