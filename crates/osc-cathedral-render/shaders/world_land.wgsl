// Reactive environments: the land outside in the worlds that have no ground of their own (Night, Nebula, Koi,
// Armada). One radial mesh round the church takes the shapes of world_react.wgsl; each world gives it its own
// relief and matter, and they melt into each other when the world changes. Exists only while `react()` > 0.

const LEVEL: f32 = -13.0; // m, where the land rests
const SPOKES: u32 = 12u;  // of a wedge
const RINGS: u32 = 240u;

// The four worlds' shares; their sum is how much of the land there is.
fn lands() -> vec4<f32> {
    return vec4<f32>(share(NIGHT), share(NEBULA), share(KOI), share(ARMADA));
}
fn presence() -> f32 {
    let s = lands();
    return clamp(s.x + s.y + s.z + s.w, 0.0, 1.0) * smoothstep(0.0, 0.6, F.world2.x) * smoothstep(0.0, 1.0, react());
}
// Direction and colour of what lights each world.
const LAMP_NIGHT: vec3<f32> = vec3<f32>(0.4153, 0.4742, -0.7763);
const LAMP_KOI: vec3<f32> = vec3<f32>(-0.2690, 0.3363, -0.9025);
const LAMP_DAWN: vec3<f32> = vec3<f32>(0.4270, 0.0870, -0.9000);

// Which note a place answers to: 0 (low) .. 1 (high), wandering over the land so that neighbours differ.
fn tone(p: vec2<f32>) -> f32 {
    let q = p - CHURCH.xz;
    let at = abs(atan2(q.x, -q.y + 1e-4)) / PI;
    return abs(fract(at * 1.15 + 0.21 * log(max(length(q), 20.0) / 60.0)) * 2.0 - 1.0);
}
// Each world's own relief at rest, metres.
fn relief(p: vec2<f32>, w: vec4<f32>) -> f32 {
    let go = F.land2.y;
    var h = 0.0;
    if w.x > 0.0 {
        // Dunes: long backs with a sharp edge.
        let a = n3(vec3<f32>(p / vec2<f32>(620.0, 430.0), 0.21));
        h += w.x * (26.0 * (a.r - 0.5) + 15.0 * sq(a.a) - 4.0);
    }
    if w.y > 0.0 {
        // Broken rock.
        let a = n3(vec3<f32>(p / 540.0, 0.63));
        let b = n3(vec3<f32>(p / 170.0, 0.37));
        h += w.y * (24.0 * (a.a - 0.35) + 9.0 * (b.a - 0.4));
    }
    if w.z > 0.0 {
        // Water: swell from two sides.
        let a = n3(vec3<f32>((p + vec2<f32>(go * 5.0, go * 8.0)) / 330.0, 0.11 + go * 0.004));
        h += w.z * (9.0 * (a.a - 0.4) + 7.0 * (a.b - 0.5));
    }
    if w.w > 0.0 {
        // Heads of cloud.
        let a = n3(vec3<f32>((p + vec2<f32>(go * 3.0, go * 1.4)) / 760.0, 0.47 + go * 0.0015));
        let b = n3(vec3<f32>((p + vec2<f32>(go * 4.0, 0.0)) / 240.0, 0.83 + go * 0.004));
        h += w.w * (38.0 * (a.g - 0.45) + 26.0 * (b.g - 0.45));
    }
    return h;
}
// Spurs and gullies cut into whatever has risen; near 1 along their crests.
fn spur(p: vec2<f32>) -> f32 {
    return n3(vec3<f32>(p / 420.0, 0.27)).a;
}
// Height of the land, metres.
fn ground(p: vec2<f32>, w: vec4<f32>) -> f32 {
    let full = dot(w, vec4<f32>(74.0, 86.0, 58.0, 92.0));
    let rise = land_rise(p, full);
    let cut = dot(w, vec4<f32>(26.0, 34.0, 12.0, 14.0)) * (spur(p) - 0.45) * (0.55 + min(max(rise, 0.0) / 45.0, 1.4));
    let own = (relief(p, w) + cut) * land_room(p);
    let far = 1.0 - smoothstep(2500.0, 6000.0, distance(p, CHURCH.xz));
    return LEVEL + (rise + own) * far - 150.0 * sq(1.0 - presence());
}

struct GroundV {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
    // The mesh is as fine as the slopes are worked out: doing it here saves most of the work per pixel.
    @location(1) n: vec3<f32>,
}
@vertex
fn vs_ground(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> GroundV {
    let wedges = array<u32, 3>(20u, 28u, 36u)[min(P.detail, 2u)];
    let step_ = TAU / f32(wedges * SPOKES);
    let a = (f32(i * SPOKES) + f32(v % (SPOKES + 1u))) * step_;
    let t = f32(v / (SPOKES + 1u)) / f32(RINGS);
    // Even steps in proportion to the distance.
    let r = 16.0 * (exp(6.0 * t) - 1.0);
    let xz = CHURCH.xz + vec2<f32>(sin(a), cos(a)) * r;
    // A wedge that lies behind the eye altogether.
    let mid = (f32(i) + 0.5) * f32(SPOKES) * step_;
    let ahead = F.cam_fwd.xz;
    let out_ = vec2<f32>(sin(mid), cos(mid));
    if dot(CHURCH.xz - F.eye.xz, ahead) < 0.0 && dot(out_, ahead) < -0.35 && abs(F.cam_fwd.y) < 0.4 && F.cam_right.w < 1.8 {
        return GroundV(NOWHERE, vec3<f32>(0.0), vec3<f32>(0.0, 1.0, 0.0));
    }
    let w = lands();
    let h = ground(xz, w);
    let e = max(1.0, 0.012 * r);
    let slope = vec2<f32>(ground(xz + vec2<f32>(e, 0.0), w), ground(xz + vec2<f32>(0.0, e), w)) - h;
    let p = vec3<f32>(xz.x, h, xz.y);
    return GroundV(clip(p), p, normalize(vec3<f32>(-slope.x, e, -slope.y)));
}

// What a spot of land is like, for every matter.
struct Spot {
    p: vec3<f32>,
    n: vec3<f32>,
    view: vec3<f32>, // from the eye
    l: f32,          // metres off
    px: f32,         // metres of land in a pixel, the long way
    up: f32,         // height above rest, 0..1 or more
    crest: f32,      // 1 on the crest of a spur
    note: f32,       // its note's level
    c: vec3<f32>,    // its colour of the cycle
    c2: vec3<f32>,   // and a second one
}
// Lines at whole x: bright in the middle, with a glow round it; `w` = change of x in a pixel. Where they would be
// closer than a few pixels they melt into their mean.
fn lines(x: f32, w: f32, wide: f32, halo: f32) -> f32 {
    let d = abs(fract(x - 0.5) - 0.5);
    let s = max(wide, 0.75 * w);
    let core = exp(-sq(d / s)) * wide / s;
    let glow = 0.22 * exp(-d / halo);
    let mean = wide * 1.77 + 0.44 * halo;
    return mix(core + glow, mean, smoothstep(0.18, 0.42, w));
}
// The sky in a mirror of this land.
fn mirror_sky(s: Spot, n: vec3<f32>) -> vec3<f32> {
    var r = reflect(s.view, n);
    r.y = abs(r.y) + 0.015;
    return around(normalize(r)).rgb;
}
fn fresnel(s: Spot, n: vec3<f32>, f0: f32) -> f32 {
    return f0 + (1.0 - f0) * falloff(max(dot(-s.view, n), 0.0), 5.0);
}
fn shine(s: Spot, n: vec3<f32>, lamp: vec3<f32>, k: f32) -> f32 {
    return pow(clamp(dot(n, normalize(lamp - s.view)), 0.0, 1.0), k);
}

// Dark glass: the moon and the sky on it, rivers of light in it.
fn glass(s: Spot) -> vec3<f32> {
    let go = F.land2.y;
    let fine = n3(vec3<f32>(s.p.xz / vec2<f32>(61.0, 43.0), 0.3));
    // Ripples the wind drew, a hand's breadth apart in this giant's sand: gone before they get as thin as a pixel.
    let lay = s.p.x * 0.83 + s.p.z * 0.56 + 15.0 * (fine.r - 0.5) + 7.0 * (fine.g - 0.5);
    let wave = cos(lay * 2.1) * smoothstep(0.75, 0.18, s.px) + 0.8 * cos(lay * 0.67 + fine.b * 6.0) * smoothstep(2.4, 0.6, s.px);
    let n = normalize(s.n + vec3<f32>(0.83, 0.0, 0.56) * wave * 0.075 * smoothstep(0.35, 0.60, fine.b));
    let f = fresnel(s, n, 0.05);
    let moon = vec3<f32>(0.55, 0.70, 1.0);
    let lit = clamp(dot(n, LAMP_NIGHT) * 1.15 - 0.12, 0.0, 1.0);
    var c = vec3<f32>(0.0015, 0.003, 0.009) + moon * (0.050 * lit * lit + 0.9 * shine(s, n, LAMP_NIGHT, 90.0) + 0.05 * shine(s, n, LAMP_NIGHT, 9.0));
    c += mirror_sky(s, n) * f * 1.3;
    // Rivers under the surface, and a finer net deeper down.
    let into = refract(s.view, n, 0.72);
    let slip = into.xz / max(-into.y, 0.35);
    let r1 = n3(vec3<f32>((s.p.xz + slip * 4.0) / 260.0, 0.15 + go * 0.0045)).a;
    let r2 = n3(vec3<f32>((s.p.xz + slip * 14.0) / 170.0, 0.55 - go * 0.004)).a;
    let soft = smoothstep(6.0, 0.8, s.px);
    // Light runs outwards along them.
    let run = sq(unit(sin(0.040 * length(s.p.xz - CHURCH.xz) - go * 1.7 + r2 * 4.0)));
    let river = mix(0.05, pow(r1, 16.0) * 9.0, soft) * (0.15 + 1.2 * run);
    let net = mix(0.03, pow(r2, 14.0) * 3.0, soft);
    let power = F.land2.w * (0.12 + 1.8 * s.note);
    c += (1.0 - f) * power * (s.c * river * 1.3 + s.c2 * net * 0.55);
    // The crests carry it to the top.
    c += mix(s.c, vec3<f32>(1.0), 0.25) * pow(s.crest, 18.0) * 7.0 * power * smoothstep(0.05, 0.9, s.up) * soft;
    return c;
}
// Dust and crystal: clouds of light shut inside, edges that burn.
fn crystal(s: Spot) -> vec3<f32> {
    let go = F.land2.y;
    let rough = smoothstep(1.3, 0.3, s.px);
    let q0 = vec3<f32>(s.p.xz / 74.0, s.p.y / 95.0);
    let b = n3(q0);
    // Broken faces: the relief of the rock, from its own height field.
    let face = vec2<f32>(n3(q0 + vec3<f32>(0.014, 0.0, 0.0)).a, n3(q0 + vec3<f32>(0.0, 0.014, 0.0)).a) - b.a;
    let n = normalize(s.n - vec3<f32>(face.x, 0.0, face.y) * 2.4 * rough);
    let core = vec3<f32>(0.0, 0.34, -0.94);
    let lit = clamp(dot(n, core) * 0.9 + 0.1, 0.0, 1.0);
    let main = land_color(0.0);
    var c = vec3<f32>(0.0018, 0.0016, 0.0045) + mix(main, vec3<f32>(1.0), 0.35) * lit * lit * (0.020 + 0.05 * b.g);
    c += mirror_sky(s, n) * fresnel(s, n, 0.04) * 1.2;
    // Look into it: three slices of the cloud within.
    let into = refract(s.view, s.n, 0.78);
    var dim = 1.0;
    for (var i = 0; i < 3; i++) {
        let q = s.p + into * (3.0 + 17.0 * f32(i));
        let m = n3(q / 210.0 + vec3<f32>(0.0, go * 0.006, 0.3 * f32(i)));
        let cloud = smoothstep(0.46, 0.78, m.r * 0.7 + m.g * 0.42);
        c += mix(s.c, s.c2, smoothstep(0.35, 0.65, m.b)) * cloud * pow(m.a, 3.0) * 3.4 * dim * (0.06 + 1.1 * s.note) * F.land2.w * 0.62;
        dim *= 0.62 * (1.0 - 0.5 * cloud);
    }
    // Cracks.
    let k = n3(s.p / 128.0 + 0.2).a;
    c += mix(s.c, vec3<f32>(1.0), 0.35) * (pow(k, 16.0) * 4.0 * rough + pow(s.crest, 16.0) * 6.0 * smoothstep(0.0, 0.8, s.up)) * F.land2.w * (0.2 + 1.2 * s.note);
    return c;
}
// Black water that heaves: the red moon's road on it, neon along the height lines.
fn water(s: Spot, bent: f32) -> vec3<f32> {
    let go = F.land2.y;
    let near = smoothstep(1.5, 0.15, s.px);
    let mid = smoothstep(6.0, 0.8, s.px);
    let a = n3(vec3<f32>((s.p.xz + go * vec2<f32>(2.0, 3.0)) / vec2<f32>(57.0, 38.0), go * 0.012)).rgb - 0.5;
    let b = n3(vec3<f32>((s.p.zx - go * vec2<f32>(1.2, 2.1)) / vec2<f32>(16.0, 11.0), 0.5 + go * 0.03)).rgb - 0.5;
    let n = normalize(s.n + vec3<f32>(a.x, 0.0, a.z) * 0.42 * mid + vec3<f32>(b.x, 0.0, b.z) * 0.26 * near);
    let f = fresnel(s, n, 0.03);
    var c = vec3<f32>(0.0012, 0.0012, 0.005) + mirror_sky(s, n) * f * 1.5;
    let red = shifted(vec3<f32>(1.0, 0.075, 0.12), one_way(0.08));
    c += red * (0.55 * shine(s, n, LAMP_KOI, 70.0) + 0.06 * shine(s, n, LAMP_KOI, 10.0));
    let oil = n3(vec3<f32>((s.p.xz + go * vec2<f32>(1.0, 4.0)) / 300.0, 0.7 + go * 0.004));
    // Light through the thin of a crest, streaked as the water runs off it.
    let thin = smoothstep(0.35, 1.05, s.up) * clamp(1.15 - s.n.y, 0.0, 1.0);
    c += s.c * thin * (0.04 + 0.42 * s.note) * (0.12 + 1.7 * pow(s.crest, 6.0) + 0.5 * sq(oil.a)) * F.land2.w;
    // Neon along the height lines, bent as oil on water is, brightest where the wave is about to break.
    let x = (s.p.y + 26.0 * (oil.r - 0.5) + 7.0 * (oil.a - 0.5) - go * 0.8) / 4.2;
    let w = (bent + 0.06 * s.px) / 4.2;
    let line = lines(x, w, 0.017, 0.05);
    let every = 0.30 + 0.70 * sq(unit(cos(TAU * (floor(x + 0.5) * 0.381966 + go * 0.05))));
    let high = 0.05 + 1.1 * smoothstep(0.0, 0.8, s.up + 0.5 * (oil.b - 0.5));
    c += mix(s.c2, s.c, smoothstep(0.4, 0.6, oil.b)) * line * every * high * (0.10 + 1.5 * s.note) * F.land2.w * 1.5;
    return c;
}
// Cloud tops in the dawn, lightning asleep inside them. The mesh is only the hull: the heads of cloud lie up to
// `DEEP` metres under it, and a short march finds them, so that they have round fronts and torn outlines.
const DEEP: f32 = 17.0;
fn heads(q: vec3<f32>, near: f32) -> f32 {
    return n3(q).g * 0.60 + mix(0.45, n3(q * 3.3 + 0.3).g, near) * 0.40;
}
fn cloudy(s: Spot, dither: f32) -> vec4<f32> {
    let go = F.land2.y;
    let drift = vec3<f32>(go * 0.010, 0.0, go * 0.005);
    let sun_at = normalize(LAMP_DAWN + vec3<f32>(0.0, 0.22, 0.0));
    let facing = max(dot(-s.view, s.n), 0.0);
    let into = max(facing, 0.14);
    let n = select(8, 5, P.detail == 0u || mirrored());
    let dt = DEEP * 1.25 / into / f32(n);
    // Small heads only where neither the pixels nor the steps are too coarse for them.
    let near = smoothstep(5.0, 0.8, s.px) * smoothstep(15.0, 5.0, dt);
    var through = 1.0;
    var lit = 0.0;
    var hollow = 0.0;
    for (var i = 0; i < n; i++) {
        let t = dt * (f32(i) + dither);
        let x = s.p + s.view * t;
        let q = x / 165.0 + drift;
        let g = heads(q, near);
        let inside = clamp((t * max(facing, 0.02) / DEEP - 1.25 * (0.80 - g)) * 5.0, 0.0, 1.0);
        if inside > 0.0 {
            let k = through * (1.0 - exp(-inside * dt * 0.30));
            let toward_sun = heads(q + sun_at * 0.055, near);
            lit += k * clamp(0.30 + (g - toward_sun) * 4.2 + 0.50 * dot(s.n, sun_at), 0.0, 1.0);
            hollow += k * smoothstep(0.32, 0.70, g);
            through -= k;
            if through < 0.03 { break; }
        }
    }
    let there_ = 1.0 - through;
    let sun = lit / max(there_, 0.02);
    let round = 0.10 + 0.90 * hollow / max(there_, 0.02);
    let toward = clamp(dot(normalize(s.view.xz + 1e-4), normalize(LAMP_DAWN.xz)) * 0.5 + 0.5, 0.0, 1.0);
    let gold = shifted(mix(vec3<f32>(0.95, 0.26, 0.40), vec3<f32>(1.25, 0.60, 0.26), sq(toward)), one_way(0.13));
    let tall = smoothstep(-0.2, 0.9, s.up);
    var c = mix(vec3<f32>(0.010, 0.022, 0.085), vec3<f32>(0.055, 0.075, 0.205), tall) * round * (0.6 + 0.8 * sun);
    c += gold * sun * sun * round * (0.22 + 0.55 * sq(toward)) * (0.35 + 0.75 * tall);
    // Light comes through where it is thin.
    c += gold * (1.0 - facing) * (1.0 - facing) * sq(toward) * 0.12;
    // Inside: patches that swell with their note.
    let in1 = n3((s.p + s.view * 26.0) / 330.0 + vec3<f32>(0.4, go * 0.006, 0.0));
    let heart = smoothstep(0.50, 0.76, in1.r * 0.65 + in1.g * 0.40);
    c += mix(s.c, vec3<f32>(1.0), 0.22 * heart * round) * heart * (0.05 + 1.25 * sq(s.note)) * F.land2.w * round * (0.35 + 0.9 * sun);
    return vec4<f32>(c, there_);
}

// Light that draws the shape itself: the lips of the terraces, the backs of the spiral's arms, streaks that rush
// down the canyon, the tops of the swell.
fn outline(kind: f32, s: Spot, d: f32) -> f32 {
    let q = s.p.xz - CHURCH.xz;
    if kind == RINGS_ {
        let k = ring_at(d);
        let px = s.px * 3.8 / max(d, 46.0);
        let wide = max(0.018, 0.8 * px);
        let x = fract(k) - 0.21;
        return (exp(-sq(x / wide)) * 0.018 / wide * 1.9 + 0.16 * exp(-max(x, -4.0 * x) * 7.0)) * step(0.02, k) * (0.25 + 1.2 * band(fract(floor(k) * 0.381966)));
    }
    if kind == VORTEX {
        let arm = vortex_arm(q, d);
        let beat = sq(unit(sin(d * 0.035 - F.land2.y * 2.2)));
        // In metres of the arm's phase, never thinner than a pixel.
        let x = acos(clamp(arm * 2.0 - 1.0, -1.0, 1.0));
        let wide = max(0.05, 6.0 * s.px / d);
        return smoothstep(40.0, 110.0, d) * (exp(-sq(x / wide)) * 0.05 / wide * 2.0 + 0.10 * exp(-3.5 * x)) * (0.3 + 0.9 * beat) * (0.3 + s.note);
    }
    if kind == CANYON {
        let z = (q.y + F.land2.y * 26.0) / 90.0;
        let lane = n3(vec3<f32>(s.p.y / 95.0, z * 0.22, 0.6)).a;
        return pow(lane, 9.0) * 2.6 * smoothstep(0.0, 0.4, s.up) * (0.2 + s.note) * smoothstep(3.0, 0.6, s.px);
    }
    if kind == SWELL {
        return smoothstep(0.35, 1.0, s.up) * (0.05 + 3.0 * pow(s.crest, 13.0)) * (0.2 + s.note);
    }
    return 0.0;
}
fn front(s: Spot, d: f32) -> vec3<f32> {
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let k = F.shocks[i]; // radius, strength, width, hue
        if k.y <= 0.0 { continue; }
        let wide = max(k.z, 0.5);
        let x = (d - k.x) / wide;
        let e = max(0.030, 0.8 * s.px / wide);
        let edge = exp(-sq(x / e)) * 0.030 / e;
        let wake = exp(-sq(x / select(1.5, 0.10, x > 0.0)));
        let hue = land_color(k.w + 0.33);
        c += k.y * (hue * wake * (0.02 + 0.30 * pow(s.crest, 5.0)) + mix(hue, vec3<f32>(1.0), 0.25) * edge * 1.5);
    }
    return c;
}

@fragment
fn fs_ground(v: GroundV) -> @location(0) vec4<f32> {
    let foot = fwidth(v.p.xz);
    let rise_px = fwidth(v.p.y);
    let cover = there(v.p, v.pos.xy, presence(), 6.0);
    if cover < 0.1 || (mirrored() && v.p.y < 0.0) {
        discard;
    }
    let w = lands();
    let d = distance(v.p.xz, CHURCH.xz);
    var s: Spot;
    s.p = v.p;
    let to = v.p - F.eye.xyz;
    s.l = length(to);
    s.view = to / max(s.l, 1e-3);
    s.px = max(foot.x, foot.y);
    s.n = normalize(v.n);
    s.up = (v.p.y - LEVEL) / 60.0;
    s.crest = spur(v.p.xz);
    let t = tone(v.p.xz);
    s.note = band(t);
    s.c = land_color(0.33 * t + 0.10 * s.up);
    s.c2 = land_color(0.33 * t + 0.45 + 0.10 * s.up);
    var c = vec3<f32>(0.0);
    if w.x > 0.0 { c += w.x * glass(s); }
    if w.y > 0.0 { c += w.y * crystal(s); }
    if w.z > 0.0 { c += w.z * water(s, rise_px); }
    var solid_ = 1.0;
    if w.w > 0.0 {
        let k = cloudy(s, 0.5 + 0.12 * (jitter(v.pos.xy) - 0.5));
        c += w.w * k.rgb;
        solid_ = 1.0 - w.w * (1.0 - k.a);
    }
    c /= max(w.x + w.y + w.z + w.w, 1e-3);
    // The land's own shocks: a sharp front that runs over the ground, and its wake.
    c += front(s, d);
    var drawn = 0.0;
    if F.land.z < 1.0 { drawn += (1.0 - F.land.z) * outline(F.land.x, s, d); }
    if F.land.z > 0.0 { drawn += F.land.z * outline(F.land.y, s, d); }
    c += mix(s.c, vec3<f32>(1.0), 0.12) * drawn * min(F.land2.x, 1.0) * (0.25 + 1.0 * F.land2.w);
    // Light lies in the valleys, and the air takes over with distance.
    let low = exp(-max(s.p.y - LEVEL + 6.0, 0.0) / 17.0);
    let mist = land_color(0.33 * t + 0.72) * (0.01 + 0.09 * s.note * F.land2.w) * low * (1.0 - exp(-s.l / 420.0));
    c = c * (1.0 - 0.45 * low * (1.0 - exp(-s.l / 420.0))) + mist;
    let haze = 1.0 - exp(-pow(s.l / 1900.0, 1.35));
    let sky = around(normalize(vec3<f32>(s.view.x, max(s.view.y, 0.012), s.view.z))).rgb;
    c = mix(c * F.world.w, sky, haze);
    // Thin cloud: what is behind it is nearly always the sky.
    if solid_ < 0.995 { c = mix(sky_at(v.pos.xy).rgb, c, solid_); }
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(12.0)), cover);
}

// --- what rises out of it ---
struct RiseV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec4<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
}
// A place on the land, more of them near by.
fn place(i: u32, k: u32, near: f32, far: f32) -> vec2<f32> {
    let h = seed3(i, k);
    let a = h.x * TAU;
    let r = near * pow(far / near, h.y);
    return CHURCH.xz + vec2<f32>(sin(a), cos(a)) * r;
}
// Glints that lie on the land, and sparks that leave its crests on their note.
@vertex
fn vs_sparks(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> RiseV {
    let xz = place(i, 800u, 58.0, 950.0);
    let rough = vec3<f32>(xz.x, 0.0, xz.y) - F.eye.xyz;
    if mirrored() || dot(rough, F.cam_fwd.xyz) < -60.0 || from_church(xz) < 24.0 {
        return RiseV(NOWHERE, vec4<f32>(0.0), vec3<f32>(0.0));
    }
    let w = lands();
    let go = F.land2.y;
    let h = seed3(i, 803u);
    let note = band(tone(xz));
    var p = vec3<f32>(xz.x, ground(xz, w), xz.y);
    var light = 0.0;
    var r = 0.10;
    let flying = i % 5u > 1u;
    if flying {
        let life = fract(go * (0.045 + 0.05 * h.x) + h.y);
        let sway = n3(p / 300.0 + vec3<f32>(0.0, life * 0.12, go * 0.004)).rgb - 0.5;
        p += vec3<f32>(sway.x * 60.0 * life, 1.0 + (18.0 + 75.0 * note) * life * (0.5 + h.z), sway.z * 60.0 * life);
        light = smoothstep(0.0, 0.10, life) * sq(1.0 - life) * smoothstep(0.42, 0.62, spur(xz)) * (0.1 + 2.4 * note);
        r = 0.16 + 0.22 * h.x;
    } else {
        // Glints turn on and off as the light slides over them.
        p.y += 0.4;
        light = pow(unit(sin(go * (0.6 + 1.4 * h.x) + h.y * TAU + 0.02 * p.x)), 8.0) * (0.5 + 1.3 * note) * (0.4 + h.z);
        light *= dot(w, vec4<f32>(1.0, 0.8, 0.7, 0.15));
    }
    let s = sprite(p, r, 1.15 * clamp(F.size.y / F.land3.w / 1080.0, 1.0, 1.6), v);
    // Smaller than a pixel: dimmer, but these are points of light, so not by its whole area.
    let c = mix(land_color(0.33 * tone(xz) + 0.25 * h.z), vec3<f32>(1.0), select(0.55, 0.15, flying));
    let fade = exp(-distance(p, F.eye.xyz) / 700.0);
    return RiseV(s.pos, s.q, c * light * (0.25 + 0.75 * sqrt(s.gain)) * fade * F.land2.w * presence() * F.world.w * 3.2);
}
@fragment
fn fs_sparks(v: RiseV) -> @location(0) vec4<f32> {
    let r2 = dot(v.q.xy, v.q.xy);
    return vec4<f32>(v.c * (exp(-5.0 * r2) - 0.0067) * step(r2, 1.0), 0.0);
}

// Columns of light that stand on the land and grow with their note.
@vertex
fn vs_columns(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> RiseV {
    // Even all round, at different distances, clear of the church.
    let h = seed3(i, 820u);
    let a = (f32(i) * 0.381966 + 0.08 * h.x) * TAU;
    let r = 130.0 * pow(5.0, h.y);
    let xz = CHURCH.xz + vec2<f32>(sin(a), cos(a)) * r;
    let note = band(fract(f32(i) * 0.2763932));
    let level = smoothstep(0.30, 0.95, note) * F.land2.w * presence();
    if level < 0.004 || mirrored() {
        return RiseV(NOWHERE, vec4<f32>(0.0, 0.0, 1.0, 1.0), vec3<f32>(0.0));
    }
    let foot = vec3<f32>(xz.x, ground(xz, lands()) - 4.0, xz.y);
    let lean = vec3<f32>(sin(F.land2.y * 0.21 + h.z * TAU), 0.0, cos(F.land2.y * 0.17 + h.x * TAU)) * 0.16;
    let b = beam(foot, foot + (vec3<f32>(0.0, 1.0, 0.0) + lean) * (90.0 + 260.0 * note), 0.0021 * r + 0.25, 0.8, v);
    let c = land_color(0.33 * tone(xz) + 0.5 * h.z);
    return RiseV(b.pos, b.q, c * level * b.gain * exp(-r / 900.0) * F.world.w * 1.1);
}
@fragment
fn fs_columns(v: RiseV) -> @location(0) vec4<f32> {
    let q = v.q.xyz / v.q.w;
    let up = clamp(q.y / max(q.z, 1e-3), 0.0, 1.0);
    let core = exp(-0.5 * q.x * q.x) + 0.18 * exp(-0.22 * q.x * q.x);
    let k = core * sq(1.0 - up) * smoothstep(-BEAM_REACH, 0.0, q.y) * max(1.0 - sq(q.x / BEAM_REACH), 0.0);
    return vec4<f32>(mix(v.c, vec3<f32>(luminance(v.c)), 0.35 * exp(-2.0 * q.x * q.x)) * k, 0.0);
}

// --- crystals ---
struct ShardV {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
    @location(1) @interpolate(flat) n: vec3<f32>,
    @location(2) t: vec2<f32>, // up the crystal 0..1, across the face
    @location(3) @interpolate(flat) c: vec4<f32>, // colour, light
}
// Six sides and a point, in clusters that grow out of the crests.
@vertex
fn vs_shards(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> ShardV {
    var o: ShardV;
    o.pos = NOWHERE;
    let w = lands();
    let cluster = i / 7u;
    let xz0 = place(cluster, 840u, 78.0, 620.0);
    let h = seed3(i, 843u);
    let g = seed3(i, 846u);
    let here = w.x * step(0.62, seed(cluster, 849u)) + w.y;
    let xz = xz0 + (h.xy - 0.5) * vec2<f32>(26.0);
    if mirrored() || here <= 0.0 || from_church(xz) < 36.0 || dot(vec3<f32>(xz.x, 0.0, xz.y) - F.eye.xyz, F.cam_fwd.xyz) < -60.0 {
        return o;
    }
    let note = band(tone(xz0));
    let grown = here * presence() * (0.30 + 0.95 * note);
    let tall = (7.0 + 26.0 * g.x * g.x * g.x + 8.0 * g.y) * grown;
    let wide = (0.9 + 1.5 * g.z) * (0.4 + 0.6 * grown) * (0.6 + 0.04 * tall);
    // They lean away from the middle of their cluster.
    let out_ = (h.xy - 0.5) * 1.15;
    let up = normalize(vec3<f32>(out_.x, 1.0, out_.y));
    let x = normalize(cross(up, vec3<f32>(0.31, 0.0, 0.95)));
    let z = cross(x, up);
    let foot = vec3<f32>(xz.x, ground(xz, w) - 3.0, xz.y);
    let side = v / 9u; // of 6: a quad and a triangle
    let k = v % 9u;
    let a0 = (f32(side) + h.z) * TAU / 6.0;
    let a1 = a0 + TAU / 6.0;
    var at_1: bool;
    var rise = 0.0;
    var thick = 1.0;
    if k < 6u {
        let c = corner(k);
        at_1 = c.x > 0.0;
        rise = select(0.0, 0.76, c.y > 0.0);
    } else {
        at_1 = k == 7u;
        rise = select(0.76, 1.0, k == 8u);
        thick = select(1.0, 0.0, k == 8u);
    }
    let a = select(a0, a1, at_1);
    let am = 0.5 * (a0 + a1);
    let ring = (x * cos(a) + z * sin(a)) * wide * thick * (0.75 + 0.33 * rise);
    let p = foot + up * rise * tall + ring;
    let flat_n = x * cos(am) + z * sin(am);
    o.n = normalize(select(flat_n, flat_n * 0.24 * tall + up * wide * 0.86, k >= 6u));
    o.pos = clip(p);
    o.p = p;
    o.t = vec2<f32>(rise, select(select(-1.0, 1.0, at_1), 0.0, k == 8u));
    o.c = vec4<f32>(land_color(0.33 * tone(xz0) + 0.10 + 0.14 * g.y), note);
    return o;
}
@fragment
fn fs_shards(v: ShardV) -> @location(0) vec4<f32> {
    let edge_px = fwidth(v.t.y);
    let cover = there(v.p, v.pos.xy, presence(), 1.0);
    if cover < 0.1 {
        discard;
    }
    let to = v.p - F.eye.xyz;
    let l = length(to);
    let view = to / max(l, 1e-3);
    let n = v.n;
    let f = 0.05 + 0.95 * falloff(abs(dot(view, n)), 4.0);
    var r = reflect(view, n);
    r.y = abs(r.y) + 0.02;
    var c = vec3<f32>(0.002, 0.002, 0.006) + around(normalize(r)).rgb / max(F.world.w, 0.2) * f * 1.4;
    // Light stands in it, denser towards the root and in the point; the edges carry it.
    let m = n3(v.p / 37.0 + view * 0.06).a;
    let deep = 0.10 + 0.9 * pow(v.t.x, 3.0) + 0.5 * sq(1.0 - v.t.x);
    c += v.c.rgb * deep * (0.12 + 0.9 * m * m) * (0.10 + 1.3 * v.c.a) * F.land2.w * (0.45 + 0.55 * abs(dot(view, n)));
    let rim = smoothstep(1.0 - max(0.07, 1.6 * edge_px), 1.0, abs(v.t.y)) * min(0.10 / max(edge_px, 1e-3), 1.0);
    c += mix(v.c.rgb, vec3<f32>(1.0), 0.45) * rim * (0.15 + 1.2 * v.c.a) * F.land2.w * (0.3 + 0.7 * v.t.x);
    let haze = 1.0 - exp(-pow(l / 1900.0, 1.35));
    let sky = around(normalize(vec3<f32>(view.x, max(view.y, 0.012), view.z))).rgb;
    return vec4<f32>(clamp(mix(c * F.world.w, sky, haze), vec3<f32>(0.0), vec3<f32>(12.0)), cover);
}
