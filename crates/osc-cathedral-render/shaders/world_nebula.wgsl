// World 1: a monumental nebula, spiral galaxies, and oscilloscope orbs dancing at every scale.

const CLUSTER: vec3<f32> = vec3<f32>(-0.2490, 0.2788, -0.9275); // the young stars that light the gas

fn galaxy(rd: vec3<f32>, dir: vec3<f32>, size: f32, tilt: vec3<f32>, spin: f32, warm: vec3<f32>, cool: vec3<f32>) -> vec3<f32> {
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
    let wind = a * 2.0 + 5.2 * log(r + 0.06) - spin;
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

@fragment
fn fs_sky(v: SkyV) -> @location(0) vec4<f32> {
    let rd = sky_ray(v);
    let ph = phase();
    let main = F.colors[0].rgb;
    let accent = F.colors[1].rgb;
    // Colours of the gas: hot near the cluster, rose and gold on the rims, cold and violet outside.
    let hot = tint(vec3<f32>(0.20, 0.85, 1.0), main, 0.45);
    let rim = tint(vec3<f32>(1.0, 0.50, 0.24), accent, 0.12);
    let rose = tint(vec3<f32>(0.95, 0.16, 0.42), accent, 0.15);
    let cold = tint(vec3<f32>(0.18, 0.16, 0.70), main, 0.30);
    var through = 1.0;
    var c = vec3<f32>(0.0);
    let n = select(select(20, 14, P.detail == 0u), 8, P.around == 1u);
    let j = 0.5 + (jitter(v.pos.xy) - 0.5) * 0.6;
    let near_cluster = clamp(dot(rd, CLUSTER) * 0.5 + 0.5, 0.0, 1.0);
    let drift = vec3<f32>(ph * 0.0009, ph * 0.0005, 0.0);
    // One slow warp for the whole ray bends the big shapes; each step adds its own detail.
    let w = n3(rd * 0.42 + drift + vec3<f32>(0.11, 0.53, 0.29)).rgb - 0.5;
    let lp = CLUSTER * 1.9;
    for (var i = 0; i < n; i++) {
        let t = 1.0 + 2.2 * (f32(i) + j) / f32(n);
        let p = rd * t;
        let q = p * 0.23 + w * 0.42 + drift;
        let big = n3(q);
        let s = n3(q * 2.9 + big.rgb * 0.22);
        // Hollowed out around the cluster, towering walls beyond, and open space elsewhere.
        let cave = smoothstep(0.20, 0.95, length(p - lp));
        let wall = big.r * 1.25 + (big.a - 0.35) * 0.22;
        let fine = n3(q * 7.7 + s.rgb * 0.15).r;
        let body = wall + s.r * 0.40 + (s.a - 0.35) * 0.20 - 1.13 + 0.16 * cave + (fine - 0.5) * 0.16;
        let gas = smoothstep(-0.26, 0.10, body);
        let dust = smoothstep(0.0, 0.16, body);
        if gas > 0.003 {
            let l = normalize(lp - p);
            var shade = 0.0;
            if dust > 0.01 {
            let ahead = n3(q + l * 0.035);
            let ahead2 = n3((q + l * 0.012) * 2.9 + big.rgb * 0.22);
            shade = clamp((wall - ahead.r * 1.25 - (ahead.a - 0.35) * 0.22) * 7.0 + (s.r - ahead2.r) * 3.5 + (fine - 0.5) * 0.7 + 0.10, 0.0, 1.0);
            }
            let r = length(p - lp);
            let near = exp(-1.5 * r);
            // Glowing gas: thin, brightest just outside the dust.
            let veil = gas * (1.0 - dust);
            var glow = mix(cold * 0.55, rose, smoothstep(0.35, 0.75, s.g + near * 0.6)) * veil * (0.05 + 0.55 * near) * (0.25 + 1.6 * sq(s.b));
            glow += hot * near * veil * 1.0 * (0.2 + 1.2 * s.b);
            // Dust: nearly black, with edges that catch the light.
            glow += mix(rim, rose, smoothstep(0.7, 2.0, r)) * sq(shade) * dust * (0.10 + 2.6 * near);
            glow += cold * dust * 0.012;
            let a = 1.0 - exp(-(gas * 0.35 + dust * 9.0) * 2.2 / f32(n));
            c += through * glow * (gas * 1.1 + dust * 3.0) * 3.0 / f32(n);
            through *= 1.0 - a;
        }
    }
    // The cluster's own haze.
    let ca = acos(clamp(dot(rd, CLUSTER), -1.0, 1.0));
    c += through * hot * (0.22 * exp(-ca * 5.0) + 0.05 * exp(-ca * 1.6)) * (1.0 + 0.5 * F.world2.w * exp(-ca * 5.0));
    c += through * cold * 0.018;
    // Galaxies far behind.
    var g = galaxy(rd, vec3<f32>(0.6078, 0.4376, -0.6626), 0.27, vec3<f32>(0.35, 0.80, -0.75), ph * 0.02, vec3<f32>(1.0, 0.78, 0.52), vec3<f32>(0.38, 0.58, 1.0));
    g += galaxy(rd, vec3<f32>(-0.6963, 0.2984, 0.6528), 0.20, vec3<f32>(-0.8, 0.45, 0.25), ph * 0.03, vec3<f32>(1.0, 0.85, 0.65), vec3<f32>(0.65, 0.45, 1.0));
    g += galaxy(rd, vec3<f32>(0.4082, -0.5774, -0.7071), 0.24, vec3<f32>(0.1, -0.9, -0.5), ph * 0.025, vec3<f32>(1.0, 0.72, 0.62), vec3<f32>(0.30, 0.85, 0.95));
    c += g * 0.42 * mix(through, 1.0, 0.25);
    return sky_out(NEBULA, c * 0.85, pow(through, 1.4));
}

// --- orbs ---
const SEGS: u32 = 400u;

struct Orb {
    p: vec3<f32>,
    r: f32,
    voice: u32,
    tier: u32, // 0 marbles in the church, 1 between, 2 moons
    glow: f32,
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
        o.r = 2.0 + 11.0 * h.x * h.x;
        let a = k.x * TAU + ph * (0.010 + 0.016 * h.y) * select(-1.0, 1.0, k.y > 0.4);
        let d = 52.0 + 190.0 * h.y * h.y + o.r;
        o.p = CHURCH + vec3<f32>(sin(a) * d * 0.85, (k.z - 0.42) * d * 1.1, cos(a) * d * 1.05);
        o.p += normalize(o.p - CHURCH) * kick * o.r * 0.30;
        o.p.y += sin(ph * 0.2 + h.z * 9.0) * 5.0;
    } else {
        o.tier = 2u;
        o.r = 50.0 + 330.0 * h.x * h.x;
        let a = k.x * TAU + ph * 0.0015;
        let d = 700.0 + 2600.0 * h.y;
        let b = (k.z - 0.45) * 1.5;
        o.p = vec3<f32>(sin(a) * cos(b), sin(b), cos(a) * cos(b)) * d;
        bounce = 1.0 + 0.10 * v.y + 0.04 * kick;
    }
    // They swell with their voice, and arrive one by one as the walls open.
    let here = smoothstep(0.0, 0.35, F.world2.x * 1.35 - seed(i, 9u));
    o.r *= (0.62 + 0.45 * v.x) * bounce * (0.4 + 0.6 * here);
    o.glow = (0.10 + 0.9 * v.x + 1.3 * v.y) * here;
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
    return tint(hues[o.voice], theme, 0.28);
}

// One throw of a figure: a Lissajous curve gone over several times while its phase slips.
fn figure(i: u32, throw_n: u32, u: f32, live: f32) -> vec3<f32> {
    var ratios = array<vec2<f32>, 9>(
        vec2<f32>(1.0, 2.0), vec2<f32>(2.0, 3.0), vec2<f32>(1.0, 1.0), vec2<f32>(3.0, 2.0), vec2<f32>(5.0, 4.0),
        vec2<f32>(3.0, 4.0), vec2<f32>(5.0, 3.0), vec2<f32>(4.0, 5.0), vec2<f32>(1.0, 3.0),
    );
    let s = i * 64u + (throw_n % 61u);
    let r = seed3(s, 20u);
    let q = seed3(s, 23u);
    let z = seed3(s, 26u);
    let f = ratios[min(u32(r.x * 9.0), 8u)];
    let mess = 0.10 + 0.34 * r.y;
    let t = u * TAU * (1.6 + 2.6 * r.z);
    let slip = (u - 0.5) * (0.5 + 1.8 * q.x);
    let x = sin(f.x * t + q.y * TAU + slip + live) + mess * sin((f.x + f.y) * t + q.z * TAU - 2.0 * live);
    let y = sin(f.y * t + z.x * TAU - 0.6 * slip) + mess * sin((f.y + 2.0) * t + z.y * TAU + live);
    let d = 0.75 * sin(t * 0.5 + z.z * TAU + live) + 0.25 * sin(1.5 * t + z.x * 9.0);
    let env = 1.0 - (0.15 + 0.35 * z.y) * (0.5 + 0.5 * sin((0.7 + 2.0 * z.z) * u * TAU + r.x * 9.0));
    let p = vec3<f32>(x, y, d) * env / (1.0 + mess);
    // Partly drawn onto the globe.
    return p * mix(1.0, 1.0 / max(length(p), 0.35), 0.42);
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
    let k = f32(v / 6u) / f32(SEGS);
    let step_u = 1.0 / f32(SEGS);
    let voice = F.voices[o.voice];
    // A new figure on every snare for some, on the slow clock for others; it snaps over quickly.
    let slow = phase() * 0.23 + seed(i, 14u) * 7.0;
    let on_hit = i % 3u != 0u;
    let throw_n = select(u32(slow), u32(F.world3.w), on_hit) + i;
    let turn = select(smoothstep(0.0, 0.12, fract(slow)), 1.0 - sq(F.world3.z), on_hit);
    let live = phase() * (0.25 + 0.3 * seed(i, 15u));
    let amp = 0.05 + 0.13 * voice.x;
    let spike = 0.5 * voice.y;
    let a = orb_point(i, o.voice, k, throw_n, turn, live, amp, spike);
    let b = orb_point(i, o.voice, k + step_u, throw_n, turn, live, amp, spike);
    let bm = beam(o.p + a * o.r, o.p + b * o.r, o.r * 0.0048, 0.55, v);
    // A slower beam burns brighter.
    let speed = length(b - a) * f32(SEGS) / 13.0;
    let hot = clamp(1.0 / (0.35 + speed), 0.35, 1.9);
    // Bright runs travel along the trace.
    let run = 0.65 + 0.9 * pow(0.5001 + 0.5 * sin((k * 2.0 - phase() * 0.45) * TAU + f32(i)), 6.0);
    var col = orb_color(o, i);
    col = mix(col, vec3<f32>(1.0), 0.04 + 0.15 * voice.y);
    // Small on screen: keep the whole figure's light, not a white knot.
    let px = o.r * px_per_m(max(c0.w, 0.1));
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
    let k = select(select(0.045, 0.030, o.tier == 2u), 0.22, o.tier == 0u);
    return GlowV(s.pos, s.q.xy * 2.4, orb_color(o, i) * o.glow * k * s.gain * shown(NEBULA), select(1.0, 0.0, o.tier == 0u));
}
@fragment
fn fs_orb_glow(v: GlowV) -> @location(0) vec4<f32> {
    let r = length(v.q);
    let edge = smoothstep(2.4, 1.2, r);
    // A thin shell of light, like the glass of a tube, and a halo.
    let shell = exp(-sq((r - 1.0) * 5.0)) * 0.35;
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
    let size = length(d) * 0.05;
    let w0 = wave_at(a.voice, k0 * 0.08) * sin(k0 * PI);
    let w1 = wave_at(a.voice, k1 * 0.08) * sin(k1 * PI);
    let sag = up * -0.10 * length(d);
    let p0 = a.p + d * k0 + (side * w0.x + up * w0.y) * size + sag * k0 * (1.0 - k0) * 4.0;
    let p1 = a.p + d * k1 + (side * w1.x + up * w1.y) * size + sag * k1 * (1.0 - k1) * 4.0;
    let bm = beam(p0, p1, 0.05, 0.55, v);
    let run = 0.25 + 2.2 * exp(-60.0 * sq(fract(k0 - phase() * 0.4 + seed(i, 1u)) - 0.5));
    let col = mix(orb_color(a, j), orb_color(b, j + 1u), k0);
    return LineV(bm.pos, bm.q, col * bm.gain * run * min(a.glow, b.glow) * 0.8 * shown(NEBULA), p0);
}
@fragment
fn fs_links(v: LineV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    return vec4<f32>(v.c * beam_light(v.q), 0.0);
}
