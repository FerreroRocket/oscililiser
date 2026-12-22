// The classic look of the stone (release 0.5.0). Kept exactly as it was: users can go back to it.

const LOOK_SKY: f32 = 1.0;
const LOOK_KEY: f32 = 1.0;

fn look_shadow(k: u32, p: vec3<f32>, n: vec3<f32>, l: vec3<f32>) -> f32 {
    let q = F.key_vp[k] * vec4<f32>(p + n * 0.05 + l * 0.07, 1.0);
    if q.w <= 0.05 { return 0.0; }
    let ndc = q.xy / q.w;
    if max(abs(ndc.x), abs(ndc.y)) >= 1.0 { return 0.0; }
    let uv = ndc * vec2<f32>(0.5, -0.5) + 0.5;
    let z = q.z / q.w;
    if MIRROR || S.counts.y == 0u {
        return textureSampleCompareLevel(shadow_tex, shadow_samp, uv, k, z);
    }
    // 3x3 bilinear taps, tent weighted; wider far from the light, like a real lamp.
    let texel = (0.9 + 0.022 * q.w) / f32(textureDimensions(shadow_tex).x);
    var s = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let w = f32((2 - abs(x)) * (2 - abs(y)));
            s += w * textureSampleCompareLevel(shadow_tex, shadow_samp, uv + vec2<f32>(f32(x), f32(y)) * texel, k, z);
        }
    }
    return s / 16.0;
}

fn look_glint(n: vec3<f32>, l: vec3<f32>, v: vec3<f32>, gloss: f32) -> f32 {
    let h = normalize(l + v);
    let nh = max(dot(n, h), 0.0);
    return pow(nh, gloss) * (gloss + 8.0) * 0.04;
}

// How a lamp's light goes round a shape.
fn look_wrap(nl: f32, ao: f32) -> f32 {
    let wrap = max((nl + 0.18) / 1.18, 0.0);
    return wrap * wrap * 1.7 + 0.16 * ao;
}
fn look_contact(at: vec2<f32>, dist: f32) -> f32 {
    return 1.0;
}
fn look_surface(s: ptr<function, Surface>, i: VsOut, nl: vec3<f32>, kind: u32, fresh: f32, px: f32) {}

fn look_ambient(p: vec3<f32>, n: vec3<f32>, flat_n: vec3<f32>, rest: vec3<f32>, ao: f32) -> vec3<f32> {
    let up = 0.5 + 0.5 * n.y;
    var light = F.ambient.rgb * (0.55 + 0.6 * up + 0.7 * abs(n.x)) * ao;
    // Daylight of the windows washes softly down the walls.
    light += (F.colors[0].rgb * 0.6 + F.colors[2].rgb * 0.8) * (F.ambient.w * 0.012 * ao * smoothstep(2.0, 24.0, rest.y));
    return light;
}
fn look_gleam(p: vec3<f32>, n: vec3<f32>, flat_n: vec3<f32>, v: vec3<f32>, gloss: f32, f0: vec3<f32>, ao: f32) -> vec3<f32> {
    return vec3<f32>(0.0);
}
// Alpha of the scene's colour.
fn look_mark(i: VsOut) -> f32 {
    return 1.0;
}
