// World 1: a monumental nebula, spiral galaxies, and oscilloscope orbs dancing at every scale.

const CLUSTER: vec3<f32> = vec3<f32>(-0.0530, 0.4695, -0.8813); // the young stars that light the gas

fn galaxy(rd: vec3<f32>, dir: vec3<f32>, size: f32, tilt: vec3<f32>, spin: f32, warm: vec3<f32>, cool: vec3<f32>, whirl: f32) -> vec3<f32> {
    let along = dot(rd, dir);
    if along < 1.0 - size * size * 2.2 {
        return vec3<f32>(0.0);
    }
    // Hit the galaxy's plane.
    let n = normalize(tilt);
    let slope = dot(rd, n);
    let t = dot(dir, n) / select(slope, 1e-4, abs(slope) < 1e-4);
    if t <= 0.0 || t > 4.0 {
        return vec3<f32>(0.0);
    }
    let h = rd * t - dir;
    let u = normalize(cross(n, vec3<f32>(0.13, 0.95, 0.27)));
    let p = vec2<f32>(dot(h, u), dot(h, cross(n, u))) / size;
    let r = length(p);
    let fade = smoothstep(1.35, 0.25, r) * smoothstep(1.0 - size * size * 2.2, 1.0 - size * size * 1.2, along);
    let a = atan2(p.y, p.x);
    let wind = a * 2.0 + 5.2 * log(r + 0.06) - spin - whirl;
    let s = n3(vec3<f32>(p * 0.9, spin * 0.01));
    let f = n3(vec3<f32>(p * 2.6, 0.4));
    let arms = pow(0.5001 + 0.5 * cos(wind + (s.r - 0.5) * 3.0), 2.2);
    let lane = pow(0.5001 + 0.5 * cos(wind + 1.0 + (s.b - 0.5) * 3.0), 6.0);
    let disc = exp(-r * 3.0) * (0.30 + 2.4 * arms * smoothstep(0.03, 0.28, r) * (0.35 + 1.3 * f.g));
    let core = exp(-r * r * 90.0) * 2.2 + exp(-r * 11.0) * 1.0;
    let col = mix(warm, cool, smoothstep(0.02, 0.45, r)) * disc * (1.0 - 0.75 * lane) + warm * core;
    let knots = vec3<f32>(1.0, 0.25, 0.45) * sq(smoothstep(0.62, 0.85, f.g + arms * 0.15)) * arms * exp(-r * 2.5);
    return (col + knots) * fade;
}

// Dark towers of dust, standing on a bank of it. Positive inside, in radians from the edge.
// `far` = the small, distant ones.
fn towers(rd: vec3<f32>, bend: vec3<f32>, far: bool) -> f32 {
    // Bearing of the axis, height of the tip, half width, lean.
    var near_ones = array<vec4<f32>, 5>(
        vec4<f32>(-0.40, 0.66, 0.105, -0.20), vec4<f32>(0.21, 0.27, 0.060, 0.22), vec4<f32>(0.50, 0.50, 0.080, 0.16),
        vec4<f32>(-0.83, 0.22, 0.085, -0.30), vec4<f32>(0.98, 0.16, 0.110, 0.30),
    );
    var far_ones = array<vec4<f32>, 5>(
        vec4<f32>(-0.14, 0.20, 0.030, 0.10), vec4<f32>(0.06, 0.12, 0.024, -0.10), vec4<f32>(0.34, 0.28, 0.034, 0.12),
        vec4<f32>(-0.60, 0.30, 0.040, -0.12), vec4<f32>(0.72, 0.22, 0.036, 0.12),
    );
    let az = atan2(rd.x, -rd.z);
    let el = asin(clamp(rd.y, -1.0, 1.0));
    let k = select(1.0, 0.45, far);
    var d = -1.0;
    for (var i = 0; i < 5; i++) {
        let t = select(near_ones[i], far_ones[i], far);
        let h = t.y - el;
        let x = az - t.x + t.w * h + 0.035 * sin(el * 7.0 + f32(i) * 2.1) * k + bend.x * 0.30 * k;
        let half = t.z * (0.62 + 0.38 * smoothstep(0.0, 0.30, h) + 1.1 * max(h - 0.25, 0.0));
        d = max(d, half - length(vec2<f32>(x, max(half - h, 0.0))));
    }
    let shore = select(-0.13, -0.05, far) - 0.9 * smoothstep(1.1, 2.3, abs(az));
    d = max(d, (shore + bend.y * 0.35 * k + 0.03 * sin(az * 5.0 + 1.0) - el) * 0.8);
    // The bank floats: open space again below it.
    let keel = select(0.56, 0.36, far) + 0.10 * sin(az * 3.0 + 0.5);
    d = min(d, (el + keel + bend.z * 0.5 * k) * 0.8);
    // Eaten away at every scale.
    let size = select(1.0, 2.1, far);
    let a = n3(rd * 0.95 * size + 0.37);
    let b = n3(rd * 2.9 * size + 0.11);
    var e = (a.r - 0.5) * 0.20 + (a.g - 0.45) * 0.06 + (b.r - 0.5) * 0.085 + (b.g - 0.45) * 0.045;
    if !far {
        let c = n3(rd * 8.3 + 0.71);
        e += (c.r - 0.5) * 0.034 + (c.a - 0.45) * 0.010;
    }
    return d + e / size;
}

// Everything out here is so far off that the walk does not move it: it is painted by direction, in layers.
@fragment
fn fs_sky(v: SkyV) -> @location(0) vec4<f32> {
    let rd = sky_ray(v);
    let ph = phase();
    let bass = F.world2.w;
    // Ionised gas in the show's colours; the edges of the dust burn hotter.
    let main = tint(vec3<f32>(0.03, 0.42, 1.0), F.colors[0].rgb, 0.65);
    // The second colour stays a second colour, also when the theme's two are alike or pale.
    let t1 = F.colors[1].rgb / max(max(F.colors[1].r, max(F.colors[1].g, F.colors[1].b)), 1e-3);
    let alike = clamp(dot(normalize(t1 + 1e-3), normalize(F.colors[0].rgb + 1e-3)) * 1.4 - 0.4, 0.0, 1.0);
    let pale = min(t1.r, min(t1.g, t1.b));
    let accent = tint(vec3<f32>(1.0, 0.05, 0.30), t1, 0.75 * (1.0 - alike) * (1.0 - pale));
    let deep = tint(vec3<f32>(0.10, 0.05, 0.65), F.colors[2].rgb, 0.35);
    let white = mix(main, vec3<f32>(1.0), 0.60);
    let ember = mix(vec3<f32>(1.0, 0.36, 0.10), accent, 0.45);

    let right = normalize(cross(CLUSTER, vec3<f32>(0.0, 1.0, 0.0)));
    let up = cross(right, CLUSTER);
    let ca = acos(clamp(dot(rd, CLUSTER), -1.0, 1.0));
    let flat_d = vec2<f32>(dot(rd, right), dot(rd, up));
    let e = flat_d / max(length(flat_d), 1e-4); // which way from the core
    let drift = vec3<f32>(ph * 0.0011, ph * 0.0006, 0.0);
    let w0 = n3(rd * 0.31 + drift + 0.29);
    let bend = w0.rgb - 0.5;

    var c = vec3<f32>(0.0012, 0.0016, 0.0050); // open space: nearly black
    var clear = 1.0;

    // Galaxies, far behind.
    let whirl = react() * TAU * fract(F.land2.y * 0.03);
    var g = galaxy(rd, vec3<f32>(0.8290, 0.3420, -0.4430), 0.24, vec3<f32>(0.75, 0.80, -0.35), ph * 0.02, vec3<f32>(1.0, 0.78, 0.52), vec3<f32>(0.38, 0.58, 1.0), whirl);
    g += galaxy(rd, vec3<f32>(-0.6963, 0.2984, 0.6528), 0.26, vec3<f32>(-0.8, 0.45, 0.25), ph * 0.03, vec3<f32>(1.0, 0.85, 0.65), vec3<f32>(0.65, 0.45, 1.0), whirl);
    g += galaxy(rd, vec3<f32>(0.30, -0.70, 0.648), 0.30, vec3<f32>(0.1, -0.9, 0.5), ph * 0.025, vec3<f32>(1.0, 0.72, 0.62), vec3<f32>(0.30, 0.85, 0.95), whirl);
    c += g * 0.42;

    // An old star's shell, over the shoulder.
    let shell_at = vec3<f32>(0.7986, 0.3090, 0.5165);
    let cs = acos(clamp(dot(rd, shell_at), -1.0, 1.0));
    if cs < 0.42 {
        let n = n3(rd * 1.7 + 0.2);
        let f = n3(rd * 5.1 + bend * 0.2);
        let x = cs - 0.25 - (n.r - 0.5) * 0.12;
        let band = exp(-sq(x / select(0.055, 0.022, x > 0.0)));
        let fil = 0.10 + 1.7 * pow(f.a, 3.0) + 0.6 * pow(n.a, 4.0);
        c += (accent * band + main * 0.55 * exp(-sq((x + 0.05) / 0.05))) * fil * 0.38 * smoothstep(0.42, 0.34, cs);
        c += main * 0.030 * smoothstep(0.25, 0.05, cs) * n.a + white * 1.5 * exp(-sq(cs / 0.004));
        clear *= 1.0 - 0.4 * band;
    }

    // The great arch: a shock front of gas round the core, sharp inside, torn into threads outside.
    if ca < 1.75 {
        let n1 = n3(rd * 0.83 + drift * 2.0 + 0.61);
        let q = rd + bend * 0.22;
        let f1 = n3(q * 1.55 + drift * 3.0 + 0.13);
        let f2 = n3(q * 4.3 + 0.47);
        let f3 = n3(q * 11.0 + 0.83);
        // Rays of the wind that blows from the core.
        let wind = n3(vec3<f32>(e * 0.85, ca * 0.16 - ph * 0.004));
        let radius = 0.74 + (w0.r - 0.5) * 0.65 + (n1.r - 0.5) * 0.30 + (f2.r - 0.5) * 0.05;
        let x = ca - radius;
        let front = exp(-sq(x / select(0.045, 0.16, x > 0.0)));
        let skirt = smoothstep(-0.02, 0.10, x) * exp(-max(x, 0.0) * 3.2);
        let thread = pow(f1.a, 4.0) * 1.5 + pow(f2.a, 4.0) * 1.3 + pow(f1.a, 2.0) * pow(f3.a, 3.0) * 1.2;
        let patchy = smoothstep(0.30, 0.66, n1.b * 0.6 + f1.b * 0.4);
        // Light runs round it with the bass.
        let run = 1.0 + 0.45 * bass * sin(e.x * 3.0 + e.y * 2.0 - ph * 1.3 + n1.g * 4.0);
        var gas = mix(main, white, 0.55 * sq(front * f2.a) * f3.a) * front * (0.04 + thread) * 0.80;
        gas += mix(accent, main, smoothstep(0.05, -0.02, x)) * front * (0.05 + 0.8 * thread) * 1.0;
        gas += mix(accent, deep, smoothstep(0.12, 0.60, x)) * skirt * (0.02 + 1.1 * thread * patchy) * 1.35;
        gas *= run * (0.25 + 0.95 * patchy) * smoothstep(1.75, 1.2, ca);
        // Lanes of dust cross in front of it.
        let lane = smoothstep(0.515, 0.63, f1.r * 0.62 + f2.r * 0.38 + (f3.r - 0.5) * 0.10);
        gas *= 1.0 - 0.94 * lane;
        gas = max(mix(vec3<f32>(luminance(gas)), gas, 1.30), vec3<f32>(0.0));
        c = c * (1.0 - 0.7 * lane * skirt) + gas;
        clear *= 1.0 - clamp(front * 0.55 + skirt * (0.35 * patchy + 0.5 * lane), 0.0, 0.95);
        // Inside: a thin blue wind round the core.
        let ray = 0.35 + 1.5 * sq(wind.a) + 0.5 * f2.a * f1.a;
        c += (main * 0.26 * exp(-ca * 5.0) + mix(main, deep, 0.5) * 0.10 * exp(-ca * 2.2)) * ray * (1.0 + 0.25 * bass);
    }
    let pulse = 1.0 + 0.35 * bass;
    c += white * (9.0 * exp(-sq(ca / 0.011)) + 0.75 * exp(-ca / 0.030)) * pulse + main * 0.42 * exp(-ca / 0.085) * pulse;
    // Its brightest neighbours.
    for (var i = 0u; i < 9u; i++) {
        let h = seed3(i, 71u);
        let o = vec2<f32>(cos(h.x * TAU), sin(h.x * TAU)) * (0.025 + 0.13 * h.y * h.y);
        let r = length(flat_d - o);
        c += white * (0.7 + 2.5 * h.z) * (exp(-sq(r / 0.0032)) + 0.05 * exp(-r / 0.010));
    }

    // Embers of an older cloud under the bank.
    let under_e = smoothstep(-0.30, -0.80, rd.y) * smoothstep(0.9, -0.5, rd.z);
    if under_e > 0.0 {
        let n = n3(rd * 1.1 + bend * 0.25 + 0.77);
        let f = n3(rd * 3.7 + bend * 0.40 + 0.23);
        let m = smoothstep(0.38, 0.66, n.r);
        c += (mix(deep, accent, m) * (0.03 + 0.9 * m) * (pow(n.a, 3.0) + pow(f.a, 4.0)) * 0.42 + main * 0.25 * m * m * pow(f.a, 6.0)) * under_e;
        clear *= 1.0 - 0.6 * m * under_e;
    }

    // Two ranks of towers, the far one in the glow.
    let to_core = normalize(CLUSTER - rd * dot(CLUSTER, rd) + vec3<f32>(1e-4));
    // (Flat against the sky: they make way for the real clouds of the reactive environments.)
    let stand = 1.0 - react() * reveal();
    if stand > 0.0 && rd.y < 0.85 && abs(atan2(rd.x, -rd.z)) < 2.4 {
        let fade = 1.0 / (0.22 + ca * ca * 1.5);
        let d1 = towers(rd, bend, true);
        if d1 > -0.02 {
            let d2 = towers(normalize(rd + to_core * 0.012), bend, true);
            let a = smoothstep(-0.003, 0.008, d1) * stand;
            let lit = clamp((d1 - d2) * 60.0 + 0.1, 0.0, 1.4);
            let haze = main * 0.050 * exp(-ca * 1.6) + deep * 0.012;
            let col = haze + mix(ember, main, 0.45) * sq(lit) * exp(-max(d1, 0.0) * 26.0) * 0.16 * fade;
            c = mix(c, col, a * 0.94);
            clear *= 1.0 - a;
        }
        let k1 = towers(rd, bend, false);
        if k1 > -0.09 {
            let k2 = towers(normalize(rd + to_core * 0.016), bend, false);
            let slope = (k1 - k2) / 0.016;
            let a = smoothstep(-0.003, 0.007, k1) * stand;
            let lit = clamp(slope * 0.75 + 0.05, 0.0, 1.5);
            let depth = max(k1, 0.0);
            // Steam boils off the side that faces the core.
            let steam = smoothstep(-0.085, 0.0, k1) * (1.0 - a) * clamp(slope, 0.0, 1.0);
            c += mix(main, white, 0.2) * sq(steam) * 0.13 * fade * stand;
            // A burning edge, relief dying away inwards, then black.
            var col = vec3<f32>(0.0010, 0.0010, 0.0030) + deep * 0.006;
            col += mix(white, ember, smoothstep(0.0, 0.016, depth)) * lit * lit * exp(-depth * 75.0) * 0.55 * fade;
            col += mix(ember, accent, smoothstep(0.02, 0.12, depth)) * sq(lit) * exp(-depth * 13.0) * 0.105 * fade;
            col += main * clamp(slope * 0.6, 0.0, 1.0) * 0.010 * fade * exp(-depth * 4.0);
            c = mix(c, col, a);
            clear *= 1.0 - a;
        }
    }
    return sky_out(NEBULA, sky_answer(c, rd, 0.18), clear);
}

// --- orbs ---
const SEGS: u32 = 560u;

struct Orb {
    p: vec3<f32>,
    r: f32,
    voice: u32,
    tier: u32, // 0 marbles in the church, 1 between, 2 moons
    glow: f32,
}
// A bearing, more often towards the altar (which is at PI) than behind.
fn ahead(x: f32) -> f32 {
    let u = x * 2.0 - 1.0;
    return PI + PI * u * mix(1.0, abs(u), 0.65);
}
fn orb(i: u32) -> Orb {
    let h = seed3(i, 0u);
    let k = seed3(i, 3u);
    let ph = phase();
    let kick = F.world3.y;
    var o: Orb;
    o.voice = i % 7u;
    let v = F.voices[o.voice];
    let t = i % 10u;
    var bounce = 1.0 + 0.25 * v.y + 0.10 * kick;
    if t < 4u {
        o.tier = 0u;
        o.r = 0.10 + 0.55 * h.x * h.x;
        let turn = ph * (0.05 + 0.05 * k.x) * select(-1.0, 1.0, k.y > 0.5) + k.z * TAU;
        let room = vec3<f32>(5.0 + 9.0 * h.y, 0.0, 8.0 + 28.0 * h.z);
        o.p = vec3<f32>(room.x * sin(turn), 2.2 + 20.0 * k.y * k.y, -36.0 + room.z * cos(turn * 0.77 + k.x * 6.0));
        o.p += vec3<f32>(sin(ph * 0.31 + k.x * 9.0), 1.1 * sin(ph * 0.43 + k.y * 9.0) + 1.0, cos(ph * 0.37 + k.z * 9.0)) * 0.9;
        o.p.y += 0.6 * kick * (0.3 + h.x);
        // Give way to the walker.
        let away = o.p - F.eye.xyz;
        let d = length(away);
        o.p += away / max(d, 0.1) * 2.2 * exp(-d * 0.8);
    } else if t < 8u {
        o.tier = 1u;
        o.r = 1.6 + 7.5 * h.x * h.x;
        let a = ahead(k.x) + ph * (0.010 + 0.016 * h.y) * select(-1.0, 1.0, k.y > 0.4);
        let d = 60.0 + 200.0 * h.y + o.r;
        o.p = CHURCH + vec3<f32>(sin(a) * d * 0.85, (k.z - 0.36) * d * 1.1, cos(a) * d * 1.05);
        o.p += normalize(o.p - CHURCH) * kick * o.r * 0.30;
        o.p.y += sin(ph * 0.2 + h.z * 9.0) * 5.0;
        if react() > 0.0 {
            // They ride on the land's height and jump with its shocks.
            o.p.y += react() * hill_share() * (20.0 * F.land2.x + 24.0 * shocks(o.p.xz).x);
        }
    } else {
        o.tier = 2u;
        let a = ahead(k.x) + ph * 0.0015;
        let d = 700.0 + 2600.0 * h.y;
        o.r = d * 0.011 * exp(2.4 * h.x * h.x);
        let b = (k.z - 0.36) * 1.6;
        o.p = vec3<f32>(sin(a) * cos(b), sin(b), cos(a) * cos(b)) * d;
        bounce = 1.0 + 0.10 * v.y + 0.04 * kick;
    }
    // They swell with their voice, and arrive one by one as the walls open.
    let here = smoothstep(0.0, 0.35, F.world2.x * 1.35 - seed(i, 9u));
    o.r *= (0.62 + 0.45 * v.x) * bounce * (0.4 + 0.6 * here);
    o.glow = (0.32 + 0.75 * v.x + 1.2 * v.y) * here;
    return o;
}
fn orb_color(o: Orb, i: u32) -> vec3<f32> {
    var hues = array<vec3<f32>, 7>(
        vec3<f32>(1.0, 0.24, 0.04),
        vec3<f32>(1.0, 0.07, 0.40),
        vec3<f32>(1.0, 0.75, 0.35),
        vec3<f32>(0.40, 0.90, 1.0),
        vec3<f32>(0.18, 1.0, 0.45),
        vec3<f32>(0.60, 0.25, 1.0),
        vec3<f32>(0.06, 0.45, 1.0),
    );
    let theme = F.colors[select(0u, select(1u, 3u, i % 5u == 1u), i % 3u == 1u)].rgb;
    return tint(hues[o.voice], theme, 0.15);
}

// One throw of a figure: a Lissajous curve gone over several times while its phase slips.
fn figure(i: u32, throw_n: u32, u: f32, live: f32) -> vec3<f32> {
    var ratios = array<vec2<f32>, 9>(
        vec2<f32>(1.0, 2.0), vec2<f32>(2.0, 3.0), vec2<f32>(1.0, 1.0), vec2<f32>(3.0, 2.0), vec2<f32>(2.0, 1.0),
        vec2<f32>(3.0, 4.0), vec2<f32>(4.0, 3.0), vec2<f32>(3.0, 1.0), vec2<f32>(1.0, 3.0),
    );
    let s = i * 64u + (throw_n % 61u);
    let r = seed3(s, 20u);
    let q = seed3(s, 23u);
    let z = seed3(s, 26u);
    let f = ratios[min(u32(r.x * 9.0), 8u)];
    let mess = 0.12 + 0.22 * r.y;
    let t = u * TAU * (5.0 + 3.0 * r.z);
    let slip = (u - 0.5) * (6.0 + 7.0 * q.x);
    // Wound round a globe: every throw fills a ball, whatever its figure.
    let x = sin(f.x * t + q.y * TAU + slip + live) + mess * sin((f.x + f.y) * t + q.z * TAU - 2.0 * live);
    let y = sin(f.y * t + z.x * TAU - 0.7 * slip) + mess * sin((f.y + 1.0) * t + z.y * TAU + live);
    let d = cos(f.x * t + q.y * TAU - 1.3 * slip + live) + 0.45 * sin(0.7 * t + z.x * 9.0);
    let p = vec3<f32>(x, y, d);
    let l = max(length(p), 0.15);
    // Most of it runs near the skin, some dives through the middle.
    let depth = 1.0 - (0.10 + 0.45 * z.y) * pow(0.5001 + 0.5 * sin((3.0 + 4.0 * z.z) * u * TAU + r.x * 9.0), 2.0);
    return p / l * mix(min(l, 1.0), 1.0, 0.72) * depth;
}
fn wave_at(voice: u32, x: f32) -> vec2<f32> {
    let k = clamp(x, 0.0, 1.0) * 510.0;
    let n = u32(k);
    let a = waves[voice * VOICE_LEN + n];
    let b = waves[voice * VOICE_LEN + n + 1u];
    return clamp(mix(a, b, fract(k)), vec2<f32>(-1.5), vec2<f32>(1.5));
}
fn orb_point(i: u32, voice: u32, u: f32, throw_n: u32, turn: f32, live: f32, amp: f32, spike: f32) -> vec3<f32> {
    var p = figure(i, throw_n, u, live);
    if turn < 1.0 {
        p = mix(figure(i, throw_n + 60u, u, live), p, turn);
    }
    // The voice's own wave shakes the beam on both axes; hits throw spikes.
    let w = wave_at(voice, 0.5 * abs(fract(u) * 2.0 - 1.0));
    let sp = pow(max(sin((3.0 + f32(i % 6u)) * u * TAU + f32(i)), 0.0), 20.0) * spike;
    p = p * (1.0 + sp) + vec3<f32>(w.x + w.y, w.x - w.y, 0.4 * w.y) * amp;
    // Slowly turning.
    let a = phase() * (0.12 + 0.2 * seed(i, 12u)) + seed(i, 13u) * TAU;
    let xz = rot2(p.xz, a);
    let yz = rot2(vec2<f32>(p.y, xz.y), 0.5 + 0.4 * sin(a * 0.6));
    return vec3<f32>(xz.x, yz.x, yz.y);
}

struct LineV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec4<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
    @location(2) p: vec3<f32>,
}
@vertex
fn vs_orbs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> LineV {
    let o = orb(i);
    let c0 = clip(o.p);
    let reach = o.r * 1.6;
    // Off the screen, or not here yet.
    if o.glow < 0.01 || c0.w < -reach || abs(c0.x) > c0.w + reach / F.cam_right.w * 1.6 + reach
        || abs(c0.y) > c0.w + reach / F.cam_up.w * 1.6 + reach {
        return LineV(NOWHERE, vec4<f32>(9.0), vec3<f32>(0.0), vec3<f32>(0.0));
    }
    // Small on screen: fewer, longer pieces.
    let px = o.r * px_per_m(max(c0.w, 0.1));
    let stride = select(select(1u, 2u, px < 60.0), 5u, px < 14.0);
    let piece = v / 6u * stride;
    if piece >= SEGS {
        return LineV(NOWHERE, vec4<f32>(9.0), vec3<f32>(0.0), vec3<f32>(0.0));
    }
    let k = f32(piece) / f32(SEGS);
    let step_u = f32(stride) / f32(SEGS);
    let voice = F.voices[o.voice];
    // A new figure on every snare for some, on the slow clock for others; it snaps over quickly.
    let slow = phase() * 0.23 + seed(i, 14u) * 7.0;
    let on_hit = i % 3u != 0u;
    let throw_n = select(u32(slow), u32(F.world3.w), on_hit) + i;
    let turn = select(smoothstep(0.0, 0.12, fract(slow)), 1.0 - sq(F.world3.z), on_hit);
    let live = phase() * (0.25 + 0.3 * seed(i, 15u));
    let amp = 0.03 + 0.10 * voice.x;
    let spike = 0.35 * voice.y;
    let a = orb_point(i, o.voice, k, throw_n, turn, live, amp, spike);
    let b = orb_point(i, o.voice, k + step_u, throw_n, turn, live, amp, spike);
    let bm = beam(o.p + a * o.r, o.p + b * o.r, o.r * 0.0048, 0.55, v);
    // A slower beam burns brighter.
    let speed = length(b - a) / step_u / 55.0;
    let hot = clamp(1.0 / (0.35 + speed), 0.35, 1.9);
    // Bright runs travel along the trace.
    let run = 0.65 + 0.9 * pow(0.5001 + 0.5 * sin((k * 2.0 - phase() * 0.45) * TAU + f32(i)), 6.0);
    var col = orb_color(o, i);
    col = mix(col, vec3<f32>(1.0), 0.04 + 0.15 * voice.y);
    // Small on screen: keep the whole figure's light, not a white knot.
    let crowd = smoothstep(4.0, 90.0, px) * 0.9 + 0.1;
    let air = select(1.0, 0.62, o.tier == 2u);
    return LineV(bm.pos, bm.q, col * bm.gain * hot * run * o.glow * crowd * air * 2.3 * shown(NEBULA), o.p + mix(a, b, 0.5) * o.r);
}
@fragment
fn fs_orbs(v: LineV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    let l = beam_light(v.q);
    // The core of a strong beam runs to white.
    let hot = smoothstep(0.6, 1.0, l) * 0.22;
    return vec4<f32>(mix(v.c, vec3<f32>(luminance(v.c)) * 1.25, hot) * l, 0.0);
}

struct GlowV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
    @location(2) @interpolate(flat) shell: f32,
}
// The soft light in and around each orb.
@vertex
fn vs_orb_glow(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> GlowV {
    let o = orb(i);
    if o.glow < 0.01 || (mirrored() && o.p.y < 0.0) {
        return GlowV(NOWHERE, vec2<f32>(0.0), vec3<f32>(0.0), 0.0);
    }
    let s = sprite(o.p, o.r * 2.4, 1.0, v);
    // Marbles burn like embers.
    let k = select(0.085, 0.22, o.tier == 0u);
    return GlowV(s.pos, s.q.xy * 2.4, orb_color(o, i) * o.glow * k * s.gain * shown(NEBULA), select(1.0, 0.0, o.tier == 0u));
}
@fragment
fn fs_orb_glow(v: GlowV) -> @location(0) vec4<f32> {
    let r = length(v.q);
    let edge = smoothstep(2.4, 1.2, r);
    // A thin shell of light, like the glass of a tube, and a halo.
    let shell = exp(-sq((r - 1.0) * 5.0)) * 0.55;
    return vec4<f32>(v.c * (exp(-r * r * 1.6) * 1.2 + exp(-r * 2.2) * 0.8 + shell * v.shell) * edge, 0.0);
}

// Threads between some of the orbs, humming with the voice they share.
const LINK_SEGS: u32 = 96u;
@vertex
fn vs_links(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> LineV {
    let j = i * 10u + 4u + i % 3u;
    let a = orb(j);
    let b = orb(j + select(1u, 11u, i % 4u == 3u));
    let k0 = f32(v / 6u) / f32(LINK_SEGS);
    let k1 = k0 + 1.0 / f32(LINK_SEGS);
    let d = b.p - a.p;
    let side = normalize(cross(d, vec3<f32>(0.2, 1.0, 0.1)));
    let up = normalize(cross(side, d));
    let size = length(d) * 0.012;
    let w0 = wave_at(a.voice, k0 * 0.08) * sin(k0 * PI);
    let w1 = wave_at(a.voice, k1 * 0.08) * sin(k1 * PI);
    let sag = up * -0.10 * length(d);
    let p0 = a.p + d * k0 + (side * w0.x + up * w0.y) * size + sag * k0 * (1.0 - k0) * 4.0;
    let p1 = a.p + d * k1 + (side * w1.x + up * w1.y) * size + sag * k1 * (1.0 - k1) * 4.0;
    let bm = beam(p0, p1, 0.05, 0.55, v);
    // Never a rod in the walker's face.
    let near = smoothstep(25.0, 60.0, length(p0 - F.eye.xyz)) * smoothstep(260.0, 120.0, length(d));
    let run = 0.25 + 2.2 * exp(-60.0 * sq(fract(k0 - phase() * 0.4 + seed(i, 1u)) - 0.5));
    let col = mix(orb_color(a, j), orb_color(b, j + 1u), k0);
    return LineV(bm.pos, bm.q, col * bm.gain * run * min(a.glow, b.glow) * 0.45 * near * shown(NEBULA), p0);
}
@fragment
fn fs_links(v: LineV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    return vec4<f32>(v.c * beam_light(v.q), 0.0);
}
