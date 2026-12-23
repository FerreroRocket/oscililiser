// CRT post: barrel curvature, chromatic aberration, bloom + halation + haze, scanlines,
// aperture-grille mask, vignette, grain, strobe, tonemap. One fullscreen pass into the target.

@group(1) @binding(0) var fast_t: texture_2d<f32>;   // fast phosphor
@group(1) @binding(1) var slow_t: texture_2d<f32>;   // slow phosphor
@group(1) @binding(2) var bloom_t: texture_2d<f32>;  // bloom level 1 (sum of all levels)
@group(1) @binding(3) var halo_t: texture_2d<f32>;   // a deep bloom level: halation / haze
@group(1) @binding(4) var smp: sampler;
@group(1) @binding(5) var stage_t: texture_2d<f32>;  // Phase 14 stage light (lights through haze), reduced res

// Virtual scanlines over the screen height, independent of the output resolution.
const SCANLINE_COUNT: f32 = 300.0;
// Halation is light scattered inside the glass: wide, slightly warmer than the beam.
const HALATION_TINT: vec3<f32> = vec3(1.0, 0.85, 0.75);
// Overdriven phosphor: light above this bleeds toward white.
const WHITE_KNEE: f32 = 2.5;
const WHITE_BLEED: f32 = 0.35;
// Phase 14E: where the light is mostly stage light (beams through haze), the white bleed starts much
// higher, so saturated beams keep their colour and only the hottest cores (lenses, laser cores) go white.
const STAGE_WHITE_KNEE: f32 = 7.0;

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn light_at(uv: vec2<f32>) -> vec3<f32> {
    let core = textureSampleLevel(fast_t, smp, uv, 0.0).rgb + textureSampleLevel(slow_t, smp, uv, 0.0).rgb;
    let glow = textureSampleLevel(bloom_t, smp, uv, 0.0).rgb;
    let wide = textureSampleLevel(halo_t, smp, uv, 0.0).rgb;
    return core + glow * F.bloom + wide * (F.halation * HALATION_TINT + vec3(F.haze));
}

fn srgb_encode(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3(0.0031308));
}

@fragment
fn fs_crt(in: FsIn) -> @location(0) vec4<f32> {
    // --- barrel curvature: sample further out toward the edges, so straight lines bow and the
    // picture sits on a curved glass face with rounded corners.
    // Grille and grain are the same in both eyes' pictures.
    let px = in.pos.xy - vec2(F.origin_x, F.origin_y);
    let p = in.uv * 2.0 - 1.0;
    let aspect = F.size.x * F.inv_size.y;
    let q = p * vec2(1.0, 1.0 / aspect);
    let warped = p * (1.0 + F.curvature * dot(q, q) * vec2(1.0, aspect * 0.5 + 0.5));
    let uv = warped * 0.5 + 0.5;

    // Soft rounded-corner bezel.
    let edge = abs(warped);
    let corner = 0.035;
    let d = length(max(edge - vec2(1.0 - corner), vec2(0.0))) - corner;
        // No bezel on the flat edge overlay.
    let screen = select(
        1.0 - smoothstep(-0.006, 0.002, max(d, max(edge.x, edge.y) - 1.0)),
        1.0,
        F.edge_overlay > 0.5,
    );
    // Stage light is in front of the glass: flat (no curvature), over the bezel too, not scanlined.
    let stage = max(textureSampleLevel(stage_t, smp, in.uv, 0.0).rgb, vec3(0.0));
    if (screen <= 0.0 && max3(stage) <= 0.0) {
        return vec4(0.0, 0.0, 0.0, select(1.0, 0.0, F.edge_overlay > 0.5));
    }

    // --- chromatic aberration: radial, growing toward the edges.
    let radial = warped * vec2(aspect, 1.0);
    let ca = F.chroma * F.inv_size.y * 2.0 * length(radial);
    let dir = select(vec2(0.0), normalize(warped), length(warped) > 1e-5);
    let off = dir * ca;
    var c = vec3(
        light_at(uv + off).r,
        light_at(uv).g,
        light_at(uv - off).b,
    );

    // --- scanlines: each virtual line is a vertical Gaussian beam profile that widens as it gets
    // brighter (bright lines bleed into the gaps, like a real CRT).
    let luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    let line = uv.y * SCANLINE_COUNT;
    let y = fract(line) - 0.5;
    let w = mix(0.20, 0.42, clamp(luma * 0.6, 0.0, 1.0));
    let profile = exp(-0.5 * y * y / (w * w)) / (w * 2.5066);   // mean over a line ~ 1
    c *= mix(1.0, profile, F.scanlines);

    // --- aperture grille: vertical RGB stripes in output pixels.
    let stripe = u32(px.x) % 3u;
    // Select the lit channel without a dynamically indexed write (FXC/DX12 can't compile those).
    let lit = vec3<f32>(vec3<u32>(0u, 1u, 2u) == vec3(stripe));
    let m = mix(vec3(1.0 - F.mask), vec3(1.0), lit);
    c *= m * (1.0 + F.mask * 0.66);

    // --- unlit glass, vignette, grain.
    c += F.background.rgb;
    let v = clamp(16.0 * uv.x * uv.y * (1.0 - uv.x) * (1.0 - uv.y), 0.0, 1.0);
    c *= pow(v, F.vignette * 0.55);
    let n = hash12(px + fract(F.time * 7.31) * 517.0) - 0.5;
    c += (c + F.background.rgb) * n * F.grain * 2.0;
    // Edge overlay: the stage light is composited separately below (beams only, fading towards the centre).
    let stage_main = select(stage, vec3(0.0), F.edge_overlay > 0.5);
    c = c * screen + stage_main;

    // --- tonemap: hue-preserving 1 - e^-x on the brightest channel (per-channel curves would
    // clip green first and turn the phosphor mint), then overdriven spots bleed toward white.
    let x = max(c, vec3(0.0)) * F.exposure;
    let peak = max3(x);
    var t = x * ((1.0 - exp(-peak)) / max(peak, 1e-6));
    let stage_share = clamp(max3(stage_main) * F.exposure / max(peak, 1e-6), 0.0, 1.0);
    let knee = mix(WHITE_KNEE, STAGE_WHITE_KNEE, stage_share);
    let over = 1.0 - exp(-max(peak - knee, 0.0) * WHITE_BLEED);
    t = mix(t, vec3(max3(t)), over);

    // --- strobe (already limited by the Director's FlashLimiter; never generated here).
    if (F.strobe_level > 0.0) {
        var area = 1.0;
        if (F.strobe.a > 0.5) {
                        // Edge-only: a frame around the screen, not the whole picture. This mask lights ≈0.243 of the
            // screen; the Director's `Controls::edge_area` (0.25) must stay ≥ that for the FlashLimiter.
            let e = max(abs(p.x), abs(p.y));
            area = smoothstep(0.82, 0.92, e);
        }
        area *= screen;
                // Colour clamped to 0..1, matching the luminance the FlashLimiter assumed.
        t = mix(t, clamp(F.strobe.rgb, vec3(0.0), vec3(1.0)), clamp(F.strobe_level, 0.0, 1.0) * area);
    }

    if (F.encode_srgb > 0.5) {
        t = srgb_encode(t);
    }
    if (F.edge_overlay > 0.5) {
        // Edge mode: only a frame band is drawn; the inside is fully transparent so the desktop shows.
        // Same geometry as the edge-only strobe mask above (the FlashLimiter assumes ≈0.25 of the screen).
                // Opacity follows brightness, so dark glass is see-through and only light covers the desktop:
        // glow over your windows rather than a black frame. (alpha ≥ every colour channel: premultiplied.)
        let e = max(abs(p.x), abs(p.y));
        let band = smoothstep(0.86, 0.94, e);
        // Stage beams reach a little further in than the band and fade out towards the centre. Only light
        // is drawn: no glass, no haze veil, nothing where there is no beam (alpha follows brightness).
        let sx = max(stage, vec3(0.0)) * F.exposure;
        let speak = max3(sx);
        var ts = sx * ((1.0 - exp(-speak)) / max(speak, 1e-6));
        if (F.encode_srgb > 0.5) {
            ts = srgb_encode(ts);
        }
        let reach = smoothstep(0.55, 0.9, e);
        let col = min(t * band + ts * reach, vec3(1.0));
        let a = max(band * clamp(2.0 * max3(t), 0.0, 1.0), reach * clamp(2.0 * max3(ts), 0.0, 1.0));
        return vec4(col, max(a, max3(col)));
    }
    return vec4(t, 1.0);
}
