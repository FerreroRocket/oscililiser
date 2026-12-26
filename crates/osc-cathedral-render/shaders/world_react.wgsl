// Reactive environments: what every world's land has in common (after world_common.wgsl).
// osc_core::cathedral::LandShow, from src/frame.rs. With `react()` = 0 nothing here changes a pixel.

const CALM: f32 = 0.0;
const SWELL: f32 = 1.0;
const PEAKS: f32 = 2.0;
const CANYON: f32 = 3.0;
const RINGS_: f32 = 4.0;
const VORTEX: f32 = 5.0;

// 0 = the land lies as it always did .. 1.
fn react() -> f32 {
    return F.land.w;
}
// The user's sliders: how high the land rises, and how far the city's buildings move. 1 = as designed, 0..2.
fn hill_share() -> f32 {
    return F.land3.x;
}
fn wobble() -> f32 {
    return F.land3.y;
}
// The music's spectrum at x = 0 (low) .. 1 (high), smooth between its 8 bands.
fn band(x: f32) -> f32 {
    let t = clamp(x, 0.0, 1.0) * 7.0;
    let i = u32(min(t, 6.0));
    let f = smoothstep(0.0, 1.0, t - f32(i));
    var v = array<f32, 8>(F.bands[0].x, F.bands[0].y, F.bands[0].z, F.bands[0].w, F.bands[1].x, F.bands[1].y, F.bands[1].z, F.bands[1].w);
    return mix(v[i], v[i + 1u], f);
}
// Metres from the church's walls (< 0 = on its ground).
fn from_church(p: vec2<f32>) -> f32 {
    let q = abs(p - vec2<f32>(0.0, -38.0)) - vec2<f32>(21.4, 40.5);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
}
// The rings of the land's own shocks: (height -1..1 or so, light 0..1, hue offset).
fn shocks(p: vec2<f32>) -> vec3<f32> {
    let d = distance(p, CHURCH.xz);
    var o = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let s = F.shocks[i]; // radius, strength, width, hue
        if s.y <= 0.0 { continue; }
        let x = (d - s.x) / max(s.z, 0.5);
        let g = exp(-x * x);
        // A crest with a trough behind it.
        o.x += s.y * (g - 0.45 * exp(-sq(x + 1.7)));
        o.y += s.y * g;
        o.z += s.w * s.y * g;
    }
    return o;
}
// Rings: which terrace is d metres from the middle, and how high it stands.
fn ring_at(d: f32) -> f32 {
    return log(max(d, 46.0) / 46.0) * 3.8;
}
fn ring_top(i: f32) -> f32 {
    if i < 0.0 { return 0.0; }
    let up = 0.5 + 0.5 * sin(F.land2.y * 1.6 - i * 1.05);
    return min(0.05 + 0.075 * i, 0.5) + 0.22 * up * up + 0.42 * band(fract(i * 0.381966)) * min(0.4 + 0.2 * i, 1.0);
}
// Vortex: 1 along the arms, 0 between them.
fn vortex_arm(q: vec2<f32>, d: f32) -> f32 {
    return 0.5 + 0.5 * sin(3.0 * atan2(q.x, q.y + 1e-4) - 7.0 * log(max(d, 20.0) / 20.0) - F.land2.y * 1.3);
}
// One shape at p, -0.3..1 (a part of the full height).
fn land_form(kind: f32, p: vec2<f32>) -> f32 {
    let go = F.land2.y;
    let q = p - CHURCH.xz;
    let d = length(q);
    if kind == SWELL {
        let a = sin(q.x * 0.031 + q.y * 0.012 - go * 0.9);
        let b = sin(q.y * 0.043 - q.x * 0.017 - go * 0.63 + 1.3);
        let c = sin((q.x + q.y) * 0.079 + go * 1.4);
        return 0.42 + 0.30 * a + 0.22 * b + 0.06 * c;
    }
    if kind == PEAKS {
        // Mountains as an equaliser: low notes behind the altar, high ones behind the visitor, alike on both
        // sides. Every peak stands still and grows with its band; spurs run down from the tips.
        let n = n3(vec3<f32>(q / 640.0, 0.43));
        let m = n3(vec3<f32>(q / 215.0, 0.81));
        let at = clamp(abs(atan2(q.x, -q.y)) / PI + 0.30 * (n.r - 0.5), 0.0, 1.0);
        let tip = smoothstep(0.18, 0.95, n.g);
        let peak = tip * tip * 1.15 + tip * (0.42 * m.a - 0.10);
        return (0.16 + 1.0 * band(at)) * peak;
    }
    if kind == CANYON {
        // Walls along the nave's axis, strata rushing towards the altar.
        let n = n3(vec3<f32>(q.x / 170.0, (q.y + go * 26.0) / 150.0, 0.17));
        let m = n3(vec3<f32>(q.x / 47.0, (q.y + go * 26.0) / 60.0, 0.71));
        let w = 40.0 + 26.0 * (n.r - 0.5) + 8.0 * F.world2.w;
        let wall = smoothstep(w - 12.0, w + 34.0, abs(q.x));
        let steps = wall * 5.0;
        let ledge = (floor(steps) + smoothstep(0.55, 0.95, fract(steps))) / 5.0;
        return mix(wall, ledge, 0.7) * (0.75 + 0.5 * n.g) + 0.10 * (m.r - 0.5) * wall;
    }
    if kind == RINGS_ {
        // An amphitheatre: terraces round the church, wider with distance; each takes its turn.
        let k = ring_at(d);
        let i = floor(k);
        return mix(ring_top(i - 1.0), ring_top(i), smoothstep(0.0, 0.20, fract(k)));
    }
    if kind == VORTEX {
        // A bowl of spiral arms, turning.
        return smoothstep(36.0, 300.0, d) * (0.26 + 0.92 * pow(vortex_arm(q, d), 1.7));
    }
    return 0.0;
}
// How much the land may rise at p: nothing at the church, all of it from about 60 m off, fading at the horizon.
fn land_room(p: vec2<f32>) -> f32 {
    let d = from_church(p);
    return smoothstep(3.0, 62.0, d) * (1.0 - 0.75 * smoothstep(900.0, 4000.0, d));
}
// Height above rest, metres; `full` = that of a shape at height 1. Shocks run through every shape.
fn land_rise(p: vec2<f32>, full: f32) -> f32 {
    if react() <= 0.0 { return 0.0; }
    let room = land_room(p);
    if room <= 0.0 { return 0.0; }
    var h = 0.0;
    if F.land.z < 1.0 { h += (1.0 - F.land.z) * land_form(F.land.x, p); }
    if F.land.z > 0.0 { h += F.land.z * land_form(F.land.y, p); }
    let far = 1.0 - smoothstep(300.0, 1200.0, from_church(p));
    return react() * hill_share() * room * full * (h * F.land2.x + 0.22 * shocks(p).x * far);
}
// The colour cycle: theme colours run into each other as `x` (turns) and the land's hue go round. All of them
// are full colours: the deep one at full light, not the pale spark.
fn land_color(x: f32) -> vec3<f32> {
    let t = fract(x + F.land2.z) * 3.0;
    let i = u32(t);
    let f = smoothstep(0.15, 0.85, fract(t));
    let deep = F.colors[2].rgb;
    let full = deep / max(max(deep.r, max(deep.g, deep.b)), 1e-3);
    var c = array<vec3<f32>, 4>(F.colors[0].rgb, F.colors[1].rgb, full, F.colors[0].rgb);
    return mix(c[i], c[i + 1u], f);
}
// A natural colour turned round the colour wheel with the land (by at most `reach` turns either way), at the
// same brightness.
fn shifted(c: vec3<f32>, reach: f32) -> vec3<f32> {
    if react() <= 0.0 { return c; }
    let a = TAU * reach * react() * sin(TAU * F.land2.z);
    let k = vec3<f32>(0.57735);
    let r = c * cos(a) + cross(k, c) * sin(a) + k * dot(k, c) * (1.0 - cos(a));
    let o = max(r, vec3<f32>(0.0));
    let y = vec3<f32>(0.2126, 0.7152, 0.0722);
    return o * (dot(c, y) / max(dot(o, y), 1e-5));
}
// `reach` for `shifted` and `sky_answer` that only ever turns one way: red to violet and never to mustard.
fn one_way(reach: f32) -> f32 {
    return -reach * sign(sin(TAU * F.land2.z));
}
// --- the painted skies ---
// They lie infinitely far off, so they never bend: what moves up there are the clouds of world_air.wgsl.
const EYE_OF_SKY: vec3<f32> = vec3<f32>(0.0, 0.42, -0.90752); // over the altar

// The land's shocks, on their way up the dome a little after they crossed the ground: strength at rd, with the
// place in the wave (-: not there yet).
fn sky_shock(up: f32, i: i32) -> vec2<f32> {
    let s = F.shocks[i];
    if s.y <= 0.0 { return vec2<f32>(0.0); }
    let at = (s.x - 110.0) / 330.0;
    let x = (up - at) / (0.13 + 0.14 * max(at, 0.0));
    return vec2<f32>(s.y * exp(-x * x) * exp(-1.1 * max(at, 0.0)) * smoothstep(50.0, 150.0, s.x), x);
}
// A finished sky with the land's life in it: its colours turn by up to `reach` and run through the land's cycle,
// and the shocks cross it as soft fronts.
fn sky_answer(c: vec3<f32>, rd: vec3<f32>, reach: f32) -> vec3<f32> {
    if react() <= 0.0 { return c; }
    let k = react();
    let up = asin(clamp(rd.y, -1.0, 1.0));
    var o = shifted(c, reach);
    // Matter takes the colour of its place in the cycle; the brightest cores keep their own.
    let y = luminance(o);
    let paint = land_color(0.38 * acos(clamp(dot(rd, EYE_OF_SKY), -1.0, 1.0)));
    o = mix(o, paint * (y / max(luminance(paint), 0.12)), k * 0.35 * smoothstep(1.2, 0.2, y));
    for (var i = 0; i < 4; i++) {
        let w = k * sky_shock(up, i).x;
        if w > 0.0 {
            o = o * (1.0 + 0.8 * w) + land_color(F.shocks[i].w + 0.33) * w * (0.015 + 0.09 * smoothstep(0.0, 0.12, y));
        }
    }
    return o;
}
