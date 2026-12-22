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
        // An equaliser round the horizon: low notes behind the altar, high ones behind the visitor, alike on
        // both sides. Every ridge is a row of peaks that stand still and grow.
        let at = abs(atan2(q.x, -q.y)) / PI;
        let row = d / 58.0;
        let ridge = pow(0.5 + 0.5 * cos(TAU * (row - 0.5)), 1.6);
        let n = n3(vec3<f32>(q / 260.0, 0.43));
        let tooth = 0.45 + 0.55 * pow(abs(sin(at * PI * 11.0 + floor(row) * 1.9)), 1.5);
        return (0.10 + 0.95 * band(at)) * ridge * tooth * (0.7 + 0.6 * n.r);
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
        // Terraces round the church; each takes its turn.
        let k = max(d - 46.0, 0.0) / 26.0;
        let i = floor(k);
        let f = fract(k);
        let step_ = smoothstep(0.0, 0.16, f) * (1.0 - smoothstep(0.84, 1.0, f));
        let up = 0.5 + 0.5 * sin(go * 1.6 - i * 1.05);
        return step_ * (0.12 + 0.60 * up * up + 0.55 * band(fract(i * 0.381966)));
    }
    if kind == VORTEX {
        let a = atan2(q.x, q.y);
        let arms = 0.5 + 0.5 * sin(3.0 * a - 9.0 * log(max(d, 20.0) / 20.0) - go * 1.3);
        return smoothstep(40.0, 330.0, d) * (0.30 + 0.85 * pow(arms, 1.6));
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
    return react() * room * full * (h * F.land2.x + 0.22 * shocks(p).x * far);
}
// The colour cycle: theme colours run into each other as `x` (turns) and the land's hue go round.
fn land_color(x: f32) -> vec3<f32> {
    let t = fract(x + F.land2.z) * 3.0;
    let i = u32(t);
    let f = smoothstep(0.15, 0.85, fract(t));
    var c = array<vec3<f32>, 4>(F.colors[0].rgb, F.colors[1].rgb, F.colors[3].rgb, F.colors[0].rgb);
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
