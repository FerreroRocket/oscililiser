// World 4: a lawless town grown over the inside of a hollow skull, so large that it has weather. Light falls
// in through the eye sockets, the broken crown and other holes. A ring portal is wedged into the nose.
//
// The skull is an ellipsoid with relief; the sky shader meets it in closed form, and everything that is
// attached to it (towns, struts) asks `wall()` where it is. Directions `q` are unit vectors in its own space.

const SKULL: vec3<f32> = vec3<f32>(0.0, 60.0, -60.0);
const SKULL_R: vec3<f32> = vec3<f32>(620.0, 500.0, 640.0);
const PORTAL: vec3<f32> = vec3<f32>(0.0, 66.0, -628.0);
const PORTAL_R: f32 = 74.0;
// Towards the star that shines in through the crown.
const SUN: vec3<f32> = vec3<f32>(0.7319, 0.5694, 0.3737);
// Where light gets in: middle, and how far it carries.
const GATES: array<vec4<f32>, 6> = array<vec4<f32>, 6>(
    vec4<f32>(-262.0, 240.0, -585.0, 220.0),
    vec4<f32>(262.0, 240.0, -585.0, 220.0),
    vec4<f32>(0.0, 76.0, -620.0, 130.0),
    vec4<f32>(167.0, 530.0, -35.0, 270.0),
    vec4<f32>(585.0, 190.0, 157.0, 170.0),
    vec4<f32>(-125.0, 150.0, 545.0, 215.0),
);

fn teal() -> vec3<f32> {
    return tint(vec3<f32>(0.08, 0.72, 0.78), F.colors[0].rgb, 0.22);
}
fn amber() -> vec3<f32> {
    return tint(vec3<f32>(1.0, 0.44, 0.12), F.colors[1].rgb, 0.08);
}
fn violet() -> vec3<f32> {
    return tint(vec3<f32>(0.46, 0.20, 0.86), F.colors[2].rgb, 0.12);
}
fn rose() -> vec3<f32> {
    return tint(vec3<f32>(1.0, 0.27, 0.42), F.colors[1].rgb, 0.10);
}
fn sunlight() -> vec3<f32> {
    return vec3<f32>(1.0, 0.74, 0.62);
}
// The land's colour cycle in strong colours only: theme main, accent and deep run into each other as `x` (turns)
// and the land's hue go round.
fn vivid(x: f32) -> vec3<f32> {
    let t = fract(x + F.land2.z) * 3.0;
    let i = u32(t);
    let deep = F.colors[2].rgb / max(max(F.colors[2].r, max(F.colors[2].g, F.colors[2].b)), 1e-3);
    var c = array<vec3<f32>, 4>(F.colors[0].rgb, F.colors[1].rgb, deep, F.colors[0].rgb);
    // Halfway between two colours they would be grey: keep them pure.
    let m = mix(c[i], c[i + 1u], smoothstep(0.15, 0.85, fract(t)));
    let top = max(m.r, max(m.g, m.b));
    let o = m - 0.75 * min(m.r, min(m.g, m.b));
    return o * top / max(max(o.r, max(o.g, o.b)), 1e-3);
}
// The air's colours with the show's in them: `k` 0 = none .. 1 = nothing else, at about the same brightness.
fn turned_air(c: vec3<f32>, x: f32, k: f32) -> vec3<f32> {
    if react() <= 0.0 { return c; }
    let y = vec3<f32>(0.30, 0.50, 0.20);
    let t = vivid(x);
    return mix(shifted(c, one_way(0.10)), t * dot(c, y) / max(dot(t, y), 0.25), k * react());
}
// An angle that turns at about `rate` radians per second of the land's travel, without a jump when that wraps
// (at 4096).
fn way(rate: f32) -> f32 {
    return TAU * fract(F.land2.y * round(rate * 651.9) / 4096.0);
}
// The land's shape as light on the walls of the skull, 0..1, looking along `rd`: bars, walls, rings or arms,
// soft enough to be thrown there from far off.
fn thrown(kind: f32, rd: vec3<f32>) -> f32 {
    let r = (1.0 - rd.y) * 2.6;
    let p = rd.xz / max(length(rd.xz), 1e-3) * r;
    let th = atan2(rd.x, -rd.z + 1e-5);
    let note = band(abs(th) / PI);
    if kind == SWELL {
        return sq(unit(sin(p.y * 2.3 + 0.9 * sin(p.x * 0.8 + way(0.35)) - way(0.7)))) * (0.35 + 0.65 * note);
    }
    if kind == PEAKS {
        let bar = smoothstep(-0.35, 0.25, cos(th * 18.0));
        let top = -0.25 + 1.15 * note;
        return bar * smoothstep(top + 0.05, top - 0.12, rd.y) * (0.35 + 0.65 * smoothstep(top - 0.7, top, rd.y));
    }
    if kind == CANYON {
        let d = abs(p.x) - 1.35 - 0.25 * sin(p.y * 1.3 + way(1.1));
        return exp(-sq(d / 0.40)) * (0.45 + 0.55 * band(unit(sin(p.y * 1.1 + way(0.9)))));
    }
    if kind == RINGS_ {
        return pow(unit(sin(r * 4.6 - way(1.2))), 2.5) * (0.30 + 0.70 * band(r / 4.0));
    }
    if kind == VORTEX {
        return pow(unit(sin(3.0 * th - 5.0 * log(r + 0.3) + way(0.8))), 2.0) * (0.35 + 0.65 * band(r / 4.0)) * smoothstep(0.1, 0.7, r);
    }
    return 0.30 * note;
}
fn thrown_light(rd: vec3<f32>) -> f32 {
    var g = 0.0;
    if F.land.z < 1.0 { g += (1.0 - F.land.z) * thrown(F.land.x, rd); }
    if F.land.z > 0.0 { g += F.land.z * thrown(F.land.y, rd); }
    return g;
}
// Shocks run through the skull as spheres: (height, light, hue offset) at p.
fn shock_at(p: vec3<f32>) -> vec3<f32> {
    return shocks(CHURCH.xz + vec2<f32>(distance(p, CHURCH), 0.0));
}
fn gate_color(i: u32) -> vec3<f32> {
    switch i {
        case 0u: { return mix(violet(), rose(), 0.35); }
        case 1u: { return mix(teal(), violet(), 0.40); }
        case 2u: { return teal(); }
        case 3u: { return mix(violet(), vec3<f32>(0.8, 0.8, 1.0), 0.35); }
        case 4u: { return mix(rose(), amber(), 0.4); }
        default: { return mix(teal(), violet(), 0.25); }
    }
}

// --- the skull ---
// A round-cornered shape around e = 0: < 0 inside, about in units of the smaller radius.
fn squarish(e: vec2<f32>, r: vec2<f32>) -> f32 {
    let a = abs(e) / r + 1e-3;
    return pow(pow(a.x, 2.5) + pow(a.y, 2.5), 0.4) - 1.0;
}
fn crown(q: vec3<f32>) -> f32 {
    return (length((q.xz - vec2<f32>(0.27, 0.04)) / vec2<f32>(0.29, 0.38)) - 1.0) * 0.3 + 3.0 * step(q.y, 0.2);
}
fn hole_noise(q: vec3<f32>) -> vec4<f32> {
    return n3(q * 0.62 + vec3<f32>(0.31, 0.07, 0.53));
}
// Holes in the bone: < 0 = open. `w` = hole_noise(q).
fn hole(q: vec3<f32>, w: vec4<f32>) -> f32 {
    let j = w.r - 0.5;
    let k = w.a - 0.5;
    var h = 1.0;
    if q.z < 0.1 {
        let e = rot2(vec2<f32>(abs(q.x) - 0.41, q.y - 0.36), 0.24);
        h = min(h, squarish(e, vec2<f32>(0.265, 0.225)) * 0.24 + j * 0.15 + k * 0.04);
        let wide = mix(0.175, 0.030, smoothstep(-0.06, 0.30, q.y));
        h = min(h, max(max(abs(q.x) - wide, q.y - 0.30), -0.19 - q.y) + j * 0.12);
    }
    if q.y > 0.2 {
        let c = crown(q);
        h = min(h, c + j * 0.70 + k * 0.10);
        // Cracks run out from it.
        let out = smoothstep(0.02, 0.42, c);
        h = min(h, abs(w.b - 0.5 + 0.10 * k) * 0.55 - 0.011 + 0.05 * out);
    }
    if q.x > 0.2 {
        h = min(h, (length((q.yz - vec2<f32>(0.26, 0.34)) / vec2<f32>(0.18, 0.25)) - 1.0) * 0.2 + j * 0.55);
    }
    if q.z > 0.2 {
        h = min(h, (length((q.xy - vec2<f32>(-0.20, 0.18)) / vec2<f32>(0.29, 0.24)) - 1.0) * 0.24 + j * 0.40);
    }
    return h;
}
// How far the bone stands inwards at q, as a part of the radius.
fn relief(q: vec3<f32>) -> f32 {
    let n = n3(q * 0.47 + vec3<f32>(0.11, 0.62, 0.29));
    var h = (n.r - 0.5) * 0.42 + 0.03;
    // Brows, and a crest along the middle of the roof.
    let ax = abs(q.x);
    h += 0.075 * exp(-sq((q.y - 0.68 + 0.35 * sq(ax - 0.35)) / 0.075)) * smoothstep(0.0, -0.4, q.z);
    h += 0.045 * exp(-sq(q.x / 0.05)) * smoothstep(0.35, 0.7, q.y);
    // Buttresses climb the sides and meet at the crown, no two alike.
    let turn = atan2(q.x - 0.16, q.z + 0.02) / TAU * 13.0 + (n.b - 0.5) * 3.2;
    let id = floor(turn);
    let x = fract(turn) - 0.5;
    let k = 0.25 + 0.75 * hash11(id + 13.0 * step(id, -1.0) + 3.0);
    h += 0.095 * k * smoothstep(0.26 * k + 0.08, 0.02, abs(x)) * smoothstep(0.97, 0.80, q.y) * smoothstep(-0.80, -0.55, q.z);
    if react() > 0.0 {
        // The bone breathes: slow swells wind round it, each bearing with its own band.
        let at = atan2(q.x, -q.z);
        let roll = sin(3.0 * at + 5.0 * q.y - way(0.45)) + 0.6 * sin(7.0 * q.y - way(0.70) + 2.0 * sin(at));
        h += react() * F.land2.x * 0.022 * roll * (0.4 + 0.9 * band(abs(at) / PI));
    }
    return clamp(h, -0.08, 0.20);
}
fn wall(q: vec3<f32>) -> vec3<f32> {
    return SKULL + SKULL_R * q * (1.0 - relief(q));
}
// Distance along a ray (scaled into the skull's space) to the shell of size s.
fn shell(o: vec3<f32>, d: vec3<f32>, s: f32) -> f32 {
    let a = dot(d, d);
    let b = dot(o, d);
    return (sqrt(max(b * b - a * (dot(o, o) - s * s), 0.0)) - b) / a;
}
// Does the star reach p? A pool of light, with the crown's shape.
fn sun_at(p: vec3<f32>) -> f32 {
    let o = (p - SKULL) / SKULL_R;
    let d = SUN / SKULL_R;
    let q = normalize(o + d * shell(o, d, 1.0));
    return smoothstep(0.02, -0.07, crown(q));
}
// Light on a surface at p.
fn light_at(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var c = vec3<f32>(0.060, 0.068, 0.092) + mix(violet(), teal(), smoothstep(-0.4, 0.4, n.z)) * 0.13 * (0.5 + 0.5 * n.y);
    for (var i = 0u; i < 6u; i++) {
        let g = GATES[i];
        let d = g.xyz - p;
        let l2 = dot(d, d);
        let k = max(dot(n, d) / sqrt(l2 + 1.0) * 0.75 + 0.25, 0.0);
        c += gate_color(i) * k * 1.9 * g.w * g.w / (g.w * g.w + l2);
    }
    c += sunlight() * sun_at(p) * max(dot(n, SUN) * 0.85 + 0.15, 0.0) * 2.6;
    // It bounces off the wall where it lands.
    let b = vec3<f32>(-420.0, 100.0, -300.0) - p;
    let b2 = dot(b, b);
    c += sunlight() * 1.1 * max(dot(n, b) / sqrt(b2 + 1.0) * 0.6 + 0.4, 0.0) * 6.2e4 / (6.2e4 + b2);
    // The town's glow from below.
    c += amber() * 0.34 * max(0.45 - 0.55 * n.y, 0.0) * smoothstep(420.0, -250.0, p.y);
    return c;
}
// Lit dust towards rd.
fn fog(rd: vec3<f32>) -> vec3<f32> {
    var c = mix(vec3<f32>(0.012, 0.020, 0.027), mix(teal(), violet(), 0.55) * 0.055, smoothstep(-0.4, 0.8, rd.y));
    for (var i = 0u; i < 6u; i++) {
        let a = max(1.0 - dot(rd, normalize(GATES[i].xyz - vec3<f32>(0.0, 10.0, -35.0))), 0.0);
        c += gate_color(i) * (0.060 * exp(-a * 14.0) + 0.024 * exp(-a * 3.0));
    }
    c += amber() * 0.095 * smoothstep(0.22, -0.55, rd.y);
    return turned_air(c, 0.60 + 0.18 * rd.y, 0.60) * (1.0 - 0.40 * react());
}
// Old bone: ochre to grey, stained, with hairline cracks. `a`, `b`: coarse and fine noise there.
fn bone_color(a: vec4<f32>, b: vec4<f32>) -> vec3<f32> {
    let k = smoothstep(0.32, 0.70, a.b * 0.30 + b.r * 0.70);
    var c = mix(vec3<f32>(0.150, 0.118, 0.092), vec3<f32>(0.400, 0.345, 0.280), k);
    c *= 0.72 + 0.56 * smoothstep(0.30, 0.70, b.b);
    let hair = smoothstep(0.016, 0.004, abs(a.r + 0.25 * b.b - 0.62));
    return c * (1.0 - 0.45 * hair * smoothstep(0.48, 0.60, a.g));
}
// Where to look up the bone's fibres: they run up the walls and meet at the crown.
fn grain(q: vec3<f32>) -> vec3<f32> {
    let d = q.xz - vec2<f32>(0.16, -0.02);
    let r = length(d) + 0.02;
    return vec3<f32>(d.x / r * 3.6, q.y * 0.85 + 0.3 * r, d.y / r * 3.6);
}
fn thickness(l: f32, y: f32) -> f32 {
    let low = 1.0 + 1.5 * smoothstep(20.0, -260.0, y);
    return 1.0 - exp(-pow(l / 960.0, 1.4) * low);
}
// What is outside.
fn nebula(rd: vec3<f32>) -> vec3<f32> {
    let ph = phase();
    let q = rd * 0.42 + vec3<f32>(0.0, ph * 0.0004, 0.13);
    let a = n3(q);
    let b = n3(q * 2.3 + a.rgb * 0.35);
    let f = n3(q * 6.1 + b.rgb * 0.25);
    let body = smoothstep(0.30, 0.78, a.r * 0.55 + b.g * 0.40 + (f.r - 0.5) * 0.35);
    let vein = smoothstep(0.50, 0.95, b.a * 0.6 + f.a * 0.4);
    var c = mix(violet() * 0.20, mix(rose(), violet(), smoothstep(0.42, 0.60, a.b)) * 0.95, body);
    c = mix(c, teal() * (0.35 + 0.9 * f.r), smoothstep(0.42, 0.78, b.b * 0.7 + f.b * 0.3) * 0.75);
    c += vec3<f32>(1.0, 0.72, 0.42) * vein * body * 0.75;
    let core = max(dot(rd, normalize(vec3<f32>(0.45, 0.38, -0.80))), 0.0);
    c += vec3<f32>(1.0, 0.76, 0.55) * 0.55 * pow(core, 90.0) * (0.4 + body);
    return c * (0.25 + 0.80 * body) * (0.75 + 0.7 * (f.g - 0.3));
}

@fragment
fn fs_sky(v: SkyV) -> @location(0) vec4<f32> {
    let rd = sky_ray(v);
    let ro = F.eye.xyz;
    let ph = phase();
    let o = (ro - SKULL) / SKULL_R;
    let d = rd / SKULL_R;
    var q = normalize(o + d * shell(o, d, 0.95));
    let s = 1.0 - relief(q);
    let t = shell(o, d, s);
    q = normalize(o + d * t);
    let p = ro + rd * t;
    let w = hole_noise(q);
    let h = hole(q, w);
    var haze = fog(rd);
    var c = vec3<f32>(0.0);
    var open = 0.0;
    var shape = 0.0;
    if react() > 0.0 {
        shape = thrown_light(rd) * react();
        haze *= 1.0 + 0.9 * (shape - 0.35 * react());
    }
    // Surface: the great swells first, then two sizes of roughness.
    let tu = normalize(cross(q, select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(q.y) > 0.8)));
    let tv = cross(q, tu);
    let r0 = relief(q);
    let swell = vec2<f32>(relief(normalize(q + tu * 0.035)) - r0, relief(normalize(q + tv * 0.035)) - r0) / 0.035;
    let m0 = q * 1.5 + vec3<f32>(0.2, 0.0, 0.4);
    let a = n3(m0);
    let mid = vec2<f32>(n3(m0 + tu * 0.020).r, n3(m0 + tv * 0.020).r) - a.r;
    let bent = (a.rgb - 0.5) * 0.30;
    let b = n3(grain(q) + bent);
    let fine = vec2<f32>(n3(grain(q + tu * 0.006) + bent).r, n3(grain(q + tv * 0.006) + bent).r) - b.r;
    let slope = swell * 3.6 + mid * 3.5 + fine * 9.0;
    let edge_lip = smoothstep(0.06, 0.0, h);
    let n = normalize(-normalize(q / SKULL_R) - tu * slope.x - tv * slope.y);
    var bone = bone_color(a, b);
    // Hollows as in spongy bone, in some places; a few are lived in.
    let sponge = smoothstep(0.52, 0.64, w.b);
    let pit = smoothstep(0.665, 0.695, w.g + 0.10 * (a.g - 0.5)) + smoothstep(0.66, 0.71, a.g) * sponge;
    bone *= (1.0 - 0.74 * min(pit, 1.0)) * (0.35 + 0.65 * smoothstep(-0.07, 0.03, r0));
    // Sutures: a wandering seam over the roof and one across it.
    let wander = (a.b - 0.5) * 0.16 + (b.b - 0.5) * 0.09;
    let seam = min(abs(q.x + wander) + 0.5 * smoothstep(0.35, 0.1, q.y), abs(q.z + 0.30 - 0.3 * q.x * q.x + wander) + 0.5 * smoothstep(0.35, 0.1, q.y));
    bone *= 1.0 - 0.80 * smoothstep(0.013, 0.004, seam);
    bone *= 1.0 + 0.5 * smoothstep(0.03, 0.014, seam);
    var lit = bone * light_at(p, n);
    lit += amber() * 0.05 * min(pit, 1.0) * smoothstep(0.50, 0.60, a.b);
    // The lip of a hole catches the light.
    lit *= (1.0 + 1.6 * edge_lip) * (1.0 - 0.45 * smoothstep(0.05, 0.10, h) * smoothstep(0.20, 0.12, h));
    if react() > 0.0 {
        // Light in the bone: seams and fibres glow by band, and flare up where a shock passes.
        let sh = shock_at(p);
        let b8 = band(abs(atan2(q.x, -q.z)) / PI);
        let vein = smoothstep(0.050, 0.010, abs(b.r - 0.5)) * smoothstep(0.40, 0.62, a.g) + 1.2 * smoothstep(0.030, 0.006, seam);
        let flow = 0.35 + 0.65 * sq(unit(sin(9.0 * q.y - way(1.1) + 6.0 * a.r)));
        lit = turned_air(lit, 0.2, 0.25) * (1.0 - 0.30 * react());
        // The land's shape, thrown over the walls.
        lit += (bone * 2.6 + 0.02) * vivid(0.10 + 0.30 * rd.y + 0.28 * shape) * shape * (0.35 + 0.65 * F.land2.w) * 2.2;
        lit += vivid(0.30 * q.y + 0.35 * a.b + sh.z) * react() * (vein * flow * (0.15 + b8) * F.land2.w * 1.1 + sh.y * (0.30 + 0.9 * vein));
    }
    if h < 0.05 {
        // The hole narrows outwards through thick bone.
        let far = shell(o, d, s + 0.12);
        let q2 = normalize(o + d * far);
        let w2 = hole_noise(q2);
        let h2 = hole(q2, w2) + 0.048 + 0.09 * (b.r - 0.5);
        let inner = smoothstep(0.004, -0.004, h);
        let sky = smoothstep(0.003, -0.003, h2);
        var side = bone * (0.35 + 1.1 * smoothstep(0.05, 0.0, h2));
        side *= mix(rose(), vec3<f32>(0.75, 0.8, 1.0), 0.6) * (1.2 + 5.0 * max(b.b - 0.45, 0.0));
        open = inner * sky;
        if open > 0.0 {
            c = turned_air(nebula(rd), 0.45, 0.60) * (1.0 + 0.9 * shape + 0.8 * react() * shock_at(p).y);
        }
        lit = mix(lit, side, inner);
    }
    // Air between here and there, thicker in banks.
    // (the banks billow round the land's shape)
    let bank = n3(vec3<f32>(rd.x, rd.y * 1.5 - ph * 0.0016, rd.z) * (0.55 + 0.035 * shape) + ph * 0.0010);
    let k = thickness(t, p.y) * clamp(0.42 + 0.55 * bank.r, 0.0, 1.0);
    lit = mix(lit, haze * (0.70 + 0.5 * bank.g), clamp(k, 0.0, 1.0));
    c = mix(lit, mix(c, haze * 1.6, 0.18), open);
    // Shafts: from the star through the crown, and out of the eyes.
    // The reactive land opens the other holes too; then all of them swing, each by its own band.
    for (var i = 0u; i < select(3u, 6u, react() > 0.0); i++) {
        let g = array<u32, 6>(3u, 0u, 1u, 2u, 4u, 5u)[i];
        let mouth = GATES[g].xyz;
        var along = select(vec3<f32>(0.2203, 0.4205, -0.8801), SUN, i == 0u);
        var gain = 1.0;
        var tone = vec3<f32>(0.0);
        if react() > 0.0 {
            let a = f32(i) * 2.1;
            let note = band(f32(i) / 5.0);
            if i >= 3u { along = normalize(mouth - CHURCH + vec3<f32>(0.0, 60.0, 0.0)); }
            along = normalize(along + react() * 0.30 * vec3<f32>(sin(way(0.45) + a), 0.6 * sin(way(0.33) + a * 1.7), cos(way(0.39) + a)));
            gain = mix(select(1.0, 0.0, i >= 3u), (0.25 + 1.5 * note) * (0.4 + 0.6 * F.land2.w) * select(1.0, 0.6, i == 0u), react());
            tone = vivid(0.17 * f32(i) + 0.1);
        }
        let wide = select(105.0, 120.0, i == 0u);
        let x = cross(rd, along);
        let sine = max(length(x), 0.05);
        let e = mouth - ro;
        let off = dot(e, x) / sine; // between the two lines
        // Where they pass, along the view and down the shaft.
        let at = dot(cross(e, along), x) / (sine * sine);
        let down = -dot(ro + rd * at - mouth, along);
        let streak = n3(vec3<f32>(off / wide * 0.42 + 0.31 * f32(i), 0.37 + ph * 0.0012, f32(i) * 0.3)).r;
        let there_ = smoothstep(0.0, 120.0, at) * smoothstep(0.0, 160.0, t - at + 120.0) * smoothstep(-90.0, 40.0, down) * exp(-max(down, 0.0) / 620.0);
        let glow = exp(-sq(off / wide)) * min(0.45 / sine, 1.5) * smoothstep(0.40, 0.64, streak) * there_;
        c += mix(select(gate_color(g) * 0.42, sunlight() * 1.1, i == 0u), tone * 0.62, react()) * gain * glow * (0.55 + 0.9 * bank.g);
    }
    // Smog over whatever lies at the bottom, lit from inside.
    let deep = smoothstep(-0.12, -0.65, rd.y);
    c = mix(c, haze * (0.7 + 0.8 * bank.g) + amber() * 0.10 * smoothstep(0.5, 0.75, bank.g) * (0.8 + 0.4 * F.world2.w), deep * 0.75);
    // The near mist lies over all that, thinner overhead.
    let veil = mist(190.0, F.eye.xyz + rd * 120.0) * (0.62 - 0.22 * rd.y);
    c = mix(c, mist_color(rd), clamp(veil * (1.0 - 0.45 * shape), 0.0, 0.8));
    // Deeper shades, for the lights to stand out against.
    c *= 1.0 - 0.45 * react();
    return sky_out(CITY, c, 0.0);
}

// Mist that hangs between the houses: luminous, in slow banks, thicker below. It sets the layers apart.
fn mist_color(rd: vec3<f32>) -> vec3<f32> {
    let up = smoothstep(-0.5, 0.9, rd.y);
    let ahead = 0.5 - 0.5 * rd.z;
    var c = mix(vec3<f32>(0.060, 0.074, 0.080), mix(teal(), vec3<f32>(0.60, 0.80, 0.85), 0.45) * 0.26, 0.25 + 0.45 * up + 0.30 * ahead * ahead);
    c = mix(c, violet() * 0.20 + rose() * 0.05, 0.30 * smoothstep(-0.3, 0.9, rd.x));
    c *= 1.35;
    // In another colour than the lights, and darker while the towns shine themselves: they need the contrast.
    return turned_air(c + amber() * 0.07 * smoothstep(0.15, -0.35, rd.y), 0.42 + 0.26 * up + 0.12 * rd.x, 0.78) * (1.0 - 0.72 * react());
}
fn mist(l: f32, p: vec3<f32>) -> f32 {
    let ph = phase();
    let bank = n3(p / vec3<f32>(170.0, 95.0, 170.0) + vec3<f32>(ph * 0.006, -ph * 0.002, ph * 0.004)).r;
    let dense = (0.10 + 2.5 * smoothstep(0.38, 0.66, bank)) * (0.75 + 0.8 * smoothstep(40.0, -40.0, p.y));
    return 0.88 * (1.0 - 0.38 * react()) * (1.0 - exp(-pow(max(l - 20.0, 0.0) / 140.0, 1.25) * dense));
}
// Light that has crossed the air from p. `c` already carries the world's level.
fn into_fog(c: vec3<f32>, p: vec3<f32>, px: vec2<f32>) -> vec3<f32> {
    let d = p - F.eye.xyz;
    let l = length(d);
    let k = thickness(l, p.y);
    let far = mix(c, mix(fog(d / l) * F.world.w, sky_at(px).rgb, 0.65 * smoothstep(0.25, 0.8, k)), k);
    return mix(far, mist_color(d / l) * F.world.w, mist(min(l, 260.0), F.eye.xyz + d * min(1.0, 150.0 / l)) * smoothstep(900.0, 200.0, l));
}

// --- struts and floating rocks of bone ---
const STRUTS: u32 = 13u;
const ROCKS: u32 = 13u;
// Ends in the skull's space, and thickness in the middle / whether it breaks off before b.
const STRUT_A: array<vec4<f32>, 13> = array<vec4<f32>, 13>(
    vec4<f32>(-0.80, -0.50, -0.30, 17.0),
    vec4<f32>(0.62, -0.60, -0.52, 20.0),
    vec4<f32>(-0.82, 0.50, -0.25, 15.0),
    vec4<f32>(-0.55, -0.60, 0.58, 21.0),
    vec4<f32>(0.88, -0.45, 0.12, 18.0),
    vec4<f32>(-0.66, 0.16, -0.74, 9.0),
    vec4<f32>(-0.02, 0.97, 0.24, 10.0),
    vec4<f32>(-0.26, 0.92, -0.28, 26.0),
    vec4<f32>(0.40, -0.80, -0.45, 24.0),
    vec4<f32>(0.62, 0.05, 0.78, 15.0),
    vec4<f32>(-0.97, 0.00, 0.22, 16.0),
    vec4<f32>(-0.10, 0.90, 0.42, 22.0),
    vec4<f32>(0.70, 0.64, -0.30, 18.0),
);
const STRUT_B: array<vec4<f32>, 13> = array<vec4<f32>, 13>(
    vec4<f32>(-0.42, 0.86, -0.28, 0.0),
    vec4<f32>(0.76, 0.62, -0.12, 0.0),
    vec4<f32>(0.50, 0.80, -0.32, 0.0),
    vec4<f32>(-0.30, 0.86, 0.42, 0.0),
    vec4<f32>(0.62, 0.76, 0.20, 0.0),
    vec4<f32>(-0.26, 0.60, -0.75, 0.0),
    vec4<f32>(0.56, 0.82, -0.12, 0.0),
    vec4<f32>(-0.17, 0.36, -0.36, 1.0),
    vec4<f32>(0.33, 0.02, -0.52, 1.0),
    vec4<f32>(0.14, 0.90, 0.40, 0.0),
    vec4<f32>(-0.62, 0.76, 0.18, 0.0),
    vec4<f32>(-0.14, 0.40, 0.44, 1.0),
    vec4<f32>(0.46, 0.34, -0.36, 1.0),
);
struct Rib {
    p: vec3<f32>,
    r: f32,
    t: vec3<f32>, // along it
}
fn rock_at(j: u32) -> vec4<f32> {
    let h = seed3(j, 600u);
    let g = seed3(j, 603u);
    let a = (f32(j) + 0.8 * h.x) / f32(ROCKS) * TAU * 3.0 + 0.4;
    let d = 175.0 + 210.0 * h.y;
    var p = CHURCH + vec3<f32>(sin(a) * d, -45.0 + 250.0 * h.z * h.z + 60.0 * g.x, cos(a) * d);
    // The way to the portal stays open.
    if p.z < -90.0 && abs(p.x) < 125.0 {
        p.x = select(-1.0, 1.0, p.x > 0.0) * (125.0 + 60.0 * g.y);
    }
    p.y += 5.0 * sin(phase() * 0.10 + f32(j) * 2.1);
    if react() > 0.0 {
        // Floating rocks ride their band, and are tossed up by the shocks.
        p.y += react() * wobble() * F.land2.x * (22.0 * (band(hash11(f32(j) + 9.0)) - 0.4) + 9.0 * shock_at(p).x);
    }
    return vec4<f32>(p, 14.0 + 20.0 * g.z * g.z);
}
// Eight ribs that close round the church like a hand: four a side, meeting high above the roof.
const NEAR_RIBS: u32 = 8u;
fn near_rib(k: u32, s: f32) -> Rib {
    let h = seed3(k, 640u) - 0.5;
    let left = select(1.0, -1.0, k < 4u);
    let z = 16.0 - 37.0 * f32(k % 4u) + 13.0 * h.x;
    let a = vec3<f32>(left * (90.0 + 14.0 * h.y), -125.0, z + 26.0 * h.z);
    let m = vec3<f32>(left * (84.0 + 10.0 * h.z), 150.0 + 24.0 * h.y, z - 12.0 * h.z);
    let b = vec3<f32>(left * (9.0 + 12.0 * h.x), 118.0 + 22.0 * h.z, z + 22.0 * h.y);
    let p = mix(mix(a, m, s), mix(m, b, s), s);
    let knuckle = 1.0 + 0.22 * exp(-sq((fract(s * 5.0 + h.y) - 0.5) * 7.0));
    return Rib(p, mix(9.5, 3.6, s) * knuckle * smoothstep(1.0, 0.93, s), normalize(mix(m - a, b - m, s)));
}
// The bones swell in slow rings that climb them, and lift a little with their own note.
fn rib(j: u32, s: f32) -> Rib {
    var o = rib_at_rest(j, s);
    if react() > 0.0 {
        let note = band(hash11(f32(j) * 1.7 + 2.0));
        o.r *= 1.0 + react() * wobble() * F.land2.x * (0.10 + 0.30 * note) * sin(s * 17.0 - way(1.1) + f32(j)) * smoothstep(1.0, 0.8, s);
    }
    return o;
}
fn rib_at_rest(j: u32, s: f32) -> Rib {
    if j >= STRUTS + ROCKS {
        return near_rib(j - STRUTS - ROCKS, s);
    }
    if j >= STRUTS {
        let r = rock_at(j - STRUTS);
        let x = s * 2.0 - 1.0;
        let lean = normalize(vec3<f32>(seed(j, 610u) - 0.5, 1.6, seed(j, 611u) - 0.5));
        return Rib(r.xyz + lean * x * r.w * 1.05, r.w * sqrt(max(1.0 - x * x, 0.0)) * (1.15 - 0.35 * x), lean);
    }
    let a4 = STRUT_A[j];
    let b4 = STRUT_B[j];
    let a = SKULL + SKULL_R * a4.xyz * 1.12;
    let b = SKULL + SKULL_R * b4.xyz * select(1.12, 1.0, b4.w > 0.5);
    let h = seed3(j, 620u) - 0.5;
    let bend = (h * vec3<f32>(260.0, 120.0, 260.0)) * select(1.0, 0.35, a4.w < 12.0);
    let m = mix(0.5 * (a + b), SKULL, select(0.0, 0.42, a4.w < 12.0)) + bend;
    let p = mix(mix(a, m, s), mix(m, b, s), s);
    let t = normalize(mix(m - a, b - m, s));
    let e = 1.0 - abs(2.0 * s - 1.0);
    var r = a4.w * (1.0 + 3.2 * exp(-e * 5.5));
    if b4.w > 0.5 {
        r = a4.w * (0.35 + 3.0 * exp(-s * 5.0) + 0.65 * (1.0 - s)) * smoothstep(1.0, 0.86, s);
    }
    return Rib(p, r, t);
}
struct BoneV {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) t: vec3<f32>,
}
const BONE_RINGS: u32 = 30u;
const BONE_SIDES: u32 = 14u;
@vertex
fn vs_bones(@builtin(vertex_index) v: u32, @builtin(instance_index) j: u32) -> BoneV {
    let k = v / 6u;
    let c = corner(v) * 0.5 + 0.5;
    let ring = k / BONE_SIDES;
    let s = (f32(ring) + c.y) / f32(BONE_RINGS);
    let a = (f32(k % BONE_SIDES) + c.x) / f32(BONE_SIDES) * TAU;
    let r = rib(j, s);
    let u = normalize(cross(r.t, vec3<f32>(0.31, 0.05, 0.95)));
    let w = cross(r.t, u);
    // Not round: it flows, with knuckles and flutes.
    let out = u * cos(a) + w * sin(a);
    let lump = n3((r.p + out * r.r) / 310.0 + f32(j) * 0.17).r - 0.5;
    let flute = 0.10 * sin(a * 3.0 + s * 5.0 + f32(j)) + 0.06 * sin(a * 5.0 - s * 9.0);
    let p = r.p + out * r.r * max(1.0 + 2.6 * lump + flute, 0.2);
    var n = out;
    if j >= STRUTS && j < STRUTS + ROCKS {
        n = normalize(out + r.t * (s * 2.0 - 1.0) * 1.2);
    }
    return BoneV(clip(p), p, n, r.t);
}
@fragment
fn fs_bones(v: BoneV) -> @location(0) vec4<f32> {
    let cover = there(v.p, v.pos.xy, solid(CITY), 6.0);
    if under(v.p) || cover < 0.1 {
        discard;
    }
    // It grows out of the wall, which has no depth of its own.
    let w0 = (v.p - SKULL) / SKULL_R;
    let deep = 1.0 - relief(normalize(w0)) - length(w0);
    if deep < 0.0 {
        discard;
    }
    // Grain runs along it.
    let along = dot(v.p, v.t);
    let q = (v.p - v.t * along * 0.72) / 150.0;
    let a = n3(q);
    let b = n3(q * 3.7);
    let e = vec3<f32>(0.02, 0.0, 0.0);
    let g = vec3<f32>(n3(q + e.xyy).r, n3(q + e.yxy).r, n3(q + e.yyx).r) - a.r;
    // Pores and hairline cracks, close by.
    let d = distance(v.p, F.eye.xyz);
    let fine = smoothstep(170.0, 50.0, d);
    let f0 = n3(q * 13.0);
    let f1 = n3(v.p / 3.1);
    let n = normalize(v.n - g * 7.0 - (b.rgb - 0.5) * 0.5 - ((f0.rgb - 0.5) * 0.7 + (f1.rgb - 0.5) * 0.45) * fine);
    let pit = smoothstep(0.64, 0.76, a.g) * smoothstep(0.50, 0.60, a.b);
    var c = bone_color(a, b) * (1.0 - 0.75 * pit);
    c *= mix(1.0, (0.55 + 0.9 * f0.r) * (0.75 + 0.5 * f1.g) * (1.0 - 0.6 * smoothstep(0.035, 0.0, abs(f0.b - 0.5))), fine);
    let to = normalize(v.p - F.eye.xyz);
    let rim = falloff(abs(dot(n, to)), 3.0);
    c = c * light_at(v.p, n) * 1.15 + fog(to) * rim * 0.8;
    if react() > 0.0 {
        let sh = shock_at(v.p);
        let pulse = sq(unit(sin(along * 0.055 - way(1.6))));
        let crack = smoothstep(0.045, 0.010, abs(b.r - 0.5));
        c = turned_air(c, 0.2, 0.25);
        c += vivid(along * 0.0035 + sh.z) * react() * (crack * (0.10 + 0.9 * pulse) * F.land2.w * 0.9 + sh.y * (0.22 + 0.9 * crack) + rim * pulse * F.land2.w * 0.30);
    }
    return vec4<f32>(mix(sky_at(v.pos.xy).rgb, into_fog(c * F.world.w, v.p, v.pos.xy), smoothstep(0.0, 0.05, deep)), cover);
}

// --- towns: heaps of boxes, one per instance ---
struct Box {
    p: vec3<f32>,
    half: vec3<f32>,
    x: vec3<f32>,
    y: vec3<f32>,
    z: vec3<f32>,
    kind: f32, // see below
    id: f32,
    lamp: vec4<f32>, // the town's own light: xyz, reach
    slide: f32,      // m by which its middle has moved back from where it is at rest, along z
}
const SHACK: f32 = 0.0;
const DECK: f32 = 1.0;
const POLE: f32 = 2.0;
const MAST: f32 = 3.0;
const DISH: f32 = 4.0;
const SIGN: f32 = 5.0;
const RING: f32 = 6.0;
const TANK: f32 = 7.0;
const HOUSE: f32 = 8.0; // a room of a street wall; id = 256 x building + room

const PARTS: u32 = 96u;
const STACKS: u32 = 13u;
const LEVELS: u32 = 5u;

struct Town {
    p: vec3<f32>,
    out: vec3<f32>,  // away from what it holds on to
    up: vec3<f32>,   // along the surface, upwards
    side: vec3<f32>,
    wide: f32,
    tall: f32,
    size: f32,
    hangs: f32, // 1 = built downwards
    rope: f32,  // m up to what it hangs from
    on: bool,
}
// Where people settled first.
const DISTRICTS: array<vec3<f32>, 14> = array<vec3<f32>, 14>(
    vec3<f32>(0.03, 0.44, -0.90),
    vec3<f32>(0.50, 0.05, -0.86),
    vec3<f32>(-0.80, 0.28, -0.52),
    vec3<f32>(-0.36, 0.72, -0.60),
    vec3<f32>(0.80, 0.02, -0.58),
    vec3<f32>(0.96, 0.02, 0.12),
    vec3<f32>(-0.10, 0.96, 0.02),
    vec3<f32>(0.42, 0.74, -0.52),
    vec3<f32>(-0.97, 0.16, 0.02),
    vec3<f32>(-0.72, 0.36, 0.58),
    vec3<f32>(0.32, 0.22, 0.92),
    vec3<f32>(-0.85, -0.12, -0.45),
    vec3<f32>(0.78, 0.42, 0.42),
    vec3<f32>(-0.36, 0.04, -0.93),
);
// Two street walls, one along each side of the church: 32 plots wide, 27 storeys high, every house built
// against the next. They lean in as they rise, and their ends close round the church.
const PLOTS: u32 = 32u;
const STOREYS: u32 = 27u;
const STOREY: f32 = 4.7;
const STREET_Y: f32 = -42.0;
struct Plot {
    p: vec3<f32>, // on the back plane, middle of the storey
    out: vec3<f32>,
    side: vec3<f32>,
    front: f32,   // m from the back plane to the face
    house: f32,
    top: f32,     // its highest storey
    rest: f32,    // `front` when nothing moves
    lift: f32,    // m it stands above its place
    wide: f32,    // stretch along the wall
}
// How a house moves with the land, in one shape: out of the wall (m), up (m), leaning over the street (m), and
// along the wall (in half lengths of it). `a` = where along the wall (-1 = the altar's end), `al` = the same for the
// whole house, `l` = storey, `id` = which house.
fn step_of(kind: f32, a: f32, al: f32, l: f32, id: f32) -> vec4<f32> {
    let note = band(al * 0.5 + 0.5);
    let own = band(fract(id * 0.381966));
    if kind == SWELL {
        // A long wave rolls down the street and through the roofs.
        return vec4<f32>(11.0 * sin(a * 6.0 - way(0.9)), 14.0 * sin(al * 5.0 - way(0.7) + 1.2), 0.0, 0.0);
    }
    if kind == PEAKS {
        // Towers as an equaliser, low notes at the altar, high ones at the door: each stands out into the
        // street as far up as its note reaches, and grows with it.
        let bar = note * (0.55 + 0.45 * fract(id * 0.618034));
        return vec4<f32>(21.0 * smoothstep(2.5, -2.5, l - 27.0 * bar) - 7.0, 34.0 * bar - 9.0, 0.0, 0.0);
    }
    if kind == CANYON {
        // The walls close over the street; ledges rush past.
        let k = clamp(l / 26.0, 0.0, 1.0);
        return vec4<f32>(10.0 * sin(a * 9.0 + way(1.3) + 0.25 * l), 3.0 * own, 26.0 * k * sqrt(k), 0.0);
    }
    if kind == RINGS_ {
        // Bands of storeys step out and in, each in turn.
        let g = floor(l / 3.0);
        let up = unit(sin(way(1.6) - g * 1.05));
        return vec4<f32>(24.0 * up * up - 8.0 + 5.0 * band(g / 8.0), 0.0, 0.0, 0.0);
    }
    if kind == VORTEX {
        // The town winds round the church: a screw of bays climbs it, and the storeys slide against each other.
        let arm = unit(sin(a * 5.0 + l * 0.32 - way(1.3)));
        return vec4<f32>(25.0 * arm * arm - 8.0, 2.0 * own, 0.0, 0.17 * sin(l * 0.17 - way(0.45)));
    }
    return vec4<f32>(3.0 * own - 1.0, 2.5 * note, 0.0, 0.0);
}
fn steps(a: f32, al: f32, l: f32, id: f32) -> vec4<f32> {
    var o = vec4<f32>(0.0);
    if F.land.z < 1.0 { o += (1.0 - F.land.z) * step_of(F.land.x, a, al, l, id); }
    if F.land.z > 0.0 { o += F.land.z * step_of(F.land.y, a, al, l, id); }
    return o * react() * wobble() * min(F.land2.x, 1.3);
}
fn plot(left: bool, c: f32, l: f32) -> Plot {
    let w = select(1.0, -1.0, left);
    var o: Plot;
    // Houses of two to four plots.
    let run = c * 0.36 + 0.45 * sin(c * 1.3 + w) + 4.0;
    let n = floor(run);
    o.house = n + select(0.0, 40.0, left);
    let h = seed3(u32(o.house), 660u);
    let g = seed3(u32(o.house), 663u);
    // Low roofs and alleys between towers.
    o.top = floor(select(16.0 + 10.4 * h.x, 7.0 + 7.0 * g.x, h.x < 0.34));
    let y = STREET_Y + (l + 0.5 + 0.6 * h.y) * STOREY;
    let a = (c + 0.5) / f32(PLOTS) * 2.0 - 1.0;
    let lean = 0.0030 * max(y, 0.0) * max(y, 0.0);
    let a3 = a * a * a;
    o.p = vec3<f32>(w * (76.0 - select(24.0, 46.0, a > 0.0) * a3 * a - lean), y, -36.0 + a * 88.0);
    // Along the wall, and square to it.
    let d = normalize(vec2<f32>(-w * select(96.0, 184.0, a > 0.0) * a3, 88.0));
    o.side = vec3<f32>(d.x, 0.0, d.y);
    o.out = vec3<f32>(-w * d.y, 0.0, w * d.x);
    o.wide = 1.0;
    var move_ = vec4<f32>(0.0);
    if react() > 0.0 {
        move_ = steps(a, ((n - 3.5) / 0.36 + 0.5) / 16.0 - 1.0, l, o.house);
        // The two walls slide opposite ways: round the church. Their ends stay.
        let slide = w * move_.w;
        o.wide = 1.0 + 0.1 * abs(slide) + max(-2.0 * a * slide, 0.0);
        let e = a + slide * (1.0 - a * a);
        let e3 = e * e * e;
        let far = 76.0 - select(24.0, 46.0, e > 0.0) * e3 * e - lean;
        // They lean over, but never close over the middle of the street.
        o.p = vec3<f32>(w * (far - min(move_.z, max(far - 36.0, 0.0))), y, -36.0 + e * 88.0);
        let t = normalize(vec2<f32>(-w * select(96.0, 184.0, e > 0.0) * e3, 88.0));
        o.side = vec3<f32>(t.x, 0.0, t.y);
        o.out = vec3<f32>(-w * t.y, 0.0, w * t.x);
        o.lift = max(move_.y, -14.0);
    }
    // Every few storeys the house steps back; here and there one juts out.
    let k = floor((l + 3.0 * h.z) / (2.0 + 3.0 * g.x));
    let j = seed3(u32(o.house) * 32u + u32(k), 670u);
    o.front = 5.0 + 17.0 * g.y - (0.6 + 1.3 * g.z) * k + 9.0 * (j.x - 0.40) * step(0.30, j.y);
    // Bays and oriels on some plots, loggias on others.
    let bay = hash21(vec2<f32>(c * 3.0 + 7.0, floor(l / 3.0) + 40.0 * w));
    o.front += 2.6 * step(0.72, bay) - 2.4 * step(bay, 0.22) + 1.3 * (hash21(vec2<f32>(c + 7.0, l + 40.0 * w)) - 0.5);
    // Now and then a whole tower stands out into the street.
    o.front = clamp(o.front + 10.0 * step(0.76, h.y), 1.5, 31.0);
    o.rest = o.front;
    if react() > 0.0 {
        // It never comes nearer than 9 m to the church, nor steps into the eye's way.
        o.p.y += o.lift;
        let e = F.eye.xyz - o.p;
        let aside = max(max(abs(dot(e, o.side)), abs(e.y)) - 9.0, 0.0);
        let clear_ = max(dot(e, o.out) - 9.0 + 1.6 * aside, o.rest);
        let room = max(min(min(from_church(o.p.xz) - 9.0, abs(o.p.x) - 20.0), clear_), 1.5);
        let hit = 7.0 * shock_at(o.p).x * react() * wobble() * F.land2.x;
        o.front = mix(o.front, clamp(o.front + move_.x + hit, 1.5, room), react());
    }
    return o;
}
// A room, and what hangs on the walls. `i` = which of the 24 blocks of 4 x 8 plots and 9 storeys.
fn street_box(i: u32, k: u32, j: u32) -> Box {
    var b: Box;
    let left = i % 8u < 4u;
    let c0 = f32((i % 4u) * 8u);
    let row = i / 8u;
    let l0 = f32(row * 9u);
    let h = seed3(j, 300u);
    let g = seed3(j, 303u);
    let y = vec3<f32>(0.0, 1.0, 0.0);
    var c = c0 + f32(k % 8u);
    var l = l0 + f32(k / 8u);
    if k >= 72u {
        c = c0 + floor(h.x * 7.999);
        l = l0 + floor(h.y * 8.999);
    }
    var q = plot(left, c, l);
    b.id = q.house * 256.0 + f32(j % 251u);
    let glow = plot(left, c, floor(l / 3.0) * 3.0 + 1.0);
    // The reach also tells how far out it stands: what lies back is in the shade.
    b.lamp = vec4<f32>(glow.p + glow.out * (glow.front + 7.0), 9.0 + 0.6 * q.front);
    if k < 72u {
        if l > q.top {
            return b;
        }
        // All the way to the back plane: nothing floats. The lowest reach into the dark.
        let deep = 0.5 * (q.front + 3.0);
        // A house that rises stays rooted.
        let down = select(0.0, 14.0 + 0.5 * max(q.lift, 0.0), l == 0.0);
        b.kind = HOUSE;
        b.x = q.side;
        b.y = y;
        b.z = q.out;
        b.half = vec3<f32>(3.05 * q.wide, 0.5 * STOREY + 0.05 + down, deep);
        b.slide = 0.5 * (q.rest - q.front);
        b.p = q.p + q.out * (deep - 3.0) - y * down;
        return b;
    }
    let e = k - 72u;
    if e < 3u {
        // From roof to roof, across over the nave.
        if row != 2u || !left || i % 2u == 1u {
            return b;
        }
        let z = f32((i % 4u) * 8u) + 3.0 + floor(3.0 * seed(i, 680u));
        let l1 = 18.0 + floor(4.0 * seed(i, 681u));
        let q0 = plot(true, z, l1);
        let q1 = plot(false, z + 2.0, l1 + 1.0);
        let p0 = q0.p + q0.out * q0.front;
        let p1 = q1.p + q1.out * q1.front;
        let a = normalize(p1 - p0);
        let x = normalize(cross(a, y));
        if e == 0u {
            b.p = 0.5 * (p0 + p1);
            b.x = x;
            b.y = a;
            b.z = cross(x, a);
            b.half = vec3<f32>(1.1, 0.5 * distance(p0, p1), 0.12);
            b.kind = DECK;
        } else {
            let o = x * select(-1.05, 1.05, e == 1u) + y * 1.1;
            pole(&b, p0 + o, p1 + o, 0.06);
            b.kind = POLE;
        }
        return b;
    }
    if l > q.top {
        // Above the roofs: masts, tanks and dishes on the house below.
        q = plot(left, c, q.top);
        let foot = q.p + q.out * (q.front * (0.25 + 0.6 * g.x)) + q.side * (h.z - 0.5) * 3.0 + y * 0.5 * STOREY;
        if e < 12u {
            pole(&b, foot, foot + vec3<f32>(g.y - 0.5, 6.0 + 15.0 * g.z * g.z, h.z - 0.5), 0.13 + 0.12 * g.y);
            b.kind = MAST;
        } else if e < 18u {
            b.half = vec3<f32>(1.3 + g.y, 1.6 + 1.3 * g.z, 1.3 + g.y);
            b.x = q.side;
            b.y = y;
            b.z = q.out;
            b.p = foot + y * (b.half.y + 0.4);
            b.kind = TANK;
        } else {
            let rad = 1.4 + 1.8 * g.y;
            b.half = vec3<f32>(rad, rad, 0.2);
            b.z = normalize(vec3<f32>(h.z - 0.5, 0.4 + 0.5 * g.z, g.x - 0.5) + q.out * 0.5);
            b.x = normalize(cross(y, b.z));
            b.y = cross(b.z, b.x);
            b.p = foot + y * (rad + 0.6);
            b.kind = DISH;
        }
        return b;
    }
    let face = q.p + q.out * q.front + q.side * (h.z - 0.5) * 4.5;
    if e < 9u {
        // Pipes down the wall.
        let r0 = 0.10 + 0.20 * g.x * g.x;
        let below = plot(left, c, max(l - 1.0 - floor(g.y * 4.0), 0.0));
        pole(&b, face + q.out * (r0 + 0.5), below.p + below.out * (below.front + r0 + 0.5) + q.side * (h.z - 0.5) * 4.5, r0);
        b.kind = POLE;
        return b;
    }
    if e < 17u {
        // Signs: upright ones stick out into the street, long ones lie along the wall.
        b.kind = SIGN;
        b.y = y;
        if g.x > 0.45 {
            b.half = vec3<f32>(0.75 + 0.6 * g.y, 2.4 + 4.6 * g.z * g.z, 0.14);
            b.z = normalize(q.side + q.out * 0.45 * sign(h.z - 0.5));
            b.x = cross(y, b.z);
            b.p = face + q.out * (b.half.x + 0.9);
        } else {
            b.half = vec3<f32>(2.2 + 3.6 * g.y, 0.65 + 0.5 * g.z, 0.14);
            b.x = q.side;
            b.z = q.out;
            b.p = face + q.out * 0.9 + y * 1.1;
        }
        b.id = f32(j % 9973u) + 200.0;
        return b;
    }
    // Awnings and balconies.
    b.half = vec3<f32>(1.6 + 2.2 * g.y, 0.09, 0.8 + 0.6 * g.z);
    b.x = q.side;
    b.z = normalize(q.out - y * 0.35 * step(0.5, g.x));
    b.y = cross(b.z, b.x);
    b.p = face + q.out * b.half.z * 0.8 - y * select(1.9, -0.9, g.x > 0.5);
    b.id = f32(j % 9973u) + 200.0;
    b.kind = DECK;
    return b;
}
// A tower that hangs from the tip of a rib and tapers to a point: storeys of rooms round a core, all of one piece.
const HANG_STOREY: f32 = 4.4;
fn hang_radius(i: u32, l: f32) -> f32 {
    let h = seed3(i, 690u);
    let k = clamp(l / 13.0, 0.0, 1.0);
    let step_ = hash21(vec2<f32>(floor(l / (1.6 + 1.4 * h.x)), f32(i)));
    var swell = 1.0;
    if react() > 0.0 {
        // Its storeys breathe out in turn.
        swell += react() * wobble() * min(F.land2.x, 1.3) * (0.45 * band(fract(floor(l / 2.0) * 0.381966)) - 0.15 + 0.22 * sin(l * 0.9 - way(1.6)));
    }
    return (9.0 + 5.0 * h.y) * (1.0 - pow(k, 1.5)) * (0.72 + 0.50 * step_) * swell + 0.9;
}
fn hang_box(t: Town, i: u32, k: u32, j: u32) -> Box {
    var b: Box;
    let h = seed3(j, 300u);
    let g = seed3(j, 303u);
    let y = vec3<f32>(0.0, 1.0, 0.0);
    var l = f32(k / 6u);
    var a = (f32(k % 6u) + 0.5) / 6.0 * TAU + 0.35 * f32(i) + 0.10 * floor(l / 3.0);
    if k >= 78u {
        l = floor(h.x * 9.0);
        a = h.y * TAU;
    }
    let out = vec3<f32>(sin(a), 0.0, cos(a));
    let r = hang_radius(i, l) * (1.0 + 0.16 * (g.x - 0.5));
    b.x = vec3<f32>(out.z, 0.0, -out.x);
    b.y = y;
    b.z = out;
    b.id = (90.0 + f32(i)) * 256.0 + f32(j % 251u);
    b.lamp = vec4<f32>(t.p - y * (l * HANG_STOREY + 6.0) + out * (r + 8.0), 19.0);
    let at = t.p - y * (l + 0.5) * HANG_STOREY;
    if k < 78u {
        b.kind = HOUSE;
        b.half = vec3<f32>(r * 0.56, 0.5 * HANG_STOREY + 0.05, r * 0.5);
        b.p = at + out * r * 0.5;
        return b;
    }
    if k == 78u {
        pole(&b, t.p - y * 3.0, t.p + y * (t.rope + 4.0), 2.4);
        b.kind = POLE;
        return b;
    }
    if k < 88u {
        // Ribs and pipes from storey to storey.
        let r1 = hang_radius(i, l + 3.0);
        pole(&b, at + out * (r + 0.6), at - y * 3.0 * HANG_STOREY + out * (r1 + 0.6), 0.16 + 0.34 * g.y * g.y);
        b.kind = POLE;
        return b;
    }
    if k < 92u {
        // Needles below.
        let foot = t.p - y * 12.0 * HANG_STOREY + out * 0.8;
        pole(&b, foot, foot - y * (5.0 + 14.0 * g.y), 0.14);
        b.kind = MAST;
        return b;
    }
    b.kind = SIGN;
    b.half = vec3<f32>(0.8, 3.0 + 3.0 * g.y, 0.14);
    b.z = normalize(b.x + out * 0.3);
    b.x = cross(y, b.z);
    b.p = at + out * (r + 1.6);
    b.id = f32(j % 9973u) + 200.0;
    return b;
}
// The first towns are blocks of the street walls (see street_box), then clusters hung over the roof.
const NEAR_TOWNS: u32 = 32u;
fn near_town(i: u32) -> Town {
    let h = seed3(i, 140u);
    let g = seed3(i, 143u);
    let k = i % 8u;
    let row = i / 8u;
    let y = vec3<f32>(0.0, 1.0, 0.0);
    var o: Town;
    o.on = true;
    o.up = y;
    if row == 3u {
        let r = near_rib(k, 0.72 + 0.22 * h.x);
        o.rope = 2.0 + 10.0 * h.y;
        o.p = r.p - y * o.rope;
        o.size = 1.0;
        o.hangs = 1.0;
        o.out = vec3<f32>(0.0, 0.0, 1.0);
        o.side = vec3<f32>(1.0, 0.0, 0.0);
        o.wide = 20.0;
        return o;
    }
    let q = plot(k < 4u, f32((i % 4u) * 8u) + 3.5, min(f32(row * 9u) + 4.0, 20.0));
    o.out = q.out;
    o.side = q.side;
    o.p = q.p;
    o.size = 1.0;
    o.wide = 20.0;
    o.tall = 20.0;
    return o;
}
fn town(i: u32) -> Town {
    if i < NEAR_TOWNS {
        return near_town(i);
    }
    return far_town(i);
}
fn far_town(i: u32) -> Town {
    let h = seed3(i, 100u);
    let g = seed3(i, 103u);
    let k = seed3(i, 106u);
    let m = i % 20u;
    var o: Town;
    o.on = true;
    let y = vec3<f32>(0.0, 1.0, 0.0);
    if m >= 17u {
        // On top of a floating rock, or under it.
        let j = i / 20u * 3u + m - 17u;
        let r = rock_at(j % ROCKS);
        o.hangs = f32((j / ROCKS) % 2u);
        o.size = r.w / 30.0;
        o.out = vec3<f32>(0.0, 0.0, 1.0);
        o.up = y;
        o.side = vec3<f32>(1.0, 0.0, 0.0);
        o.wide = 24.0;
        o.p = r.xyz + y * r.w * select(0.80, -0.75, o.hangs > 0.5);
        o.tall = 0.0;
        return o;
    }
    if m >= 14u {
        // Hung from the roof on chains and pipes.
        let q = normalize(vec3<f32>((h.x - 0.5) * 1.5, 0.85, (h.y - 0.5) * 1.6 - 0.05));
        o.on = hole(q, hole_noise(q)) > 0.03;
        o.rope = 25.0 + 210.0 * g.x * g.x;
        o.p = wall(q) - y * o.rope;
        o.size = 0.9 + 0.8 * g.y;
        o.hangs = 1.0;
        o.out = vec3<f32>(0.0, 0.0, 1.0);
        o.up = y;
        o.side = vec3<f32>(1.0, 0.0, 0.0);
        o.wide = 30.0;
        return o;
    }
    if m >= 9u {
        // Around a strut.
        let r = rib(u32(h.x * 0.999 * f32(STRUTS)), 0.14 + 0.70 * h.y);
        let a = h.z * TAU;
        let f = vec3<f32>(sin(a), 0.0, cos(a));
        o.out = normalize(f - r.t * dot(f, r.t) + vec3<f32>(0.0, 1e-3, 0.0));
        o.p = r.p + o.out * r.r * 0.9;
        o.size = 0.65 + 0.55 * g.x;
        o.wide = 15.0 + 10.0 * g.y;
        o.tall = 26.0 + 26.0 * g.z;
    } else {
        var q = DISTRICTS[u32(h.x * 13.999)] + (vec3<f32>(h.y, h.z, g.x) + vec3<f32>(g.y, g.z, k.x) - 1.0) * 0.27;
        if m == 8u {
            q = sphere_dir(0.35 + 0.6 * h.y, h.z);
        }
        q = normalize(q);
        o.on = hole(q, hole_noise(q)) > 0.02;
        o.p = wall(q);
        o.out = -normalize(q / SKULL_R);
        o.size = 1.1 + 1.3 * k.y * k.y;
        o.wide = 30.0 + 22.0 * g.y;
        o.tall = 16.0 + 26.0 * k.z;
        if o.out.y < -0.72 {
            o.hangs = 1.0;
            o.up = y;
            o.side = vec3<f32>(1.0, 0.0, 0.0);
            o.out = vec3<f32>(0.0, 0.0, 1.0);
            o.tall = 0.0;
            return o;
        }
    }
    o.up = normalize(y - o.out * o.out.y);
    o.side = cross(o.up, o.out);
    return o;
}
// A stack of rooms in a town. All in the town's own metres.
struct Stack {
    at: vec3<f32>, // side, up, out: its foot
    w: f32,
    h: f32,        // half height of a room
    turn: f32,
    levels: f32,
    step_y: f32,   // from one room to the next
}
fn stack_of(t: Town, i: u32, c: u32) -> Stack {
    let h = seed3(i * STACKS + c, 700u);
    let g = seed3(i * STACKS + c, 703u);
    var o: Stack;
    if i < NEAR_TOWNS - 8u {
        // Somewhere on the face of the street wall.
        let left = i % 8u < 4u;
        let c1 = f32((i % 4u) * 8u) + floor(h.x * 7.999);
        let roof = plot(left, c1, 0.0).top;
        let q = plot(left, c1, min(f32(i / 8u * 9u) + floor(h.y * 8.999), roof));
        let p = q.p + q.out * (q.front + 0.4) - t.p;
        o.at = vec3<f32>(dot(p, t.side), p.y, dot(p, t.out));
        o.w = 1.0;
        o.h = 2.0;
        o.levels = 1.0;
        o.step_y = STOREY;
        return o;
    }
    if i < NEAR_TOWNS {
        // On a hanging tower.
        let l = floor(h.x * 11.0);
        let a = h.y * TAU;
        let r = hang_radius(i, l) + 0.3;
        o.at = vec3<f32>(sin(a) * r, -(l + g.x) * HANG_STOREY, cos(a) * r);
        o.w = 0.6;
        o.h = 2.0;
        o.levels = 1.0;
        o.step_y = 2.0;
        return o;
    }
    return far_stack(t, i, c);
}
fn far_stack(t: Town, i: u32, c: u32) -> Stack {
    let h = seed3(i * STACKS + c, 700u);
    let g = seed3(i * STACKS + c, 703u);
    let r = (f32(c) + 0.6 * h.x) / f32(STACKS);
    let a = f32(c) * 2.39996 + h.y * 1.6 + f32(i);
    let d = pow(r, 0.7) * vec2<f32>(cos(a), sin(a));
    var o: Stack;
    o.w = mix(8.5, 3.0, r) * (0.65 + 0.8 * h.z);
    o.h = 1.7 + 3.0 * g.x * g.x;
    o.turn = (g.y - 0.5) * 1.5;
    o.levels = floor(1.6 + 3.9 * g.z * (1.15 - 0.6 * r) + 0.9 * (1.0 - r));
    o.step_y = o.h * 1.9;
    var out = 0.0;
    if react() > 0.0 {
        // Stacks grow and shrink like bars, and pump out of the wall.
        let own = f32(i * STACKS + c);
        let far = t.p - CHURCH;
        let m = steps(atan2(far.x, -far.z) / PI, abs(atan2(far.x, -far.z)) * 2.0 / PI - 1.0, 12.0 + far.y / 12.0, own);
        let grow = clamp(1.0 + 0.030 * m.y + react() * wobble() * F.land2.x * 0.7 * (band(hash11(own * 0.77)) - 0.35), 0.6, 2.4);
        o.h *= grow;
        o.step_y *= grow;
        out = max(0.7 * m.x + 0.4 * m.z, -1.0) + 6.0 * shock_at(t.p).x * react() * wobble();
    }
    if t.hangs > 0.5 || t.tall == 0.0 {
        o.at = vec3<f32>(d.x * t.wide * 0.75, (g.x - 0.5) * 5.0, d.y * t.wide * 0.75);
        o.step_y *= select(1.0, -1.0, t.hangs > 0.5);
    } else {
        o.at = vec3<f32>(d.x * t.wide, d.y * t.tall, o.w * (0.45 + 0.5 * g.y) + 9.0 * h.y * h.y + out);
    }
    return o;
}
fn turned(b: ptr<function, Box>, x0: vec3<f32>, z0: vec3<f32>, yaw: f32, lean: vec2<f32>) {
    let x = normalize(vec3<f32>(x0.x, 0.0, x0.z) + vec3<f32>(1e-4, 0.0, 0.0));
    let z = vec3<f32>(-x.z, 0.0, x.x) * select(-1.0, 1.0, dot(vec3<f32>(-x.z, 0.0, x.x), z0) >= 0.0);
    let c = cos(yaw);
    let s = sin(yaw);
    let a = x * c + z * s;
    let y = normalize(vec3<f32>(0.0, 1.0, 0.0) + x * lean.x + z * lean.y);
    (*b).y = y;
    (*b).x = normalize(a - y * dot(a, y));
    (*b).z = cross((*b).x, y);
}
// A pole from a to b.
fn pole(b: ptr<function, Box>, p0: vec3<f32>, p1: vec3<f32>, w: f32) {
    let d = p1 - p0;
    let l = max(length(d), 0.01);
    let y = d / l;
    let x = normalize(cross(y, vec3<f32>(0.36, 0.11, 0.93)));
    (*b).p = 0.5 * (p0 + p1);
    (*b).y = y;
    (*b).x = x;
    (*b).z = cross(x, y);
    (*b).half = vec3<f32>(w, 0.5 * l, w);
}
fn ring_box(i: u32) -> Box {
    var b: Box;
    let ph = phase();
    b.kind = RING;
    b.id = f32(i);
    b.lamp = vec4<f32>(PORTAL, 90.0);
    let h = seed3(i, 40u);
    var k = i;
    if k < 128u {
        // Two rings bolted together out of whatever was at hand; one of them turns, and lacks pieces.
        let ring = k / 72u;
        k = k % 72u;
        let n = select(72.0, 56.0, ring == 1u);
        let a = (f32(k) + 0.5 + 0.3 * (h.x - 0.5)) / n * TAU + select(0.0, ph * 0.035, ring == 1u);
        let out = vec3<f32>(cos(a), sin(a), 0.0);
        let r = PORTAL_R * select(1.0, 1.15, ring == 1u) * (1.0 + 0.012 * F.world3.y * f32(ring));
        b.p = PORTAL + out * (r + 5.0 * h.y * h.y) + vec3<f32>(0.0, 0.0, select(0.0, 9.0, ring == 1u) + 3.0 * h.z);
        b.x = normalize(vec3<f32>(-out.y, out.x, 0.0) + out * 0.16 * (h.z - 0.5));
        b.y = vec3<f32>(-b.x.y, b.x.x, 0.0);
        b.z = vec3<f32>(0.0, 0.0, 1.0);
        b.half = vec3<f32>(r * PI / n * (0.8 + 0.6 * h.y), 2.5 + 5.0 * h.x * h.x, 4.0 + 5.0 * h.z);
        if ring == 1u && hash11(floor(f32(k) / 5.0) + 3.0) < 0.42 {
            b.half = vec3<f32>(0.0);
        }
        return b;
    }
    // Arms, wedged into the bone.
    k -= 128u;
    let a = (f32(k / 2u) + 0.8 * seed(k / 2u, 44u)) / 21.0 * TAU;
    let out = vec3<f32>(cos(a), sin(a), 0.0);
    let bend = vec3<f32>(-out.y, out.x, 0.0) * (h.x - 0.5) * 60.0;
    pole(&b, PORTAL + out * PORTAL_R * 1.04, PORTAL + out * PORTAL_R * (1.45 + 0.5 * h.y) + bend + vec3<f32>(0.0, 0.0, 14.0 * h.z - 24.0), 0.9 + 2.4 * h.z * h.z);
    b.kind = POLE;
    return b;
}
// Part `j` of a town on the bone (counted from the first town of all).
fn far_box(j: u32) -> Box {
    var b: Box;
    let ti = j / PARTS;
    let k = j % PARTS;
    let t = far_town(ti);
    b.id = f32(j % 9973u) + 200.0;
    if !t.on {
        return b;
    }
    let h = seed3(j, 300u);
    let g = seed3(j, 303u);
    let u = t.size;
    let way = select(1.0, -1.0, t.hangs > 0.5);
    b.lamp = vec4<f32>(t.p + t.out * 16.0 * u + vec3<f32>(0.0, way * 8.0 * u, 0.0), 26.0 * u);
    let c = select(k % STACKS, (k * 5u + 1u) % STACKS, k >= STACKS * (LEVELS + 1u));
    let s = far_stack(t, ti, c);
    let foot = t.p + (t.side * s.at.x + t.up * s.at.y + t.out * s.at.z) * u;
    let top = foot + vec3<f32>(0.0, (s.levels - 0.5) * s.step_y * u, 0.0);
    if k < STACKS * LEVELS {
        // Rooms, piled up carelessly.
        let l = f32(k / STACKS);
        if l >= s.levels {
            return b;
        }
        let slip = (g.xy - 0.5) * s.w * 0.75 * min(l + 0.4, 1.6);
        b.half = vec3<f32>(s.w * (0.55 + 0.75 * h.x), s.h * (0.80 + 0.50 * h.y), s.w * (0.50 + 0.65 * h.z)) * u;
        b.kind = SHACK;
        if g.z > 0.90 {
            b.half = vec3<f32>(min(b.half.x, 5.0 * u), b.half.y * 1.1, min(b.half.x, 5.0 * u));
            b.kind = TANK;
        }
        turned(&b, t.side, t.out, s.turn + (h.y - 0.5) * 0.9, (vec2<f32>(h.z, g.z) - 0.5) * 0.22);
        b.p = foot + (t.side * slip.x + t.out * slip.y) * u + vec3<f32>(0.0, l * s.step_y * u, 0.0);
        return b;
    }
    if k < STACKS * (LEVELS + 1u) {
        // What each stack stands on.
        let wide = 1.15 + 0.75 * g.x * g.x;
        b.half = vec3<f32>(s.w * wide, 0.35 + 0.35 * h.x, s.w * (1.05 + 0.5 * g.y)) * u;
        turned(&b, t.side, t.out, s.turn * 0.5 + (h.y - 0.5) * 0.3, (h.yz - 0.5) * 0.12);
        b.p = foot - vec3<f32>(0.0, (abs(s.h) * 1.05 + 0.3) * u * way, 0.0);
        b.kind = DECK;
        return b;
    }
    let e = k - STACKS * (LEVELS + 1u);
    b.kind = POLE;
    if e == 0u && t.rope > 0.0 {
        pole(&b, t.p - vec3<f32>(0.0, 6.0, 0.0), t.p + vec3<f32>(6.0 * h.x, t.rope + 30.0, 6.0 * h.y), 2.2 * u);
        return b;
    }
    if e < 7u {
        // Props down to the bone, or pipes along the stacks.
        let a = foot + (t.side * (h.x - 0.5) * s.w * 1.6 - vec3<f32>(0.0, s.h, 0.0) * way + t.out * s.w * 0.5) * u;
        var to = a - t.out * (s.at.z + s.w + 6.0) * u - t.up * (6.0 + 22.0 * h.y) * u + t.side * (h.z - 0.5) * 14.0 * u;
        if t.tall == 0.0 || e > 4u {
            to = a + (t.side * (h.y - 0.5) * 50.0 + t.up * (h.z - 0.5) * 26.0 + t.out * (g.x - 0.5) * 24.0) * u;
        }
        pole(&b, a, to, (0.30 + 0.75 * g.y * g.y) * u);
        return b;
    }
    if e < 11u {
        // Masts, one with a crane's arm.
        let l = (7.0 + 24.0 * h.x * h.x) * u;
        let base = top + t.side * (h.y - 0.5) * s.w * u;
        let tip = base + vec3<f32>((h.z - 0.5) * 0.2, way, (g.x - 0.5) * 0.2) * l;
        b.kind = MAST;
        if e == 8u {
            // The arm swings on the mast before it.
            let s7 = far_stack(t, ti, ((k - 1u) * 5u + 1u) % STACKS);
            let h7 = seed3(j - 1u, 300u);
            let g7 = seed3(j - 1u, 303u);
            let l7 = (7.0 + 24.0 * h7.x * h7.x) * u;
            let f7 = t.p + (t.side * s7.at.x + t.up * s7.at.y + t.out * s7.at.z) * u + vec3<f32>(0.0, (s7.levels - 0.5) * s7.step_y * u, 0.0);
            let tip7 = f7 + t.side * (h7.y - 0.5) * s7.w * u + vec3<f32>((h7.z - 0.5) * 0.2, way, (g7.x - 0.5) * 0.2) * l7 * 0.92;
            let a = g.y * TAU + 0.7 * sin(phase() * 0.05 * (0.5 + g.z) + g.x * TAU);
            let arm = vec3<f32>(cos(a), 0.12, sin(a)) * (16.0 + 16.0 * h.x) * u;
            pole(&b, tip7 - arm * 0.28, tip7 + arm, 0.42 * u);
            return b;
        }
        pole(&b, base, tip, (0.18 + 0.20 * g.y) * u);
        return b;
    }
    if e < 13u {
        let r = (2.2 + 4.0 * h.x * h.x) * u;
        b.kind = DISH;
        b.half = vec3<f32>(r, r, 0.35 * u);
        b.z = normalize(vec3<f32>(h.y - 0.5, 0.25 + 0.5 * h.z, g.x - 0.5) + t.out * 0.4);
        b.x = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), b.z));
        b.y = cross(b.z, b.x);
        b.p = top + vec3<f32>(0.0, way * (s.h + 1.5) * u, 0.0);
        return b;
    }
    // Signs, turned roughly this way.
    b.kind = SIGN;
    let here = normalize(vec3<f32>(CHURCH.x - t.p.x, 0.0, CHURCH.z - t.p.z));
    let flat_ = h.x > 0.62;
    b.half = select(vec3<f32>(1.0 + 1.2 * h.y, 4.0 + 8.0 * h.z * h.z, 0.25), vec3<f32>(4.0 + 7.0 * h.z, 1.2 + 1.0 * h.y, 0.25), flat_) * u;
    turned(&b, vec3<f32>(here.z, 0.0, -here.x), here, (g.x - 0.5) * 1.3, (g.yz - 0.5) * 0.08);
    b.p = foot + here * (s.w * 1.45 + 1.0) * u + vec3<f32>(0.0, s.step_y * u * (0.2 + 1.4 * g.y), 0.0);
    return b;
}

struct CityV {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
    @location(1) uv: vec2<f32>, // on this face, m
    @location(2) n: vec3<f32>,
    @location(3) @interpolate(flat) info: vec4<f32>, // kind, id, face half size
    @location(4) @interpolate(flat) lamp: vec4<f32>,
    @location(5) @interpolate(flat) live: vec4<f32>, // the reactive land's light in it; how far its pattern slid (m)
    @location(7) @interpolate(flat) wash: f32,
    @location(6) @interpolate(flat) play: vec4<f32>, // Tune: level, way, at, shock
}
// How a house plays the music in its windows.
struct Tune {
    color: vec3<f32>,
    level: f32, // of its own note or voice, 0..1
    way_: f32,  // METER, CHECK, CLIMB or VOICE
    at: f32,    // how high up the meter this box is, 0..1
    shock: f32, // light of a shock passing through
    wash: f32,  // light of the box as a whole
}
const METER: f32 = 0.0;
const CHECK: f32 = 1.0;
const CLIMB: f32 = 2.0;
const VOICE: f32 = 3.0;
fn tune(b: Box) -> Tune {
    var o: Tune;
    let q = b.p - CHURCH;
    let sh = shock_at(b.p);
    let near = length(q.xz) < 135.0;
    // Which house: of the street, of a hanging tower, or a few boxes of a town on the bone.
    let own = select(floor(b.id / 13.0) + 300.0, floor(b.id / 256.0), near);
    let h = hash11(own * 0.61 + 0.3);
    var note = band(fract(own * 0.381966));
    o.at = hash11(b.id * 0.917);
    if near && own < 89.0 {
        // Its note as the land's shapes use it: low at the altar's end of the street, high at the door's.
        let along = ((own - select(0.0, 40.0, own >= 39.5) - 3.5) / 0.36 + 0.5) / 32.0;
        note = pow(band(along) * (0.55 + 0.45 * fract(own * 0.618034)) + 1e-4, 0.75);
        o.at = (b.p.y + 42.0) / 127.0;
    }
    o.level = note;
    o.way_ = select(select(select(VOICE, CLIMB, h < 0.84), CHECK, h < 0.68), METER, h < 0.46);
    if o.way_ == VOICE {
        let v = F.voices[u32(fract(own * 0.7549) * 6.999)];
        o.level = clamp(0.85 * v.x * clamp(v.z, 0.0, 1.0), 0.0, 1.0);
    }
    // Neighbours differ: some keep their warm lamps, the rest take the cycle's colours.
    let warm = mix(amber(), vec3<f32>(1.0, 0.55, 0.20), 0.5);
    let x = 0.42 * hash11(own * 1.37 + 5.0) + 0.22 * clamp(o.at, 0.0, 1.0);
    o.color = mix(vivid(x + sh.z), warm, 0.90 * step(0.83, hash11(own * 2.11 + 1.0))) * react();
    o.shock = clamp(sh.y, 0.0, 1.0);
    // What steps out of the wall lights up as well.
    let head = o.level * 1.05 - o.at;
    let lit = select(o.level, smoothstep(-0.05, 0.05, head), o.way_ == METER);
    o.wash = (0.45 * lit + 0.55 * smoothstep(2.0, 16.0, -2.0 * b.slide)) * F.land2.w + 0.7 * sq(o.shock);
    return o;
}
// Is a window lit? 0..1, soft. `r` = its own hash, `cell` = its place on the wall, `up` = how high up the meter.
fn playing(live: vec4<f32>, r: f32, cell: vec2<f32>, up: f32, blur: f32) -> f32 {
    let level = live.x;
    // Two sways a bar: always soft, and as many go out as come on.
    let sway = TAU * 2.0 * F.clock.y;
    var on = 0.0;
    if live.y == METER {
        let head = level * 1.05 - up + 0.07 * (r - 0.5);
        on = smoothstep(-0.035, 0.035, head) * (0.45 + 0.75 * exp(-9.0 * max(head, 0.0)));
    } else {
        // More of them the louder it is.
        let some = smoothstep(r - 0.18, r + 0.12, 1.25 * level - 0.10);
        if live.y == CHECK {
            let odd = 2.0 * fract(0.5 * (cell.x + cell.y)) - 0.5;
            on = some * (0.5 + 1.0 * odd * (1.0 - blur) * cos(sway));
        } else if live.y == CLIMB {
            on = some * (0.20 + 0.80 * sq(unit(sin(up * 42.0 - sway))));
        } else {
            on = some * 0.9;
        }
    }
    let swept = smoothstep(0.55 * r, 0.55 * r + 0.35, live.w);
    return max(on * (0.35 + 0.65 * F.land2.w), swept * 1.15);
}
// The boxes are drawn in four parts, each with a shader of its own: the portal's ring, the street walls, the
// hanging towers and the towns on the bone. One shader for all of them is so big that Windows' software renderer
// never finished drawing it.
@vertex
fn vs_ring(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CityV {
    return box_corner(ring_box(i), v);
}
@vertex
fn vs_street(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CityV {
    return box_corner(street_box(i / PARTS, i % PARTS, i), v);
}
@vertex
fn vs_towers(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CityV {
    let j = (NEAR_TOWNS - 8u) * PARTS + i;
    let ti = j / PARTS;
    return box_corner(hang_box(near_town(ti), ti, j % PARTS, j), v);
}
@vertex
fn vs_towns(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CityV {
    return box_corner(far_box(NEAR_TOWNS * PARTS + i), v);
}
fn box_corner(b: Box, v: u32) -> CityV {
    var o: CityV;
    o.pos = NOWHERE;
    if b.half.x == 0.0 {
        return o;
    }
    let face = v / 6u;
    let c = corner(v);
    var s = select(-1.0, 1.0, face % 2u == 0u);
    var q = vec3<f32>(c.x, c.y, s);
    var uv = c * b.half.xy;
    var n = b.z * s;
    var size = b.half.xy;
    var axis = 0u;
    if b.kind == TANK {
        // Six sides, shaded round.
        let a = (f32(face) + 0.5 + 0.5 * c.x) / 6.0 * TAU;
        q = vec3<f32>(cos(a), c.y, sin(a));
        n = b.x * q.x + b.z * q.z;
        uv = vec2<f32>(a * b.half.x, c.y * b.half.y);
        size = vec2<f32>(1e3, b.half.y);
    } else if face / 2u == 1u {
        q = vec3<f32>(s, c.y, c.x);
        uv = c * b.half.zy;
        n = b.x * s;
        size = b.half.zy;
    } else if face / 2u == 2u {
        q = vec3<f32>(c.x, s, c.y);
        uv = c * b.half.xz;
        n = b.y * s;
        size = b.half.xz;
    }
    let p = b.p + b.x * q.x * b.half.x + b.y * q.y * b.half.y + b.z * q.z * b.half.z;
    if b.kind != TANK && dot(n, F.eye.xyz - p) <= 0.0 {
        return o;
    }
    o.p = p;
    o.uv = uv;
    o.n = n;
    o.info = vec4<f32>(b.kind, b.id + f32(face) * 0.37 * select(1.0, 0.0, b.kind == TANK), size);
    o.lamp = b.lamp;
    if react() > 0.0 {
        let t = tune(b);
        o.live = vec4<f32>(t.color, select(0.0, b.slide, face / 2u == 1u));
        o.play = vec4<f32>(t.level, t.way_, t.at, t.shock);
        o.wash = t.wash;
    }
    o.pos = clip(p);
    return o;
}
// Colours of tubes and signs.
fn neon(h: f32) -> vec3<f32> {
    return shifted(neon_at_rest(h), one_way(0.12));
}
fn neon_at_rest(h: f32) -> vec3<f32> {
    if h < 0.34 {
        return amber();
    }
    if h < 0.56 {
        return rose();
    }
    if h < 0.80 {
        return teal();
    }
    return select(vec3<f32>(0.45, 1.0, 0.30), violet(), h > 0.88);
}
@fragment
fn fs_ring(v: CityV) -> @location(0) vec4<f32> {
    return box_light(v);
}
@fragment
fn fs_street(v: CityV) -> @location(0) vec4<f32> {
    return box_light(v);
}
@fragment
fn fs_towers(v: CityV) -> @location(0) vec4<f32> {
    return box_light(v);
}
@fragment
fn fs_towns(v: CityV) -> @location(0) vec4<f32> {
    return box_light(v);
}
fn box_light(v: CityV) -> vec4<f32> {
    let cover = there(v.p, v.pos.xy, solid(CITY), 6.0);
    // The houses of a street wall look like one house from room to room.
    let house = v.info.x == HOUSE;
    let kind = select(v.info.x, SHACK, house);
    if under(v.p) || cover < 0.1 {
        discard;
    }
    let id = v.info.y;
    let px = max(fwidth(v.uv.x), fwidth(v.uv.y)) + 1e-4;
    if kind == DISH && length(v.uv) > v.info.z {
        discard;
    }
    let ph = phase();
    let bass = F.world2.w;
    let beat = F.clock.x;
    let own = select(id, floor(id / 256.0) + 0.5, house);
    let h = hash11(own * 0.731);
    let h2 = hash11(own * 1.417 + 7.0);
    let n = normalize(v.n);
    // Sheet metal, painted once, rusty since.
    let stain = n3(vec3<f32>(v.uv / vec2<f32>(46.0, 90.0), h));
    var paint = mix(vec3<f32>(0.115, 0.085, 0.062), vec3<f32>(0.085, 0.088, 0.092), step(0.42, h));
    paint = mix(paint, vec3<f32>(0.055, 0.115, 0.120), step(0.74, h));
    paint = mix(paint, vec3<f32>(0.190, 0.120, 0.045), step(0.90, h));
    var uv = v.uv;
    if react() > 0.0 { uv.x += v.live.w; } // the pattern stays where it is as the house steps out
    let sheet = floor(uv / vec2<f32>(2.3 + 2.0 * h2, 3.1));
    paint *= 0.70 + 0.6 * mix(0.5, hash21(sheet + id), 1.0 - smoothstep(0.6, 2.4, px));
    paint = mix(paint, vec3<f32>(0.120, 0.050, 0.022), smoothstep(0.46, 0.66, stain.r));
    paint *= 1.0 - 0.5 * smoothstep(0.55, 0.80, stain.a);
    let wave = 0.5 + 0.5 * sin(v.uv.x * 9.0);
    paint *= mix(0.85, 0.65 + 0.5 * wave, (1.0 - smoothstep(0.06, 0.22, px)) * step(0.3, h2));
    // Close by: grime that has run down, and scratches.
    let close = 1.0 - smoothstep(0.05, 0.16, px);
    if close > 0.0 {
        let run = n3(vec3<f32>(v.uv / vec2<f32>(2.6, 13.0), h + 0.2));
        let spot = n3(vec3<f32>(v.uv / 1.9, h2));
        paint *= mix(1.0, (0.50 + 1.0 * run.r) * (0.72 + 0.56 * spot.g), close);
        paint = mix(paint, vec3<f32>(0.050, 0.024, 0.012), close * 0.7 * smoothstep(0.58, 0.72, run.b * 0.6 + spot.r * 0.4));
    }
    if n.y < -0.6 && kind != POLE && kind != MAST {
        // From below. No two alike: planks, patched sheets or bare plate, on a few beams set by eye.
        let seen = 1.0 - smoothstep(0.15, 0.7, px);
        let sort = hash11(id * 3.1 + 4.0);
        let wide = select(0.45, 2.7, sort > 0.45) * (0.8 + 0.5 * h);
        let row = v.uv.y / wide + 0.25 * sin(v.uv.x * 0.21 + h * 9.0);
        let r1 = hash21(vec2<f32>(floor(row), id));
        let piece = hash21(vec2<f32>(floor(v.uv.x / (3.0 + 5.0 * r1) + r1 * 7.0), floor(row) + id));
        var under_ = mix(vec3<f32>(0.036, 0.031, 0.029), vec3<f32>(0.092, 0.066, 0.046), piece * piece);
        under_ = mix(under_, vec3<f32>(0.040, 0.070, 0.074), step(0.86, piece) * step(0.45, sort));
        under_ = mix(under_, vec3<f32>(0.105, 0.042, 0.018), 0.7 * smoothstep(0.45, 0.70, stain.r));
        let seam = (0.5 - abs(fract(row) - 0.5)) * wide;
        under_ *= mix(1.0, smoothstep(0.01, 0.035 + px, seam), 0.7 * smoothstep(0.14, 0.04, px));
        // Beams: here and there, each its own width and a little askew.
        let bx = v.uv.x / 5.2 + 0.03 * v.uv.y * (h - 0.5);
        let rb = hash21(vec2<f32>(floor(bx), id + 3.0));
        let off = abs(fract(bx) - 0.3 - 0.4 * rb) * 5.2;
        let half_w = (0.10 + 0.26 * rb * rb) * step(0.35, fract(rb * 7.3));
        let girder = abs(v.uv.y - v.info.w * (h2 - 0.5) * 1.2);
        under_ *= 0.45 + 0.55 * smoothstep(half_w, half_w + 0.9, off) * smoothstep(0.2, 1.3, girder);
        let on_beam = max(smoothstep(half_w + px, half_w, off) * step(0.05, half_w), smoothstep(0.28 + px, 0.28, girder));
        under_ = mix(under_, vec3<f32>(0.070, 0.050, 0.040) * (0.6 + 0.8 * stain.b), on_beam * 0.85);
        paint = mix(paint * 0.45, under_, seen);
    }
    if house {
        // Soot and shade: iron and stone more than paint.
        let grey = dot(paint, vec3<f32>(0.3, 0.5, 0.2));
        paint = mix(vec3<f32>(grey), paint, 0.42) * (0.30 + 0.25 * hash11(own * 5.3 + 1.0));
        paint *= mix(0.30, 1.25, smoothstep(10.0, 21.0, v.lamp.w));
        // Seams between storeys, pilasters between plots.
        paint *= 0.45 + 0.55 * smoothstep(0.0, 0.5 + px, v.info.w - abs(v.uv.y));
        let fin = abs(fract(v.uv.x / (0.8 + 1.1 * h2)) - 0.5);
        paint *= mix(1.0, 0.55 + 0.75 * smoothstep(0.20, 0.32, fin), (1.0 - smoothstep(0.10, 0.45, px)) * step(0.45, hash11(own * 2.9)));
    }
    var light = light_at(v.p, n);
    // Its neighbours' lamps.
    let d = v.lamp.xyz - v.p;
    let l2 = dot(d, d);
    let near_lamp = v.lamp.w * v.lamp.w / (v.lamp.w * v.lamp.w + l2);
    light += mix(amber(), vec3<f32>(1.0, 0.62, 0.32), 0.4) * select(1.9, 1.1, house) * near_lamp * (0.45 + 0.55 * max(dot(n, d) / sqrt(l2 + 1.0), 0.0)) * 0.9;
    var c = paint * light * 2.3;
    let edge = min(v.info.z - abs(v.uv.x), v.info.w - abs(v.uv.y));
    c *= 0.55 + 0.45 * smoothstep(0.0, 0.8 + px, edge);
    let upright = abs(n.y) < 0.6;
    if react() > 0.0 {
        // The music's light washes over the walls.
        c = turned_air(c, 0.2, 0.22) + (paint * 1.3 + 0.006) * v.live.rgb * v.wash;
    }
    let chase = exp(-5.0 * fract(length(v.p.xz) / 170.0 + v.p.y / 240.0 - beat + h2 * 0.25)) * (0.35 + bass);
    if kind == SHACK || (kind == TANK && upright) {
        // Windows: no two rooms alike, many dark.
        let lived = select(smoothstep(0.36, 0.52, h2), 0.70 * step(0.30, hash11(id * 1.9)) * smoothstep(0.15, 0.75, hash11(own * 7.7 + floor((v.p.y + 60.0) / 14.0))), house) * (0.25 + 0.60 * hash11(id * 2.3 + 1.0)) * select(1.0, 0.40, kind == TANK || !upright);
        let cell_size = select(vec2<f32>(2.0 + 4.6 * h * h, 1.7 + 2.6 * hash11(id + 0.5)), vec2<f32>(0.75 + 1.1 * h, 1.15 + 1.2 * h2), house);
        let lift = hash11(floor(uv.x / cell_size.x) + id) * 1.3;
        let w = (uv + vec2<f32>(h2 * 7.0, lift)) / cell_size;
        let cell = floor(w);
        let r = hash33(vec3<f32>(cell, id));
        let r2 = hash21(cell * 1.7 + id * 0.3);
        let size = vec2<f32>(0.10 + 0.32 * r.x, 0.10 + 0.26 * r.y);
        let f = abs(fract(w) - 0.5 - (r.yx - 0.5) * 0.25) - size;
        let soft = clamp(px / cell_size, vec2<f32>(0.02), vec2<f32>(0.6));
        let pane = clamp(0.5 - f / soft, vec2<f32>(0.0), vec2<f32>(1.0));
        let near_l = pane.x * pane.y * step(1.0 - lived, r.z) * smoothstep(0.0, 0.5, edge);
        let lit = mix(near_l, lived * select(0.22, 0.13, house), smoothstep(0.30, 0.80, px / cell_size.x));
        var hue = mix(amber(), vec3<f32>(1.0, 0.72, 0.42), r2);
        hue = mix(hue, neon(r2 * 7.0 - floor(r2 * 7.0)), step(select(0.80, 0.95, house), hash11(id * 0.37 + 2.0 + floor(r2 * 3.0))));
        let shimmer = 0.80 + 0.20 * sin(ph * (0.4 + r2 * 2.0) + r2 * 90.0);
        // Now and then a bad tube. Slowly: it may hang close by.
        let bad = select(1.0, 0.35 + 0.65 * step(0.35, hash11(floor(ph * 1.7) * 0.17 + r2 * 31.0)), r2 > 0.965);
        let own_light = hue * lit * shimmer * bad * (0.75 + 1.7 * chase) * (0.45 + 1.1 * r.y);
        if react() <= 0.0 || !upright {
            c += own_light;
        } else {
            // The windows play the music (see tune()); a few keep their own light. Too far to tell them apart they
            // melt into an even glow, storey by storey.
            let blur = smoothstep(0.30, 0.80, px / cell_size.x);
            let mid = (cell.y + 0.5) * cell_size.y - lift;
            let up = v.play.z + mix(mid, v.uv.y, blur) / 127.0 * select(0.0, 1.0, house);
            let on = playing(v.play, mix(r2, 0.5, blur), cell, up, blur);
            // More of the wall is glass than anyone lives behind.
            let glass = step(0.16, fract(r.z * 7.13)) * smoothstep(0.0, 0.5, edge);
            let full_ = mix(pane.x * pane.y * glass, select(0.25, 0.17, house), blur);
            let tone = mix(v.live.rgb, hue * react(), 0.22 * r.x);
            c += own_light * (1.0 - 0.55 * react() * max(on, 0.35));
            c += tone * full_ * on * (0.75 + 0.8 * r.y) * 2.3;
            // It spills on the wall round them.
            let off = max(f, vec2<f32>(0.0));
            c += (paint * 5.0 + 0.015) * tone * on * glass * exp(-7.0 * (off.x + off.y)) * (1.0 - blur) * 0.55;
            // A tube of light under every storey.
            let tube = line_px(v.uv.y + v.info.w - 0.30, 0.055, px) * select(0.35, 1.0, house) * step(0.55, fract(own * 0.618));
            c += v.live.rgb * v.wash * tube * 1.5;
        }
    }
    if kind == DECK || (kind == SHACK && hash11(id * 0.731) > 0.86) {
        // Strings of lamps and tubes along edges.
        let y = v.uv.y + v.info.w * select(0.0, 0.8, kind == SHACK);
        let strip = line_px(y, 0.16, px) * select(0.0, 1.0, upright);
        let dash = smoothstep(0.32, 0.18, abs(fract(v.uv.x / (2.5 + 3.0 * h2)) - 0.5));
        let tube = select(mix(dash, 0.45, smoothstep(0.8, 2.5, px)), 1.0, kind == SHACK);
        c += neon(select(h2 * 0.5, h2, kind == SHACK)) * strip * tube * (0.35 + 1.9 * chase) * step(0.40, h2);
    }
    if kind == SIGN && v.info.z > 0.6 {
        // Letters nobody here can read.
        let tall = v.info.w > v.info.z;
        let half = min(v.info.z, v.info.w);
        let q = select(v.uv, v.uv.yx, tall) / half * 0.5 + vec2<f32>(50.0, 0.5);
        let cell = floor(q.x);
        let f = vec2<f32>(fract(q.x), q.y) - 0.5;
        let r = hash33(vec3<f32>(cell, id, 3.0));
        let r3 = hash33(vec3<f32>(cell, id, 9.0));
        let m = px / half * 0.5;
        var s = 0.0;
        if max(abs(f.x), abs(f.y)) < 0.40 {
            s += line_px(f.x - (r.x - 0.5) * 0.5, 0.045, m) * step(abs(f.y), 0.36);
            s += line_px(f.y - (r.y - 0.5) * 0.5, 0.045, m) * step(abs(f.x), 0.32) * step(0.25, r3.x);
            s += line_px(f.y - 0.30 * sign(r.z - 0.5), 0.045, m) * step(abs(f.x), 0.32);
            s += line_px(f.x + f.y * sign(r3.y - 0.5) - 0.1, 0.045, m) * step(0.5, r3.z);
        }
        let frame = line_px(edge - half * 0.12, half * 0.05, px) * step(0.5, h2);
        let glow = 0.10 + mix(min(s, 1.3), 0.17, smoothstep(0.10, 0.30, m)) + 0.7 * frame;
        let bad = select(1.0, 0.45 + 0.55 * step(0.4, hash11(floor(ph * 1.3) * 0.31 + h)), h2 > 0.86);
        let pulse = 0.75 + 0.55 * exp(-4.0 * fract(beat + h)) * (0.4 + bass);
        c = c * 0.3 + neon(h) * glow * bad * pulse * 2.6;
    }
    if kind == RING {
        let inner = max(dot(n, normalize(PORTAL - v.p)), 0.0);
        c += teal() * inner * 0.55 * (0.8 + 0.5 * bass);
        let run = exp(-6.0 * fract(floor(id) / 72.0 * 3.0 - ph * 0.35));
        let lamp = smoothstep(0.50, 0.20, length(v.uv / max(v.info.zw, vec2<f32>(0.1)))) * step(0.45, h);
        c += mix(teal(), vec3<f32>(1.0, 0.9, 0.7), 0.5) * lamp * (0.12 + 2.0 * run) * step(0.7, abs(n.z));
    }
    if kind == MAST {
        let tip = smoothstep(v.info.w - 1.6 - px, v.info.w - 0.8, v.uv.y);
        c += vec3<f32>(1.0, 0.10, 0.06) * tip * (0.4 + 2.2 * pow(unit(sin(ph * 1.7 + id)), 8.0));
    }
    return vec4<f32>(into_fog(c * F.world.w, v.p, v.pos.xy), cover);
}
fn line_px(x: f32, w: f32, px: f32) -> f32 {
    let s = max(w, px * 0.75);
    return exp(-sq(x / s)) * w / s;
}

// --- slack cables, some with lamps on them ---
struct CableV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec4<f32>,
    @location(1) p: vec3<f32>,
    @location(2) along: f32, // m
    @location(3) @interpolate(flat) c: vec4<f32>, // lamps, thinness
}
const CABLE_STEPS: u32 = 12u;
@vertex
fn vs_cables(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CableV {
    var o: CableV;
    o.pos = NOWHERE;
    let h = seed3(i, 800u);
    let g = seed3(i, 803u);
    // Every other one between the near towns.
    let near = i % 2u == 0u;
    let ti = u32(h.x * 0.999 * select(array<f32, 3>(82.0, 117.0, 162.0)[min(P.detail, 2u)], f32(NEAR_TOWNS), near));
    let t = town(ti);
    if !t.on {
        return o;
    }
    let s = stack_of(t, ti, u32(h.y * 12.999));
    let a = t.p + (t.side * s.at.x + t.up * s.at.y + t.out * (s.at.z + s.w * 0.6)) * t.size + vec3<f32>(0.0, s.step_y * (s.levels - 1.0) * t.size, 0.0);
    // To the nearest of a few other towns, else across this one.
    var b = a;
    var best = 330.0;
    for (var k = 1u; k < 7u; k++) {
        let u = town(select(NEAR_TOWNS + (ti + k * 7u + u32(h.z * 40.0)) % 50u, (ti + k * 5u + u32(h.z * 31.0)) % NEAR_TOWNS, near));
        let l = distance(u.p, a);
        if u.on && l < best && l > 40.0 {
            best = l;
            b = u.p + u.out * 14.0 * u.size;
        }
    }
    if best > 329.0 {
        let s2 = stack_of(t, ti, u32(g.x * 12.999));
        b = t.p + (t.side * s2.at.x + t.up * s2.at.y + t.out * (s2.at.z + s2.w * 0.6)) * t.size + vec3<f32>(0.0, s2.step_y * s2.levels * t.size, 0.0);
    }
    let l = distance(a, b);
    // Not through the church.
    let mid = 0.5 * (a + b);
    let sag = l * (0.10 + 0.16 * g.y) * select(1.0, 0.7, near);
    let clear_ = select(length((mid - CHURCH).xz) >= 100.0, a.x * b.x > 0.0 && min(abs(a.x), abs(b.x)) > 40.0 || min(a.y, b.y) - sag > 50.0, near);
    if l < 8.0 || !clear_ {
        return o;
    }
    let e = f32(v / 6u) / f32(CABLE_STEPS);
    let e1 = e + 1.0 / f32(CABLE_STEPS);
    let sway = 0.03 * l * sin(phase() * 0.4 + g.z * TAU);
    let p0 = mix(a, b, e) + vec3<f32>(sway, -sag, 0.0) * 4.0 * e * (1.0 - e);
    let p1 = mix(a, b, e1) + vec3<f32>(sway, -sag, 0.0) * 4.0 * e1 * (1.0 - e1);
    let bm = beam(p0, p1, select(0.24, 0.07, near), 0.42, v);
    let far = corner(v).x > 0.0;
    o.pos = bm.pos;
    o.q = bm.q;
    o.p = select(p0, p1, far);
    o.along = select(e, e1, far) * l;
    let c = neon(select(0.1, g.x, g.x > 0.72)) * step(0.58, g.z);
    o.c = vec4<f32>(c, max(bm.gain, 0.30));
    if near {
        o.along *= 1.7;
    }
    return o;
}
@fragment
fn fs_cables(v: CableV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    let k = clamp(beam_light(v.q), 0.0, 1.0);
    let px = fwidth(v.along);
    let bead = mix(exp(-sq((fract(v.along / 9.0) - 0.5) * 9.0 / max(0.5, px))) * min(1.0, 0.5 / max(px, 1e-3) + 0.2), 0.10, smoothstep(2.0, 5.0, px));
    let fade = 1.0 - thickness(distance(v.p, F.eye.xyz), v.p.y);
    let a = k * v.c.w * 0.8 * solid(CITY);
    return vec4<f32>(into_fog(vec3<f32>(0.006, 0.007, 0.010) * F.world.w, v.p, v.pos.xy) * a + v.c.rgb * bead * k * fade * 1.3 * solid(CITY) * F.world.w, a);
}

// --- glow in the smog around towns, and smoke ---
struct SmokeV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) p: vec3<f32>,
    @location(2) @interpolate(flat) c: vec4<f32>,
}
@vertex
fn vs_smoke(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> SmokeV {
    let towns = array<u32, 3>(82u, 117u, 162u)[min(P.detail, 2u)];
    let puff = i >= towns;
    let ti = select(i, ((i - towns) / 9u * 7u + 3u) % towns, puff);
    let t = town(ti);
    let h = seed3(i, 820u);
    var p = t.p + t.out * 10.0 * t.size;
    var r = 46.0 * t.size;
    var c = vec4<f32>(mix(amber(), neon(h.x), 0.25) * (0.060 + 0.025 * F.world2.w), 0.0);
    if react() > 0.0 {
        c = vec4<f32>(turned_air(c.rgb, h.x * 0.6, 0.6) * (1.0 + react() * 1.6 * (F.land2.w * band(h.y) + shock_at(p).y)), 0.0);
    }
    if puff {
        let one = seed3(ti, 830u);
        let age = fract(f32((i - towns) % 9u) / 9.0 + phase() * 0.020 * (0.7 + 0.6 * one.x));
        let rise = age * (90.0 + 70.0 * one.y);
        p += vec3<f32>(rise * 0.35 * (one.z - 0.5) + 6.0 * sin(age * 7.0 + one.x * 9.0), rise, 6.0 * cos(age * 6.0 + h.y));
        r = (5.0 + 30.0 * age) * t.size;
        let k = 0.34 * smoothstep(0.0, 0.12, age) * (1.0 - age) * (1.0 - age);
        c = vec4<f32>(mix(amber() * 0.26, vec3<f32>(0.035, 0.040, 0.055), smoothstep(0.0, 0.45, age)) * k, k);
    }
    let s = sprite(p, r, 0.5, v);
    if !t.on || (puff && t.hangs > 0.5) || distance(p, F.eye.xyz) < 1.6 * r + 60.0 {
        return SmokeV(NOWHERE, vec2<f32>(0.0), p, vec4<f32>(0.0));
    }
    let fade = 1.0 - thickness(distance(p, F.eye.xyz), p.y);
    let on = solid(CITY);
    return SmokeV(s.pos, s.q.xy, p, vec4<f32>(c.rgb * fade * F.world.w, c.a * fade) * on);
}
@fragment
fn fs_smoke(v: SmokeV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    let r = dot(v.q, v.q);
    let g = sq(max(1.0 - r, 0.0));
    if v.c.a <= 0.0 {
        return vec4<f32>(v.c.rgb * g, 0.0);
    }
    let w = n3(v.p / 95.0 - vec3<f32>(0.0, phase() * 0.012, 0.0)).g;
    return v.c * g * smoothstep(0.22, 0.62, w);
}

// --- the light in the portal ---
struct DiscV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) p: vec3<f32>,
}
@vertex
fn vs_portal(@builtin(vertex_index) v: u32) -> DiscV {
    let k = corner(v) * 1.9;
    let p = PORTAL + vec3<f32>(k * PORTAL_R, -2.0);
    return DiscV(clip(p), k, p);
}
@fragment
fn fs_portal(v: DiscV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    let r = length(v.q);
    let a = atan2(v.q.y, v.q.x);
    let ph = phase();
    let halo = exp(-max(r - 0.95, 0.0) * 4.5) * smoothstep(1.9, 1.1, r) * 0.20;
    let inside = smoothstep(1.0, 0.985, r);
    // A slow whirl of bright mist, with a paler land beyond it.
    let turn = a + 2.2 / (r + 0.35) - ph * 0.10;
    let q = vec3<f32>(cos(turn) * r, sin(turn) * r, ph * 0.02) * 0.42;
    let s = n3(q);
    let f = n3(q * 2.9 + s.rgb * 0.2);
    let mist = smoothstep(0.30, 0.75, s.r * 0.6 + f.g * 0.45);
    let ripple = pow(unit(sin(r * 26.0 - ph * 3.5)), 6.0) * F.world2.w * r;
    var c = teal() * (0.16 + 0.55 * mist + 0.25 * ripple) + vec3<f32>(0.75, 0.95, 0.90) * (0.45 * exp(-r * r * 3.0) + 0.30 * mist * mist);
    c += amber() * 0.22 * smoothstep(0.55, 1.0, r) * f.b;
    c *= 0.85 + 0.15 * F.world3.y;
    var ring = teal();
    if react() > 0.0 {
        // Its colours go round, bands draw rings in it, and shocks brighten its rim.
        ring = turned_air(ring, 0.1, 0.85);
        c = turned_air(c, 0.1 + 0.30 * r, 0.80);
        let e = 0.5 - 0.5 * cos(TAU * (r * 5.0) - way(2.2));
        c += vivid(0.35 + 0.45 * r) * pow(e, 3.0) * band(r) * F.land2.w * react() * 0.9;
        c += ring * react() * shock_at(PORTAL).y * 0.8;
    }
    let k = shown(CITY) * smoothstep(0.0, 0.8, F.world2.x);
    let cover = inside * 0.92 * smoothstep(0.0, 0.8, F.world2.x) * share(CITY);
    return vec4<f32>((c * inside * 0.60 + ring * halo) * k, cover);
}

// --- tiny lights: stars outside, lamps on the stacks, welders ---
struct DotV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
}
const STARS: u32 = 2400u;
@vertex
fn vs_lamps(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> DotV {
    let g = seed3(i, 403u);
    let h = seed3(i, 406u);
    let on = solid(CITY) * F.world.w;
    let nothing = DotV(NOWHERE, vec2<f32>(0.0), vec3<f32>(0.0));
    if i < STARS {
        // Aimed at the holes.
        let q = normalize((GATES[array<u32, 6>(0u, 1u, 3u, 3u, 4u, 5u)[i % 6u]].xyz - SKULL) / SKULL_R + (g - 0.5) * 0.95);
        let rd = normalize(SKULL + SKULL_R * q - F.eye.xyz);
        if hole(q, hole_noise(q)) > -0.055 {
            return nothing;
        }
        let s = sprite(F.eye.xyz + rd * 3000.0, 1.0, 0.75 + 0.7 * pow(h.x, 9.0), v);
        let flux = 0.10 + 0.5 * pow(h.x, 4.0) + 2.4 * pow(h.x, 40.0);
        return DotV(s.pos, s.q.xy, mix(vec3<f32>(1.0, 0.80, 0.65), vec3<f32>(0.7, 0.85, 1.0), h.y) * flux * on);
    }
    let ti = u32(g.x * 0.9999 * array<f32, 3>(82.0, 117.0, 162.0)[min(P.detail, 2u)]);
    let t = town(ti);
    if !t.on {
        return nothing;
    }
    let s = stack_of(t, ti, u32(g.y * 12.999));
    let k = (g.z * s.levels - 0.4) * s.step_y;
    let spread = select(1.0 + 2.4 * h.z * h.z * h.z, 1.0, ti < NEAR_TOWNS);
    var at = vec3<f32>(s.at.x * spread, s.at.y * spread + k, s.at.z);
    at += vec3<f32>((h.x - 0.5) * 2.4, 0.0, select(sign(h.y - 0.5), 1.0, t.tall > 0.0) * 1.15) * s.w;
    let p = t.p + (t.side * at.x + t.up * at.y + t.out * at.z) * t.size;
    if under(p) {
        return nothing;
    }
    let weld = i % 331u == 0u;
    let dist = distance(p, F.eye.xyz);
    let fade = 1.0 - thickness(dist, p.y);
    let ph = phase();
    // None close by: they flicker.
    if weld && ti < NEAR_TOWNS {
        return nothing;
    }
    if weld {
        let busy = smoothstep(0.1, 0.4, sin(ph * 0.23 * (0.6 + h.x) + h.y * TAU));
        let spark = 0.25 + 0.75 * hash11(floor(ph * 11.0) * 0.137 + h.z * 51.0);
        let e = sprite(p, 5.5, 2.0, v);
        return DotV(e.pos, e.q.xy, vec3<f32>(0.65, 0.85, 1.0) * busy * spark * fade * 3.2 * on);
    }
    let e = sprite(p, (0.42 + 0.35 * h.x) * select(1.0, 0.5, ti < NEAR_TOWNS), 0.62, v);
    let chase = exp(-5.0 * fract(length(p.xz) / 170.0 + p.y / 240.0 - F.clock.x)) * (0.4 + F.world2.w);
    let tw = 0.8 + 0.2 * sin(ph * (0.6 + 2.0 * h.z) + g.x * 50.0);
    let hue = hash11(f32(ti) * 3.7 + floor(h.y * 6.0));
    var c = select(mix(amber(), vec3<f32>(1.0, 0.80, 0.52), h.x), neon(hue), hue > 0.60);
    if react() > 0.0 {
        let sh = shock_at(p);
        c = turned_air(c, hue * 0.5, 0.5) + vivid(hue * 0.5 + sh.z) * react() * (F.land2.w * band(h.y) + 2.0 * sh.y);
    }
    return DotV(e.pos, e.q.xy, c * fade * tw * (0.7 + 2.2 * chase) * max(e.gain, 0.28) * 2.0 * on);
}
@fragment
fn fs_lamps(v: DotV) -> @location(0) vec4<f32> {
    let r = dot(v.q, v.q);
    return vec4<f32>(v.c * (exp(-r * 5.0) + 0.12 * exp(-r * 1.5)) * max(1.0 - r, 0.0), 0.0);
}

// --- shafts of light that fall between the houses and through the open church ---
struct RayV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec4<f32>,
    @location(1) p: vec3<f32>,
    @location(2) @interpolate(flat) c: vec4<f32>, // colour, seed
}
@vertex
fn vs_rays(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> RayV {
    let h = seed3(i, 860u);
    let g = seed3(i, 863u);
    let ph = phase();
    // They come from the crown, nearly parallel, and wander slowly.
    let dir = normalize(vec3<f32>(-0.42 + 0.16 * (h.x - 0.5), -1.0, 0.24 + 0.16 * (h.y - 0.5)) + 0.03 * vec3<f32>(sin(ph * 0.05 + g.x * TAU), 0.0, cos(ph * 0.04 + g.y * TAU)));
    let foot = vec3<f32>((fract(f32(i) * 0.618 + 0.13) - 0.5) * 116.0, -30.0, -36.0 + (h.z - 0.5) * 165.0);
    let a = foot - dir * 235.0;
    let wide = 2.6 + 8.0 * g.z * g.z;
    let b = beam(a, foot, wide, 1.0, v);
    // Not when the eye stands in it.
    let off = length(cross(F.eye.xyz - foot, dir));
    let clear_ = smoothstep(wide * 0.6, wide * 2.6, off);
    let slow = 0.75 + 0.25 * sin(ph * 0.09 + g.x * TAU);
    let c = turned_air(mix(mix(teal(), vec3<f32>(0.75, 0.95, 1.0), 0.55), sunlight(), step(0.66, g.y)), 0.50 + 0.30 * g.x, 0.70) * (1.0 - 0.45 * react());
    let p = select(a, foot, corner(v).x > 0.0);
    return RayV(b.pos, b.q, p, vec4<f32>(c * (0.20 + 0.26 * h.z) * slow * clear_ * (0.85 + 0.35 * F.world2.w) * solid(CITY) * F.world.w, g.x));
}
@fragment
fn fs_rays(v: RayV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    let across = v.q.x / v.q.w;
    // Rays within the ray, and mist drifting through it.
    let streak = n3(vec3<f32>(across * 0.13 + v.c.w * 7.0, 0.4 + phase() * 0.002, v.c.w)).r;
    let drift = n3(v.p / 85.0 + vec3<f32>(phase() * 0.012, 0.0, across * 0.05)).g;
    let body = beam_light(v.q) * smoothstep(0.30, 0.66, streak) * (0.45 + 1.1 * smoothstep(0.35, 0.65, drift));
    let ends = smoothstep(-34.0, 25.0, v.p.y) * smoothstep(205.0, 120.0, v.p.y);
    return vec4<f32>(v.c.rgb * body * ends, 0.0);
}

// --- traffic ---
struct CarV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec4<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
    @location(2) p: vec3<f32>,
}
// Loops that wander around the church, up and down between the struts.
fn route(h: vec3<f32>, g: vec3<f32>, u: f32) -> vec3<f32> {
    let a = u * TAU;
    let d = (225.0 + 130.0 * h.x) * (1.0 + 0.24 * sin(2.0 * a + h.y * TAU) + 0.15 * sin(3.0 * a + h.z * TAU));
    let y = -20.0 + 190.0 * g.x + (30.0 + 60.0 * g.y) * sin(a + g.z * TAU) + 32.0 * sin(3.0 * a + h.x * 9.0);
    return CHURCH + vec3<f32>(sin(a) * d, y, cos(a) * d * 1.12);
}
@vertex
fn vs_traffic(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CarV {
    // Two of three keep to a few loose streams, the rest go their own way.
    let own = i % 3u == 0u;
    let r = select(i % 17u, i + 40u, own);
    let h = seed3(r, 500u);
    let g = seed3(r, 503u);
    let k = seed3(i, 506u);
    let m = seed3(i, 509u);
    let flow = select(-1.0, 1.0, (r & 1u) == 0u);
    let speed = 0.010 + 0.010 * g.x + select(0.0, 0.006 * m.x, own);
    // Bunched up, never evenly spaced.
    let u = fract(k.x + 0.035 * sin(k.x * 40.0 + f32(r)) + flow * phase() * speed);
    let off = (vec3<f32>(k.y, k.z, m.y) - 0.5) * vec3<f32>(16.0, 11.0, 16.0) * (0.3 + m.z);
    let p = route(h, g, u) + off;
    let dir = normalize(route(h, g, u + 0.002 * flow) + off - p);
    let away = p - F.eye.xyz;
    let front = dot(dir, away) < 0.0;
    let bm = beam(p, p + dir * (0.7 + 2.6 * sq(k.y * k.y)), 0.14 + 0.16 * sq(k.y * k.y), 0.50, v);
    let c = select(vec3<f32>(1.0, 0.13, 0.05), mix(vec3<f32>(1.0, 0.80, 0.52), vec3<f32>(0.70, 0.92, 1.0), k.z), front);
    let fade = 1.0 - thickness(length(away), p.y);
    return CarV(bm.pos, bm.q, c * max(bm.gain, 0.16) * fade * 2.2 * solid(CITY) * F.world.w, p);
}
@fragment
fn fs_traffic(v: CarV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    return vec4<f32>(v.c * beam_light(v.q), 0.0);
}
