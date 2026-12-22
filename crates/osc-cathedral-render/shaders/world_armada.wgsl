// World 5: an armada over the clouds at dawn. Stars above, beams across the sky, distant bursts.

const SUN: vec3<f32> = vec3<f32>(0.4286, -0.0350, -0.9028); // just under the horizon

fn dawn(rd: vec3<f32>) -> vec3<f32> {
    let y = rd.y;
    let toward = clamp(dot(normalize(vec3<f32>(rd.x, 0.0, rd.z) + vec3<f32>(1e-4)), normalize(vec3<f32>(SUN.x, 0.0, SUN.z))) * 0.5 + 0.5, 0.0, 1.0);
    let a = acos(clamp(dot(rd, SUN), -1.0, 1.0));
    let up = max(y, 0.0);
    var c = mix(vec3<f32>(0.022, 0.075, 0.23), vec3<f32>(0.0035, 0.011, 0.052), smoothstep(0.0, 0.70, up));
    let low = mix(vec3<f32>(0.13, 0.12, 0.30), vec3<f32>(0.95, 0.40, 0.28), sq(toward));
    c = mix(c, low * (0.16 + 0.40 * sq(toward)), exp(-up * mix(9.0, 6.0, toward)));
    c += vec3<f32>(1.0, 0.62, 0.28) * (0.65 * exp(-a * 7.0) + 0.10 * exp(-a * 2.6));
    return c;
}

// Height of the cloud tops: a sea below, banks and towers further out.
fn cloud(p: vec3<f32>, big: f32) -> f32 {
    let d = length(p.xz);
    let top = -430.0 + 2500.0 * smoothstep(0.50, 0.72, big) * smoothstep(1500.0, 5200.0, d);
    return (top - p.y) / 420.0;
}

// The lumps of a cloud at q: added to `cloud`, above 0 is inside.
fn puff(q: vec3<f32>, fine: vec3<f32>) -> f32 {
    let s = n3(q / 3400.0);
    let f = n3(fine / 830.0);
    return (s.g - 0.45) * 1.75 + (s.r - 0.5) * 0.9 + (f.g - 0.42) * 0.70;
}
fn banks(q: vec3<f32>) -> f32 {
    return n3(vec3<f32>(q.x / 21000.0, 0.35, q.z / 21000.0)).r;
}

@fragment
fn fs_sky(v: SkyV) -> @location(0) vec4<f32> {
    let rd = sky_ray(v);
    let ph = phase();
    var c = dawn(rd);
    let y = rd.y;
    var clear = smoothstep(0.02, 0.40, y);
    // Cloud and nebula move with the land; dawn and horizon stay.
    let moved = sky_warp(rd, 1.0);
    // The march can't take as much bending as a flat lookup without showing its steps.
    var bent = rd;
    if react() > 0.0 { bent = normalize(mix(rd, moved, 0.4)); }
    // A nebula shines through where the sky is dark.
    if y > 0.0 {
        let w = n3(moved * 0.55 + vec3<f32>(0.7, 0.2, 0.1)).rgb - 0.5;
        let q = moved * 1.15 + w * 0.45;
        let s = n3(q);
        let f = n3(q * 3.0 + s.rgb * 0.25);
        let centre = normalize(vec3<f32>(-0.10, 0.62, -0.78));
        let area = exp(-sq(acos(clamp(dot(moved, centre), -1.0, 1.0)) / 0.75)) + 0.25;
        let g = smoothstep(0.42, 0.78, s.r * 0.62 + f.r * 0.40) * area * smoothstep(0.05, 0.40, y);
        let hue = mix(tint(vec3<f32>(0.10, 0.50, 1.0), F.colors[0].rgb, 0.2), tint(vec3<f32>(0.90, 0.22, 0.75), F.colors[1].rgb, 0.15), smoothstep(0.40, 0.62, s.b * 0.6 + f.g * 0.4));
        c += hue * g * (0.10 + 0.55 * sq(f.b)) * 0.85;
        c += vec3<f32>(0.8, 0.85, 1.0) * sq(g) * 0.12;
        clear *= 1.0 - 0.5 * g;
    }
    // Cumulus, marched.
    let n = select(select(30, 20, P.detail == 0u), 12, P.around == 1u);
    let j = 0.5 + (jitter(v.pos.xy) - 0.5) * 0.35;
    var through = 1.0;
    var light = vec3<f32>(0.0);
    var dist = 0.0;
    let drift = vec3<f32>(ph * 14.0, 0.0, ph * 6.0);
    let sun_flat = normalize(vec3<f32>(SUN.x, 0.10, SUN.z));
    let a = acos(clamp(dot(rd, SUN), -1.0, 1.0));
    let t_in = clamp(300.0 / max(-y, 0.01), 250.0, 1200.0);
    let ratio = pow(16000.0 / t_in, 1.0 / f32(n));
    var t = t_in * pow(ratio, j - 0.5);
    var inside = false;
    for (var i = 0; i < n; i++) {
        var p = bent * t;
        let dt = t * (ratio - 1.0);
        if p.y > 2300.0 || through < 0.02 {
            break;
        }
        var q = p + drift;
        var h = cloud(p, banks(q));
        if h > -0.75 {
            var lumps = puff(q, q);
            if h + lumps > 0.0 && !inside {
                // Just entered: close in on the surface, so its outline is clean.
                var lo = t / ratio;
                var hi = t;
                for (var b = 0; b < 3; b++) {
                    let m = 0.5 * (lo + hi);
                    let pm = bent * m;
                    let qm = pm + drift;
                    if cloud(pm, banks(qm)) + puff(qm, qm) > 0.0 {
                        hi = m;
                    } else {
                        lo = m;
                    }
                }
                t = mix(lo, hi, 0.85) + dt * 0.10;
                p = bent * t;
                q = p + drift;
                h = cloud(p, banks(q));
                lumps = puff(q, q);
            }
            let d = clamp((h + lumps) * 1.5, 0.0, 1.0);
            inside = d > 0.0;
            if d > 0.0 {
                // How much cloud lies towards the dawn from here.
                let lit = clamp(0.34 + (lumps - puff(q + sun_flat * 260.0, q + sun_flat * 90.0)) * 1.7, 0.0, 1.0);
                let tall = smoothstep(-700.0, 1500.0, p.y);
                let k = 1.0 - exp(-d * dt / 210.0);
                // Gold where the light grazes, rose on the flanks, blue in the shade.
                let gold = mix(vec3<f32>(0.85, 0.30, 0.34), vec3<f32>(1.20, 0.62, 0.28), exp(-a * 1.5));
                var col = mix(vec3<f32>(0.012, 0.026, 0.085), vec3<f32>(0.040, 0.060, 0.155), tall) * (0.6 + 0.8 * lit);
                col += gold * lit * sq(lit) * (0.30 + 0.85 * exp(-a * 1.5)) * (0.40 + 0.75 * tall);
                col += vec3<f32>(1.0, 0.55, 0.30) * (1.0 - d) * exp(-a * 3.6) * 0.40;
                // Air between.
                let far = 1.0 - exp(-t / 13000.0);
                col = mix(col, dawn(normalize(vec3<f32>(rd.x, 0.03, rd.z))) * 0.85, far);
                light += through * k * col;
                dist += through * k * t;
                through *= 1.0 - k;
            }
        }
        t *= ratio;
    }
    if y < 0.0 {
        // Nothing solid below: only darker blue and more cloud.
        c = mix(vec3<f32>(0.012, 0.030, 0.095), dawn(normalize(vec3<f32>(rd.x, 0.02, rd.z))), exp(y * 14.0));
    }
    c = c * through + light;
    return sky_out(ARMADA, sky_answer(c, rd, moved, one_way(0.13), 0.42 * smoothstep(0.0, 0.2, y)), clear * sq(through));
}

// --- ships ---
struct Ship {
    p: vec3<f32>,
    fwd: vec3<f32>,
    up: vec3<f32>,
    size: f32,
    big: bool,
}
const CAPITALS: u32 = 3u;
// Where ship i is, `ago` seconds back.
fn course(i: u32, ago: f32) -> vec3<f32> {
    let ph = phase() - ago;
    if i < CAPITALS {
        let f = f32(i);
        let x = array<f32, 3>(-1500.0, 1900.0, 300.0)[i];
        return vec3<f32>(x + sin(ph * 0.01 + f) * 60.0, array<f32, 3>(330.0, 560.0, -180.0)[i] + 14.0 * sin(ph * 0.09 + f * 2.0), array<f32, 3>(-2100.0, -1500.0, 2300.0)[i] - ph * 4.0 * select(1.0, -1.0, i == 1u));
    }
    let n = i - CAPITALS;
    let wing = n / 7u;
    let slot = n % 7u;
    let h = seed3(wing, 600u);
    let g = seed3(wing, 603u);
    let near = wing % 3u == 0u;
    // Long shallow arcs over and beside the church.
    let a = h.x * TAU;
    let dir = vec3<f32>(sin(a), 0.0, cos(a));
    let side = vec3<f32>(dir.z, 0.0, -dir.x);
    let long = 5200.0;
    let speed = select(105.0, 175.0, near) * (0.85 + 0.4 * h.y);
    let x = (fract(h.z + ph * speed / long) - 0.5) * long;
    let off = select(260.0 + 900.0 * g.x, 70.0 + 90.0 * g.x, near) * select(-1.0, 1.0, g.y > 0.5);
    let high = select(120.0 + 520.0 * g.z, 52.0 + 60.0 * g.z, near);
    // Formation: a ragged V.
    let k = f32((slot + 1u) / 2u);
    let s = select(-1.0, 1.0, slot % 2u == 0u);
    let loose = seed3(n, 610u) - 0.5;
    let own = side * s * k * (24.0 + 8.0 * loose.x) - dir * k * (26.0 + 16.0 * loose.y) + vec3<f32>(0.0, loose.z * 14.0, 0.0);
    let weave = side * sin(ph * 0.35 + g.x * 9.0 + loose.x) * 26.0 + vec3<f32>(0.0, sin(ph * 0.27 + g.z * 9.0) * 12.0 + 0.00003 * x * x, 0.0);
    var p = CHURCH + dir * x + side * off + vec3<f32>(0.0, high, 0.0) + own + weave;
    if react() > 0.0 {
        // Over the peaks, wing by wing.
        p.y += react() * (55.0 * F.land2.x + 30.0 * band(h.y));
    }
    return p;
}
fn ship(i: u32) -> Ship {
    var o: Ship;
    o.big = i < CAPITALS;
    o.p = course(i, 0.0);
    let back = course(i, 0.15);
    let back2 = course(i, 1.0);
    o.fwd = normalize(o.p - back);
    // Bank into the curve.
    let bend = (o.p - back) / 0.15 - (o.p - back2);
    let side = normalize(cross(o.fwd, vec3<f32>(0.0, 1.0, 0.0)));
    o.up = normalize(vec3<f32>(0.0, 1.0, 0.0) + side * clamp(dot(bend, side) * 0.11, -1.1, 1.1));
    o.size = select(1.0, 24.0, o.big);
    // They come out of the distance as the walls open.
    o.p += -o.fwd * (1.0 - reveal()) * select(2500.0, 300.0, o.big);
    return o;
}
struct ShipV {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) rest: vec4<f32>,
    @location(3) @interpolate(flat) id: vec2<f32>, // number, capital
}
@vertex
fn vs_ships(@location(0) p: vec4<f32>, @location(1) n: vec4<f32>, @location(2) d: vec4<f32>, @builtin(instance_index) i: u32) -> ShipV {
    let s = ship(i);
    let right = normalize(cross(s.fwd, s.up));
    let up = cross(right, s.fwd);
    var k = p.xyz * s.size;
    var m = n.xyz;
    if s.big {
        // Carriers: longer and flatter.
        k *= vec3<f32>(0.75, 0.85, 1.35);
        m = normalize(m / vec3<f32>(0.75, 0.85, 1.35));
    }
    let w = s.p + right * k.x + up * k.y - s.fwd * k.z;
    return ShipV(clip(w), w, right * m.x + up * m.y - s.fwd * m.z, vec4<f32>(k, p.w), vec2<f32>(f32(i), select(0.0, 1.0, s.big)));
}
@fragment
fn fs_ships(v: ShipV) -> @location(0) vec4<f32> {
    let big = v.id.y > 0.5;
    let cover = there(v.rest.xyz, v.pos.xy, solid(ARMADA), select(0.5, 14.0, big));
    if under(v.p) || cover < 0.1 {
        discard;
    }
    let n = normalize(v.n);
    let away = v.p - F.eye.xyz;
    let l = length(away);
    let view = -away / l;
    let part = v.rest.w;
    let px = l / px_per_m(1.0);
    let h = hash11(v.id.x * 3.7 + 1.0);
    // Dark metal with copper panels.
    let scale = select(1.0, 13.0, big);
    let q = v.rest.xz / scale;
    let cell = floor(vec2<f32>(q.x * 1.1, q.y * 0.55) + vec2<f32>(0.0, 0.5 * floor(q.x * 1.1)));
    let r1 = hash21(cell + v.id.x);
    let fine = 1.0 - smoothstep(0.2, 1.2, px / scale);
    var metal = mix(vec3<f32>(0.10, 0.13, 0.19), vec3<f32>(0.32, 0.17, 0.10), step(0.76, r1) * fine) * (0.75 + 0.5 * r1 * fine);
    if part == 1.0 {
        metal = mix(metal, vec3<f32>(0.05, 0.11, 0.22) + 0.1 * h, 0.6);
    }
    if part == 5.0 {
        metal = vec3<f32>(0.01, 0.015, 0.02);
    }
    let sun = normalize(vec3<f32>(SUN.x, 0.06, SUN.z));
    var c = metal * (vec3<f32>(1.0, 0.50, 0.26) * max(dot(n, sun), 0.0) * 2.4
        + vec3<f32>(0.75, 0.34, 0.30) * max(-n.y * 0.6 + 0.2, 0.0) * 0.6
        + vec3<f32>(0.14, 0.26, 0.60) * (0.5 + 0.5 * n.y));
    let fresnel = falloff(max(dot(n, view), 0.0), 4.0);
    c += around(reflect(-view, n)).rgb / max(shown(ARMADA), 0.02) * (0.10 + 0.6 * fresnel) * select(1.0, 1.8, part == 5.0);
    let half = normalize(sun + view);
    c += vec3<f32>(1.0, 0.62, 0.36) * pow(max(dot(n, half), 0.0), 40.0) * 1.3;
    let glow = tint(vec3<f32>(0.15, 0.75, 1.0), F.colors[0].rgb, 0.35);
    if part == 4.0 {
        c = mix(glow, vec3<f32>(1.0), 0.55) * (2.6 + 1.8 * F.world2.w);
    }
    // Lit seams along the blades' leading edges and the spine.
    if part == 1.0 {
        let tip = smoothstep(7.5, 10.5, abs(v.rest.x) / select(1.0, 18.0, big));
        c += glow * tip * (0.5 + 1.2 * F.world2.w);
    }
    if big {
        // Rows of ports.
        let g = vec2<f32>(v.rest.z / 5.0, (v.rest.y + abs(v.rest.x) * 0.3) / 3.6);
        let on = step(0.62, hash21(floor(g) + v.id.x * 7.0)) * step(0.45, noise3(vec3<f32>(g * 0.10, v.id.x)));
        let f = abs(fract(g) - 0.5);
        let soft = clamp(px / vec2<f32>(5.0, 3.6), vec2<f32>(0.03), vec2<f32>(0.5));
        let pane = smoothstep(vec2<f32>(0.26) + soft, vec2<f32>(0.26) - soft, f);
        let lit = mix(pane.x * pane.y * on, 0.06, smoothstep(0.4, 1.2, px / 3.6));
        c += vec3<f32>(1.0, 0.76, 0.46) * lit * 0.95 * step(abs(n.y), 0.9);
    }
    let k = 1.0 - exp(-l / 5200.0);
    c = mix(c, dawn(normalize(vec3<f32>(-view.x, max(-view.y, 0.0) + 0.02, -view.z))) * 0.9, k);
    return vec4<f32>(c * F.world.w, cover);
}

// --- engine trails, beams ---
struct RayV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec4<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
    @location(2) p: vec3<f32>,
}
const TRAIL: u32 = 14u;
@vertex
fn vs_trails(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> RayV {
    // Two engines a ship.
    let id = i / 2u;
    let s = ship(id);
    let right = normalize(cross(s.fwd, s.up));
    let k = f32(v / 6u) / f32(TRAIL);
    let k1 = k + 1.0 / f32(TRAIL);
    let gap = right * select(-1.0, 1.0, i % 2u == 0u) * 2.05 * s.size * select(1.0, 0.75, s.big);
    let tail = 10.6 * s.size * select(1.0, 1.35, s.big);
    let long = select(0.95, 22.0, s.big) * (0.8 + 0.4 * F.world2.z);
    let gone = -s.fwd * (1.0 - reveal()) * select(2500.0, 300.0, s.big);
    let a = course(id, long * k * k + tail / 160.0 * select(1.0, 0.0, s.big)) + gap + gone - s.fwd * select(0.0, tail, s.big);
    let b = course(id, long * k1 * k1 + tail / 160.0 * select(1.0, 0.0, s.big)) + gap + gone - s.fwd * select(0.0, tail, s.big);
    let bm = beam(a, b, 0.22 * select(1.0, 16.0, s.big) * (1.0 + 1.6 * k), 0.6, v);
    let glow = tint(vec3<f32>(0.15, 0.70, 1.0), F.colors[0].rgb, 0.35);
    let hot = exp(-k * 7.0);
    let g = (hot * 2.4 + 0.55 * sq(1.0 - k)) * (0.8 + 0.5 * F.world2.w) * exp(-length(a - F.eye.xyz) / 5200.0);
    return RayV(bm.pos, bm.q, mix(glow, vec3<f32>(1.0), hot * 0.6) * g * max(bm.gain, 0.25) * solid(ARMADA) * F.world.w, a);
}
@fragment
fn fs_trails(v: RayV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    return vec4<f32>(v.c * beam_light(v.q), 0.0);
}
// Long beams from ship to somewhere far, on every snare.
@vertex
fn vs_lances(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> RayV {
    let snare = F.world3.z;
    if snare < 0.01 {
        return RayV(NOWHERE, vec4<f32>(9.0), vec3<f32>(0.0), vec3<f32>(0.0));
    }
    let sd = u32(F.world3.w) * 131u + i * 17u;
    let h = seed3(sd, 0u);
    let g = seed3(sd, 3u);
    let from_ship = CAPITALS + u32(h.x * 70.0);
    let a = course(select(from_ship, u32(h.y * 3.0), i == 0u), 0.0);
    let aim = sphere_dir(0.50 + 0.30 * g.x, g.y);
    let end = a + normalize(aim * vec3<f32>(1.0, 0.8, 1.0) + normalize(CHURCH + vec3<f32>(0.0, 260.0, 0.0) - a) * 1.1) * 5200.0;
    // The front of the beam shoots out at once, its tail follows.
    let k = f32(v / 6u) / 10.0;
    let t0 = falloff(snare, 2.0) * 0.8;
    let p0 = mix(a, end, t0 + (1.0 - t0) * k);
    let p1 = mix(a, end, t0 + (1.0 - t0) * (k + 0.1));
    let bm = beam(p0, p1, 0.7, 0.75, v);
    let green = tint(vec3<f32>(0.10, 1.0, 0.35), F.colors[1].rgb, 0.25);
    let cyan = tint(vec3<f32>(0.08, 0.75, 1.0), F.colors[0].rgb, 0.25);
    let c = mix(select(green, cyan, g.z > 0.55), vec3<f32>(1.0), 0.15);
    let far = exp(-length(p0 - F.eye.xyz) / 5000.0);
    return RayV(bm.pos, bm.q, c * pow(snare, 1.3) * max(bm.gain, 0.4) * far * 2.8 * solid(ARMADA) * F.world.w, p0);
}
@fragment
fn fs_lances(v: RayV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    return vec4<f32>(mix(v.c, vec3<f32>(luminance(v.c)), 0.4 * exp(-sq(v.q.x / v.q.w) * 2.0)) * beam_light(v.q), 0.0);
}

// --- bursts of energy, far off, on the kick ---
struct BurstV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) c: vec4<f32>, // colour, age
    @location(2) @interpolate(flat) id: f32,
}
@vertex
fn vs_bursts(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> BurstV {
    let kick = F.world3.y;
    let sd = u32(F.world3.w) * 7u + i;
    let h = seed3(sd, 700u);
    let a = (h.x - 0.5) * 2.6;
    let d = 1500.0 + 1500.0 * h.y;
    let p = vec3<f32>(sin(a) * d, 180.0 + 900.0 * h.z, -cos(a) * d);
    let age = 1.0 - kick;
    if kick < 0.01 {
        return BurstV(NOWHERE, vec2<f32>(0.0), vec4<f32>(0.0), 0.0);
    }
    let s = sprite(p, 60.0 + 70.0 * seed(sd, 703u), 1.0, v);
    let c = select(vec3<f32>(1.0, 0.62, 0.22), tint(vec3<f32>(0.45, 0.55, 1.0), F.colors[3].rgb, 0.3), i % 2u == 1u);
    return BurstV(s.pos, s.q.xy, vec4<f32>(c * solid(ARMADA) * F.world.w, age), f32(sd % 977u));
}
@fragment
fn fs_bursts(v: BurstV) -> @location(0) vec4<f32> {
    let r = length(v.q);
    let age = v.c.a;
    let a = atan2(v.q.y, v.q.x);
    let front = 0.10 + 0.80 * pow(age, 0.55);
    let n = noise3(vec3<f32>(cos(a) * 3.0, sin(a) * 3.0, v.id));
    let spikes = pow(noise3(vec3<f32>(cos(a) * 9.0, sin(a) * 9.0, v.id + 4.0)), 3.0);
    let ring = exp(-sq((r - front * (0.75 + 0.5 * n)) / 0.055)) * 0.8;
    let rays = spikes * exp(-sq((r - front * 0.9) / 0.25)) * 1.7;
    let core = exp(-r * r / (0.004 + 0.02 * age)) * 3.6 * (1.0 - age);
    let k = sq(1.0 - age) * max(1.0 - r * r, 0.0);
    return vec4<f32>((v.c.rgb * (ring + rays) * 1.5 + mix(v.c.rgb, vec3<f32>(1.0), 0.6) * core) * k, 0.0);
}
