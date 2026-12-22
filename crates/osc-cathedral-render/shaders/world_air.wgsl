// Reactive environments: real clouds over the land. A volume in metres round the church, marched from the eye, so
// near banks slide past far ones, hide each other and shade themselves. The land's shapes stand in it as bodies
// (waves, towers, walls, rings, a funnel), the bands light them from inside, and solid islets hang between them.
// Marched at reduced size in `World::prepare`, then laid over the painted sky, which is what lies infinitely far off.

struct Air {
    lamp: vec3<f32>,  // towards the light
    cover: f32,       // how much cloud there is besides the shape
    lit: vec3<f32>,   // light on its bright side
    thick: f32,       // extinction, 1/m
    dark: vec3<f32>,  // light in its shade
    glow: f32,        // how strongly the music lights it from inside
    low: f32,         // m, between which heights it lies
    high: f32,
    mass: f32,        // how solid the shapes are
    gap: f32,         // cosine: nothing hangs in front of what stands in the lamp's place (2 = no such hole)
}
fn air_of(kind: f32) -> Air {
    if kind == NIGHT { return Air(vec3<f32>(0.4153, 0.4742, -0.7763), 0.28, vec3<f32>(0.34, 0.42, 0.62), 0.045, vec3<f32>(0.010, 0.014, 0.034), 0.55, 80.0, 430.0, 1.0, 0.985); }
    if kind == NEBULA { return Air(vec3<f32>(-0.0530, 0.4695, -0.8813), 0.30, vec3<f32>(0.30, 0.38, 0.62), 0.040, vec3<f32>(0.010, 0.008, 0.030), 1.0, 70.0, 520.0, 1.0, 0.990); }
    if kind == KOI { return Air(vec3<f32>(-0.2690, 0.3363, -0.9025), 0.24, vec3<f32>(0.80, 0.045, 0.085), 0.050, vec3<f32>(0.014, 0.004, 0.012), 0.60, 90.0, 430.0, 0.95, 0.930); }
    if kind == AURORA { return Air(vec3<f32>(-0.2988, 0.1200, -0.9468), 0.10, vec3<f32>(0.85, 0.44, 0.30), 0.035, vec3<f32>(0.030, 0.022, 0.065), 0.60, 110.0, 460.0, 0.72, 2.0); }
    if kind == CITY { return Air(vec3<f32>(0.0, 0.35, -0.9368), 0.34, vec3<f32>(0.24, 0.20, 0.42), 0.013, vec3<f32>(0.012, 0.010, 0.028), 0.65, 70.0, 330.0, 0.9, 0.985); }
    return Air(vec3<f32>(0.4270, 0.1500, -0.8917), 0.34, vec3<f32>(0.95, 0.60, 0.46), 0.055, vec3<f32>(0.030, 0.034, 0.070), 0.55, 90.0, 520.0, 1.0, 0.985);
}
// The air of this moment: two worlds melt into each other.
fn air_now() -> Air {
    let a = air_of(F.world.x);
    let k = F.world.z;
    if k <= 0.0 { return a; }
    let b = air_of(F.world.y);
    return Air(normalize(mix(a.lamp, b.lamp, k) + vec3<f32>(0.0, 1e-3, 0.0)), mix(a.cover, b.cover, k), mix(a.lit, b.lit, k), mix(a.thick, b.thick, k), mix(a.dark, b.dark, k), mix(a.glow, b.glow, k), mix(a.low, b.low, k), mix(a.high, b.high, k), mix(a.mass, b.mass, k), mix(a.gap, b.gap, k));
}
fn air_amount() -> f32 {
    return react() * reveal();
}

// One shape's body at p: (how much of it, 0..1; light in it, 0..1; its place in the colour cycle).
fn body(kind: f32, p: vec3<f32>) -> vec3<f32> {
    let go = F.land2.y;
    let high = min(F.land2.x, 1.3);
    let q = p.xz - CHURCH.xz;
    let d = length(q);
    if kind == SWELL {
        // Two decks of rollers over each other, on their way to the visitor.
        let a = sin(q.y * 0.0125 + q.x * 0.0045 - go * 0.42);
        let b = sin(q.x * 0.0150 - q.y * 0.0040 + go * 0.27);
        let one = p.y - (150.0 + high * (44.0 * a + 26.0 * b));
        let two = p.y - (315.0 - high * (40.0 * b - 34.0 * a));
        let f = exp(-sq(one / 34.0)) * smoothstep(-0.75, 0.5, a + 0.4 * b) + 0.8 * exp(-sq(two / 40.0)) * smoothstep(0.6, -0.5, a - 0.5 * b);
        return vec3<f32>(f, sq(max(a, 0.0)) * band(unit(b)), 0.30 * a);
    }
    if kind == PEAKS {
        // Towers of cloud in two circles, each as high as its band.
        let far = step(520.0, d);
        let n = mix(9.0, 14.0, far);
        let turn = (atan2(q.x, -q.y + 1e-4) / TAU + 0.5) * n + 0.5 * far;
        let i = floor(turn);
        let h = hash21(vec2<f32>(i - select(0.0, n, i >= n), far + 3.0));
        let around_ = (fract(turn) - 0.5) / n * TAU * d;
        let r = d - mix(235.0, 760.0, far) - 90.0 * (h - 0.5);
        let b = band(abs((i + 0.5) / n * 2.0 - 1.0));
        let top = 120.0 + high * (60.0 + 330.0 * b) * (0.65 + 0.6 * h);
        let wide = mix(50.0, 105.0, far) * (1.0 + 0.25 * sin(p.y * 0.028 + h * 9.0));
        let f = exp(-sq(length(vec2<f32>(r, around_)) / wide)) * smoothstep(top + 30.0, top - 45.0, p.y);
        return vec3<f32>(1.25 * f, (0.25 + b) * smoothstep(top - 190.0, top - 10.0, p.y) * f, h);
    }
    if kind == CANYON {
        // Two walls along the nave, that stream past.
        let bend = 34.0 * sin(p.z * 0.0075 + go * 0.16);
        let x = abs(q.x + bend * smoothstep(60.0, 400.0, d));
        let w = 95.0 + 0.20 * p.y + 24.0 * sin((p.z - go * 26.0) * 0.021) - 22.0 * high * F.bands[0].x;
        let f = smoothstep(w - 12.0, w + 50.0, x) * smoothstep(w + 430.0, w + 170.0, x) * smoothstep(430.0, 260.0, p.y);
        let run = unit(sin((p.z - go * 60.0) * 0.018));
        return vec3<f32>(f, smoothstep(w + 100.0, w + 20.0, x) * f * band(clamp((p.y - 80.0) / 300.0, 0.0, 1.0)) * (0.35 + 0.9 * sq(run)), 0.0012 * p.y);
    }
    if kind == RINGS_ {
        // Rings of cloud that open out from over the church, the wider the higher.
        let u = d / 175.0 - go * 0.11;
        let i = floor(u);
        let r = (fract(u) - 0.5) * 175.0;
        let y = p.y - (105.0 + 0.30 * d);
        let b = band(fract(i * 0.381966));
        let fat = 30.0 + high * 26.0 * b;
        let f = exp(-(r * r + y * y * 1.3) / sq(fat)) * smoothstep(40.0, 150.0, d);
        return vec3<f32>(1.2 * f, (0.2 + b) * f, i * 0.2);
    }
    if kind == VORTEX {
        // A wheel of arms round a funnel over the church, and a clear eye.
        let a = atan2(q.x, -q.y + 1e-4);
        let arm = unit(cos(2.0 * a + 4.4 * log(max(d, 30.0) / 30.0) + go * 0.50));
        let y = p.y - (130.0 + 0.26 * d + 30.0 * arm);
        let wall = 46.0 + 0.42 * max(p.y - 80.0, 0.0);
        let funnel = exp(-sq((d - wall) / 26.0)) * smoothstep(420.0, 240.0, p.y) * (0.55 + 0.45 * arm);
        let f = arm * arm * exp(-sq(y / 46.0)) * smoothstep(60.0, 170.0, d) + 0.75 * funnel;
        return vec3<f32>(1.1 * f, sq(arm) * f * (0.35 + band(clamp(d / 700.0, 0.0, 1.0))), d * 0.0011);
    }
    // At rest: a few long banks.
    return vec3<f32>(0.42 * smoothstep(0.42, 0.62, n3(p * vec3<f32>(0.0009, 0.0020, 0.0009) + 0.17).r), 0.20, 0.0);
}
fn bodies(p: vec3<f32>) -> vec3<f32> {
    var o = vec3<f32>(0.0);
    if F.land.z < 1.0 { o += (1.0 - F.land.z) * body(F.land.x, p); }
    if F.land.z > 0.0 { o += F.land.z * body(F.land.y, p); }
    return o;
}
// Where in the noise p is: everything travels over the visitor.
fn air_flow(p: vec3<f32>) -> vec3<f32> {
    return p + vec3<f32>(F.land2.y * 2.0, -F.land2.y * 0.8, -F.land2.y * 15.0);
}
// How much cloud at p, 0..1, without its fine edge.
fn cloud(p: vec3<f32>, f: f32, a: Air) -> f32 {
    let s = n3(air_flow(p) / 330.0);
    let edge = smoothstep(a.low, a.low + 45.0, p.y) * smoothstep(a.high, a.high - 110.0, p.y);
    return clamp((f * a.mass + (s.r - 0.5) * 1.5 + (s.g - 0.5) * 0.8 - 0.62 + a.cover) * 2.2, 0.0, 1.0) * edge;
}
const SIDE_LAMP: vec3<f32> = vec3<f32>(-0.7428, 0.5571, 0.3714);
struct March {
    light: vec3<f32>,
    through: f32,
}
const FAR: f32 = 2600.0;
fn air(eye: vec3<f32>, rd: vec3<f32>, end: f32, steps: i32, dither: f32) -> March {
    let a = air_now();
    var o = March(vec3<f32>(0.0), 1.0);
    // Where the ray is between the two heights.
    let y = select(rd.y, select(-1e-4, 1e-4, rd.y >= 0.0), abs(rd.y) < 1e-4);
    let ta = (a.low - eye.y) / y;
    let tb = (a.high - eye.y) / y;
    let t0 = max(min(ta, tb), 25.0);
    let t1 = min(max(ta, tb), min(end, FAR));
    if t1 <= t0 { return o; }
    let grow = pow(t1 / t0, 1.0 / f32(steps));
    let toward = dot(rd, a.lamp);
    // Forward scatter: thin edges burn round the light.
    let phase = 0.62 + 0.38 * toward * toward + 2.4 * pow(max(toward, 0.0), 14.0);
    let strike = u32(F.world3.w);
    let h = seed3(strike, 911u);
    let bolt = vec3<f32>((h.x - 0.5) * 620.0, 150.0 + 130.0 * h.y, -150.0 - 420.0 * h.z);
    let hole = smoothstep(a.gap - 0.05, a.gap + 0.02, toward);
    var t = t0;
    for (var i = 0; i < steps; i++) {
        let next = t * grow;
        let at = mix(t, next, dither);
        let dt = next - t;
        t = next;
        let p = eye + rd * at;
        let b = bodies(p);
        var den = cloud(p, b.x, a);
        den *= 1.0 - 0.9 * hole;
        if den <= 0.0 { continue; }
        let q = air_flow(p);
        // Billows and wisps eat into the edges, finer the nearer they are.
        let e = n3(q / 118.0 + 0.37);
        // (Turned, and half of it wisps: rows of equal beads would show.)
        let f3 = n3(vec3<f32>(rot2(q.xz, 0.7), q.y * 1.3).xzy / 49.0 + e.rba * 0.10);
        let fine = 0.45 * f3.g + 0.55 * f3.a;
        let near = smoothstep(1100.0, 250.0, at);
        // Heads of cloud near by; far off softer masses, or they would look like beads.
        let far = 0.25 + 0.55 * smoothstep(250.0, 800.0, at);
        let lump = mix(e.g, e.r, far);
        let bite = 1.15 * (0.78 - lump) + 0.60 * near * (0.62 - fine);
        den = clamp((den - bite * (1.15 - den)) * 2.6 - 0.75, 0.0, 1.0);
        den *= smoothstep(FAR, FAR * 0.45, at);
        if den <= 0.004 { continue; }
        // Its own shade: what lies between here and the light.
        let p1 = p + a.lamp * 38.0;
        let p2 = p + SIDE_LAMP * 34.0;
        // (The bite again: billows shade themselves, not only the great bodies.)
        let e1 = n3((q + a.lamp * 20.0) / 118.0 + 0.37);
        let g1 = mix(e1.g, e1.r, far);
        let e2 = n3((q + SIDE_LAMP * 20.0) / 118.0 + 0.37);
        let g2 = mix(e2.g, e2.r, far);
        let deep1 = cloud(p1, bodies(p1).x, a) * 1.5 + den * 0.6 + 4.5 * (g1 - lump);
        let deep2 = cloud(p2, bodies(p2).x, a) * 1.5 + den * 0.4 + 4.5 * (g2 - lump);
        let sun = min(exp(-1.7 * deep1), 2.0);
        let side = min(exp(-1.7 * deep2), 2.0);
        let up = clamp((p.y - a.low) / (a.high - a.low), 0.0, 1.0);
        let paint = land_color(b.z + 0.25 * (e.r - 0.5));
        var c = shifted(a.lit, 0.10) * sun * phase * 0.62 + a.dark * (0.5 + 1.1 * up);
        // A second, coloured light from the side gives them their relief.
        c += mix(paint, a.lit, 0.25) * side * 0.30;
        // The show's light, inside it: strongest deep in the body, where it has to shine through.
        c += paint * a.glow * F.land2.w * b.y * (0.10 + 0.90 * e.a * e.a) * 0.85;
        // Dim colour from the land below on its underside.
        c += land_color(0.33 + b.z) * a.glow * 0.045 * (1.0 - up) * (0.4 + F.bands[0].x);
        // Shock waves pass through it as shells.
        let r = distance(p, CHURCH);
        for (var k = 0; k < 4; k++) {
            let s = F.shocks[k];
            if s.y <= 0.0 { continue; }
            c += land_color(s.w + 0.33) * s.y * exp(-sq((r - s.x * 1.25) / (s.z + 26.0))) * a.glow * 0.60;
        }
        // Lightning in the banks on the snare.
        let l = p - bolt;
        c += mix(paint, vec3<f32>(1.0), 0.55) * F.world3.z * a.glow * 1.6 / (1.0 + dot(l, l) / 4200.0);
        let lose = exp(-den * dt * a.thick);
        o.light += c * (o.through * (1.0 - lose));
        o.through *= lose;
        if o.through < 0.015 {
            o.through = 0.0;
            break;
        }
    }
    return o;
}
@fragment
fn fs_air(v: SkyV) -> @location(0) vec4<f32> {
    let steps = select(array<i32, 3>(18, 28, 42)[P.detail], 12, P.around == 1u);
    let m = air(F.eye.xyz, sky_ray(v), FAR, steps, jitter(floor(v.pos.xy)));
    let k = air_amount();
    return vec4<f32>(min(m.light, vec3<f32>(12.0)) * k * F.world.w, mix(1.0, m.through, k));
}
// Over the painted sky. Four taps between texels take the grain of the march out.
@fragment
fn fs_over(v: SkyV) -> @location(0) vec4<f32> {
    let o = 0.75 / vec2<f32>(textureDimensions(sky_t));
    let uv = clamp(vec2<f32>(v.ndc.x * 0.5 + 0.5, 0.5 - v.ndc.y * 0.5), 2.0 * o, 1.0 - 2.0 * o);
    return 0.25 * (textureSampleLevel(sky_t, around_s, uv + vec2<f32>(o.x, o.y), 0.0)
        + textureSampleLevel(sky_t, around_s, uv + vec2<f32>(-o.x, o.y), 0.0)
        + textureSampleLevel(sky_t, around_s, uv + vec2<f32>(o.x, -o.y), 0.0)
        + textureSampleLevel(sky_t, around_s, uv + vec2<f32>(-o.x, -o.y), 0.0));
}

// --- islets: solid things that hang in it ---
const SIDE: u32 = 9u; // cells along an edge of the cube each is blown up from
struct Islet {
    at: vec3<f32>,
    size: f32,
}
// Where a shape puts islet i: they sit in its bodies.
fn berth(kind: f32, i: u32) -> Islet {
    let go = F.land2.y;
    let h = seed3(i, 951u);
    let g = seed3(i, 957u);
    let big = 7.0 + 30.0 * g.x * g.x * g.x;
    if kind == PEAKS {
        let far = step(0.6, g.y);
        let n = mix(9.0, 14.0, far);
        let k = floor(h.x * n);
        let a = ((k + 0.5 - 0.5 * far) / n - 0.5) * TAU + 0.2 * (h.z - 0.5);
        let b = band(abs((k + 0.5) / n * 2.0 - 1.0));
        let r = mix(215.0, 640.0, far) + 60.0 * (g.z - 0.5);
        return Islet(vec3<f32>(sin(a) * r, 100.0 + (h.y * (120.0 + 260.0 * b)) * min(F.land2.x, 1.3), CHURCH.z - cos(a) * r), big * (1.0 + far));
    }
    if kind == CANYON {
        let z = fract(h.x + go * 0.017) * 1500.0 - 1150.0;
        let x = select(-1.0, 1.0, h.z > 0.5) * (75.0 + 110.0 * g.y);
        return Islet(vec3<f32>(x, 85.0 + 190.0 * h.y, z), big * smoothstep(350.0, 150.0, z) * smoothstep(-1150.0, -950.0, z));
    }
    if kind == RINGS_ {
        let u = fract(h.x + go * 0.11 / 5.0) * 5.0;
        let r = u * 175.0;
        let a = h.y * TAU + go * 0.03;
        return Islet(vec3<f32>(sin(a) * r, 112.0 + 0.30 * r + 30.0 * (g.y - 0.5), CHURCH.z - cos(a) * r), big * smoothstep(0.6, 1.3, u) * smoothstep(5.0, 4.0, u));
    }
    if kind == VORTEX {
        let r = 120.0 + 620.0 * h.x * h.x + 40.0 * g.y;
        let a = h.y * TAU - go * 28.0 / r;
        return Islet(vec3<f32>(sin(a) * r, 125.0 + 0.26 * r + 90.0 * (h.z - 0.4), CHURCH.z - cos(a) * r), big);
    }
    // Adrift, over the visitor and away behind.
    let z = fract(h.x + go * 0.006) * 1500.0 - 1100.0;
    let x = (h.y - 0.5) * 1100.0;
    let y = 95.0 + 230.0 * h.z + select(0.0, 26.0, kind == SWELL) * sin(z * 0.0125 + x * 0.0045 - go * 0.42) * min(F.land2.x, 1.3);
    return Islet(vec3<f32>(x, y, z), big * smoothstep(400.0, 220.0, z) * smoothstep(-1100.0, -900.0, z));
}
struct IsletV {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
    @location(1) local: vec3<f32>,
    @location(2) @interpolate(flat) id: vec2<f32>, // band, hue
    @location(3) veil: vec4<f32>,
    @location(4) out: vec3<f32>,
}
// Its matter by world: (stretch upwards, flat top 0..1, facets 0..1, veins of light 0..1).
fn matter(kind: f32) -> vec4<f32> {
    if kind == NIGHT { return vec4<f32>(2.3, 0.0, 1.0, 0.35); }
    if kind == NEBULA { return vec4<f32>(0.85, 0.0, 0.3, 1.0); }
    if kind == KOI { return vec4<f32>(0.75, 0.5, 0.2, 0.7); }
    if kind == AURORA { return vec4<f32>(1.15, 1.0, 0.2, 0.25); }
    return vec4<f32>(1.0, 0.9, 0.5, 0.4);
}
fn isle_world() -> f32 {
    return select(F.world.x, F.world.y, F.world.z > 0.5);
}
@vertex
fn vs_islets(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> IsletV {
    var o: IsletV;
    o.pos = NOWHERE;
    // The rough floor mirrors a third of them.
    if mirrored() && i % 3u != 0u { return o; }
    var home = Islet(vec3<f32>(0.0), 0.0);
    if F.land.z < 1.0 {
        let b = berth(F.land.x, i);
        home = Islet(b.at * (1.0 - F.land.z), b.size * (1.0 - F.land.z));
    }
    if F.land.z > 0.0 {
        let b = berth(F.land.y, i);
        home = Islet(home.at + b.at * F.land.z, home.size + b.size * F.land.z);
    }
    // Clear of hills that were asked to stand higher.
    home.at.y += 80.0 * max(hill_share() - 1.0, 0.0);
    // They grow in with the land, and change matter when the world is half gone.
    let size = home.size * air_amount() * smoothstep(0.0, 0.35, abs(F.world.z - 0.5)) * F.world.w;
    if size < 0.5 { return o; }
    let c = v % 6u;
    let cell = v / 6u;
    let face = cell / (SIDE * SIDE);
    let k = cell % (SIDE * SIDE);
    let s = select(c, 6u - c, c > 2u);
    let uv = (vec2<f32>(f32(k % SIDE + (s & 1u)), f32(k / SIDE + (s >> 1u))) / f32(SIDE)) * 2.0 - 1.0;
    let w = select(-1.0, 1.0, (face & 1u) == 1u);
    var n = vec3<f32>(uv.x, uv.y, w);
    if face / 2u == 1u { n = vec3<f32>(w, uv.x, uv.y); }
    if face / 2u == 2u { n = vec3<f32>(uv.y, w, uv.x); }
    n = normalize(n);
    let h = seed3(i, 963u);
    let m = matter(isle_world());
    // Lumps, then gullies.
    let l = n3(n * 0.16 + h);
    let f = n3(n * 0.42 + h.zxy);
    var r = 0.62 + 0.75 * (l.g - 0.3) + 0.45 * (f.a - 0.35);
    // Broken off along planes.
    for (var j = 0u; j < 5u; j++) {
        let g = seed3(i * 8u + j, 971u);
        let cut = dot(n, sphere_dir(g.x, g.y));
        if cut > 0.05 { r = mix(r, min(r, (0.42 + 0.25 * g.z) / cut), m.z); }
    }
    var q = n * r;
    q.y *= m.x;
    // A flat top with a rounded shoulder; the root hangs down.
    if q.y > 0.0 { q.y *= 1.0 - 0.80 * m.y; } else { q.y *= 1.0 + 0.7 * m.y; }
    o.local = q;
    let turn = h.x * TAU + F.land2.y * (h.y - 0.5) * 0.12;
    let tilt = (1.0 - m.y) * (h.z - 0.5) * 1.6;
    q = vec3<f32>(rot2(q.xy, tilt), q.z).xyz;
    let flat_ = rot2(q.xz, turn);
    q = vec3<f32>(flat_.x, q.y, flat_.y);
    o.out = q;
    let b = band(h.y);
    o.p = home.at + q * size * (1.0 + 0.10 * b);
    o.p.y += 8.0 * b;
    o.id = vec2<f32>(b, h.z);
    if under(o.p) { return o; }
    // The cloud between it and the eye.
    let to = o.p - F.eye.xyz;
    let away = length(to);
    let veil = air(F.eye.xyz, to / away, away, select(7, 3, mirrored()), 0.5);
    o.veil = vec4<f32>(veil.light * F.world.w, veil.through);
    o.pos = clip(o.p);
    return o;
}
@fragment
fn fs_islets(v: IsletV) -> @location(0) vec4<f32> {
    let kind = isle_world();
    let m = matter(kind);
    let a = air_of(kind);
    let eye = normalize(F.eye.xyz - v.p);
    var n = normalize(cross(dpdx(v.p), dpdy(v.p)));
    n *= sign(dot(n, eye) + 1e-5);
    // Weathered rock hides the edges of its triangles; broken glass shows them.
    n = normalize(mix(normalize(v.out), n, 0.25 + 0.75 * m.z));
    let g = n3(v.local * 0.9 + v.id.y);
    let f = n3(v.local * 2.7 + v.id.y);
    n = normalize(n + (vec3<f32>(g.r + f.a, g.b + f.b, f.r + g.a) - 1.0) * 1.3 * (1.0 - 0.6 * m.z));
    let lit = max(dot(n, a.lamp), 0.0);
    var stone = vec3<f32>(0.090, 0.080, 0.096) * (0.25 + 1.2 * f.g * (0.4 + g.g));
    if kind == AURORA {
        // Turf on top.
        stone = mix(stone, land_color(0.1) * 0.10 * (0.5 + f.r), smoothstep(0.35, 0.75, n.y) * step(-0.05, v.local.y));
    }
    var c = stone * (shifted(a.lit, 0.10) * (2.6 * lit) + a.dark * 6.0 * (0.6 + 0.4 * n.y));
    // The coloured light from the side that the clouds have too.
    let side = max(dot(n, SIDE_LAMP), 0.0);
    c += stone * 2.6 * mix(land_color(v.id.y * 0.6), a.lit, 0.35) * side * (0.5 + 0.5 * F.land2.w);
    // Rim: the bright sky behind it wraps round.
    let rim = falloff(max(dot(n, eye), 0.0), 3.0);
    c += a.lit * rim * (0.05 + 0.40 * max(dot(-eye, a.lamp), 0.0));
    // Polished faces mirror the sky.
    let up = reflect(-eye, n);
    c += around(up).rgb * (0.04 + 0.5 * rim) * m.z;
    // Veins that carry its band.
    let vein = smoothstep(0.80, 0.98, g.a) + 0.45 * smoothstep(0.86, 1.0, f.a);
    let paint = land_color(v.id.y * 0.5);
    c += paint * vein * m.w * (0.10 + 1.5 * v.id.x * F.land2.w);
    // Light from the land under it.
    c += land_color(0.33) * 0.05 * max(-n.y, 0.0) * (0.3 + F.bands[0].x);
    c = c * F.world.w * v.veil.w + v.veil.rgb;
    // Very far off they are the sky's.
    let gone = smoothstep(700.0, 2000.0, distance(v.p, F.eye.xyz));
    return vec4<f32>(mix(c, sky_at(v.pos.xy).rgb, gone), 1.0);
}
