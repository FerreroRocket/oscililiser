// World 3: a golden evening under teal aurora, on a plain of tall grass that dances.

const SUN: vec3<f32> = vec3<f32>(-0.2988, 0.0598, -0.9524);
const GROUND: f32 = -1.35;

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
// The show's colours in the evening's: `k` 0 = none .. 1 = nothing else, at about the same brightness.
fn evening(c: vec3<f32>, k: f32) -> vec3<f32> {
    if react() <= 0.0 { return c; }
    let t = vivid(0.0);
    let y = dot(c, vec3<f32>(0.30, 0.50, 0.20));
    return mix(shifted(c, one_way(0.07)), t * y / max(dot(t, vec3<f32>(0.30, 0.50, 0.20)), 0.25), k * react());
}
// An angle that turns at about `rate` radians per second of the land's travel, without a jump when that wraps
// (at 4096).
fn way(rate: f32) -> f32 {
    return TAU * fract(F.land2.y * round(rate * 651.9) / 4096.0);
}
// Where the curtains hang in one shape: (how near p is to one, 0..1; how high it stands there, 0..1).
// `p` = a point of the aurora's layer, zenith = 0, altar towards -y; `t` = half thickness.
fn hung(kind: f32, p: vec2<f32>, t: f32) -> vec2<f32> {
    let r = length(p);
    let th = atan2(p.x, -p.y + 1e-5);
    let note = band(abs(th) / PI);
    var d = 9.0;
    var high = 0.4;
    var bright = 1.0;
    if kind == CALM {
        // One slow ribbon, low over the altar.
        d = p.y + 2.3 + 0.45 * sin(p.x * 0.9 + way(0.21));
        high = 0.25 + 0.30 * note;
    } else if kind == SWELL {
        // Long waves that roll over from the altar to the door.
        let u = p.y * 0.42 + 0.30 * sin(p.x * 0.60 + way(0.35)) - way(0.42) / TAU;
        d = (fract(u) - 0.5) / 0.42;
        high = 0.35 + 0.45 * note;
    } else if kind == PEAKS {
        // An equaliser round the horizon: spikes, a band to each bearing.
        d = min(abs(r - 2.1), abs(r - 4.4));
        let tooth = unit(cos(th * 26.0));
        high = (0.15 + 1.05 * note) * (0.35 + 0.65 * tooth);
        bright = 0.10 + 1.25 * tooth * tooth;
    } else if kind == CANYON {
        // Two walls of light along the nave.
        d = abs(p.x) - 1.25 - 0.22 * sin(p.y * 0.9 + way(1.1));
        high = 0.55 + 0.55 * band(unit(sin(p.y * 0.7 + way(0.8))));
    } else if kind == RINGS_ {
        // Rings that open from the zenith.
        let u = r * 0.52 - way(0.55) / TAU;
        d = (fract(u) - 0.5) / 0.52;
        high = 0.25 + 0.45 * band(r / 6.0) + 0.15 * note;
    } else {
        // Three arms wind round the zenith.
        let u = (3.0 * th - 4.5 * log(r + 0.25) + way(0.6)) / TAU;
        d = (fract(u) - 0.5) * TAU * r / 5.4;
        high = (0.35 + 0.45 * band(r / 6.0)) * smoothstep(0.05, 0.6, r);
    }
    return vec2<f32>(exp(-sq(d / t)) * bright, clamp(high, 0.0, 1.0));
}
// What the sky's shape does on a broad scale, 0..1: clouds gather and glow there.
fn gathered(rd: vec3<f32>) -> f32 {
    let p = rd.xz / (max(rd.y, 0.0) + 0.16);
    var g = 0.0;
    if F.land.z < 1.0 {
        let a = hung(F.land.x, p, 0.55);
        g += (1.0 - F.land.z) * a.x * (0.35 + 0.65 * a.y);
    }
    if F.land.z > 0.0 {
        let b = hung(F.land.y, p, 0.55);
        g += F.land.z * b.x * (0.35 + 0.65 * b.y);
    }
    return g;
}
// The land's shocks reach the sky later: they open from the zenith once they are well away from the church.
fn front_at(rd: vec3<f32>) -> vec3<f32> {
    let r = length(rd.xz) / (max(rd.y, 0.0) + 0.16);
    return shocks(CHURCH.xz + vec2<f32>(120.0 + 60.0 * r, 0.0));
}
// The reactive aurora: the same march as below through curtains that stand where the land's shape wants them.
fn aurora_live(rd: vec3<f32>, dither: f32) -> vec3<f32> {
    let ph = phase();
    let n = select(select(30, 18, P.detail == 0u), 12, P.around == 1u);
    // Fewer steps want thicker curtains, as bright in all.
    let t = select(select(0.12, 0.16, P.detail == 0u), 0.24, P.around == 1u);
    let sh = front_at(rd);
    let base = rd.xz / (rd.y + 0.16) * (1.0 - 0.10 * sh.x);
    let w = n3(vec3<f32>(base * 0.055, ph * 0.006)).rgb - 0.5;
    let fold = w.xy * 1.1 + 0.05 * vec2<f32>(sin(base.y * 3.1 + ph * 1.3), cos(base.x * 2.7 - ph * 1.1)) * (0.5 + F.world3.x);
    let low = vivid(0.06 + sh.z);
    let mid = vivid(0.30 + sh.z);
    let high = vivid(0.56 + sh.z);
    var c = vec3<f32>(0.0);
    for (var i = 0; i < n; i++) {
        let h = (f32(i) + dither) / f32(n);
        let p = base * (1.0 + h * 1.5) + fold;
        var light = 0.0;
        var tall = 0.0;
        for (var k = 0; k < 2; k++) {
            let part = select(1.0 - F.land.z, F.land.z, k == 1);
            if part <= 0.0 { continue; }
            let a = hung(select(F.land.x, F.land.y, k == 1), p, t);
            let x = h / max(a.y, 0.05);
            let l = part * a.x * exp(-1.6 * x) * smoothstep(1.25, 0.75, x);
            light += l;
            tall += l * x;
        }
        if light < 0.002 { continue; }
        let x = clamp(tall / light, 0.0, 1.0);
        let rays = 0.62 * n3(vec3<f32>(p * 0.85, 0.7 + ph * 0.012)).b + 0.38 * n3(vec3<f32>(p * 2.6, 0.2 + ph * 0.02)).b;
        let col = mix(mix(low, mid, smoothstep(0.05, 0.40, x)), high, smoothstep(0.40, 0.95, x));
        c += col * light * smoothstep(0.0, 0.05, h) * (0.18 + 2.1 * sq(smoothstep(0.30, 0.70, rays)));
    }
    let loud = (0.45 + 0.75 * F.land2.w) * (0.75 + 0.35 * min(F.land2.x, 1.3));
    return c * 5.6 / f32(n) * (0.12 / t) * smoothstep(0.01, 0.16, rd.y) * loud * (1.0 + 1.1 * sh.y);
}
// How much the sky over a bearing answers the music: low notes behind the altar, high ones behind the visitor.
fn answer(rd: vec3<f32>) -> f32 {
    if react() <= 0.0 { return 0.0; }
    let b = band(abs(atan2(rd.x, -rd.z)) / PI);
    return react() * (0.4 + 0.6 * F.land2.w) * b;
}
fn aurora_light(rd: vec3<f32>, dither: f32) -> vec3<f32> {
    if rd.y < 0.02 {
        return vec3<f32>(0.0);
    }
    let ph = phase();
    let bass = F.world2.w;
    let treble = F.world3.x;
    let n = select(select(30, 18, P.detail == 0u), 12, P.around == 1u);
    let low = tint(vec3<f32>(0.03, 1.0, 0.62), F.colors[1].rgb, 0.25);
    let mid = tint(vec3<f32>(0.02, 0.78, 0.90), F.colors[0].rgb, 0.25);
    let high = tint(vec3<f32>(0.35, 0.16, 0.95), F.colors[2].rgb, 0.15);
    let base = rd.xz / (rd.y + 0.16);
    // One broad warp folds the curtains.
    let w = n3(vec3<f32>(base * 0.055, ph * 0.006)).rgb - 0.5;
    var c = vec3<f32>(0.0);
    for (var i = 0; i < n; i++) {
        let h = (f32(i) + dither) / f32(n);
        let p = base * (1.0 + h * 0.42);
        var q = p * 0.060 + w.xy * 0.20;
        q += 0.0035 * (0.4 + treble) * vec2<f32>(sin(p.y * 5.0 + ph * 2.3), cos(p.x * 4.0 - ph * 1.9));
        let f = n3(vec3<f32>(q, 0.31 + ph * 0.0045));
        // Curtains stand where the field crosses a value: thin, sharp at the hem, soft above.
        let sharp = mix(20.0, 9.0, h);
        let sheet = exp(-sq((f.r - 0.50) * sharp)) + 0.7 * exp(-sq((f.b - 0.56) * sharp));
        let rays = n3(vec3<f32>(q * 7.0, 0.7 + ph * 0.012)).b;
        let up = smoothstep(0.0, 0.05, h) * exp(-h * 2.7);
        let bands = 0.65 + 0.35 * sin(p.x * 1.1 + p.y * 0.8 - ph * 1.6) * (0.4 + bass);
        let col = mix(mix(low, mid, smoothstep(0.0, 0.35, h)), high, smoothstep(0.35, 0.95, h));
        c += col * sheet * up * (0.25 + 1.5 * sq(smoothstep(0.25, 0.75, rays))) * bands;
    }
    return c * 5.0 / f32(n) * smoothstep(0.02, 0.26, rd.y) * (0.26 + 0.20 * bass + 0.08 * F.world2.z);
}

fn dusk(rd: vec3<f32>) -> vec3<f32> {
    let c = dusk_at_rest(rd);
    if react() <= 0.0 { return c; }
    // Round the sun it stays warm.
    return evening(c, 0.92 * smoothstep(0.93, 0.35, dot(rd, SUN)));
}
fn dusk_at_rest(rd: vec3<f32>) -> vec3<f32> {
    let y = max(rd.y, 0.0);
    let toward = clamp(dot(normalize(vec3<f32>(rd.x, 0.0, rd.z) + vec3<f32>(1e-4)), normalize(vec3<f32>(SUN.x, 0.0, SUN.z))) * 0.5 + 0.5, 0.0, 1.0);
    let a = acos(clamp(dot(rd, SUN), -1.0, 1.0));
    var c = mix(vec3<f32>(0.045, 0.13, 0.17), vec3<f32>(0.003, 0.020, 0.040), smoothstep(0.0, 0.75, y));
    let gold = mix(vec3<f32>(0.42, 0.14, 0.12), vec3<f32>(1.0, 0.42, 0.10), sq(toward));
    c = mix(c, gold * (0.20 + 0.50 * toward * toward), exp(-y * mix(8.0, 3.6, toward)));
    c += vec3<f32>(1.0, 0.56, 0.20) * (0.75 * exp(-a * 8.0) + 0.16 * exp(-a * 2.4));
    return c;
}

@fragment
fn fs_sky(v: SkyV) -> @location(0) vec4<f32> {
    let rd = sky_ray(v);
    let ph = phase();
    var c = dusk(rd);
    let sun_a = acos(clamp(dot(rd, SUN), -1.0, 1.0));
    c += vec3<f32>(1.0, 0.80, 0.46) * 3.2 * exp(-sq(sun_a / 0.048)) + vec3<f32>(1.0, 0.7, 0.35) * 1.2 * exp(-sun_a * 26.0);
    let y = rd.y;
    var clear = smoothstep(0.25, 0.8, y) * 0.8;
    if y > -0.01 {
        let j = 0.5 + (jitter(v.pos.xy) - 0.5) * 0.8;
        if react() < 1.0 { c += aurora_light(rd, j) * (1.0 - react()); }
        var shape = 0.0;
        var front = vec3<f32>(0.0);
        if react() > 0.0 {
            shape = gathered(rd) * react();
            front = front_at(rd) * react();
            // Air lit by the curtains, and by the fronts that cross it.
            c = c * (1.0 - 0.45 * react() * smoothstep(0.10, 0.5, y)) + vivid(0.30) * shape * 0.05 * smoothstep(0.0, 0.2, y);
            c += vivid(0.15 + front.z) * front.y * 0.10 * smoothstep(0.0, 0.15, y);
            c += aurora_live(rd, j) * react();
        }
        let a = acos(clamp(dot(rd, SUN), -1.0, 1.0));
        let warm = exp(-a * 1.35);
        for (var k = 1; k >= 0; k--) {
            // High wisps, then broken cloud nearer the ground.
            let h = select(1500.0, 5200.0, k == 1);
            let t = h / (y + select(0.055, 0.10, k == 1));
            let tile = select(vec3<f32>(9000.0, 1.0, 5200.0), vec3<f32>(30000.0, 1.0, 11000.0), k == 1);
            let p = vec3<f32>(rd.x * t + ph * 9.0, 0.0, rd.z * t) / tile + vec3<f32>(0.1, 0.25 + 0.4 * f32(k), 0.6);
            let w = n3(p * 0.5).rgb - 0.5;
            let q = p + w * 0.10;
            let s = n3(q);
            let f = n3(q * 3.7 + w * 0.3);
            let ff = n3(q * 9.1);
            let d = s.r * 0.9 + s.g * 0.22 + (f.r - 0.5) * 0.34 + (ff.g - 0.4) * 0.09;
            let l = vec3<f32>(SUN.x, 0.0, SUN.z) * 0.012;
            let d2 = n3(q + l).r * 0.9 + s.g * 0.22 + (n3((q + l * 0.4) * 3.7 + w * 0.3).r - 0.5) * 0.34 + (ff.g - 0.4) * 0.09;
            // Clouds gather under the curtains, and roll as a front goes through.
            let cover = smoothstep(0.56, select(0.74, 0.86, k == 1), d + 0.10 * (shape - 0.30 * react()) + 0.05 * front.x) * select(1.0, 0.55, k == 1);
            let rim = clamp((d - d2) * 6.0 + 0.35, 0.0, 1.0);
            let thin = 1.0 - smoothstep(0.62, 0.90, d);
            let shade_c = mix(vec3<f32>(0.045, 0.060, 0.085), vec3<f32>(0.24, 0.095, 0.075), exp(-y * 4.0) * (0.4 + warm));
            let lit_c = mix(vec3<f32>(0.24, 0.105, 0.10), vec3<f32>(1.05, 0.48, 0.16), clamp(warm * 1.7, 0.0, 1.0));
            var cloud = mix(shade_c, lit_c, rim * (0.35 + 0.45 * thin));
            cloud += vec3<f32>(1.0, 0.55, 0.22) * thin * exp(-a * 4.0) * 0.8;
            cloud += vec3<f32>(0.006, 0.06, 0.055) * smoothstep(0.1, 0.5, y) * (0.3 + 0.4 * F.world2.w);
            if react() > 0.0 {
                cloud = evening(cloud, 0.85 * smoothstep(0.65, 0.25, warm));
                cloud *= 1.0 - 0.35 * react() * smoothstep(0.1, 0.5, y);
                cloud += vivid(0.12 + 0.2 * f32(k) + front.z) * (answer(rd) * shape * 0.22 + front.y * 0.25) * (0.35 + 0.65 * thin) * smoothstep(0.02, 0.2, y);
            }
            let fade = smoothstep(-0.005, select(0.09, 0.16, k == 1), y);
            c = mix(c, cloud, cover * fade * 0.92);
            clear *= 1.0 - cover * fade;
        }
    }
    // Haze where the plain ends.
    c = mix(c, dusk(normalize(vec3<f32>(rd.x, 0.012, rd.z))) * 0.92, exp(-abs(y) * 28.0) * 0.75);
    return sky_out(AURORA, c, clear);
}

// --- the plain ---
fn footprint(p: vec2<f32>) -> bool {
    return (abs(p.x) < 18.2 && p.y < 2.4 && p.y > -78.5) || (abs(p.x) < 21.4 && p.y < -40.8 && p.y > -56.2);
}
// The meadow comes up over the floor of the open church (`FloorShow::sink`): seen from the floor, that is
// the floor sinking into it, and rising out again.
fn sunk() -> f32 {
    return F.floor.x;
}
fn ground_y() -> f32 {
    return mix(GROUND, 0.07, sunk());
}
// Grass grows on the church's ground only when it is there; never through the altar's steps.
fn bare(p: vec2<f32>) -> bool {
    if !footprint(p) { return false; }
    return sunk() < 0.72 || (abs(p.x) < 6.0 && p.y < -59.5 && p.y > -73.0);
}
// The shapes of the reactive land, m. It never stands in the visitor's way: a clearing follows the eye through.
fn full(p: vec2<f32>) -> f32 {
    let d = distance(p, CHURCH.xz);
    // Calm, swell, peaks, canyon, rings, vortex: some are low by nature where they can be seen from the floor.
    var size = array<f32, 6>(1.0, 1.0, 1.75, 1.0, 1.55, 1.35);
    let k = mix(size[u32(clamp(F.land.x, 0.0, 5.0))], size[u32(clamp(F.land.y, 0.0, 5.0))], F.land.z);
    return (40.0 + 34.0 * smoothstep(80.0, 450.0, d)) * k;
}
fn swelling(p: vec2<f32>) -> f32 {
    let h = land_rise(p, full(p));
    if h <= 0.0 { return h; }
    let d = distance(p, F.eye.xz);
    let roof = max(F.eye.y - ground_y() - 1.8, 0.0) + 0.05 * d + 1.5 * max(d - 24.0, 0.0);
    let k = max(3.0 - abs(h - roof), 0.0) / 3.0;
    return max(min(h, roof) - 0.75 * k * k, 0.0);
}
// The light in the land: waves of it run with the shocks and climb the slopes, bands light the crests.
// `h` = swelling(p), `wind` = gust(p).x, `soft` 0..1 = too far to tell the lines apart.
fn veins(p: vec2<f32>, h: f32, wind: f32, soft: f32) -> vec3<f32> {
    if react() <= 0.0 { return vec3<f32>(0.0); }
    let q = p - CHURCH.xz;
    let x = h / full(p);
    let sh = shocks(p);
    let b = band(abs(atan2(q.x, -q.y)) / PI);
    let crest = sq(smoothstep(0.22, 0.95, x)) * (0.15 + 1.0 * b) * (0.75 + 1.0 * wind);
    let k = fract(h / 8.5 - way(1.885) / TAU + wind * 1.4) - 0.5;
    let line = mix(exp(-sq(k * 7.5)), 0.23, soft) * smoothstep(0.03, 0.16, x);
    // Streams of light in the wind, where the land lies flat.
    let stream = sq(smoothstep(0.02, 0.26, wind)) * (1.0 - smoothstep(0.05, 0.4, x));
    let k1 = F.land2.w * (0.80 * crest + (0.25 + 0.75 * b) * (0.62 * line + 0.35 * stream)) + sh.y * (0.35 + 0.65 * F.land2.w);
    let far = 1.0 - 0.8 * smoothstep(300.0, 1500.0, length(q));
    return vivid(0.55 * x + 0.35 * wind + sh.z) * k1 * far * react();
}
fn land(p: vec2<f32>) -> f32 {
    let h = land_at_rest(p);
    if react() <= 0.0 { return h; }
    return h + swelling(p);
}
fn land_at_rest(p: vec2<f32>) -> f32 {
    let d = distance(p, CHURCH.xz);
    let a = n3(vec3<f32>(p / 900.0, 0.13));
    let b = n3(vec3<f32>(p / 15000.0, 0.77));
    let b2 = n3(vec3<f32>(p / 26000.0, 0.21));
    let far = smoothstep(900.0, 5200.0, d);
    var h = (a.r - 0.5) * 34.0 * smoothstep(60.0, 700.0, d);
    // Hills round the edge, highest to the right of the altar; the west of the sun stays open.
    let right = smoothstep(-0.30, 0.7, dot(normalize(p - CHURCH.xz + vec2<f32>(0.01)), vec2<f32>(0.98, 0.20)));
    h += far * (0.06 + 1.0 * right) * (pow(max(b.r, 0.0), 2.0) * 1500.0 + (b2.a - 0.35) * 260.0 - 160.0);
    // Uneven on its way up, so that it takes the floor in patches.
    let s = sunk();
    let lumps = (n3(vec3<f32>(p / 21.0, 0.37)).g - 0.75) * 1.5 * s * (1.0 - s) * 2.0;
    return ground_y() + max(h, -14.0) + min(lumps, 0.0);
}
// The dance: fronts that spread from the church on every kick, and slow swells with the bass.
fn dance(p: vec2<f32>) -> vec2<f32> {
    let d = distance(p, CHURCH.xz);
    let kick = F.world3.y;
    let front = 24.0 + 150.0 * falloff(kick, 1.15);
    let ring = kick * exp(-sq((d - front) / mix(16.0, 6.0, kick)));
    let swell = (0.5 + 0.5 * sin(d * 0.085 - phase() * 2.2)) * F.world2.w;
    return vec2<f32>(ring, swell);
}
fn gust(p: vec2<f32>) -> vec3<f32> {
    let ph = phase();
    return n3(vec3<f32>((p + vec2<f32>(ph * 5.0, ph * 2.6)) / 95.0, 0.2 + ph * 0.01)).rgb - 0.5;
}
fn air(c: vec3<f32>, p: vec3<f32>) -> vec3<f32> {
    let d = p - F.eye.xyz;
    let l = length(d);
    let r = d / l;
    let k = 1.0 - exp(-pow(l / 2100.0, 0.85));
    return mix(c, dusk(normalize(vec3<f32>(r.x, max(r.y, 0.0) * 0.4 + 0.012, r.z))) * vec3<f32>(0.62, 0.60, 0.66), k);
}

struct LandV {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
}
const RINGS: u32 = 72u;
const SPOKES: u32 = 144u;
// A finer net for the moving land, evenly fine up to 300 m, in wedges (12 cells across, 240 outwards: WEDGE in
// world.rs) round the church. It stands in for the other one.
@vertex
fn vs_land_live(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> LandV {
    if mirrored() {
        return LandV(NOWHERE, vec3<f32>(0.0));
    }
    let wedges = array<u32, 3>(20u, 26u, 32u)[min(P.detail, 2u)];
    let a = f32((i * 12u + v % 13u) % (wedges * 12u)) / f32(wedges * 12u) * TAU;
    let ring = f32(v / 13u);
    let r = select(300.0 * exp((ring - 150.0) * 0.0378), ring * 2.0, ring < 150.0);
    let xz = CHURCH.xz + vec2<f32>(sin(a), cos(a)) * r;
    let p = vec3<f32>(xz.x, land(xz), xz.y);
    return LandV(clip(p), p);
}
@fragment
fn fs_land_live(v: LandV) -> @location(0) vec4<f32> {
    return land_light(v);
}
@vertex
fn vs_land(@builtin(vertex_index) v: u32) -> LandV {
    if react() > 0.0 {
        return LandV(NOWHERE, vec3<f32>(0.0));
    }
    let q = v / 6u;
    let c = corner(v) * 0.5 + 0.5;
    let ring = f32(q / SPOKES) + c.y;
    let a = (f32(q % SPOKES) + c.x) / f32(SPOKES) * TAU;
    let r = 9000.0 * pow(ring / f32(RINGS), 3.2);
    let xz = CHURCH.xz + vec2<f32>(sin(a), cos(a)) * r;
    let p = vec3<f32>(xz.x, land(xz), xz.y);
    if mirrored() {
        return LandV(NOWHERE, p);
    }
    return LandV(clip(p), p);
}
@fragment
fn fs_land(v: LandV) -> @location(0) vec4<f32> {
    return land_light(v);
}
fn land_light(v: LandV) -> vec4<f32> {
    let cover = there(v.p, v.pos.xy, solid(AURORA), 0.5);
    if cover < 0.1 {
        discard;
    }
    let l = distance(v.p, F.eye.xyz);
    let px = l / px_per_m(1.0);
    let e = 4.0 + l * 0.012;
    let h0 = land_at_rest(v.p.xz);
    var slope = vec2<f32>(h0 - land_at_rest(v.p.xz + vec2<f32>(e, 0.0)), h0 - land_at_rest(v.p.xz + vec2<f32>(0.0, e)));
    var lift = 0.0;
    if react() > 0.0 {
        lift = swelling(v.p.xz);
        slope += lift - vec2<f32>(swelling(v.p.xz + vec2<f32>(e, 0.0)), swelling(v.p.xz + vec2<f32>(0.0, e)));
    }
    let n = normalize(vec3<f32>(slope.x, e, slope.y));
    let a = n3(vec3<f32>(v.p.xz / 210.0, 0.4));
    let b = n3(vec3<f32>(v.p.xz / 23.0, 0.1));
    let f = mix(n3(vec3<f32>(v.p.xz / vec2<f32>(5.0, 3.1), 0.9)).b, 0.5, smoothstep(0.05, 0.4, px));
    let view = normalize(v.p - F.eye.xyz);
    let back = pow(clamp(dot(view, SUN), 0.0, 1.0), 5.0);
    let wind = gust(v.p.xz);
    let w = dance(v.p.xz);
    var c = mix(vec3<f32>(0.060, 0.030, 0.012), vec3<f32>(0.20, 0.085, 0.020), smoothstep(0.35, 0.65, a.r * 0.5 + b.g * 0.5));
    c = mix(c, vec3<f32>(0.24, 0.045, 0.035), smoothstep(0.55, 0.70, a.b) * 0.5);
    // Between the stems it is dark.
    c *= (0.45 + 1.1 * f) * mix(0.30, 0.75, smoothstep(40.0, 400.0, l));
    let lit = clamp(dot(n, normalize(vec3<f32>(SUN.x, 0.25, SUN.z))) * 1.9 + 0.30, 0.05, 1.8);
    c *= vec3<f32>(1.5, 0.95, 0.60) * lit * (1.0 + 3.0 * back + 1.4 * wind.x);
    c += vec3<f32>(0.0, 0.035, 0.030) * (0.3 + 0.7 * F.world2.w) * (0.5 + b.r);
    c += tint(vec3<f32>(0.05, 0.9, 0.65), F.colors[1].rgb, 0.4) * w.x * smoothstep(1.0, 0.72, F.world3.y) * 0.12 * f;
    if react() > 0.0 {
        // Slopes show their earth, darker, so that the light on them carries.
        c = evening(c, 0.30) * (1.0 - 0.45 * react() * smoothstep(0.95, 0.60, n.y));
        c += veins(v.p.xz, lift, wind.x, smoothstep(1.0, 3.5, px)) * (0.06 + 1.1 * f) * (0.45 + 1.1 * b.g) * 0.62;
    }
    // Close by, matted stalks and moss: two layers of short streaks, each patch lying its own way.
    let close = smoothstep(16.0, 5.0, l) * smoothstep(0.03, 0.01, px);
    if close > 0.0 {
        let q = v.p.xz + 0.25 * (n3(vec3<f32>(v.p.xz / 3.0, 0.6)).rg - 0.5);
        let s1 = n3(vec3<f32>(dot(q, vec2<f32>(0.8, 0.6)) * 2.6, dot(q, vec2<f32>(-0.6, 0.8)) * 0.35, 0.2)).b;
        let s2 = n3(vec3<f32>(dot(q, vec2<f32>(0.5, -0.87)) * 3.4, dot(q, vec2<f32>(0.87, 0.5)) * 0.5, 0.7)).g;
        let straw = smoothstep(0.42, 0.72, 0.6 * s1 + 0.4 * s2);
        let mat = mix(vec3<f32>(0.012, 0.011, 0.005), vec3<f32>(0.085, 0.048, 0.016), straw * (0.4 + 0.9 * b.g));
        c = mix(c, mat * (0.8 + 1.5 * back + 0.8 * wind.x), 0.85 * close);
    }
    return vec4<f32>(air(c, v.p) * F.world.w, cover);
}

// --- grass ---
struct GrassV {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
    @location(1) t: vec2<f32>, // up the blade, across
    @location(2) @interpolate(flat) c: vec4<f32>, // colour, flower
    @location(3) @interpolate(flat) glow: vec3<f32>,
    @location(4) n: vec3<f32>, // of a blade near the eye; 0 = far off, no shape
}
fn blade_color(a: f32, b: f32, red: f32) -> vec3<f32> {
    let c = mix(vec3<f32>(0.085, 0.060, 0.012), vec3<f32>(0.30, 0.140, 0.026), b);
    return mix(c, vec3<f32>(0.30, 0.040, 0.030), smoothstep(0.52, 0.66, red) * 0.8 * a);
}
// How a blade is lit from afar, where its own shape doesn't show.
fn blade_light(c: vec3<f32>, t: f32, view: vec3<f32>) -> vec3<f32> {
    // Light comes through the blades when the sun is behind them.
    let back = pow(clamp(dot(view, SUN), 0.0, 1.0), 6.0);
    return c * (0.10 + 0.90 * t * t) * (vec3<f32>(1.25, 0.80, 0.50) * (0.55 + 2.8 * back) + vec3<f32>(0.03, 0.13, 0.15));
}
// Blades hang down the slopes and lie down before a crest: the slope outwards from the church will do.
fn downhill(p: vec2<f32>, out: vec2<f32>, h: f32) -> vec2<f32> {
    if react() <= 0.0 { return vec2<f32>(0.0); }
    // Too far off to see it.
    if distance(p, F.eye.xz) > 60.0 { return vec2<f32>(0.0); }
    return out * clamp((h - swelling(p + out * 2.0)) * 0.30, -0.8, 0.8);
}
// Blades live on a grid that stays put while the eye moves; `v` counts a clump's vertices.
fn grass(v: u32, i: u32, side: u32, cell: f32, blades: u32, size: f32) -> GrassV {
    var o: GrassV;
    o.pos = NOWHERE;
    if mirrored() {
        return o;
    }
    let home = floor(F.eye.xz / cell);
    let g = vec2<f32>(f32(i % side), f32(i / side)) - 0.5 * f32(side) + home;
    let id = u32(i32(g.x) + 20000) * 40009u + u32(i32(g.y) + 20000);
    let b = v / 15u;
    let h = seed3(id, b * 6u);
    let k = seed3(id, b * 6u + 3u);
    let xz = (g + 0.5 + (h.xy - 0.5) * 1.5) * cell;
    var rough_away = vec3<f32>(xz.x, ground_y(), xz.y) - F.eye.xyz;
    var lift = 0.0;
    if react() > 0.0 && max(abs(xz.x - F.eye.x), abs(xz.y - F.eye.z)) <= cell * f32(side) * 0.5 {
        // Behind the eye, or beside the picture, however high the land stands there?
        let at_most = dot(rough_away, F.cam_fwd.xyz) + 130.0 * max(F.cam_fwd.y, 0.0);
        if at_most < -8.0 || abs(dot(rough_away, F.cam_right.xyz)) > (at_most * 1.15 + 5.0) * F.cam_right.w + 3.0 { return o; }
        lift = swelling(xz);
        rough_away.y += lift;
    }
    // Behind, inside the church, or past the edge of the patch.
    if bare(xz) || dot(rough_away, F.cam_fwd.xyz) < -3.0 || max(abs(xz.x - F.eye.x), abs(xz.y - F.eye.z)) > cell * f32(side) * 0.5 {
        return o;
    }
    let c0 = clip(F.eye.xyz + rough_away);
    if abs(c0.x) > c0.w * 1.15 + 3.0 {
        return o;
    }
    let root = vec3<f32>(xz.x, land_at_rest(xz) + lift, xz.y);
    let away = root - F.eye.xyz;
    let patch_n = n3(vec3<f32>(xz / 38.0, 0.55));
    let flower = select(0.0, 1.0, h.z < (0.03 + 0.20 * smoothstep(0.55, 0.72, patch_n.g + patch_n.r * 0.2)) * select(0.35, 1.0, cell < 1.0) && b == 0u);
    var height = size * (0.40 + 0.95 * k.x) * (0.35 + 1.25 * patch_n.r) * select(1.0, 1.25, flower > 0.5);
    if footprint(xz) {
        height *= 0.55 * smoothstep(0.72, 1.0, sunk());
    }
    // Three pieces: two quads and a tip.
    let q = v % 15u;
    var row: f32;
    var across: f32;
    if q < 12u {
        let c = corner(q);
        row = f32(q / 6u) + c.y * 0.5 + 0.5;
        across = c.x;
    } else {
        row = 2.0 + select(0.0, 1.0, q == 14u);
        across = select(select(1.0, -1.0, q == 12u), 0.0, q == 14u);
    }
    let t = select(vec4<f32>(0.0, 0.42, 0.78, 1.0), vec4<f32>(0.0, 0.85, 0.945, 1.0), flower > 0.5)[u32(row)];
    let head = flower > 0.5 && q >= 6u;
    // Near the eye the lawn takes over; only the flowers stay.
    let flat_d = distance(xz, F.eye.xz);
    let far = smoothstep(LAWN_R * 0.55, LAWN_R * 0.95, flat_d);
    if flower < 0.5 {
        if far <= 0.0 { return o; }
        height *= far;
    } else {
        height *= mix(0.65, 1.0, far);
    }
    // Bent by wind, swells and fronts.
    let wind = gust(xz);
    let w = dance(xz);
    let shine = w.x * smoothstep(1.0, 0.72, F.world3.y);
    let flutter = sin(phase() * (2.6 + 2.0 * k.y) + k.z * TAU) * (0.05 + 0.10 * F.world3.x);
    let out = normalize(xz - CHURCH.xz + vec2<f32>(0.01));
    let lean = (h.xy - 0.5) * 0.7 + vec2<f32>(0.75, 0.40) * (0.28 + 1.3 * wind.x) + out * (1.35 * w.x + 0.30 * (w.y - 0.4)) + flutter + downhill(xz, out, lift);
    let bend = lean * t * t * height;
    let up = height * t * (1.0 - 0.20 * min(dot(lean, lean), 1.5) * t);
    var p = root + vec3<f32>(bend.x, up, bend.y);
    let right = normalize(cross(away, vec3<f32>(0.0, 1.0, 0.0)));
    let width = max(size * 0.0105 * (0.7 + 0.6 * k.y), 0.50 * F.land3.w / px_per_m(max(c0.w, 0.5)));
    var ww = width * array<f32, 4>(1.0, 0.85, 0.5, 0.0)[u32(row)];
    if flower > 0.5 {
        ww = width * mix(0.35, 0.6, far);
    }
    if head {
        // A bloom on top of the stem, half turned to the eye.
        if q >= 12u { return o; }
        let to_eye = -normalize(away);
        let face = normalize(to_eye + vec3<f32>(lean.x, 1.1, lean.y));
        let u = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), face));
        let c = corner(q);
        let rad = size * (0.022 + 0.014 * k.z);
        p = root + vec3<f32>(lean.x, 1.0 - 0.20 * min(dot(lean, lean), 1.5), lean.y) * height;
        p += (u * c.x + cross(face, u) * c.y) * rad;
        o.t = c;
    } else {
        if flower > 0.5 {
            // The stem in one piece.
            let c = corner(q);
            let y = c.y * 0.5 + 0.5;
            p = root + vec3<f32>(lean.x, 1.0 - 0.20 * min(dot(lean, lean), 1.5), lean.y) * height * y;
            o.t = vec2<f32>(y, c.x);
            p += right * c.x * ww;
        } else {
            o.t = vec2<f32>(t, across);
            p += right * across * ww;
        }
    }
    o.pos = clip(p);
    o.p = p;
    let c = blade_color(k.y, k.z, patch_n.b);
    let bloom = mix(vec3<f32>(1.0, 0.22, 0.30), select(vec3<f32>(1.0, 0.75, 0.35), tint(vec3<f32>(0.2, 0.7, 1.0), F.colors[0].rgb, 0.5), k.y > 0.6), step(0.35, k.y));
    o.c = vec4<f32>(select(c, bloom * 0.35, head), select(0.0, 1.0, head));
    o.glow = tint(vec3<f32>(0.05, 1.0, 0.70), F.colors[1].rgb, 0.45) * (1.7 * shine + 0.10 * w.y * F.world2.w);
    if react() > 0.0 {
        o.glow += veins(xz, lift, wind.x, 0.0) * (0.55 + 0.9 * k.x);
        o.c = vec4<f32>(evening(o.c.rgb, 0.30), o.c.w);
    }
    if head {
        o.glow += bloom * (0.10 + 0.55 * F.world3.x * (0.5 + 0.5 * sin(phase() * 3.0 + k.x * TAU)) + 1.2 * shine);
    }
    return o;
}
@vertex
fn vs_grass(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> GrassV {
    let side = array<u32, 3>(110u, 140u, 170u)[P.detail];
    return grass(v, i, side, array<f32, 3>(0.64, 0.52, 0.45)[P.detail], 4u, 1.45);
}
@vertex
fn vs_tufts(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> GrassV {
    let side = array<u32, 3>(110u, 140u, 170u)[P.detail];
    return grass(v, i, side, array<f32, 3>(2.1, 1.8, 1.6)[P.detail], 2u, 1.9);
}
// --- the lawn: fine, dense blades round the eye ---
const LAWN_R: f32 = 6.4;
fn rim(d: f32) -> f32 {
    return smoothstep(LAWN_R * 0.25, LAWN_R * 0.80, d);
}
@vertex
fn vs_lawn(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> GrassV {
    var o: GrassV;
    o.pos = NOWHERE;
    if mirrored() {
        return o;
    }
    let side = array<u32, 3>(76u, 100u, 128u)[P.detail];
    let cell = 2.0 * LAWN_R / f32(side);
    let home = floor(F.eye.xz / cell);
    let g = vec2<f32>(f32(i % side), f32(i / side)) - 0.5 * f32(side) + home;
    let id = u32(i32(g.x) + 20000) * 40009u + u32(i32(g.y) + 20000);
    let b = v / 21u;
    let h = seed3(id, 90u + b * 9u);
    let k = seed3(id, 93u + b * 9u);
    let m = seed3(id, 96u + b * 9u);
    let xz = (g + h.xy * 1.6 - 0.3) * cell;
    let d = distance(xz, F.eye.xz);
    if d > LAWN_R { return o; }
    var lift = 0.0;
    if react() > 0.0 { lift = swelling(xz); }
    if bare(xz) || dot(vec3<f32>(xz.x, ground_y() + lift, xz.y) - F.eye.xyz, F.cam_fwd.xyz) < -1.0 {
        return o;
    }
    let patch_n = n3(vec3<f32>(xz / 38.0, 0.55));
    let tuft = n3(vec3<f32>(xz / 4.3, 0.31)).rgb;
    // Mostly undergrowth, some long stalks above it, taller in tufts.
    let long = smoothstep(0.62, 1.0, h.z);
    var height = mix(0.16 + 0.26 * k.x, 0.55 + 0.75 * k.x, long) * (0.45 + 1.1 * tuft.r) * (0.6 + 0.8 * patch_n.r);
    height *= smoothstep(LAWN_R, LAWN_R * 0.75, d);
    if footprint(xz) {
        height *= smoothstep(0.72, 1.0, sunk());
    }
    let q = v % 21u;
    var row: f32;
    var across: f32;
    if q < 18u {
        let c = corner(q);
        row = f32(q / 6u) + c.y * 0.5 + 0.5;
        across = c.x;
    } else {
        row = 3.0 + select(0.0, 1.0, q == 20u);
        across = select(select(1.0, -1.0, q == 18u), 0.0, q == 20u);
    }
    let t = array<f32, 5>(0.0, 0.30, 0.58, 0.82, 1.0)[u32(row)];
    let wind = gust(xz);
    let w = dance(xz);
    let ripple = sin(phase() * (2.2 + 1.6 * k.y) + k.z * TAU + dot(xz, vec2<f32>(1.1, 0.6)));
    let a = h.x * 91.7;
    let own = vec2<f32>(cos(a), sin(a));
    let out = normalize(xz - CHURCH.xz + vec2<f32>(0.01));
    // Each droops its own way; tips give most.
    var lean = own * (0.12 + 0.75 * m.x * m.x) + (tuft.gb - 0.5) * 0.9 + vec2<f32>(0.75, 0.40) * (0.16 + 1.0 * wind.x)
        + out * (0.9 * w.x + 0.15 * (w.y - 0.4)) + downhill(xz, out, lift) + own.yx * ripple * (0.03 + 0.06 * F.world3.x);
    // Parted a little where the visitor stands.
    let from_eye = (xz - F.eye.xz) / max(d, 0.05);
    lean += from_eye * 0.9 * smoothstep(1.1, 0.2, d);
    let l = min(length(lean), 1.35);
    let dir = lean / max(length(lean), 1e-3);
    // An arc of the blade's own length: `l` = how far it has turned at the tip.
    let turn = l * 1.25 * t;
    let reach = select(sin(turn * 0.5) * sin(turn * 0.5) * 2.0 / max(l * 1.25, 1e-3), 0.0, l < 1e-3);
    let up = select(sin(turn) / max(l * 1.25, 1e-3), t, l < 1e-3);
    let root = vec3<f32>(xz.x, land_at_rest(xz) + lift - 0.02, xz.y);
    var p = root + vec3<f32>(dir.x * reach, up, dir.y * reach) * height;
    // A ribbon that faces its own way, but never quite edge on.
    let away = p - F.eye.xyz;
    let to_side = normalize(cross(away, vec3<f32>(0.0, 1.0, 0.0)));
    let own_side = vec3<f32>(-dir.y, 0.0, dir.x);
    let flip = select(-1.0, 1.0, dot(own_side, to_side) >= 0.0);
    let side_v = normalize(own_side * flip * 0.7 + to_side * 0.6);
    let wide = mix(0.0036, 0.0060, k.y) * (0.7 + 0.5 * long) * array<f32, 5>(0.75, 1.0, 0.85, 0.5, 0.0)[u32(row)];
    p += side_v * across * max(wide, select(0.40, 0.0, row > 3.5) * F.land3.w / px_per_m(max(length(away), 0.3)));
    let along = normalize(vec3<f32>(dir.x * sin(turn), cos(turn), dir.y * sin(turn)));
    var n = normalize(cross(side_v, along));
    n = normalize(n * select(-1.0, 1.0, dot(n, away) < 0.0) + side_v * across * 0.55);
    o.pos = clip(p);
    o.p = p;
    o.t = vec2<f32>(t, across);
    o.n = n;
    // Green at heart, straw and rust in patches like the plain around it.
    var c = mix(vec3<f32>(0.045, 0.070, 0.014), vec3<f32>(0.150, 0.115, 0.026), smoothstep(0.25, 0.75, 0.55 * k.z + 0.45 * tuft.g));
    c = mix(c, vec3<f32>(0.330, 0.185, 0.055), smoothstep(0.72, 0.95, m.y));
    c = mix(c, vec3<f32>(0.26, 0.055, 0.030), smoothstep(0.50, 0.66, patch_n.b) * 0.7 * k.y);
    c *= 0.75 + 0.5 * m.z;
    // Towards the rim it takes the colours of the grass beyond.
    let beyond = blade_color(k.y, k.z, patch_n.b);
    o.c = vec4<f32>(mix(c, beyond, rim(d)), 0.0);
    let shine = w.x * smoothstep(1.0, 0.72, F.world3.y);
    o.glow = tint(vec3<f32>(0.05, 1.0, 0.70), F.colors[1].rgb, 0.45) * (1.1 * shine + 0.05 * w.y * F.world2.w);
    if react() > 0.0 {
        o.glow += veins(xz, lift, wind.x, 0.0) * (0.35 + 0.5 * k.x);
        o.c = vec4<f32>(evening(o.c.rgb, 0.30), 0.0);
    }
    return o;
}
@fragment
fn fs_lawn(v: GrassV) -> @location(0) vec4<f32> {
    let cover = there(v.p, v.pos.xy, solid(AURORA), 0.5);
    let l = distance(v.p, F.eye.xyz);
    let view = (v.p - F.eye.xyz) / max(l, 1e-3);
    let n = normalize(v.n);
    let t = v.t.x;
    // Fine ribs along the blade, a pale midrib, a dry tip.
    let px = l / px_per_m(1.0);
    let near = smoothstep(0.0018, 0.0006, px);
    let rib = mix(1.0, 0.88 + 0.24 * (0.5 + 0.5 * cos(v.t.y * 15.0)), near) + 0.35 * near * exp(-sq(v.t.y * 7.0));
    var albedo = mix(v.c.rgb, vec3<f32>(0.36, 0.22, 0.08), 0.65 * smoothstep(0.70, 1.0, t)) * rib;
    // Deep in the grass it is dark.
    let deep = mix(0.10, 1.0, smoothstep(0.0, 0.75, t));
    let s = normalize(vec3<f32>(SUN.x, 0.22, SUN.z));
    let front = max(dot(n, s), 0.0);
    let through = max(dot(-n, s), 0.0) * (0.5 + 1.6 * pow(clamp(dot(view, SUN), 0.0, 1.0), 3.0));
    let sheen = pow(max(dot(reflect(view, n), s), 0.0), 22.0);
    var c = albedo * vec3<f32>(2.3, 1.45, 0.85) * (front + 0.15);
    c += albedo * vec3<f32>(2.3, 1.7, 0.6) * through;
    c += albedo * vec3<f32>(0.42, 0.60, 0.72) * (0.55 + 0.45 * n.y);
    c += vec3<f32>(1.0, 0.62, 0.34) * 0.16 * sheen;
    c = mix(c * deep, blade_light(v.c.rgb, t, view), rim(distance(v.p.xz, F.eye.xz)));
    c += v.glow * lit_part(t) * 0.55;
    if cover < 0.1 {
        discard;
    }
    return vec4<f32>(air(c, v.p) * F.world.w, cover);
}

// How far down a blade its light reaches: with the land's light the whole blade shines.
fn lit_part(t: f32) -> f32 {
    let tip = smoothstep(0.35, 1.0, t);
    if react() <= 0.0 { return tip; }
    return mix(tip, 0.30 + 0.70 * t * t, react());
}
fn grass_light(v: GrassV) -> vec4<f32> {
    var cover = there(v.p, v.pos.xy, solid(AURORA), 0.5);
    if v.c.w > 0.5 {
        // Five petals round a golden heart.
        let r = length(v.t);
        let a = atan2(v.t.y, v.t.x);
        let edge = 0.62 + 0.36 * abs(cos(a * 2.5));
        let px = distance(v.p, F.eye.xyz) / px_per_m(1.0) / 0.045;
        cover *= clamp((edge - r) / max(px, 0.01) + 0.5, 0.0, 1.0);
        let petal = mix(0.55, 1.25, smoothstep(0.15, 0.9, r)) * (0.85 + 0.15 * cos(a * 25.0 + r * 3.0) * smoothstep(0.25, 0.05, px));
        let view = normalize(v.p - F.eye.xyz);
        let heart = smoothstep(0.24, 0.17, r);
        let back = pow(clamp(dot(view, SUN), 0.0, 1.0), 4.0);
        let lit = vec3<f32>(1.5, 1.05, 0.75) * (0.75 + 1.6 * back) + vec3<f32>(0.10, 0.2, 0.25);
        let c = mix(v.c.rgb * petal, vec3<f32>(0.42, 0.24, 0.03), heart) * lit + v.glow * 0.6 * petal;
        if cover < 0.13 {
            discard;
        }
        return vec4<f32>(air(c, v.p) * F.world.w, cover);
    }
    if cover < 0.1 {
        discard;
    }
    let view = normalize(v.p - F.eye.xyz);
    let t = v.t.x;
    var c = blade_light(v.c.rgb, t, view);
    c += v.glow * lit_part(t) * 0.75;
    return vec4<f32>(air(c, v.p) * F.world.w, cover);
}
@fragment
fn fs_grass(v: GrassV) -> @location(0) vec4<f32> {
    return grass_light(v);
}
@fragment
fn fs_tufts(v: GrassV) -> @location(0) vec4<f32> {
    return grass_light(v);
}

// --- fireflies ---
struct FlyV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
}
@vertex
fn vs_fireflies(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> FlyV {
    let h = seed3(i, 0u);
    let g = seed3(i, 3u);
    let ph = phase();
    let e = F.eye.xyz;
    let box_m = vec2<f32>(120.0, 120.0);
    var xz = e.xz + (fract(h.xy + (vec2<f32>(0.7, 0.4) * ph - e.xz) / box_m) - 0.5) * box_m;
    xz += vec2<f32>(sin(ph * 0.7 + g.x * 9.0), cos(ph * 0.6 + g.y * 9.0)) * 1.6;
    var p = vec3<f32>(xz.x, ground_y() + 0.8 + 9.0 * h.z * h.z * h.z + 0.6 * sin(ph * 0.9 + g.z * 9.0) + 1.5 * F.world3.y * g.x, xz.y);
    if react() > 0.0 { p.y += swelling(xz); }
    let blink = pow(0.5001 + 0.5 * sin(ph * (0.8 + g.y) + g.z * TAU), 3.0);
    let s = sprite(p, 0.045, 0.8, v);
    let d = distance(p, e);
    let c = mix(vec3<f32>(1.0, 0.62, 0.16), tint(vec3<f32>(0.1, 1.0, 0.7), F.colors[1].rgb, 0.4), step(0.55, g.x));
    let k = blink * (1.4 + 1.6 * F.world3.x) * s.gain * smoothstep(1.0, 3.0, d) * smoothstep(60.0, 45.0, d) * solid(AURORA) * F.world.w;
    if bare(xz) {
        return FlyV(NOWHERE, vec2<f32>(0.0), vec3<f32>(0.0));
    }
    return FlyV(s.pos, s.q.xy, c * k);
}
@fragment
fn fs_fireflies(v: FlyV) -> @location(0) vec4<f32> {
    let r = dot(v.q, v.q);
    return vec4<f32>(v.c * (exp(-r * 14.0) * 2.2 + exp(-r * 3.5) * 0.25) * max(1.0 - r, 0.0), 0.0);
}
