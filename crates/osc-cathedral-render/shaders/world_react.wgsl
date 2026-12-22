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
    return react() * room * full * (h * F.land2.x + 0.22 * shocks(p).x * far);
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
// --- the skies move as the land does ---
// Everything turns about the same place: over the altar, where the visitor looks.
const EYE_OF_SKY: vec3<f32> = vec3<f32>(0.0, 0.42, -0.90752);

// Which way, and how far, one shape draws the sky at rd (a tangent, about radians). Even everywhere: each push
// dies away where its own coordinates have a pole.
fn sky_move(kind: f32, rd: vec3<f32>) -> vec3<f32> {
    let go = F.land2.y;
    let high = min(F.land2.x, 1.3);
    let c = clamp(dot(rd, EYE_OF_SKY), -1.0, 1.0);
    let ang = acos(c);
    let to_eye = EYE_OF_SKY - rd * c;
    if kind == SWELL {
        // Slow waves fold it from two sides.
        let a = sin(dot(rd, vec3<f32>(3.1, 1.7, 1.2)) - go * 0.33);
        let b = sin(dot(rd, vec3<f32>(-2.0, 3.3, 2.3)) + go * 0.26 + 1.7 * a);
        return high * (vec3<f32>(0.08, 0.14, -0.04) * a + vec3<f32>(0.10, -0.09, 0.08) * b);
    }
    if kind == PEAKS {
        // Towers rise, one band to a bearing.
        let az = atan2(rd.x, -rd.z + 1e-5);
        let up = band(abs(az) / PI) * (0.55 + 0.45 * cos(az * 9.0)) + 0.25 * cos(az * 4.0);
        return vec3<f32>(0.0, -0.44 * high * up * (1.0 - rd.y * rd.y), 0.0);
    }
    if kind == CANYON {
        // It parts along the nave, over the visitor's head, and leans away on both sides.
        let near = exp(-sq(rd.x / 0.42));
        return high * vec3<f32>(-0.80 * rd.x * near, 0.0, 0.0);
    }
    if kind == RINGS_ {
        // Shells run outwards from over the altar.
        return to_eye * high * 0.085 * sin(ang * 11.0 - go * 1.6);
    }
    if kind == VORTEX {
        // Wound up round the eye; it breathes, so that it never winds itself to threads.
        let turn = high * (2.9 + 0.35 * sin(go * 0.31)) * exp(-1.35 * ang) + 0.10 * sin(go * 0.19);
        let r = rd * cos(turn) + cross(EYE_OF_SKY, rd) * sin(turn) + EYE_OF_SKY * c * (1.0 - cos(turn));
        return r - rd;
    }
    return 0.03 * vec3<f32>(sin(rd.y * 3.0 + go * 0.2), sin(rd.z * 3.0 - go * 0.17), 0.0);
}
// The land's shocks, on their way up the dome a little after they crossed the ground: strength at rd, with the
// place in the wave (-: not there yet).
fn sky_shock(up: f32, i: i32) -> vec2<f32> {
    let s = F.shocks[i];
    if s.y <= 0.0 { return vec2<f32>(0.0); }
    let at = (s.x - 110.0) / 330.0;
    let x = (up - at) / (0.13 + 0.14 * max(at, 0.0));
    return vec2<f32>(s.y * exp(-x * x) * exp(-1.1 * max(at, 0.0)) * smoothstep(50.0, 150.0, s.x), x);
}
// Where a sky must be looked up to show it moved, in place of rd. `hold` = 1 keeps the horizon and all below it
// where they are, 0 = there is no horizon.
fn sky_warp(rd: vec3<f32>, hold: f32) -> vec3<f32> {
    if react() <= 0.0 { return rd; }
    var m = vec3<f32>(0.0);
    if F.land.z < 1.0 { m += (1.0 - F.land.z) * sky_move(F.land.x, rd); }
    if F.land.z > 0.0 { m += F.land.z * sky_move(F.land.y, rd); }
    // The low notes push everything outwards from the eye.
    let c = dot(rd, EYE_OF_SKY);
    m += (EYE_OF_SKY - rd * c) * 0.17 * (F.bands[0].x * 0.6 + F.bands[0].y * 0.4) * (0.6 + 0.4 * c);
    let up = asin(clamp(rd.y, -1.0, 1.0));
    for (var i = 0; i < 4; i++) {
        let k = sky_shock(up, i);
        m.y -= 0.16 * k.x * (1.0 - rd.y * rd.y);
    }
    let free = mix(1.0, smoothstep(0.0, 0.30, rd.y), hold);
    var o = normalize(rd + m * react() * free);
    if hold > 0.0 {
        o.y = max(o.y, min(rd.y, 0.02));
        o = normalize(o);
    }
    return o;
}
// Light that draws the shape in the sky, 0..1.
fn sky_form(kind: f32, rd: vec3<f32>) -> f32 {
    let go = F.land2.y;
    let ang = acos(clamp(dot(rd, EYE_OF_SKY), -1.0, 1.0));
    if kind == SWELL {
        let a = sin(dot(rd, vec3<f32>(3.1, 1.7, 1.2)) - go * 0.33);
        // The backs of the folds: long curtains, sharp below and fading upwards.
        let x = fract((dot(rd, vec3<f32>(-2.0, 7.4, 2.4)) + go * 0.40 + 1.9 * a) / TAU);
        return smoothstep(0.0, 0.17, x) * exp(-3.0 * x) * smoothstep(1.0, 0.85, x) * (0.40 + 0.95 * band(0.5 + 0.5 * a));
    }
    if kind == PEAKS {
        let az = atan2(rd.x, -rd.z + 1e-5);
        let b = band(abs(az) / PI);
        // Towers with round heads that rise and sink with their band.
        let tooth = unit(cos(az * 9.0));
        let top = 0.10 + (0.30 + 0.62 * b) * (0.35 + 0.65 * tooth);
        let x = (abs(rd.y) - top) / 0.14;
        return (0.25 + 1.0 * b) * (0.30 * smoothstep(0.6, -0.6, x) * (0.4 + 0.6 * sq(tooth)) + 0.9 * exp(-sq(select(x * 0.45, x * 1.6, x > 0.0))) * (1.0 - rd.y * rd.y));
    }
    if kind == CANYON {
        // The rift, and light that rushes through it towards the altar.
        let run = n3(vec3<f32>(rd.x * 0.8, atan2(rd.z, abs(rd.y) + 0.15) * 0.22 + go * 0.035, 0.3)).a;
        // Both edges of the rift burn; between them it is open.
        let edge = 0.25 + 0.05 * sin(atan2(rd.z, abs(rd.y) + 0.15) * 3.0 + go * 0.5);
        let x = abs(rd.x) - edge;
        return exp(-sq(x / select(0.18, 0.035, x < 0.0))) * (0.35 + 1.5 * sq(run)) + 0.55 * exp(-sq(rd.x / 0.07)) * sq(run);
    }
    if kind == RINGS_ {
        let x = ang * 11.0 / TAU - go * 1.6 / TAU;
        return pow(unit(cos(TAU * (x - 0.12))), 6.0) * (0.45 + 0.95 * band(clamp(ang / 2.2, 0.0, 1.0)));
    }
    if kind == VORTEX {
        let side = vec3<f32>(1.0, 0.0, 0.0);
        let a = atan2(dot(rd, side), dot(rd, cross(EYE_OF_SKY, side)) + 1e-5);
        let arm = unit(cos(2.0 * a + 4.2 * log(ang + 0.12) + go * 0.55));
        return pow(arm, 3.0) * smoothstep(0.02, 0.35, ang) * exp(-0.55 * ang) * 1.2 + 0.8 * exp(-sq(ang / 0.13));
    }
    return 0.25;
}
// A finished sky with the land's life in it: `rd` = the pixel's own direction. Its colours turn by up to `reach`
// and run through the land's cycle, its light gathers along the shape, and the shocks cross it as soft fronts.
// `moved` = where the warp looked it up; `gas` = how much there is that can glow.
fn sky_answer(c: vec3<f32>, rd: vec3<f32>, moved: vec3<f32>, reach: f32, gas: f32) -> vec3<f32> {
    if react() <= 0.0 { return c; }
    let k = react();
    var form = 0.0;
    if F.land.z < 1.0 { form += (1.0 - F.land.z) * sky_form(F.land.x, rd); }
    if F.land.z > 0.0 { form += F.land.z * sky_form(F.land.y, rd); }
    form *= min(F.land2.x, 1.0) * (0.35 + 0.65 * F.land2.w);
    let up = asin(clamp(rd.y, -1.0, 1.0));
    let at = 0.38 * acos(clamp(dot(rd, EYE_OF_SKY), -1.0, 1.0));
    var o = shifted(c, reach);
    // Matter takes the colour of its place in the cycle; the brightest cores keep their own.
    let y = luminance(o);
    let paint = land_color(at);
    let same = paint * (y / max(luminance(paint), 0.12));
    o = mix(o, same, k * (0.10 + 0.50 * min(form, 1.0)) * smoothstep(1.2, 0.2, y));
    o *= mix(1.0, 0.70 + 1.5 * min(form, 1.2), k);
    // Threads and clouds of gas that the shape lights up, and that lie still in it.
    let big = n3(moved * 0.9 + 0.31);
    let fine = n3(moved * 2.7 + big.rgb * 0.25);
    let thread = pow(fine.a, 3.0) * (0.35 + 1.6 * smoothstep(0.35, 0.65, big.r)) + 0.35 * smoothstep(0.45, 0.8, big.g);
    o += mix(paint, land_color(at + 0.4), smoothstep(0.42, 0.62, big.b)) * form * k * gas * (0.03 + 0.62 * thread);
    for (var i = 0; i < 4; i++) {
        let w = k * sky_shock(up, i).x;
        if w > 0.0 {
            o = o * (1.0 + 1.1 * w) + land_color(F.shocks[i].w + 0.33) * w * (0.030 + 0.12 * smoothstep(0.0, 0.12, y));
        }
    }
    return o;
}
