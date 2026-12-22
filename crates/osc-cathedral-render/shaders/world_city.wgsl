// World 4: an endless vertical city in teal and amber fog, with a ring portal behind the altar.

const PORTAL: vec3<f32> = vec3<f32>(0.0, 66.0, -640.0);
const PORTAL_R: f32 = 150.0;

fn teal() -> vec3<f32> {
    return tint(vec3<f32>(0.08, 0.72, 0.78), F.colors[0].rgb, 0.22);
}
fn amber() -> vec3<f32> {
    return tint(vec3<f32>(1.0, 0.44, 0.12), F.colors[1].rgb, 0.08);
}
// The colour the fog takes towards rd: teal daylight falls from above, amber glows up from the streets.
fn fog(rd: vec3<f32>) -> vec3<f32> {
    let y = rd.y;
    let ahead = normalize(PORTAL - vec3<f32>(0.0, 2.0, -30.0));
    let a = acos(clamp(dot(rd, ahead), -1.0, 1.0));
    var c = mix(vec3<f32>(0.013, 0.021, 0.027), mix(teal(), vec3<f32>(0.30, 0.52, 0.72), 0.35) * 0.095, smoothstep(-0.25, 0.9, y));
    c += amber() * 0.105 * smoothstep(0.16, -0.85, y);
    // Warm quarters and cold ones.
    let quarter = n3(vec3<f32>(rd.x * 0.35, 0.15, rd.z * 0.35)).b;
    c += amber() * 0.060 * smoothstep(0.46, 0.62, quarter) * smoothstep(0.75, -0.1, y);
    c += teal() * (0.21 * exp(-a * 3.2) + 0.030 * exp(-a * 1.1));
    return c;
}

@fragment
fn fs_sky(v: SkyV) -> @location(0) vec4<f32> {
    let rd = sky_ray(v);
    let ph = phase();
    let around_a = atan2(rd.x, -rd.z);
    let flat_l = max(length(rd.xz), 0.05);
    let slope = rd.y / flat_l;
    var c = fog(rd);
    // Drifting banks of fog and shafts of light from far above.
    let w = n3(vec3<f32>(rd.x, rd.y * 1.6 - ph * 0.002, rd.z) * 0.8 + ph * 0.0012);
    c *= 0.55 + 0.95 * w.r;
    let shaft = n3(vec3<f32>(rd.x, 0.05 * rd.y, rd.z) * 1.9 + vec3<f32>(ph * 0.0015, 0.0, 0.0));
    c += teal() * sq(smoothstep(0.52, 0.85, shaft.r)) * smoothstep(-0.30, 0.85, rd.y) * 0.30;
    // Rows of far towers, back to front, standing and hanging.
    let px = select(2.0 * F.cam_up.w / (F.size.y * 0.5), 0.012, P.around == 1u);
    for (var k = 5; k >= 0; k--) {
        let f = f32(k);
        let r = 850.0 * pow(1.42, f);
        let wide = 46.0 + 10.0 * f;
        let u = around_a * r / wide + f * 17.3;
        let y = slope * r;
        // Two sizes of tower share each row.
        var body = 0.0;
        var edge_id = 0.0;
        for (var j = 0u; j < 2u; j++) {
            let uu = u * select(1.0, 0.43, j == 1u) + f32(j) * 7.7;
            let id = floor(uu);
            let x = abs(fract(uu) - 0.5);
            let h = hash21(vec2<f32>(id, f * 3.1 + f32(j) * 11.0));
            let g = hash21(vec2<f32>(id + 0.5, f * 5.7 + f32(j) * 3.0));
            let step_in = 0.09 * floor(max(y - (h - 0.6) * 500.0, 0.0) / 45.0);
            let half = 0.28 + 0.20 * g;
            let top = -260.0 + 560.0 * h * h + f * 26.0;
            let low = 380.0 + 620.0 * g - f * 10.0;
            let e = px * r / wide;
            let stands = smoothstep(e, -e, x - half + step_in * 0.8) * smoothstep(3.0 + px * r, -px * r, y - top);
            let hangs = smoothstep(e, -e, x - (half - 0.10) * smoothstep(low - 40.0, low + 260.0, y)) * step(low - 40.0, y) * step(0.55, h);
            let b = max(stands, hangs);
            if b > body {
                body = b;
                edge_id = h + g;
            }
        }
        if body > 0.0 {
            let far = 1.0 - exp(-r / 1900.0);
            // Windows, too small to see one by one.
            let cell = vec2<f32>(u * wide / 7.0, y / 6.5);
            let on = hash21(floor(cell) + f * 9.0);
            let block = n3(vec3<f32>(u * 0.21, y / 420.0, f * 0.3 + 0.2));
            let fine = 1.0 - smoothstep(0.25, 0.9, px * r / 6.5);
            let lit = mix(0.10, smoothstep(0.80, 0.86, on), fine) * smoothstep(0.42, 0.68, block.g);
            let warm = mix(amber(), mix(teal(), vec3<f32>(0.9, 1.0, 1.0), 0.4), smoothstep(0.52, 0.64, block.b));
            let run = 0.75 + 0.6 * pow(0.5001 + 0.5 * sin(y * 0.02 - ph * 3.0 + edge_id * 6.0), 4.0) * F.world2.w;
            let wall = fog(rd) * (0.10 + 0.75 * far + 0.10 * edge_id);
            let col = wall + warm * lit * run * 0.85 * exp(-r / 2600.0) * (1.0 + 0.4 * smoothstep(0.2, -0.6, rd.y));
            c = mix(c, col, body * (0.93 - 0.05 * f));
        }
    }
    // Streets far, far down.
    let deep = smoothstep(-0.55, -0.95, rd.y);
    if deep > 0.0 {
        let p = rd.xz / max(-rd.y, 0.1);
        let g1 = n3(vec3<f32>(p * 0.9, 0.3));
        let lanes = pow(max(n3(vec3<f32>(p * 1.1, 0.6)).a, 0.0), 3.0);
        c += amber() * deep * (0.10 * smoothstep(0.35, 0.8, g1.g) + 0.10 * lanes) * (0.8 + 0.4 * F.world2.w);
    }
    // Low fog in front of it all.
    let mist = n3(vec3<f32>(rd.x * 1.2 + ph * 0.003, rd.y * 2.2, rd.z * 1.2) + 0.41).r;
    c = mix(c, fog(rd) * 1.15, smoothstep(0.42, 0.80, mist) * 0.65);
    return sky_out(CITY, c, 0.0);
}

// --- buildings: one box per instance ---
struct Box {
    p: vec3<f32>,
    half: vec3<f32>,
    x: vec3<f32>,
    y: vec3<f32>,
    z: vec3<f32>,
    kind: f32, // 0 tower, 1 greeble, 2 ledge, 3 bridge, 4 ring, 5 mast
    id: f32,
}
const RING_BOXES: u32 = 288u;
const BRIDGES: u32 = 44u;
const PARTS: u32 = 26u;

struct Tower {
    p: vec2<f32>,
    turn: f32,
    wide: vec2<f32>,
    low: f32,
    top: f32,
    hangs: bool,
    dist: f32,
}
fn tower(t: u32) -> Tower {
    let h = seed3(t, 100u);
    let g = seed3(t, 103u);
    let k = seed3(t, 106u);
    var o: Tower;
    // Denser far out; a clear avenue runs from the altar to the portal.
    let n = f32(t);
    let a = n * 2.39996 + h.x * 0.9;
    let d = 100.0 + 760.0 * pow(fract(n * 0.61803 + h.y * 0.15), 0.9);
    o.p = CHURCH.xz + vec2<f32>(sin(a), cos(a)) * d * vec2<f32>(0.92, 1.08);
    let lane = 74.0 + 70.0 * smoothstep(-100.0, -620.0, o.p.y);
    if o.p.y < -70.0 && abs(o.p.x) < lane {
        o.p.x = select(-1.0, 1.0, o.p.x > 0.0) * (lane + abs(o.p.x) * 0.4);
    }
    o.dist = d;
    o.turn = (h.z - 0.5) * 0.7;
    let size = 9.0 + 21.0 * g.x * smoothstep(60.0, 300.0, d) + 9.0 * g.y;
    o.wide = vec2<f32>(size, size * (0.6 + 0.8 * g.z));
    o.hangs = k.x < 0.22;
    if o.hangs {
        o.top = 900.0;
        o.low = 62.0 + 260.0 * k.y * k.y + 40.0 * k.z;
    } else {
        o.low = -950.0;
        o.top = -110.0 + 420.0 * k.y * k.y * smoothstep(60.0, 420.0, d) + 70.0 * k.z;
    }
    return o;
}
fn city_box(i: u32) -> Box {
    var b: Box;
    b.x = vec3<f32>(1.0, 0.0, 0.0);
    b.y = vec3<f32>(0.0, 1.0, 0.0);
    b.z = vec3<f32>(0.0, 0.0, 1.0);
    if i < RING_BOXES {
        // The portal: broken rings turning against each other.
        let ring = i / 72u;
        let k = i % 72u;
        let f = f32(ring);
        let ph = phase();
        let a = (f32(k) + 0.5) / 72.0 * TAU + ph * array<f32, 4>(0.030, -0.045, 0.022, -0.012)[ring];
        let gap = hash21(vec2<f32>(floor(f32(k) / array<f32, 4>(9.0, 5.0, 6.0, 4.0)[ring]), f + 2.0)) < array<f32, 4>(0.0, 0.25, 0.40, 0.55)[ring];
        let r = PORTAL_R * array<f32, 4>(1.0, 1.13, 1.30, 1.55)[ring] * (1.0 + 0.012 * F.world3.y * (1.0 + f));
        let out = vec3<f32>(cos(a), sin(a), 0.0);
        b.p = PORTAL + out * r + vec3<f32>(0.0, 0.0, array<f32, 4>(0.0, 9.0, 24.0, 46.0)[ring]);
        b.x = vec3<f32>(-out.y, out.x, 0.0);
        b.y = out;
        b.half = vec3<f32>(r * TAU / 144.0 * select(0.94, 1.02, ring == 0u), array<f32, 4>(5.5, 7.5, 6.0, 9.0)[ring] * (0.7 + 0.6 * hash21(vec2<f32>(f32(k), f))), array<f32, 4>(9.0, 6.0, 8.0, 5.0)[ring]);
        if gap {
            b.half = vec3<f32>(0.0);
        }
        b.kind = 4.0;
        b.id = f * 100.0 + f32(k);
        return b;
    }
    if i < RING_BOXES + BRIDGES {
        let j = i - RING_BOXES;
        let h = seed3(j, 200u);
        let g = seed3(j, 203u);
        let a = h.x * TAU;
        let out = vec3<f32>(sin(a), 0.0, cos(a));
        let d = 78.0 + 480.0 * h.y;
        b.x = vec3<f32>(out.z, 0.0, -out.x);
        b.z = out;
        b.p = CHURCH + out * d + b.x * (g.x - 0.5) * 200.0;
        b.p.y = -30.0 - 330.0 * h.z + 260.0 * g.y * step(0.45, g.z);
        b.half = vec3<f32>(90.0 + 190.0 * g.x, 1.6 + 4.0 * g.y, 3.0 + 6.0 * g.z);
        // Nothing crosses the avenue at the height of the portal.
        if b.p.z < -110.0 && abs(b.p.x) < 330.0 && b.p.y > -60.0 {
            b.p.y = -60.0 - 90.0 * h.z;
        }
        b.kind = 3.0;
        b.id = f32(j) + 700.0;
        return b;
    }
    let j = i - RING_BOXES - BRIDGES;
    let t = j / PARTS;
    let k = j % PARTS;
    let o = tower(t);
    let s = sin(o.turn);
    let c = cos(o.turn);
    b.x = vec3<f32>(c, 0.0, s);
    b.z = vec3<f32>(-s, 0.0, c);
    b.id = f32(t) + 1000.0;
    let foot = vec3<f32>(o.p.x, 0.0, o.p.y);
    let h = seed3(j, 300u);
    let g = seed3(j, 303u);
    // The end one sees: the top of a standing tower, the tip of a hanging one.
    let tip = select(o.top, o.low, o.hangs);
    let away = select(-1.0, 1.0, o.hangs);
    if k < 4u {
        // The shaft, stepping in towards its end.
        let f = f32(k);
        let shrink = array<f32, 4>(1.0, 0.80, 0.58, 0.30)[k];
        let len = array<f32, 4>(0.0, 60.0, 34.0, 16.0)[k] * (0.7 + 0.8 * h.x);
        let near_end = array<f32, 4>(70.0, 34.0, 12.0, 0.0)[k] * (0.8 + 0.5 * seed(t, 120u));
        let far_end = select(near_end + len, 900.0, k == 0u);
        let y0 = tip + away * near_end;
        let y1 = tip + away * far_end;
        b.p = foot + vec3<f32>(0.0, 0.5 * (y0 + y1), 0.0);
        b.half = vec3<f32>(o.wide.x * shrink, 0.5 * abs(y1 - y0), o.wide.y * shrink);
        b.kind = 0.0;
        return b;
    }
    if k == 4u || k == 5u {
        // Masts.
        let l = 14.0 + 50.0 * h.x;
        b.half = vec3<f32>(0.35, l * 0.5, 0.35) * (1.0 + g.x);
        b.half.y = l * 0.5;
        b.p = foot + vec3<f32>((h.y - 0.5) * o.wide.x * 0.4, tip - away * l * 0.45, (h.z - 0.5) * o.wide.y * 0.4);
        b.kind = 5.0;
        return b;
    }
    let y = tip + away * (4.0 + 260.0 * h.x * h.x + 10.0 * f32(k));
    if k < 12u {
        // Decks all the way round.
        let grow = 1.06 + 0.35 * g.x * g.x;
        b.half = vec3<f32>(o.wide.x * grow, 0.7 + 2.6 * h.y, o.wide.y * (1.04 + 0.30 * g.y * g.y));
        b.p = foot + vec3<f32>(0.0, tip + away * (74.0 + 330.0 * h.x * h.x), 0.0);
        b.kind = 2.0;
        return b;
    }
    // Blocks stuck to the sides.
    let side = select(-1.0, 1.0, g.x > 0.5);
    let on_x = g.y > 0.5;
    let deep = 1.0 + 5.0 * h.z * h.z;
    let along = 0.12 + 0.34 * g.z;
    let tall = 3.0 + 34.0 * h.y * h.y;
    let yy = tip + away * (75.0 + 330.0 * h.x * h.x);
    if on_x {
        b.half = vec3<f32>(deep, tall, o.wide.y * along);
        b.p = foot + b.x * side * (o.wide.x + deep * 0.6) + b.z * (h.z * 2.0 - 1.0) * o.wide.y * (1.0 - along);
    } else {
        b.half = vec3<f32>(o.wide.x * along, tall, deep);
        b.p = foot + b.z * side * (o.wide.y + deep * 0.6) + b.x * (h.z * 2.0 - 1.0) * o.wide.x * (1.0 - along);
    }
    b.p.y = yy;
    b.kind = 1.0;
    return b;
}

struct CityV {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec3<f32>,
    @location(1) uv: vec2<f32>, // on this face, m
    @location(2) @interpolate(flat) n: vec3<f32>,
    @location(3) @interpolate(flat) info: vec4<f32>, // kind, id, face half size
}
@vertex
fn vs_city(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CityV {
    let b = city_box(i);
    var o: CityV;
    o.pos = NOWHERE;
    if b.half.x == 0.0 {
        return o;
    }
    let face = v / 6u;
    let c = corner(v);
    let s = select(-1.0, 1.0, face % 2u == 0u);
    var q = vec3<f32>(c.x, c.y, s);
    var uv = c * b.half.xy;
    var n = b.z * s;
    var size = b.half.xy;
    if face / 2u == 1u {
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
    if dot(n, F.eye.xyz - p) <= 0.0 {
        return o;
    }
    o.p = p;
    if b.kind == 0.0 && face / 2u != 2u {
        uv.y = p.y; // rows of windows run on across a tower's parts
    }
    o.uv = uv;
    o.n = n;
    o.info = vec4<f32>(b.kind, b.id + f32(face) * 0.37, size);
    o.pos = clip(p);
    return o;
}
// `c` already carries the world's level. What is far melts into the sky picture itself.
fn into_fog(c: vec3<f32>, p: vec3<f32>, px: vec2<f32>) -> vec3<f32> {
    let d = p - F.eye.xyz;
    let l = length(d);
    let low = 1.0 + 1.6 * smoothstep(-60.0, -600.0, p.y) + 0.5 * smoothstep(150.0, 700.0, p.y);
    let k = 1.0 - exp(-pow(l / 700.0, 1.5) * low);
    return mix(c, mix(fog(d / l) * 0.95 * F.world.w, sky_at(px).rgb, smoothstep(0.35, 0.95, k)), k);
}
@fragment
fn fs_city(v: CityV) -> @location(0) vec4<f32> {
    let cover = there(v.p, v.pos.xy, solid(CITY), 6.0);
    if under(v.p) || cover < 0.1 {
        discard;
    }
    let kind = v.info.x;
    let id = v.info.y;
    let ph = phase();
    let bass = F.world2.w;
    let l = distance(v.p, F.eye.xyz);
    let px = max(fwidth(v.uv.x), fwidth(v.uv.y));
    let h = hash11(id * 0.731);
    // Metal in plates of three sizes.
    let p1 = floor(v.uv / vec2<f32>(9.0, 5.0));
    let p2 = floor(v.uv / vec2<f32>(2.6, 1.7) + vec2<f32>(0.5 * p1.y, 0.0));
    let a1 = hash21(p1 + id);
    let a2 = mix(0.5, hash21(p2 + id * 1.3), 1.0 - smoothstep(0.5, 1.8, px));
    var metal = mix(vec3<f32>(0.022, 0.026, 0.032), vec3<f32>(0.070, 0.055, 0.042), h) * (0.45 + 0.6 * a1 + 0.5 * a2);
    let f1 = abs(fract(v.uv / vec2<f32>(9.0, 5.0)) - 0.5) * vec2<f32>(9.0, 5.0);
    let groove = smoothstep(0.35, 0.10, min(4.5 - f1.x, 2.5 - f1.y) - px * 0.3) * (1.0 - smoothstep(0.3, 1.4, px));
    metal *= 1.0 - 0.6 * groove;
    // Light: teal from above and the portal, amber from the streets.
    let to_portal = normalize(PORTAL - v.p);
    var light = teal() * (0.55 * (0.5 + 0.5 * v.n.y) + 1.5 * max(dot(v.n, to_portal), 0.0) * exp(-distance(v.p, PORTAL) / 480.0));
    light += amber() * (0.55 * max(0.4 - 0.6 * v.n.y, 0.0)) * smoothstep(150.0, -350.0, v.p.y);
    light += vec3<f32>(0.10, 0.12, 0.14);
    var c = metal * light * 3.0;
    let edge = min(v.info.z - abs(v.uv.x), v.info.w - abs(v.uv.y));
    // Windows. When they get smaller than a pixel only their average is left.
    let walls = abs(v.n.y) < 0.5;
    let beat = F.clock.x;
    if walls && kind < 3.5 {
        let size = select(vec2<f32>(2.3, 3.4), vec2<f32>(1.5, 1.9), kind > 0.5 && kind < 1.5);
        let q = v.uv / size;
        let cell = floor(q);
        let on = hash21(cell + id * 3.1);
        let zone = n3(vec3<f32>(v.uv / vec2<f32>(110.0, 160.0) + id * 0.37, 0.1));
        let density = smoothstep(0.38, 0.68, zone.g) * 0.55 + 0.05 + select(0.0, 0.35, kind == 2.0);
        let f = abs(fract(q) - 0.5);
        let soft = clamp(px / size, vec2<f32>(0.02), vec2<f32>(0.5));
        let pane = smoothstep(vec2<f32>(0.33) + soft, vec2<f32>(0.33) - soft, f);
        let near_l = pane.x * pane.y * step(1.0 - density, on);
        let far_l = 0.40 * density;
        let lit = mix(near_l, far_l, smoothstep(0.35, 0.95, px / size.x));
        let hue_h = hash21(cell * 0.71 + id);
        var hue = mix(amber(), vec3<f32>(1.0, 0.80, 0.55), hue_h);
        hue = mix(hue, mix(teal(), vec3<f32>(0.8, 1.0, 1.0), 0.45), smoothstep(0.50, 0.60, zone.b));
        // Light chases up the walls on the beat.
        let row = floor(v.uv.y / 3.4) * 3.4;
        let chase = exp(-5.0 * fract(row / 150.0 - beat - h * 3.0)) * (0.4 + bass);
        let blink = 0.65 + 0.35 * sin(ph * (0.3 + on * 1.4) + on * 90.0);
        c += hue * lit * blink * (0.50 + 1.6 * chase) * (0.65 + 0.8 * hue_h);
    }
    // Neon along some edges and under the decks.
    if h > 0.62 && kind < 3.5 && kind != 1.0 {
        let strip = line_px(v.info.z - abs(v.uv.x) - 0.5, 0.22, px);
        let run = 0.30 + 1.6 * exp(-4.0 * fract(v.p.y / 260.0 - beat * 0.5 + h * 5.0)) * (0.3 + bass);
        c += select(teal(), select(amber(), vec3<f32>(1.0, 0.12, 0.30), h > 0.90), h > 0.78) * strip * run * 1.5 * select(0.0, 1.0, walls);
    }
    if kind == 2.0 || kind == 3.0 {
        let strip = line_px(v.uv.y + v.info.w * 0.55, 0.16, px) * select(0.0, 1.0, walls);
        let dash = smoothstep(0.30, 0.20, abs(fract(v.uv.x / 7.0) - 0.5));
        c += amber() * strip * mix(dash, 0.5, smoothstep(1.0, 4.0, px)) * 1.6;
    }
    if kind == 4.0 {
        // The portal's rings: lit inside, with lights that run round.
        let inner = max(dot(v.n, normalize(PORTAL - v.p)), 0.0);
        c += teal() * inner * 0.55 * (0.8 + 0.5 * bass);
        let seg = floor(v.info.y);
        let run = exp(-6.0 * fract(seg / 72.0 * 3.0 - ph * 0.35));
        let lamp = smoothstep(0.55, 0.25, length(v.uv / max(v.info.zw, vec2<f32>(0.1))));
        c += mix(teal(), vec3<f32>(1.0), 0.5) * lamp * (0.15 + 2.2 * run) * step(0.7, abs(v.n.z));
        c += teal() * line_px(edge - 0.7, 0.35, px) * 0.55;
    }
    if kind == 5.0 {
        c += vec3<f32>(1.0, 0.10, 0.06) * smoothstep(0.92, 0.97, abs(v.uv.y) / v.info.w) * (0.4 + 2.0 * pow(0.5001 + 0.5 * sin(ph * 2.0 + id), 8.0));
    }
    return vec4<f32>(into_fog(c * F.world.w, v.p, v.pos.xy), cover);
}
fn line_px(x: f32, w: f32, px: f32) -> f32 {
    let s = max(w, px * 0.75);
    return exp(-sq(x / s)) * w / s;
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
    let ripple = pow(0.5001 + 0.5 * sin(r * 26.0 - ph * 3.5), 6.0) * F.world2.w * r;
    var c = teal() * (0.16 + 0.55 * mist + 0.25 * ripple) + vec3<f32>(0.75, 0.95, 0.90) * (0.45 * exp(-r * r * 3.0) + 0.30 * mist * mist);
    c += amber() * 0.22 * smoothstep(0.55, 1.0, r) * f.b;
    c *= 0.85 + 0.15 * F.world3.y;
    let k = shown(CITY) * smoothstep(0.0, 0.8, F.world2.x);
    let cover = inside * 0.92 * smoothstep(0.0, 0.8, F.world2.x) * share(CITY);
    return vec4<f32>((c * inside * 0.66 + teal() * halo) * k, cover);
}

// --- tiny lights everywhere ---
struct DotV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
}
@vertex
fn vs_lamps(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> DotV {
    // They hang in columns and rows, as if on buildings the fog hides.
    let col = i / 24u;
    let h = seed3(col, 400u);
    let g = seed3(i, 403u);
    let a = h.x * TAU;
    let d = 130.0 + 1500.0 * h.y;
    let out = vec3<f32>(sin(a), 0.0, cos(a));
    let side = vec3<f32>(out.z, 0.0, -out.x);
    let depth_y = h.z * h.z;
    var p = CHURCH + out * d + side * (floor(g.x * 9.0) - 4.0) * 6.5;
    p.y = 330.0 - 1150.0 * depth_y + (floor(g.y * 40.0) - 20.0) * 4.6;
    let dist = distance(p, F.eye.xyz);
    let s = sprite(p, 0.55, 0.62, v);
    if under(p) || (p.z < -110.0 && abs(p.x) < 185.0 && p.y > -70.0) {
        return DotV(NOWHERE, vec2<f32>(0.0), vec3<f32>(0.0));
    }
    let chase = exp(-5.0 * fract(p.y / 210.0 - F.clock.x + h.x * 4.0)) * (0.4 + F.world2.w);
    let tw = 0.7 + 0.3 * sin(phase() * (1.0 + 3.0 * g.z) + g.x * 50.0);
    let c = select(mix(amber(), vec3<f32>(1.0, 0.85, 0.6), g.z), mix(teal(), vec3<f32>(0.8, 1.0, 1.0), g.z * 0.6), h.x * 7.0 - floor(h.x * 7.0) > 0.58);
    let low = 1.0 + 0.8 * smoothstep(-80.0, -700.0, p.y);
    let air = exp(-pow(dist / 1000.0, 1.2) * low);
    return DotV(s.pos, s.q.xy, c * air * tw * (0.9 + 2.6 * chase) * max(s.gain, 0.30) * 1.6 * solid(CITY) * F.world.w);
}
@fragment
fn fs_lamps(v: DotV) -> @location(0) vec4<f32> {
    let r = dot(v.q, v.q);
    return vec4<f32>(v.c * (exp(-r * 5.0) + 0.12 * exp(-r * 1.5)) * max(1.0 - r, 0.0), 0.0);
}

// --- traffic ---
struct CarV {
    @builtin(position) pos: vec4<f32>,
    @location(0) q: vec4<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
    @location(2) p: vec3<f32>,
}
@vertex
fn vs_traffic(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CarV {
    let lane = i % 26u;
    let h = seed3(lane, 500u);
    let g = seed3(lane, 503u);
    let k = seed3(i, 506u);
    let a = h.x * TAU;
    let out = vec3<f32>(sin(a), 0.0, cos(a));
    let dir = vec3<f32>(out.z, 0.0, -out.x);
    let d = 72.0 + 480.0 * h.y;
    let long = 1500.0;
    let flow = select(-1.0, 1.0, i % 52u < 26u);
    let speed = 38.0 + 30.0 * g.x;
    let x = (fract(k.x + flow * phase() * speed / long) - 0.5) * long;
    let level = -20.0 - 300.0 * h.z * h.z + 190.0 * g.y * step(0.5, g.z);
    // Two directions side by side, a gentle sag, and lanes a few cars wide.
    var p = CHURCH + out * (d + flow * 3.0 + (k.y - 0.5) * 2.0) + dir * x;
    p.y = level + (k.z - 0.5) * 1.6 + 26.0 * sin(x * 0.0035 + h.x * 9.0);
    let away = p - F.eye.xyz;
    let front = dot(dir * flow, away) < 0.0;
    let bm = beam(p, p + dir * flow * (1.6 + 2.4 * k.y), 0.11, 0.55, v);
    let c = select(vec3<f32>(1.0, 0.10, 0.05), mix(vec3<f32>(1.0, 0.86, 0.62), vec3<f32>(0.75, 0.95, 1.0), k.z), front);
    let l = length(away);
    let fade = smoothstep(0.5, 0.42, abs(x) / long) * exp(-pow(l / 900.0, 1.2));
    return CarV(bm.pos, bm.q, c * max(bm.gain, 0.22) * fade * 3.4 * solid(CITY) * F.world.w, p);
}
@fragment
fn fs_traffic(v: CarV) -> @location(0) vec4<f32> {
    if under(v.p) {
        discard;
    }
    return vec4<f32>(v.c * beam_light(v.q), 0.0);
}
