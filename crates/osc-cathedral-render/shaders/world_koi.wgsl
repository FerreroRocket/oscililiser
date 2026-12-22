// World 2: a colossal cyber koi circling the church under a crimson moon.

const MOON: vec3<f32> = vec3<f32>(-0.2690, 0.3363, -0.9025);

@fragment
fn fs_sky(v: SkyV) -> @location(0) vec4<f32> {
    let rd = sky_ray(v);
    let ph = phase();
    let y = rd.y;
    let red = vec3<f32>(1.0, 0.045, 0.10);
    let magenta = vec3<f32>(1.0, 0.08, 0.52);
    let violet = tint(vec3<f32>(0.17, 0.05, 0.50), F.colors[2].rgb, 0.2);
    let cyan = tint(vec3<f32>(0.02, 0.62, 1.0), F.colors[0].rgb, 0.35);
    var c = mix(vec3<f32>(0.0035, 0.005, 0.022), vec3<f32>(0.020, 0.012, 0.070), exp(-max(y, 0.0) * 2.6));
    c += magenta * 0.030 * exp(-abs(y) * 14.0);
    let m = acos(clamp(dot(rd, MOON), -1.0, 1.0));
    let edge = max(m - 0.29, 0.0);
    c += red * (0.20 * exp(-edge * 9.0) + 0.022 * exp(-edge * 1.9));
    var clear = 1.0;
    // Heavy clouds in two decks overhead, rimmed by the moon.
    // The clouds move with the land; moon and horizon stay.
    let own = sky_warp(rd, 1.0);
    if y > -0.02 {
        for (var k = 1; k >= 0; k--) {
            let h = 900.0 + 900.0 * f32(k);
            let t = h / (own.y + 0.10);
            let p = vec3<f32>(own.x * t + ph * (14.0 - 5.0 * f32(k)), h * 1.7, own.z * t) / 5200.0;
            let w = n3(p * 0.6 + 0.3).rgb - 0.5;
            let q = p * vec3<f32>(1.0, 1.0, 1.35) + w * 0.13;
            let s = n3(q);
            let f = n3(q * 3.3 + w * 0.2);
            let ff = n3(q * 8.7);
            let d = s.r * 0.85 + s.g * 0.25 + (f.g - 0.4) * 0.30 + (ff.g - 0.4) * 0.09;
            let l = normalize(vec3<f32>(MOON.x, 0.0, MOON.z) - vec3<f32>(rd.x, 0.0, rd.z) * 0.6) * 0.016;
            let s2 = n3(q + l);
            let f2 = n3((q + l * 0.35) * 3.3 + w * 0.2);
            let d2 = s2.r * 0.85 + s2.g * 0.25 + (f2.g - 0.4) * 0.30 + (ff.g - 0.4) * 0.09;
            let cover = smoothstep(0.60, 0.76, d);
            let rim = clamp((d - d2) * 5.0 + 0.12, 0.0, 1.0);
            let thin = cover * (1.0 - smoothstep(0.66, 0.86, d));
            var cloud = violet * (0.018 + 0.16 * rim * rim) + vec3<f32>(0.002, 0.003, 0.010);
            cloud += red * (rim * rim * 0.9 + thin * 0.55) * (0.60 * exp(-edge * 4.2) + 0.018);
            cloud += magenta * 0.030 * exp(-y * 7.0) * (0.2 + rim);
            let a = cover * smoothstep(-0.02, 0.06, y);
            c = mix(c, cloud, a);
            clear *= 1.0 - a * 0.97;
        }
    }
    // Below: a dark sea of cloud with a neon city somewhere under it.
    if y < 0.0 {
        let sea = cloud_sea(rd, 300.0, 240.0, 1500.0, 0.09, normalize(vec3<f32>(MOON.x, 0.25, MOON.z)), vec2<f32>(ph * 9.0, ph * 3.0), jitter(v.pos.xy));
        let p = rd * min(sea.w, 6000.0);
        let tp = vec3<f32>(p.x + ph * 9.0, 0.0, p.z + ph * 3.0);
        let town = n3(tp / 2900.0);
        let block = n3(tp / 520.0 + 0.4);
        let glow = mix(cyan, magenta, smoothstep(0.42, 0.58, town.r * 0.6 + block.r * 0.4));
        let beat = 0.75 + 0.35 * F.world2.w;
        var cloud = red * sq(sea.x) * 0.16 * exp(-edge * 1.2) + violet * sq(sea.x) * 0.12 + vec3<f32>(0.003, 0.003, 0.012);
        cloud += glow * sea.y * smoothstep(0.42, 0.78, town.b * 0.65 + block.g * 0.45) * 0.26 * beat;
        let deep = glow * 0.15 * smoothstep(0.40, 0.75, town.b * 0.6 + block.g * 0.5) * beat + vec3<f32>(0.004, 0.003, 0.016);
        let below = mix(deep, cloud, sea.z);
        let air = vec3<f32>(0.020, 0.012, 0.070) + magenta * 0.030 + red * (0.20 * exp(-edge * 9.0) + 0.022 * exp(-edge * 1.9));
        c = mix(air, below, select(0.0, exp(-sea.w / 5200.0), sea.w < 9e5));
        clear = 0.0;
    }
    return sky_out(KOI, sky_answer(c, rd, own, one_way(0.08), 0.75 * smoothstep(0.0, 0.2, y)), clear);
}

// --- the swim ---
struct Swimmer {
    a: f32,      // where its nose is on the loop
    scale: f32,
    wide: f32,   // size of the loop
    centre: vec3<f32>,
    dir: f32,
    beat: f32,   // phase of the tail
}
const COLOSSUS: f32 = 2.0; // the great one is 140 m long
fn swimmer(i: u32) -> Swimmer {
    let ph = phase();
    if i == 0u {
        return Swimmer(ph * 0.165 + 2.2, COLOSSUS, 1.0 + 1.6 * (1.0 - reveal()), vec3<f32>(0.0, 0.0, -156.0), 1.0, ph * 1.15);
    }
    let h = seed3(i, 40u);
    let s = 0.22 + 0.34 * h.x;
    let low = select(1.0, -1.0, i % 2u == 0u);
    return Swimmer(ph * (0.05 + 0.05 * h.y) + h.z * TAU, s, 1.7 + 1.5 * h.y, vec3<f32>(0.0, select(5.0 + 60.0 * h.z, -150.0 - 60.0 * h.z, low < 0.0), -156.0), low, ph * (1.7 + h.x) + h.y * 9.0);
}
// The loop: a leaning ring beyond the altar end. The near side passes close behind and above the apse and fills
// the view, the far side crosses the moon, so it is in sight from the nave all the way round. Fins, tail and
// sway included, the great one keeps clear of the church.
fn loop_at(s: Swimmer, a: f32) -> vec3<f32> {
    let up = 76.0 - 4.0 * cos(a) + 6.0 * sin(2.0 * a + 0.6);
    let p = vec3<f32>(76.0 * sin(a) * s.dir, up, 48.0 * cos(a));
    return s.centre + p * vec3<f32>(s.wide, mix(1.0, s.wide, 0.3), s.wide);
}
fn loop_speed(s: Swimmer, a: f32) -> f32 {
    return length(vec3<f32>(76.0 * cos(a), 4.0 * sin(a) + 12.0 * cos(2.0 * a + 0.6), 48.0 * sin(a))) * s.wide;
}
// Spine point z metres behind the nose (at the fish's own size), without and with the tail's beat.
fn spine(s: Swimmer, z: f32) -> vec3<f32> {
    let d = z * s.scale;
    let a1 = s.a - 0.25 * d / loop_speed(s, s.a);
    let a2 = s.a - 0.5 * d / loop_speed(s, a1);
    return loop_at(s, s.a - d / loop_speed(s, a2));
}
fn sway(s: Swimmer, z: f32) -> f32 {
    let k = clamp(z / 54.0, -0.2, 1.6);
    return (0.25 + 3.4 * k * k) * sin(z * 0.085 - s.beat) + 0.35 * sin(s.beat);
}
struct Bones {
    p: vec3<f32>,
    x: vec3<f32>,
    y: vec3<f32>,
    z: vec3<f32>, // towards the tail
}
fn bones(s: Swimmer, z: f32) -> Bones {
    let e = 1.2;
    let p0 = spine(s, z - e);
    let p1 = spine(s, z + e);
    var t = normalize(p1 - p0);
    let flat_x = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), t));
    // Lean into the turn.
    let far = normalize(spine(s, z + 14.0) - spine(s, z + 6.0));
    let lean = clamp(dot(far - t, flat_x) * 2.6, -0.75, 0.75);
    let x = normalize(flat_x + vec3<f32>(0.0, lean, 0.0));
    let slope = (sway(s, z + e) - sway(s, z - e)) / (2.0 * e);
    let p = 0.5 * (p0 + p1) + x * sway(s, z) * s.scale;
    t = normalize(t + x * slope);
    let xx = normalize(x - t * dot(x, t));
    return Bones(p, xx, cross(t, xx), t);
}

struct Skin {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) d: vec4<f32>,
    @location(3) rest: vec4<f32>, // resting place, part
    @location(4) @interpolate(flat) id: u32,
    @location(5) tail: vec3<f32>, // direction of the body here
    @location(6) k: f32,
}
struct Rest {
    @location(0) p: vec4<f32>,
    @location(1) n: vec4<f32>,
    @location(2) d: vec4<f32>,
}
// With reactive environments: higher waves, higher flight.
fn lift() -> f32 {
    return react() * 16.0 * F.land2.x;
}
fn swim(v: Rest, id: u32) -> Skin {
    let s = swimmer(id);
    var p = v.p.xyz;
    let ph = phase();
    var n = v.n.xyz;
    if v.p.w == 3.0 {
        // Veils: soft waves run out along the rays, more towards the tips.
        let t = v.d.y;
        let q = v.d.x;
        let a = s.beat * 1.15 - t * 3.4 - q * 2.2 + v.d.z * TAU;
        let amp = t * t * (1.6 + 1.7 * select(0.0, 1.0, v.n.w == 2.0)) + t * 0.35;
        p += n * amp * (sin(a) + 0.35 * sin(a * 2.3 + q * 6.0));
        n = normalize(n + normalize(p - vec3<f32>(0.0, 0.0, p.z) + 1e-3) * -amp * 0.22 * cos(a));
        // Pectorals row slowly.
        if v.n.w == 1.0 {
            p.y += t * 2.4 * sin(s.beat * 0.5 + v.p.z * 0.05);
        }
    } else if v.p.w == 2.0 {
        let t = v.d.x;
        p += vec3<f32>(sin(ph * 1.3 + v.d.y * 9.0 - t * 4.0), cos(ph * 1.1 + v.d.y * 7.0 - t * 3.0), 0.0) * t * t * 1.2;
    } else if p.z < 13.0 {
        // The gills breathe.
        p *= vec3<f32>(vec2<f32>(1.0 + 0.012 * smoothstep(7.0, 12.0, p.z) * sin(ph * 1.7)), 1.0);
    }
    // Pointed to where the body has bent to: far-out fins follow the spine where they are.
    let b = bones(s, p.z);
    var w = b.p + (b.x * p.x + b.y * p.y) * s.scale;
    if react() > 0.0 { w.y += lift(); }
    var o: Skin;
    o.p = w;
    o.n = b.x * n.x + b.y * n.y + b.z * n.z;
    o.d = v.d;
    o.rest = v.p;
    o.id = id;
    o.tail = b.z;
    o.k = v.n.w;
    o.pos = clip(w);
    return o;
}
@vertex
fn vs_koi(v: Rest) -> Skin {
    return swim(v, 0u);
}
@vertex
fn vs_koi_far(v: Rest, @builtin(instance_index) i: u32) -> Skin {
    return swim(v, i + 1u);
}
@vertex
fn vs_koi_fins(v: Rest) -> Skin {
    return swim(v, 0u);
}
@vertex
fn vs_koi_far_fins(v: Rest, @builtin(instance_index) i: u32) -> Skin {
    return swim(v, i + 1u);
}

fn neon_a() -> vec3<f32> {
    return tint(vec3<f32>(0.03, 0.62, 1.0), F.colors[0].rgb, 0.40);
}
fn neon_b() -> vec3<f32> {
    return tint(vec3<f32>(1.0, 0.05, 0.62), F.colors[1].rgb, 0.12);
}
// A line of light `x` away from zero, `w` wide, never thinner than a pixel (px = pixel size in x).
fn line_at(x: f32, w: f32, px: f32) -> f32 {
    let s = max(w, px * 0.75);
    return exp(-sq(x / s)) * w / s;
}
// The same for lines that repeat every unit: `x` from the nearest one; even grey where they are too fine.
fn lines_at(x: f32, w: f32, px: f32) -> f32 {
    return mix(line_at(x, w, px), w * 1.77, smoothstep(0.22, 0.55, px));
}
struct Lit {
    n: vec3<f32>,
    albedo: vec3<f32>,
    rough: f32,
    glow: vec3<f32>,
}
fn shade(l: Lit, p: vec3<f32>) -> vec3<f32> {
    let v = normalize(F.eye.xyz - p);
    let facing = max(dot(l.n, v), 0.0);
    let fresnel = falloff(facing, 4.0);
    let red = vec3<f32>(1.0, 0.07, 0.13);
    // Moon behind, neon below, violet air above.
    let moon = max(dot(l.n, MOON), 0.0);
    let wrap = max(dot(l.n, MOON) * 0.5 + 0.5, 0.0);
    var light = red * (moon * 0.75 + 0.10 * wrap) + vec3<f32>(0.13, 0.12, 0.34) * (0.55 + 0.45 * l.n.y);
    light += neon_a() * (0.30 + 0.25 * F.world2.w) * max(0.45 - 0.55 * l.n.y, 0.0);
    // A cool lamp from the church, so what faces the viewer reads.
    light += vec3<f32>(0.62, 0.68, 1.0) * 0.62 * facing;
    // Deep shade underneath and at grazing angles keeps the plates apart.
    let depth_c = 0.35 + 0.65 * smoothstep(-0.9, 0.5, l.n.y + 0.6 * facing);
    var c = l.albedo * light * depth_c * depth_c;
    let r = reflect(-v, l.n);
    let sky = around(r).rgb + around(normalize(r + vec3<f32>(0.12, 0.1, 0.0))).rgb;
    c += sky * 0.7 * mix(l.albedo * 1.6, vec3<f32>(1.0), fresnel) * (1.0 - l.rough * 0.6);
    let h = normalize(MOON + v);
    c += red * pow(max(dot(l.n, h), 0.0), mix(120.0, 18.0, l.rough)) * mix(3.0, 0.8, l.rough);
    let h2 = normalize(vec3<f32>(0.35, 0.75, 0.55) + v);
    c += vec3<f32>(0.55, 0.75, 1.0) * pow(max(dot(l.n, h2), 0.0), mix(90.0, 16.0, l.rough)) * mix(1.4, 0.35, l.rough);
    c += red * fresnel * 0.35 * wrap;
    return c + l.glow;
}

fn koi_skin(v: Skin) -> vec4<f32> {
    let cover = there(v.rest.xyz, v.pos.xy, solid(KOI), 1.0);
    if under(v.p) || cover < 0.1 {
        discard;
    }
    let ph = phase();
    let bass = F.world2.w;
    let treble = F.world3.x;
    let kick = F.world3.y;
    var n = normalize(v.n);
    let z = v.rest.z;
    let a = v.d.x;
    let side = abs(a);
    var l: Lit;
    // World directions along the body and round it.
    let along = normalize(v.tail - n * dot(v.tail, n));
    let round = cross(n, along);
    let pz = fwidth(z);
    if v.rest.w == 1.0 {
        // The eye: a black pupil in a burning red ring, set in steel.
        let q = v.d.xyz;
        let r = length(q.xy) / 0.92;
        let w = atan2(q.y, q.x);
        let pr = fwidth(r);
        let pupil = 0.27 + 0.06 * bass;
        let iris = smoothstep(pupil - pr, pupil + pr, r) * (1.0 - smoothstep(0.60 - pr, 0.60 + pr, r));
        let rays = 0.45 + 0.75 * noise3(vec3<f32>(cos(w) * 7.0, sin(w) * 7.0, r * 3.0));
        let ring = line_at(r - pupil - 0.03, 0.025, pr) + line_at(r - 0.60, 0.030, pr);
        let socket = smoothstep(0.70, 0.74, r) * (0.35 + 0.65 * smoothstep(0.03, 0.09, abs(r - 0.86)));
        l.n = n;
        l.albedo = mix(vec3<f32>(0.004), vec3<f32>(0.42, 0.40, 0.60), socket);
        l.rough = select(0.10, 0.4, r > 0.72);
        let hot = mix(vec3<f32>(1.0, 0.012, 0.05), vec3<f32>(1.0, 0.16, 0.10), smoothstep(0.62, 0.30, r));
        l.glow = hot * iris * rays * (2.0 + 1.6 * bass) + (hot + 0.25) * ring * (2.6 + 2.0 * kick);
        l.glow += neon_a() * line_at(r - 0.97, 0.03, pr) * (0.8 + bass);
        return vec4<f32>(shade(l, v.p), cover);
    }
    if v.rest.w == 2.0 {
        l.n = n;
        l.albedo = vec3<f32>(0.20, 0.18, 0.32);
        l.rough = 1.0;
        l.glow = mix(neon_b(), neon_a(), v.d.x) * (0.15 + 1.5 * v.d.x * v.d.x) * (0.7 + 0.8 * bass);
        return vec4<f32>(shade(l, v.p), cover);
    }
    let gill = v.k; // the edge of its cover, m
    let patch_n = n3(vec3<f32>(a * 0.10 + 0.2, z * 0.011, 0.37));
    let markings = smoothstep(0.52, 0.58, patch_n.r + 0.10 * (patch_n.g - 0.4) + 0.10 * cos(a));
    let steel = vec3<f32>(0.090, 0.085, 0.185);
    let bright = vec3<f32>(0.52, 0.50, 0.72);
    let ink = vec3<f32>(0.006, 0.005, 0.016);
    let crimson = vec3<f32>(0.62, 0.025, 0.10);
    var glow = vec3<f32>(0.0);
    let pulse = pow(0.5001 + 0.5 * sin(z * 0.19 - ph * 3.2), 5.0); // light running to the tail
    let pm = max(pz, fwidth(side * v.d.z)); // m per pixel at the fish's own size
    if z > gill {
        let u = v.d.y;
        let ridge = 0.34 + 0.05 * sin(z * 0.5);       // armour along the back
        let keel = 2.36 - 0.05 * sin(z * 0.5);        // and under the belly
        let back = side < ridge;
        if back || side > keel {
            // Chevron plates, one behind the other.
            let across = select((PI - side) * v.d.z, side * v.d.z, back);
            let wide = select((PI - keel) * v.d.z, ridge * v.d.z, back);
            let pitch = select(2.3, 1.7, back);
            let x = (z - select(0.55, -0.35, back) * across) / pitch;
            let f = fract(x);
            let h = hash11(floor(x) + 3.0);
            let e = f * pitch;                         // m from the plate's front edge
            let gap = min(e, pitch - e);
            let border = wide - across;
            let fine = 1.0 - smoothstep(0.15, 0.6, pm);
            let bev = smoothstep(0.34, 0.08, min(gap, border));
            n = normalize(n - along * (f - 0.4) * 0.55 * fine + along * sign(f - 0.5) * bev * 0.6 * step(gap, border) * fine);
            l.albedo = mix(steel * 1.2, bright, 0.25 + 0.75 * f) * (0.75 + 0.4 * h);
            l.albedo = mix(l.albedo, crimson * (0.5 + 0.6 * f), step(0.66, h) * select(0.35, 1.0, back));
            l.albedo = mix(l.albedo, ink, max(smoothstep(0.15, 0.09, gap), smoothstep(0.16, 0.10, border)) * mix(0.35, 1.0, fine));
            let seam = line_at(gap, 0.050, pm) + 0.8 * line_at(border, 0.050, pm);
            glow += mix(neon_b(), neon_a(), select(0.75, 0.0, back)) * seam * (0.55 + 1.1 * bass + 2.0 * pulse * bass);
            // A stud in every other plate.
            let stud = length(vec2<f32>(e - pitch * 0.52, across - wide * 0.45));
            glow += neon_a() * smoothstep(0.17 + pm, 0.12, stud) * step(0.5, fract(floor(x) * 0.5)) * (0.4 + 1.6 * pulse) * fine;
            l.rough = 0.30;
        } else {
            // Overlapping scales. Rows are half a unit apart, every other one shifted.
            let w = a / TAU * 28.0;
            let i0 = floor(u * 2.0);
            var top = vec2<f32>(0.0);
            var id = vec2<f32>(0.0);
            var edge = 0.0;
            for (var k = -1; k <= 2; k++) {
                let row = i0 + f32(k) - 1.0;
                let shift = 0.5 * (row - 2.0 * floor(row * 0.5));
                let c = floor(w - shift) + 0.5 + shift;
                let q = vec2<f32>(u - row * 0.5, w - c);
                let d = 0.80 - length(q * vec2<f32>(1.0, 1.12));
                if d > 0.0 {
                    top = q;
                    id = vec2<f32>(row, c - 28.0 * floor(c / 28.0));
                    edge = d;
                    break;
                }
            }
            let h = hash21(id + 3.7);
            let h2 = hash21(id * 1.7 + 11.0);
            let pu = max(fwidth(u), fwidth(w));
            let fine = 1.0 - smoothstep(0.12, 0.50, pu); // individual scales can be seen
            // Each plate lifts towards its free edge; a bevel at the rim, a ridge along the middle.
            let r = max(length(top), 0.05);
            let out = top / r;
            let bevel = smoothstep(0.20, 0.09, edge) * smoothstep(0.05, 0.09, edge);
            var tilt = -0.42 * along * smoothstep(-0.1, 0.7, top.x) + (h2 - 0.5) * 0.20 * round;
            tilt += (along * out.x + round * out.y) * bevel * 0.9;
            tilt += round * sign(top.y) * smoothstep(0.02, 0.10, abs(top.y)) * 0.22;
            n = normalize(n + tilt * fine);
            // Dark where it comes out from under the next one, pale at its lip, then a black gap.
            let lip = smoothstep(0.60, 0.10, edge);
            let red = markings * smoothstep(0.50, 0.56, patch_n.b);
            var plate = mix(steel * 0.35, bright, sq(lip) * lip) * (0.75 + 0.45 * h);
            plate = mix(plate, crimson * (0.25 + 1.1 * lip) * (0.7 + 0.5 * h), red);
            plate = mix(plate, ink, smoothstep(0.075, 0.045, edge));
            l.albedo = mix(mix(steel, bright, 0.38) * mix(vec3<f32>(1.0), crimson * 2.0, red), plate, fine);
            // The gaps glow, and the treble makes single scales flicker in waves.
            let rim = line_at(edge - 0.020, 0.022, pu) * mix(0.45, 1.0, fine);
            let hue = mix(neon_a(), neon_b(), smoothstep(-0.3, 0.6, cos(a) + 0.5 * sin(z * 0.12)));
            glow += hue * rim * (0.40 + 0.9 * bass + 2.2 * pulse * (0.35 + 0.65 * bass));
            let wave = sin(id.x * 0.32 - ph * 6.0 + h * 2.0) * sin(id.y * 0.7 + ph * 1.7);
            let lit = smoothstep(0.86 - 0.35 * treble, 1.0, h2 * 0.65 + 0.35 * wave + 0.15 * treble);
            glow += hue * lit * treble * (0.15 + 0.9 * lip) * mix(0.4, 1.0, fine);
            // A cable along its side, in a dark channel.
            let lx = (side - 1.62) * v.d.z;
            let channel = smoothstep(0.42 + pm, 0.34, abs(lx));
            l.albedo = mix(l.albedo, ink * 2.0, channel);
            let beads = 0.35 + 0.65 * smoothstep(0.40, 0.25, abs(fract(z * 0.55 - ph * 0.8) - 0.5));
            glow += neon_a() * line_at(lx, 0.10, pm) * beads * (1.6 + 2.4 * bass + 2.0 * kick * pulse);
            glow += neon_b() * line_at(abs(lx) - 0.38, 0.035, pm) * 0.7;
            l.rough = 0.36 - 0.12 * markings;
        }
        // Under the gill cover it is dark, with a glowing edge.
        let g = z - gill;
        l.albedo *= smoothstep(0.0, 1.1, g) * 0.8 + 0.2;
        glow += neon_a() * exp(-g * 2.6) * (0.5 + 1.6 * bass);
    } else {
        // Head: big armour plates, outlined in black with a lit core.
        let q = vec2<f32>(z, side * 3.3);
        let pq = max(pz, fwidth(q.y));
        let from_eye = vec2<f32>(z - 5.3, (side - 1.16) * 3.4);
        let re = length(from_eye);
        let ae = atan2(from_eye.y, from_eye.x);
        let open = smoothstep(1.9, 2.3, re);
        // Distance to the nearest seam, and which plate this is.
        let arc1 = z - (gill - 2.9) + 0.05 * sq(q.y - 5.6);
        let arc2 = z - (gill - 1.3) + 0.03 * sq(q.y - 5.2);
        let crown = q.y - 1.15 - 0.45 * sin(z * 0.42);
        let cheek = q.y - 6.0 - 0.09 * sq(z - 6.0);
        let jaw = q.y - 8.2 + 0.20 * z;
        let brow = q.y - 2.6 + 0.10 * (z - 5.0);
        let on1 = step(1.3, q.y);
        let on2 = step(0.0, arc1);
        var d = gill - z - 0.30;
        d = min(d, mix(9.0, abs(arc1), on1));
        d = min(d, mix(9.0, abs(arc2), on1 * step(3.6, q.y)));
        d = min(d, abs(crown));
        d = min(d, mix(9.0, abs(cheek), (1.0 - on2) * open));
        d = min(d, abs(jaw));
        d = min(d, mix(9.0, abs(brow), (1.0 - on2) * step(7.0, z)));
        d = min(d, abs(re - 2.10));
        let plate_id = on2 * 1.0 + step(0.0, arc2) * 2.0 + step(0.0, crown) * 4.0 + step(0.0, cheek) * 8.0 + step(0.0, jaw) * 16.0 + step(re, 2.10) * 32.0;
        let h = hash11(plate_id * 1.37 + 0.7);
        l.albedo = mix(steel * 1.5, bright * 1.05, 0.35 + 0.65 * h) * (0.72 + 0.28 * smoothstep(0.1, 1.2, d));
        l.albedo = mix(l.albedo, crimson, select(0.0, 0.9, crown < 0.0 && z > 2.2));
        // Panel cuts and rivets on the plates.
        let cut = abs(fract(z * 0.62 + 0.18 * q.y + h) - 0.5) / 0.62;
        let cuts = step(0.45, h) * smoothstep(0.050 + pz, 0.030, cut) * smoothstep(0.35, 0.6, d) * (1.0 - smoothstep(0.05, 0.2, pz));
        l.albedo = mix(l.albedo, ink, cuts * 0.8);
        let rivet = length(fract(vec2<f32>(z, q.y) * 0.9) - 0.5) / 0.9;
        glow += neon_a() * smoothstep(0.10 + pz, 0.06, rivet) * step(0.80, hash21(floor(vec2<f32>(z, q.y) * 0.9))) * smoothstep(0.3, 0.5, d) * 0.9;
        l.albedo = mix(l.albedo, ink, smoothstep(0.17 + pq * 0.5, 0.11, d));
        n = normalize(n + along * smoothstep(0.42, 0.16, d) * 0.35 + (round * (h - 0.5) + along * (hash11(plate_id + 4.0) - 0.5)) * 0.35);
        l.rough = 0.16 + 0.22 * h;
        let runs = pow(0.5001 + 0.5 * sin(z * 0.9 + q.y * 0.5 - ph * 4.0), 4.0);
        glow += mix(neon_a(), neon_b(), step(5.0, q.y + z * 0.25) * step(q.y, 7.4)) * line_at(d, 0.050, pq) * (0.9 + 1.3 * bass + 2.2 * runs * bass);
        // Dark mouth with fire behind it.
        let mouth = exp(-sq((side - 1.75) / 0.12)) * smoothstep(2.6, 0.6, z);
        l.albedo *= 1.0 - 0.9 * mouth;
        glow += vec3<f32>(1.0, 0.10, 0.25) * mouth * 0.6;
    }
    l.n = n;
    l.glow = glow * 1.15;
    return vec4<f32>(shade(l, v.p), cover);
}
fn koi_air(c: vec3<f32>, p: vec3<f32>) -> vec3<f32> {
    let d = p - F.eye.xyz;
    let far = 1.0 - exp(-length(d) / 900.0);
    return mix(c * F.world.w, around(normalize(d)).rgb, far);
}
@fragment
fn fs_koi(v: Skin) -> @location(0) vec4<f32> {
    let c = koi_skin(v);
    return vec4<f32>(koi_air(c.rgb, v.p), c.a);
}
@fragment
fn fs_koi_far(v: Skin) -> @location(0) vec4<f32> {
    let c = koi_skin(v);
    return vec4<f32>(koi_air(c.rgb, v.p), c.a);
}

fn fin_light(v: Skin) -> vec4<f32> {
    if under(v.p) {
        discard;
    }
    let q = v.d.x;
    let t = v.d.y;
    let bass = F.world2.w;
    let rays = select(17.0, 40.0, v.k == 2.0);
    let x = q * rays + 0.25 * sin(t * 7.0 + q * 20.0) * t;
    let px = fwidth(x);
    // Rays that split towards the tips.
    let ray = lines_at(abs(fract(x) - 0.5), 0.075, px);
    let half_ray = lines_at(abs(fract(x + 0.5) - 0.5), 0.045, px) * smoothstep(0.35, 0.6, t);
    let bars = lines_at(abs(fract(t * 9.0 - 0.6 * sq(q - 0.5)) - 0.5), 0.05, fwidth(t * 9.0)) * 0.35;
    let torn = n3(vec3<f32>(q * 1.7, t * 0.35, v.d.z)).r;
    let edge = 1.0 - smoothstep(0.90, 1.0, t + (torn - 0.5) * 0.22);
    let sides = smoothstep(0.0, 0.015, q) * smoothstep(1.0, 0.985, q);
    let view = normalize(F.eye.xyz - v.p);
    let n = normalize(v.n);
    let grazing = falloff(abs(dot(n, view)), 2.0);
    let run = pow(0.5001 + 0.5 * sin(t * 5.0 - phase() * 3.2 + q * 3.0), 4.0);
    let hue = mix(neon_a(), neon_b(), smoothstep(0.15, 0.95, t + 0.25 * sin(q * 5.0)));
    let back = pow(max(dot(-view, MOON), 0.0), 3.0);
    var c = hue * (ray + half_ray + bars) * (0.16 + 0.40 * bass + 1.0 * run * (0.3 + bass));
    let skin_c = mix(vec3<f32>(0.10, 0.08, 0.22), vec3<f32>(0.20, 0.03, 0.12), t);
    let cover = (0.42 - 0.22 * t + 0.35 * grazing) * edge;
    c += skin_c * cover * (0.35 + 1.0 * grazing) + vec3<f32>(1.0, 0.06, 0.13) * back * 0.18 * cover;
    c += hue * smoothstep(0.82, 0.97, t + (torn - 0.5) * 0.22) * edge * 0.28;
    c += hue * (1.0 - sides) * 0.8 * edge;
    return vec4<f32>(c * edge * F.world.w, cover) * solid(KOI);
}
@fragment
fn fs_koi_fins(v: Skin) -> @location(0) vec4<f32> {
    return fin_light(v);
}
@fragment
fn fs_koi_far_fins(v: Skin) -> @location(0) vec4<f32> {
    let k = exp(-distance(v.p, F.eye.xyz) / 900.0);
    return fin_light(v) * k;
}

// --- ribbons of light round it ---
struct RayV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec4<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
    @location(2) p: vec3<f32>,
}
const RIB: u32 = 170u;
fn ribbon(s: Swimmer, i: u32, k: f32) -> vec3<f32> {
    let band = i / 6u;
    let strand = f32(i % 6u);
    let f = f32(band);
    let ph = phase();
    let z = mix(-16.0, 84.0, k);
    let b = bones(s, clamp(z, -20.0, 90.0));
    let turn = z * (0.10 + 0.022 * f) * select(1.0, -1.0, band == 1u) - ph * (1.1 + 0.2 * f) + f * 2.2 + strand * 0.045;
    let body = 5.6 * smoothstep(-16.0, 12.0, z) * smoothstep(90.0, 20.0, z);
    let r = body + 3.2 + 4.2 * (0.5 + 0.5 * sin(z * 0.06 + f * 2.0 - ph * 0.5)) + strand * 0.30 * sin(z * 0.13 + ph + f)
        + 0.8 * F.world3.y * sin(z * 0.4);
    return b.p + (b.x * cos(turn) * 0.9 + b.y * sin(turn) * 1.12) * r * s.scale;
}
@vertex
fn vs_ribbons(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> RayV {
    let s = swimmer(0u);
    let k = f32(v / 6u) / f32(RIB);
    var a = ribbon(s, i, k);
    var b = ribbon(s, i, k + 1.0 / f32(RIB));
    if react() > 0.0 {
        a.y += lift();
        b.y += lift();
    }
    let main_strand = i % 6u == 2u;
    let bm = beam(a, b, select(0.07, 0.26, main_strand), 0.55, v);
    let ends = smoothstep(0.0, 0.25, k) * smoothstep(1.0, 0.55, k);
    let run = 0.30 + 1.5 * pow(0.5001 + 0.5 * sin(k * 19.0 - phase() * 4.0 + f32(i / 6u) * 2.0), 3.0) * (0.35 + F.world2.w);
    let c = mix(neon_a(), neon_b(), select(0.0, 0.85, i / 6u == 2u));
    let g = bm.gain * ends * run * select(0.40, 1.5, main_strand) * solid(KOI) * F.world.w;
    return RayV(bm.pos, bm.q, c * g, a);
}
@fragment
fn fs_ribbons(v: RayV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    let l = beam_light(v.q);
    return vec4<f32>(mix(v.c, vec3<f32>(luminance(v.c)) * 1.2, 0.25 * smoothstep(0.7, 1.0, l)) * l, 0.0);
}

// --- lightning on the snare ---
const BOLT: u32 = 72u;
fn jag(s: u32, k: f32, rough: f32) -> vec3<f32> {
    var o = vec3<f32>(0.0);
    var amp = rough;
    var n = 3.0;
    for (var i = 0u; i < 4u; i++) {
        let x = k * n;
        let c = u32(x);
        o += mix(seed3(s + c, 50u + i * 7u), seed3(s + c + 1u, 50u + i * 7u), fract(x)) * 2.0 * amp - amp;
        n *= 2.3;
        amp *= 0.52;
    }
    return o * (1.0 - pow(abs(k * 2.0 - 1.0), 6.0));
}
@vertex
fn vs_bolts(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> RayV {
    let snare = F.world3.z;
    let power = pow(snare, 1.6);
    // Each arc: a hot core, its glow, and three thin branches.
    let arm = i % 5u;
    let sd = u32(F.world3.w) * 97u + (i / 5u) * 1009u;
    if power < 0.01 {
        return RayV(NOWHERE, vec4<f32>(9.0), vec3<f32>(0.0), vec3<f32>(0.0));
    }
    let s = swimmer(0u);
    let h = seed3(sd, 0u);
    let g = seed3(sd, 3u);
    let b0 = bones(s, 2.0 + 44.0 * h.x);
    // Out of its back or flank, far up into the sky.
    let t0 = PI * (0.12 + 0.76 * g.x);
    let out = b0.x * cos(t0) + b0.y * sin(t0);
    let a = b0.p + out * 4.6 * s.scale;
    let aim = normalize(out + vec3<f32>(0.0, 0.45, 0.0) + b0.z * (h.y - 0.5) * 1.6 + (seed3(sd, 6u) - 0.5) * 0.7);
    var b = a + aim * (95.0 + 110.0 * g.y);
    let k0 = f32(v / 6u) / f32(BOLT);
    let k1 = k0 + 1.0 / f32(BOLT);
    let long = length(b - a);
    var from_p = a;
    var rough = long * 0.085;
    var js = sd;
    var width = 0.20;
    var gain = 6.5;
    var c = mix(neon_a(), vec3<f32>(0.85, 0.97, 1.0), 0.80);
    if arm == 1u {
        width = 1.5;
        gain = 0.55;
        c = neon_a();
    } else if arm > 1u {
        let at = 0.18 + 0.20 * f32(arm - 2u) + 0.12 * seed(sd, 10u + arm);
        from_p = mix(a, b, at) + jag(sd, at, rough);
        b = from_p + normalize(aim + (seed3(sd, 20u + arm * 3u) - 0.5) * 2.4) * long * (0.20 + 0.28 * seed(sd, 14u + arm));
        rough = length(b - from_p) * 0.11;
        js = sd + arm * 313u;
        width = 0.08;
        gain = 2.2;
        c = mix(neon_a(), vec3<f32>(1.0), 0.35);
    }
    var p0 = mix(from_p, b, k0) + jag(js, k0, rough);
    var p1 = mix(from_p, b, k1) + jag(js, k1, rough);
    if react() > 0.0 {
        p0.y += lift();
        p1.y += lift();
    }
    let bm = beam(p0, p1, width * (1.0 - 0.6 * k0), 0.6, v);
    let taper = 1.0 - sq(k0) * select(0.85, 1.0, arm > 1u);
    return RayV(bm.pos, bm.q, c * bm.gain * gain * power * taper * solid(KOI) * F.world.w, p0);
}
@fragment
fn fs_bolts(v: RayV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    return vec4<f32>(v.c * beam_light(v.q), 0.0);
}

// --- petals and embers in the air ---
struct PetalV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) c: vec4<f32>,
}
@vertex
fn vs_petals(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> PetalV {
    let h = seed3(i, 0u);
    let g = seed3(i, 3u);
    let ph = phase();
    let ember = i % 5u < 2u;
    let box_m = vec3<f32>(110.0, 60.0, 110.0);
    let fall = select(vec3<f32>(1.6, -1.5 - g.x, 0.8), vec3<f32>(0.8, 1.6 + 2.0 * g.x, 0.3), ember);
    let e = F.eye.xyz;
    var p = e + (fract(h + (fall * ph - e) / box_m) - 0.5) * box_m;
    p += vec3<f32>(sin(ph * 0.9 + g.y * 9.0), sin(ph * 1.3 + g.z * 9.0) * 0.4, cos(ph * 0.8 + g.x * 9.0)) * 0.9;
    let d = distance(p, e);
    let near = smoothstep(0.6, 2.5, d) * smoothstep(55.0, 40.0, d) * solid(KOI) * F.world.w;
    let k = corner(v);
    if ember {
        let s = sprite(p, 0.035, 0.7, v);
        let c = mix(vec3<f32>(1.0, 0.25, 0.05), neon_b(), g.z) * (1.2 + 1.5 * F.world2.w) * s.gain;
        return PetalV(s.pos, s.q.xy, vec4<f32>(c * near, 0.0));
    }
    // A tumbling leaf.
    let a = ph * (1.0 + g.x) + g.y * TAU;
    let b = ph * (0.7 + g.z) + g.x * TAU;
    let x = vec3<f32>(cos(a), sin(a) * sin(b), sin(a) * cos(b));
    let y = vec3<f32>(0.0, cos(b), -sin(b));
    let w = p + (x * k.x * 0.09 + y * k.y * 0.06) * (0.7 + g.y);
    let n = cross(x, y);
    let lit = 0.25 + 0.75 * abs(dot(n, MOON));
    let c = mix(vec3<f32>(1.0, 0.16, 0.45), vec3<f32>(1.0, 0.45, 0.65), g.z) * lit * 0.55;
    return PetalV(select(clip(w), NOWHERE, mirrored() && w.y < 0.0), k, vec4<f32>(c * near, near / max(F.world.w, 0.01)));
}
@fragment
fn fs_petals(v: PetalV) -> @location(0) vec4<f32> {
    let r = dot(v.q, v.q);
    if v.c.a == 0.0 {
        return vec4<f32>(v.c.rgb * exp(-r * 4.0) * max(1.0 - r, 0.0), 0.0);
    }
    let notch = smoothstep(0.0, 0.25, abs(v.q.y) + 0.9 - v.q.x);
    let a = smoothstep(1.0, 0.8, r) * notch;
    return vec4<f32>(v.c.rgb * a * (0.75 + 0.35 * v.q.x), v.c.a * a);
}
