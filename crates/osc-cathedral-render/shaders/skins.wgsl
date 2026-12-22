// Projection mapping: patterns thrown on the stone from the church's centre line. Colour comes from the
// theme. Every skin returns light (linear), later multiplied by the stone's own colour.

struct Spot {
    rest: vec3<f32>,
    uv: vec2<f32>,   // unrolled wall position, m
    n: vec3<f32>,    // rest normal
    flow: f32,
    vein: f32,
    edge: f32,
    ao: f32,
    px: f32,         // size of a pixel here, m
}

// Unroll walls and vault around the nave's axis; faces turned to the west or east stay flat.
fn unroll(p: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    if abs(n.z) > 0.72 { return vec2<f32>(p.x + 100.0, p.y); }
    if n.y > 0.8 { return p.zx; }
    let a = atan2(p.x, p.y - 8.0);
    return vec2<f32>(p.z, a * 11.0);
}

fn hash22(p: vec2<f32>) -> vec2<f32> {
    var q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.xx + q.yz) * q.zy);
}
fn rot2(a: f32) -> mat2x2<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat2x2<f32>(c, s, -s, c);
}

// 1. Water light: two layers of folded waves, frost blue between.
fn water(q: vec2<f32>, t: f32) -> f32 {
    var i = q;
    var c = 0.0;
    for (var n = 1; n <= 4; n++) {
        let tt = t * (1.0 - 0.32 * f32(n));
        i = q + vec2<f32>(cos(tt - i.x) + sin(tt + i.y), sin(tt - i.y) + cos(tt + i.x));
        let w = vec2<f32>(q.x / (sin(i.x + tt) + 1e-3), q.y / (cos(i.y + tt) + 1e-3));
        c += 1.0 / max(length(w), 1e-3);
    }
    return c * 0.25;
}
fn caustic_net(q: vec2<f32>, t: f32) -> f32 {
    let w = (fract(q / TAU) * TAU) - 250.0;
    let c = 1.17 - pow(water(w, t) / 0.005, 1.4);
    return pow(abs(c), 8.0);
}
fn skin_caustics(s: Spot, t: f32, hit: f32) -> vec3<f32> {
    let warp = textureSampleLevel(grain_tex, repeat_samp, vec3<f32>(s.uv * 0.02, t * 0.01), 0.0).xy - 0.5;
    let q = s.uv + warp * 5.0;
    let big = min(caustic_net(q * vec2<f32>(0.75, 0.55), t * 0.5), 2.5);
    let small = min(caustic_net(rot2(0.6) * q * 1.9 + 3.0, t * 0.7 + 9.0), 2.0);
    let streak = textureSampleLevel(grain_tex, repeat_samp, vec3<f32>(s.uv.x * 0.35, s.uv.y * 0.02 + t * 0.02, 0.3), 0.0).a;
    let deep = F.colors[2].rgb * 0.75 + F.colors[0].rgb * 0.08;
    let patch_ = smoothstep(0.25, 0.8, textureSampleLevel(cells_tex, repeat_samp, s.rest * 0.035 + t * 0.004, 0.0).a);
    var c = deep * 1.6 * (0.08 + 0.6 * streak * streak + 0.3 * patch_);
    c += F.colors[0].rgb * big * (0.42 + hit * 0.8) * (0.1 + patch_);
    c += mix(F.colors[1].rgb, F.colors[3].rgb, 0.4) * small * big * (0.22 + 0.5 * hit);
    c += F.colors[3].rgb * s.edge * (0.5 + 0.9 * streak);
    c += F.colors[1].rgb * s.vein * 0.35;
    return c;
}

// 2. Leaded glass: Voronoi cells, each its own jewel colour, dark borders.
fn jewel(h: f32) -> vec3<f32> {
    // Walk round the theme's colours, spiced with pure jewel tones.
    let k = h * 5.0;
    if k < 1.0 { return F.colors[0].rgb; }
    if k < 2.0 { return F.colors[1].rgb; }
    if k < 3.0 { return mix(F.colors[2].rgb, F.colors[0].rgb, 0.35) * 1.4; }
    if k < 3.4 { return F.colors[3].rgb; }
    let a = fract(h * 23.7) * TAU;
    return pow(vec3<f32>(0.55) + 0.45 * cos(vec3<f32>(a, a - 2.09, a + 2.09)), vec3<f32>(2.2));
}
fn skin_glass(s: Spot, t: f32, hit: f32) -> vec3<f32> {
    // Small mosaic on the shafts, big panes on the webs.
    let fine = step(0.35, s.vein);
    let q = s.uv * mix(0.52, 1.25, fine);
    let cell = floor(q);
    let f = fract(q);
    var d1 = 9.0;
    var near = vec2<f32>(0.0);
    var id = vec2<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let g = vec2<f32>(f32(x), f32(y));
            let h = hash22(cell + g);
            let r = g + 0.5 + 0.42 * sin(t * 0.35 + TAU * h) - f;
            let d = dot(r, r);
            if d < d1 { d1 = d; near = r; id = cell + g; }
        }
    }
    var border = 9.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let g = vec2<f32>(f32(x), f32(y));
            let h = hash22(cell + g);
            let r = g + 0.5 + 0.42 * sin(t * 0.35 + TAU * h) - f;
            let e = r - near;
            if dot(e, e) > 1e-5 { border = min(border, dot(0.5 * (near + r), normalize(e))); }
        }
    }
    let h = hash21(id + 3.1);
    let beat = 0.5 + 0.5 * sin(t * (0.5 + h) + h * 40.0);
    let punch = hit * step(0.6, fract(h * 7.3 + floor(t) * 0.37));
    let aa = s.px * 1.2;
    let lead = smoothstep(0.055 - aa, 0.075 + aa, border);
    let sheen = 0.65 + 0.5 * smoothstep(0.0, 0.5, border);
    let cloud = textureSampleLevel(grain_tex, repeat_samp, vec3<f32>(s.uv * 0.23, h), 0.0).a;
    var c = jewel(h) * (0.18 + 1.3 * beat * beat + 1.8 * punch) * sheen * (0.45 + 1.1 * cloud);
    // The shafts carry paler light, like sunlight through the glass.
    c = mix(c, mix(c, F.colors[3].rgb * (0.4 + beat), 0.5) * 1.2, fine);
    return c * lead * 2.3 + F.colors[3].rgb * s.edge * 0.35;
}

// 3. Molten gold in the carving, deep red between.
fn skin_gold(s: Spot, t: f32, hit: f32) -> vec3<f32> {
    let n = textureSampleLevel(grain_tex, repeat_samp, vec3<f32>(s.uv * 0.045, t * 0.02), 0.0).a;
    let flow = 0.5 + 0.5 * sin(s.flow * 0.8 - t * 1.6 + n * 9.0);
    let gold = mix(vec3<f32>(1.0, 0.42, 0.045), F.colors[1].rgb, 0.2);
    let blood = mix(vec3<f32>(0.75, 0.05, 0.008), F.colors[0].rgb, 0.4);
    // Shafts glow like embers; only their edges, and the crests running up them, are gold.
    let line = max(s.edge, s.vein * (0.10 + 0.75 * pow(flow, 5.0)));
    // Hot from below, as if a furnace burned under the floor.
    let heat = 0.55 + 0.75 * exp(-max(s.rest.y, 0.0) * 0.09);
    var c = blood * (0.22 + 1.1 * n * n) * heat;
    c += blood * s.vein * (0.9 + 0.8 * n);
    c += gold * line * (0.6 + 2.2 * flow * flow + 2.0 * hit);
    // Filigree on plain walls: fine veins of gold that come and go.
    let r = textureSampleLevel(cells_tex, repeat_samp, vec3<f32>(s.uv * 0.12, 0.37), 0.0).b;
    let w = smoothstep(0.90 - s.px, 0.99, r) * smoothstep(0.35, 0.7, n);
    c += gold * w * (0.15 + 0.6 * flow) * (1.0 - s.vein);
    return c;
}

// 4. Rings of light from the altar.
fn skin_rings(s: Spot, t: f32, hit: f32) -> vec3<f32> {
    let d = distance(s.rest, vec3<f32>(0.0, 5.0, -66.0));
    let n = textureSampleLevel(grain_tex, repeat_samp, s.rest * 0.03, 0.0).a - 0.5;
    let x = d * 0.16 - t * 0.5 + n * 0.25;
    let k = floor(x);
    let f = fract(x);
    let ring = exp(-(1.0 - f) * 9.0) + smoothstep(0.985, 1.0, 1.0 - f) * 0.6;
    let thin = 1.0 - smoothstep(0.0, 0.05 + s.px * 0.4, abs(fract(d * 0.8 - t * 0.5) - 0.5));
    let tint = mix(F.colors[0].rgb, F.colors[1].rgb, hash11(k + 7.0));
    var c = F.colors[2].rgb * 0.22;
    c += tint * ring * (1.5 + 1.6 * hit + s.edge);
    c += F.colors[3].rgb * thin * ring * 0.8;
    c += tint * (s.edge * 0.4 + s.vein * 0.25) * (0.3 + f);
    return c;
}

// 5. Circuit traces with packets running along them.
fn traces(q: vec2<f32>, t: f32, px: f32, seed: f32) -> vec2<f32> {
    // Lanes along x; each lane holds runs of random length, some of them jogging to the next lane.
    let lane = floor(q.y);
    let h = hash21(vec2<f32>(lane, seed));
    let len = 5.0 + 9.0 * h;
    let run_x = q.x / len + h * 17.0;
    let run = floor(run_x);
    let f = fract(run_x) * len;
    let k = hash21(vec2<f32>(run, lane * 3.7 + seed));
    if k < 0.22 { return vec2<f32>(0.0); }
    let jog = select(0.0, 0.5, k > 0.6);
    let at = len * (0.3 + 0.4 * fract(k * 9.0));
    let y = fract(q.y) - 0.25 - jog * clamp(f - at, 0.0, 1.0) / 1.0;
    let slope = select(1.0, 0.89, jog > 0.0 && f > at && f < at + 1.0);
    let w = 0.045;
    let inside = step(0.35, f) * step(f, len - 0.35);
    let line = (1.0 - smoothstep(w, w + px, abs(y) * slope)) * inside;
    let e0 = length(vec2<f32>(f - 0.35, y));
    let y1 = fract(q.y) - 0.25 - jog;
    let e1 = length(vec2<f32>(f - len + 0.35, y1));
    let e = min(e0, e1);
    let pad = (1.0 - smoothstep(0.13, 0.13 + px, e)) * smoothstep(0.06 - px, 0.06, e);
    let speed = (0.5 + k) * select(-1.0, 1.0, k > 0.5);
    let head = fract(run_x * 0.7 - t * speed * 0.35 + k * 5.0);
    let packet = pow(head, 26.0) * line;
    return vec2<f32>(max(line, pad), packet);
}
fn skin_circuit(s: Spot, t: f32, hit: f32) -> vec3<f32> {
    let aa = clamp(s.px * 2.6, 0.01, 0.6);
    let area = floor(s.uv / 6.0);
    let turn = hash21(area + 0.5) > 0.5;
    let q = select(s.uv, s.uv.yx, turn) * 1.9;
    let a = traces(q, t, aa, 1.0);
    let b = traces(q * 0.5 + 7.7, t * 0.7, aa * 0.5, 5.0);
    let fade = 1.0 / (1.0 + aa * 2.0);
    let sweep = pow(0.5 + 0.5 * sin(s.uv.x * 0.18 + s.uv.y * 0.07 - t * 0.8), 3.0);
    var c = F.colors[2].rgb * 0.10;
    c += F.colors[0].rgb * a.x * (0.3 + 0.9 * sweep + 1.0 * hit) * fade;
    c += F.colors[1].rgb * b.x * (0.25 + 0.8 * hit) * fade;
    c += (F.colors[3].rgb * 2.6 * a.y + F.colors[1].rgb * 3.4 * b.y) * (0.8 + hit) * fade * fade;
    c += F.colors[0].rgb * (s.vein * 0.35 + s.edge * 0.45);
    return c;
}

// 6. The voices' waves as bright lines round the walls and the vault.
fn skin_scope(s: Spot, t: f32, hit: f32) -> vec3<f32> {
    let side = select(0u, 1u, s.uv.y >= 0.0);
    let v = abs(s.uv.y) - 2.0; // up the wall is towards 0 (the crown), down is large
    var c = F.colors[2].rgb * 0.07 + F.colors[0].rgb * s.edge * 0.12;
    let u = clamp((s.uv.x + 78.0) / 80.0, 0.0, 0.998) * f32(VOICE_LEN - 2u);
    let k = u32(u);
    let fr = fract(u);
    for (var i = 0u; i < 7u; i++) {
        let voice = F.voices[i];
        let strength = max(voice.x, voice.z * 0.35);
        if strength < 0.02 { continue; }
        let base = 1.5 + f32(i) * 3.6;
        let amp = 2.3 * (0.6 + 0.4 * hit);
        if abs(v - base) > amp + 1.6 { continue; }
        let at = i * VOICE_LEN + k;
        let w0 = waves[at][side];
        let w1 = waves[at + 1u][side];
        let y = base + mix(w0, w1, fr) * amp;
        let slope = (w1 - w0) * amp * f32(VOICE_LEN) / 80.0;
        let d = abs(v - y) / sqrt(1.0 + slope * slope);
        let tint = mix(F.colors[i % 2u].rgb, F.colors[3].rgb, 0.12 * f32(i % 3u));
        let core = 1.0 - smoothstep(0.035, 0.07 + s.px * 1.2, d);
        c += tint * strength * (core * (3.2 + 2.5 * voice.y) + 0.5 * exp(-d * 3.0));
        c += F.colors[3].rgb * strength * core * 0.6;
    }
    return c;
}

fn one_skin(kind: u32, s: Spot) -> vec3<f32> {
    let t = F.skin2.x;
    let hit = F.skin2.y;
    switch kind {
        case 1u: { return skin_caustics(s, t, hit); }
        case 2u: { return skin_glass(s, t, hit); }
        case 3u: { return skin_gold(s, t, hit); }
        case 4u: { return skin_rings(s, t, hit); }
        case 5u: { return skin_circuit(s, t, hit); }
        case 6u: { return skin_scope(s, t, hit); }
        default: { return vec3<f32>(0.0); }
    }
}

fn skin_light(s: Spot) -> vec3<f32> {
    let a = u32(F.skin.x + 0.5);
    let b = u32(F.skin.y + 0.5);
    let m = clamp(F.skin.z, 0.0, 1.0);
    // Cross-fade through a creeping noise edge, not a flat dissolve.
    var k = m;
    if m > 0.0 && m < 1.0 {
        let n = textureSampleLevel(cells_tex, repeat_samp, s.rest * 0.03, 0.0).a;
        k = smoothstep(n - 0.12, n + 0.12, m * 1.24 - 0.12);
    }
    var c = vec3<f32>(0.0);
    if k < 1.0 { c += one_skin(a, s) * (1.0 - k); }
    if k > 0.0 { c += one_skin(b, s) * k; }
    return c * F.skin.w;
}
