// The new look of the stone: bounced light from probes, contact shadows, soft shadows, scanned materials and
// physically based highlights. Needs gi_common.wgsl.

@group(3) @binding(0) var contact_tex: texture_2d<f32>; // half size: open 0..1, distance
@group(3) @binding(1) var sh_r: texture_3d<f32>;
@group(3) @binding(2) var sh_g: texture_3d<f32>;
@group(3) @binding(3) var sh_b: texture_3d<f32>;
@group(3) @binding(4) var sh_samp: sampler;
@group(3) @binding(5) var skin_tex: texture_2d_array<f32>; // colour over its average / 2
@group(3) @binding(6) var form_tex: texture_2d_array<f32>; // normal xy, roughness, height
@group(3) @binding(7) var skin_samp: sampler;

const LOOK_SKY: f32 = 0.45;
const LOOK_KEY: f32 = 1.45;
const TILES: array<f32, 5> = array<f32, 5>(0.55, 0.9, 0.42, 1.6, 0.8); // per metre

// ---------------------------------------------------------------- shadows

var<private> pixel: vec2<f32>; // set by look_contact

fn look_shadow(k: u32, p: vec3<f32>, n: vec3<f32>, l: vec3<f32>) -> f32 {
    let q = F.key_vp[k] * vec4<f32>(p + n * 0.05 + l * 0.05, 1.0);
    if q.w <= 0.05 { return 0.0; }
    let ndc = q.xy / q.w;
    if max(abs(ndc.x), abs(ndc.y)) >= 1.0 { return 0.0; }
    let uv = ndc * vec2<f32>(0.5, -0.5) + 0.5;
    let z = q.z / q.w;
    if MIRROR {
        return textureSampleCompareLevel(shadow_tex, shadow_samp, uv, k, z);
    }
    let size = f32(textureDimensions(shadow_tex).x);
    // A lamp half a metre wide: what is far behind the edge that shades it gets a wide soft rim.
    let per_m = 0.5 / F.key_dir[k].w; // uv per metre, one metre from the light
    // Neighbouring pixels turn the pattern by different, evenly spread amounts, so it reads as a smooth rim.
    let spin = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715)))) * TAU;
    let wide = clamp(0.30 * per_m / q.w * 0.5, 1.5 / size, 0.012);
    var near = 0.0;
    var found = 0.0;
    for (var i = 0; i < 8; i++) {
        let r = sqrt((f32(i) + 0.5) / 8.0) * wide;
        let a = f32(i) * 2.3999632 + spin;
        let d = textureLoad(shadow_tex, vec2<i32>((uv + r * vec2<f32>(cos(a), sin(a))) * size), k, 0);
        if d > z * 1.004 {
            near += q.w * z / d; // distance of what is in the way
            found += 1.0;
        }
    }
    if found < 0.5 { return 1.0; }
    near /= found;
    let rim = clamp(0.30 * (q.w - near) / max(near, 0.5) * per_m / q.w, 1.2 / size, 0.012);
    let taps = select(8, 14, S.counts.y > 1u);
    var s = 0.0;
    for (var i = 0; i < taps; i++) {
        let r = sqrt((f32(i) + 0.5) / f32(taps)) * rim;
        let a = f32(i) * 2.3999632 + spin;
        s += textureSampleCompareLevel(shadow_tex, shadow_samp, uv + r * vec2<f32>(cos(a), sin(a)), k, z);
    }
    return s / f32(taps);
}

// A lamp the size of a bowl: hardly any light past the edge, the rest comes back from the walls.
fn look_wrap(nl: f32, ao: f32) -> f32 {
    let wrap = max((nl + 0.06) / 1.06, 0.0);
    return wrap * (0.45 + 0.55 * wrap) * 1.75 * (0.35 + 0.65 * ao);
}

// Darkness in corners and under edges, from the picture's depth (contact.wgsl).
fn look_contact(at: vec2<f32>, dist: f32) -> f32 {
    pixel = at;
    if MIRROR { return 1.0; }
    let hs = vec2<i32>(textureDimensions(contact_tex));
    let hp = at * 0.5 - 0.5;
    let base = vec2<i32>(floor(hp));
    let f = hp - floor(hp);
    var sum = 0.0;
    var all = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<i32>(i & 1, i >> 1);
        let t = textureLoad(contact_tex, clamp(base + o, vec2<i32>(0), hs - 1), 0).xy;
        let near = select(1.0 - f, f, o == vec2<i32>(1));
        let off = abs(t.y - dist) / (0.05 + dist * 0.02);
        let w = (near.x * near.y + 0.01) / (1.0 + off * off * 8.0);
        sum += t.x * w;
        all += w;
    }
    return sum / max(all, 1e-5);
}

// ---------------------------------------------------------------- materials

// GGX. `gloss` stands for the roughness: alpha^2 = 2 / (gloss + 2).
fn look_glint(n: vec3<f32>, l: vec3<f32>, v: vec3<f32>, gloss: f32) -> f32 {
    let h = normalize(l + v);
    let nh = max(dot(n, h), 0.0);
    let nv = max(dot(n, v), 0.03);
    let nl = max(dot(n, l), 0.03);
    let a2 = 2.0 / (gloss + 2.0);
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let vis = 0.5 / mix(2.0 * nl * nv, nl + nv, sqrt(a2));
    // Every surface mirrors at a glancing angle.
    let edge = 1.0 + 6.0 * falloff(max(dot(l, h), 0.0), 5.0);
    return min(a2 / (d * d) * vis * edge, 40.0);
}

struct Tex {
    skin: vec3<f32>,
    form: vec4<f32>, // rough, height, 0, 0
    bump: vec3<f32>,
}
// A material wrapped round the stone from three sides.
fn wrapped(at: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, n: vec3<f32>, layer: i32) -> Tex {
    var w = pow(abs(n), vec3<f32>(5.0));
    w /= w.x + w.y + w.z;
    var o = Tex(vec3<f32>(0.0), vec4<f32>(0.0), vec3<f32>(0.0));
    var all = 0.0;
    let fine = F.land3.z;
    for (var a = 0; a < 3; a++) {
        if w[a] < 0.06 { continue; }
        // Seen along x: z across, y up; along y: x, z; along z: x, y.
        var uv = at.zy;
        var gx = dx.zy;
        var gy = dy.zy;
        if a == 1 { uv = at.xz; gx = dx.xz; gy = dy.xz; }
        if a == 2 { uv = at.xy; gx = dx.xy; gy = dy.xy; }
        let c = textureSampleGrad(skin_tex, skin_samp, uv, layer, gx * fine, gy * fine).rgb;
        // Shapes no finer than the finished picture shows: glints on them would flicker.
        let m = textureSampleGrad(form_tex, skin_samp, uv, layer, gx * F.land3.w, gy * F.land3.w);
        let t = m.xy * 2.0 - 1.0;
        o.skin += c * w[a];
        o.form += vec4<f32>(m.zw, 0.0, 0.0) * w[a];
        if a == 0 { o.bump += vec3<f32>(0.0, t.y, t.x) * w[a]; }
        if a == 1 { o.bump += vec3<f32>(t.x, 0.0, t.y) * w[a]; }
        if a == 2 { o.bump += vec3<f32>(t.x, t.y, 0.0) * w[a]; }
        all += w[a];
    }
    o.skin /= all;
    o.form /= all;
    return o;
}

fn look_surface(s: ptr<function, Surface>, i: VsOut, nl: vec3<f32>, kind: u32, fresh: f32, px: f32) {
    var layer = 0;
    if kind == 1u { layer = 2; }
    if kind == 2u { layer = 3; }
    if kind == 4u { layer = 4; }
    if kind == 6u { layer = 1; }
    let seed = pieces[i.ids.x].pos.w;
    var tiles = TILES;
    let k = tiles[layer];
    let at = i.local.xyz * k + seed * vec3<f32>(17.31, 5.77, 9.13);
    let dx = dpdx(i.local.xyz) * k;
    let dy = dpdy(i.local.xyz) * k;
    var t = wrapped(at, dx, dy, nl, layer);
    if layer == 0 {
        // Eight centuries of weather: the smooth dressed face has flaked off in patches, most of all along
        // the edges, down to the rougher stone. Where it broke today it is all rough.
        let where_ = textureSampleLevel(cells_tex, repeat_samp, i.rest.xyz * 0.13, 0.0).a * 0.6
            + textureSampleLevel(grain_tex, repeat_samp, i.rest.xyz * 0.47, 0.0).a * 0.4;
        let flaked = smoothstep(0.55, 0.66, where_ + 0.16 * (0.5 - t.form.y) + 0.10 * i.normal.w * i.normal.w);
        let k = max(flaked * 0.95, fresh);
        if k > 0.02 {
            let r = wrapped(at * 0.85 + 0.37, dx * 0.85, dy * 0.85, nl, 1);
            // The same stone inside, so mostly its light and dark, little of its colour.
            let skin = mix(vec3<f32>(dot(r.skin, vec3<f32>(0.3, 0.59, 0.11))), r.skin, 0.35) * 0.75 + 0.115;
            t.skin = mix(t.skin, skin, k);
            t.form = mix(t.form, r.form, k);
            t.bump = mix(t.bump, r.bump * 1.15, k);
        }
        // The rim of a flake catches the light.
        t.skin *= 1.0 + 0.35 * flaked * (1.0 - flaked) * 4.0;
    }
    var strength = 1.0;
    var rough = clamp(t.form.x, 0.05, 1.0);
    var tint = 1.0;
    switch layer {
        case 2: {
            // Polished, but walked on for centuries.
            strength = 0.10;
            rough = 0.10 + 0.35 * rough;
            tint = 0.8;
        }
        case 3: {
            // Gold leaf over carving.
            strength = 0.45;
            rough = 0.22 + 0.35 * rough;
            tint = 0.5;
            (*s).albedo *= 0.35;
            (*s).f0 = vec3<f32>(0.98, 0.70, 0.32);
        }
        case 4: {
            strength = 0.8;
            rough = 0.35 + 0.45 * rough;
            (*s).f0 = vec3<f32>(0.04);
        }
        default: {
            strength = 1.7;
            rough = 0.55 + 0.45 * rough;
            (*s).f0 = vec3<f32>(0.04);
        }
    }
    // Paler, less yellow stone, so that coloured light stays the colour it is.
    if layer < 2 { (*s).albedo *= vec3<f32>(0.94, 0.99, 1.20); }
    (*s).albedo *= mix(vec3<f32>(1.0), t.skin * 2.0, tint) * (0.72 + 0.42 * t.form.y);
    (*s).bump = (*s).bump * 0.55 + t.bump * strength;
    // Curvature and carving finer than a pixel make a surface look rougher, instead of sparkling.
    let bend = dpdx(nl);
    let bend2 = dpdy(nl);
    let alpha = rough * rough;
    let a2 = min(alpha * alpha + min(0.5 * (dot(bend, bend) + dot(bend2, bend2)), 0.25) + 0.05 * clamp(px * 40.0 - 0.3, 0.0, 1.0), 1.0);
    (*s).gloss = 2.0 / max(a2, 2e-4) - 2.0;
}

// ---------------------------------------------------------------- light from all around

fn look_ambient(p: vec3<f32>, n: vec3<f32>, flat_n: vec3<f32>, rest: vec3<f32>, ao: f32) -> vec3<f32> {
    let k = in_grid(p);
    let bounced = toward(around_at(p + flat_n * 0.6), n, 2.0);
    // A little light that comes from nowhere keeps the darkest corners readable.
    let base = F.ambient.rgb * (0.55 + 0.35 * n.y + 0.3 * abs(n.x));
    // Bounced light inside a crease keeps some of its strength: pale stone passes it on.
    let open = mix(ao, 1.0, 0.18);
    // Light that has been round the walls keeps its colour here: real stone would grey it, and the show would
    // lose its punch.
    let grey = vec3<f32>(dot(bounced, vec3<f32>(0.2126, 0.7152, 0.0722)));
    let vivid = max(mix(grey, bounced, 1.3), vec3<f32>(0.0));
    return vivid * (1.45 * k * open * ao) + base * mix(1.0, 0.10, k) * ao;
}
fn look_gleam(p: vec3<f32>, n: vec3<f32>, flat_n: vec3<f32>, v: vec3<f32>, gloss: f32, f0: vec3<f32>, ao: f32) -> vec3<f32> {
    let a2 = 2.0 / (gloss + 2.0);
    let rough = sqrt(sqrt(a2));
    let r = reflect(-v, n);
    let env = toward(around_at(p + flat_n * 0.6 + r * 0.5), r, mix(3.4, 2.0, rough)) * in_grid(p) + F.ambient.rgb * 0.3;
    // Karis' fit of the environment term.
    let nv = max(dot(n, v), 0.0);
    let q = rough * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a = min(q.x * q.x, exp2(-9.28 * nv)) * q.x + q.y;
    let ab = vec2<f32>(-1.04, 1.04) * a + q.zw;
    return env * (f0 * ab.x + ab.y) * ao;
}

// 2 = stone that stands still: its picture may be steadied over time (settle.wgsl).
fn look_mark(i: VsOut) -> f32 {
    return select(1.0, 2.0, !MIRROR && poses[i.ids.x].pos.w <= 0.0 && F.floor.z <= 0.0);
}
