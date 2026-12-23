// Stone, marble, gold, glass and flames, lit by two shadowed key lights and the alcoves' lamps.
// What differs between the two looks is in look_classic.wgsl and look_new.wgsl (the `look_*` functions).

@group(2) @binding(0) var shadow_tex: texture_depth_2d_array;
@group(2) @binding(1) var shadow_samp: sampler_comparison;
@group(2) @binding(2) var mirror_tex: texture_2d<f32>;
@group(2) @binding(3) var clamp_samp: sampler;

override MIRROR: bool = false; // the floor's reflection: cheaper, and nothing below the floor

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) flow: f32,
    @location(3) traits: vec4<f32>, // vein, ao, edge, material
    @location(4) cell: u32,
    @location(5) piece: u32,
}
struct VsOut {
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(perspective, centroid) now: vec4<f32>,    // world, ao
    @location(1) @interpolate(perspective, centroid) rest: vec4<f32>,   // world at home, flow
    @location(2) @interpolate(perspective, centroid) local: vec4<f32>,  // on the stone (m), vein
    @location(3) @interpolate(perspective, centroid) normal: vec4<f32>, // module space, edge
    @location(4) @interpolate(flat) ids: vec3<u32>, // piece, cell, material
}

fn outside_mirror(y: f32) -> bool {
    return MIRROR && y < 0.0;
}

@vertex
fn vs_stone(v: VsIn) -> VsOut {
    let at = place(v.piece, v.pos);
    let p = pieces[v.piece];
    var o: VsOut;
    o.clip = F.view_proj * vec4<f32>(at.now, 1.0);
    o.now = vec4<f32>(at.now, v.traits.y);
    o.rest = vec4<f32>(at.rest, p.scale.w + p.flow_scale * v.flow);
    o.local = vec4<f32>(v.pos * p.scale.xyz, v.traits.x);
    o.normal = vec4<f32>(normalize(v.normal.xyz / p.scale.xyz), v.traits.z);
    o.ids = vec3<u32>(v.piece, v.cell, u32(v.traits.w * 255.0 + 0.5));
    return o;
}

struct DepthOut {
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) rest: vec3<f32>,
    @location(1) y: f32,
    @location(2) @interpolate(flat) zone: u32,
    @location(3) @interpolate(flat) worn: vec2<f32>, // crumbled, role
}
@vertex
fn vs_depth(@location(0) pos: vec3<f32>, @location(5) piece: u32) -> DepthOut {
    let at = place(piece, pos);
    var o: DepthOut;
    o.clip = F.view_proj * vec4<f32>(at.now, 1.0);
    o.rest = at.rest;
    o.y = at.now.y;
    o.zone = pieces[piece].zone;
    o.worn = poses[piece].shrink.yz;
    return o;
}
// How far a spot is from the edge of a hole, m (< 0 = gone), from a 0..1 field and its threshold.
fn to_edge(field: f32, gone: f32, px: f32) -> f32 {
    // Up close the 8-bit field is too coarse for a derivative: assume its usual slope there.
    let slope = mix(0.15, clamp(fwidth(field) / px, 0.02, 1.0), smoothstep(0.004, 0.015, px));
    return (field - gone) / slope;
}
// Only while there are holes. Their edges are smooth: as many samples as the pixel is covered.
@fragment
fn fs_dissolve(i: DepthOut) -> @builtin(sample_mask) u32 {
    let px = max(distance(i.rest, F.eye.xyz), 0.2) * F.cam_up.w * 2.0 * F.size.w;
    let skeleton = F.skin2.z;
    // Derivatives need every pixel to get here.
    var a = 1e3;
    if skeleton > 0.0 { a = to_edge(dissolve_at(i.rest), skeleton, px); }
    let b = to_edge(crumble_at(i.rest, i.zone, i.worn.y), i.worn.x, px);
    var d = 1e3;
    if skeleton > 0.0 && i.zone != ZONE_FLOOR { d = a; }
    if i.worn.x > 0.0 { d = min(d, b); }
    let cover = clamp(d / px + 0.5, 0.0, 1.0);
    if cover < 0.13 { discard; }
    return array<u32, 5>(0u, 8u, 9u, 11u, 0xffffffffu)[u32(cover * 4.0 + 0.5)];
}

// ---------------------------------------------------------------- light

struct Lit {
    diffuse: vec3<f32>,
    spec: vec3<f32>,
}

fn key_lights(p: vec3<f32>, n: vec3<f32>, flat_n: vec3<f32>, v: vec3<f32>, gloss: f32) -> Lit {
    var o = Lit(vec3<f32>(0.0), vec3<f32>(0.0));
    for (var k = 0u; k < 2u; k++) {
        if F.key_color[k].w < 0.5 { continue; }
        let to = F.key_pos[k].xyz - p;
        let d = length(to);
        let l = to / d;
        let nl = dot(n, l);
        if nl <= 0.0 { continue; }
        let c = dot(-l, F.key_dir[k].xyz);
        let edge = F.key_pos[k].w;
        let spot = smoothstep(edge, mix(edge, 1.0, 0.45), c);
        // From behind it counts for nothing (below): spare the shadow.
        if spot <= 0.0 || dot(flat_n, l) <= 0.0 { continue; }
        let s = look_shadow(k, p, flat_n, l);
        if s <= 0.0 { continue; }
        let x = d * 0.1;
        let fall = 1.0 / (0.25 + 0.75 * x * sqrt(x));
        let e = F.key_color[k].rgb * LOOK_KEY * (spot * s * fall * smoothstep(0.0, 0.08, dot(flat_n, l)));
        o.diffuse += e * nl;
        o.spec += e * nl * look_glint(n, l, v, gloss);
    }
    return o;
}

fn lamp_light(piece: u32, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>, gloss: f32, ao: f32) -> Lit {
    var o = Lit(vec3<f32>(0.0), vec3<f32>(0.0));
    let packed = vec2<u32>(pieces[piece].lamps0, pieces[piece].lamps1);
    for (var k = 0u; k < 8u; k++) {
        let i = (packed[k / 4u] >> ((k % 4u) * 8u)) & 255u;
        if i >= NUM_ALCOVES { break; }
        let lamp = F.alcove_color[i];
        if lamp.w <= 0.002 { continue; }
        let to = F.alcove_pos[i].xyz - p;
        let r = F.alcove_pos[i].w;
        let d2 = dot(to, to);
        let win = 1.0 - d2 / (r * r);
        if win <= 0.0 { continue; }
        let d = sqrt(d2);
        let l = to / max(d, 0.05);
        // Lamps shine out of their alcove; what is behind them only gets the bounce.
        let front = smoothstep(-0.75, 0.25, dot(-l, F.alcove_facing[i].xyz)) * 0.8 + 0.2;
        // Smoothly nothing beyond the alcove's mouth, so no stone's lamp list can show.
        let ahead = -dot(to, F.alcove_facing[i].xyz);
        let aside = sqrt(max(d2 - ahead * ahead, 0.0)) / (5.5 + 0.8 * max(ahead, 0.0));
        let cone = 1.0 - smoothstep(0.65, 1.0, aside);
        if cone <= 0.0 { continue; }
        let fall = win * win / (0.07 + d2 * 0.105) * front * cone;
        // Hot near the lamp, deep colour farther out.
        let pure = lamp.rgb / max(max(lamp.r, max(lamp.g, lamp.b)), 1e-4);
        let c = lamp.rgb * mix(vec3<f32>(1.0), pure, min(d * 0.2, 1.2)) + vec3<f32>(0.14, 0.12, 0.10) * (lamp.w / (0.4 + d2));
        let nl = dot(n, l);
        o.diffuse += c * fall * look_wrap(nl, ao);
        if nl > 0.0 { o.spec += lamp.rgb * fall * nl * look_glint(n, l, v, gloss); }
    }
    return o;
}

// ---------------------------------------------------------------- materials

fn glass_color(i: VsOut) -> vec3<f32> {
    let h = hash11(f32(i.ids.y % 4096u) + 0.37);
    let h2 = hash11(f32(i.ids.y % 4096u) * 1.7 + 11.1);
    // Jewel tones, most of them near the theme.
    let a = h * TAU;
    let pure = pow(max(vec3<f32>(0.5) + 0.5 * cos(vec3<f32>(a, a - 2.09, a + 2.09)), vec3<f32>(0.0)), vec3<f32>(1.8));
    var theme = F.colors[0].rgb;
    if h2 > 0.45 { theme = F.colors[1].rgb; }
    if h2 > 0.7 { theme = F.colors[2].rgb * 1.8; }
    if h2 > 0.9 { theme = F.colors[3].rgb; }
    return mix(theme, pure, 0.30) + 0.02;
}

// What a look may change about a stone before it is lit.
struct Surface {
    albedo: vec3<f32>,
    bump: vec3<f32>,
    gloss: f32,
    f0: vec3<f32>,
}

struct StoneOut {
    @location(0) color: vec4<f32>,
}

fn dist_to(p: vec3<f32>) -> f32 {
    return dot(p - F.eye.xyz, F.cam_fwd.xyz + F.cam_right.xyz * F.formation.z);
}

// How far the floor has turned to the neon world's dark glass, which dims everything on it to GLASS.
const GLASS: f32 = 0.55;
fn neon_floor(rest: vec3<f32>) -> f32 {
    let sk = F.skin2.z;
    return max(smoothstep(0.0, 0.06, sk - dissolve_at(rest) * 0.98) * step(1e-4, sk), F.floor.y);
}
// What the mirrored view shows here.
fn reflection(clip: vec2<f32>, g1: vec4<f32>, g2: vec4<f32>, dist: f32, fres: f32) -> vec3<f32> {
    // It shares our screen coordinates. A breath of waviness, more blur far off.
    let wave = (g1.xy + g2.yz - 1.0) * vec2<f32>(0.010, 0.030) / (1.0 + dist * 0.10);
    let uv = clip * F.size.zw + wave;
    let blur = vec2<f32>(0.0012, 0.0045) * (0.5 + min(dist, 30.0) * 0.05);
    var r = textureSampleLevel(mirror_tex, clamp_samp, uv, 0.0).rgb * 0.36;
    r += textureSampleLevel(mirror_tex, clamp_samp, uv + blur, 0.0).rgb * 0.16;
    r += textureSampleLevel(mirror_tex, clamp_samp, uv - blur, 0.0).rgb * 0.16;
    r += textureSampleLevel(mirror_tex, clamp_samp, uv + vec2<f32>(blur.x, -blur.y) * 2.0, 0.0).rgb * 0.16;
    r += textureSampleLevel(mirror_tex, clamp_samp, uv - vec2<f32>(blur.x, -blur.y) * 2.0, 0.0).rgb * 0.16;
    let polish = (0.13 + 0.87 * fres) * (0.85 + 0.3 * g2.a);
    return r * polish;
}
// The same for a polished stone by itself, with shade's numbers.
fn mirrored_light(i: VsOut) -> vec3<f32> {
    let shift = pieces[i.ids.x].pos.w * vec3<f32>(7.31, 3.77, 5.13);
    let g1 = textureSample(grain_tex, repeat_samp, i.local.xyz * 0.95 + shift);
    let g2 = textureSample(grain_tex, repeat_samp, i.local.xyz * 0.21 + shift);
    let flat_n = quat_rotate(poses[i.ids.x].quat, normalize(i.normal.xyz));
    let to_eye = F.eye.xyz - i.now.xyz;
    let dist = length(to_eye);
    let nv = max(dot(flat_n, to_eye / max(dist, 1e-3)), 0.02);
    let k = smoothstep(0.8, 0.98, flat_n.y) * step(i.now.y, 0.35) * step(0.5, S.eye.w);
    return reflection(i.clip.xy, g1, g2, dist, 0.05 + 0.95 * falloff(nv, 4.0)) * k * mix(1.0, GLASS, neon_floor(i.rest.xyz));
}

fn shade(i: VsOut, front: bool) -> vec4<f32> {
    let piece = i.ids.x;
    let zone = pieces[piece].zone;
    let seed = pieces[piece].pos.w;
    let loose = poses[piece].pos.w;
    let q = poses[piece].quat;
    let mat_id = i.ids.z;
    let p = i.now.xyz;
    let rest = i.rest.xyz;
    let ao_raw = i.now.w * look_contact(i.clip.xy, dist_to(i.now.xyz));
    let flow = i.rest.w;
    let to_eye = F.eye.xyz - p;
    let dist = length(to_eye);
    let v = to_eye / max(dist, 1e-3);
    let px = dist * F.cam_up.w * 2.0 * F.size.w; // a pixel, m
    // Lines finer than a pixel fade instead of shimmering.
    // Both are interpolated over whole faces: a vein is a line at most 4 cm to each side of its spine,
    // an edge one of 2 cm.
    let off_vein = (1.0 - i.local.w) * px / max(fwidth(i.local.w), 1e-4);
    let vein = i.local.w * (0.12 + 0.88 * (1.0 - smoothstep(0.018, 0.045 + px, off_vein))) * clamp(0.035 / px, 0.30, 1.0);
    let off_edge = (1.0 - i.normal.w) * px / max(fwidth(i.normal.w), 1e-4);
    let edge = i.normal.w * (1.0 - smoothstep(0.006, 0.022 + px, off_edge)) * clamp(0.014 / px, 0.12, 1.0);
    var nl = normalize(i.normal.xyz);
    if !front { nl = -nl; }
    let flat_n = quat_rotate(q, nl);
    let ao = ao_raw * ao_raw;

    // Grain sticks to the stone: sampled in its own space.
    let shift = seed * vec3<f32>(7.31, 3.77, 5.13);
    let g1 = textureSample(grain_tex, repeat_samp, i.local.xyz * 0.95 + shift);
    let g2 = textureSample(grain_tex, repeat_samp, i.local.xyz * 0.21 + shift);
    let near = 1.0 / (1.0 + dist * 0.05);

    // How far this spot is from the dissolving edge, in metres.
    var to_rim = 1e3;
    if F.skin2.z > 0.0 {
        to_rim = to_edge(dissolve_at(rest), F.skin2.z, px);
    }
    // ... and from where it broke off.
    var to_break = 1e3;
    let worn = poses[piece].shrink.y;
    if worn > 0.0 { to_break = to_edge(crumble_at(rest, zone, poses[piece].shrink.z), worn, px); }

    if mat_id == 5u {
        // Candle flames.
        let f = 0.75 + 0.35 * noise3(vec3<f32>(seed * 77.0, f32(i.ids.y % 97u), F.eye.w * 7.0));
        return vec4<f32>(vec3<f32>(1.0, 0.50, 0.14) * (5.0 * f), 0.0);
    }
    if mat_id == 3u {
        let jewel = glass_color(i);
        let n = noise3(rest * vec3<f32>(2.3, 1.7, 2.3)) * 0.5 + g2.a * 0.7;
        let hot = max(jewel.r, max(jewel.g, jewel.b));
        var c = jewel * (F.ambient.w * (0.40 + 1.0 * n * n + 0.5 * n));
        c += jewel * S.world_light.rgb * 1.3;
        c += jewel / max(hot, 0.05) * pulse_light(flow, rest.z, zone, 0.6) * 0.35;
        c *= 1.0 - 0.75 * edge;
        // A faint gleam of the glass itself from inside.
        let keys = key_lights(p, flat_n, flat_n, v, 90.0);
        c += keys.spec * 0.12;
        return vec4<f32>(min(c, vec3<f32>(12.0)), 0.30 * (1.0 - edge));
    }

    // ---- surface
    var bump = ((g1.xyz - 0.5) * 0.8 * near + (g2.xyz - 0.5) * 0.5) * (1.0 - 0.6 * edge);
    var albedo = vec3<f32>(0.62, 0.55, 0.45);
    var gloss = 14.0;
    var f0 = vec3<f32>(0.025);
    var joint = 0.0;
    var reflect_k = 0.0;
    let rest_n = quat_rotate(pieces[piece].quat, nl);
    if mat_id == 0u {
        // Ashlar: courses of blocks, each a little different.
        let wall = smoothstep(0.75, 0.45, abs(rest_n.y)) * smoothstep(0.6, 0.2, vein);
        let h = 0.62;
        let row = floor(rest.y / h);
        let along = select(rest.x, rest.z, abs(rest_n.x) > abs(rest_n.z)) / 1.24 + 0.5 * (row - 2.0 * floor(row * 0.5));
        let col = floor(along);
        let tone = hash31(vec3<f32>(row, col, floor(seed * 64.0)));
        let fy = abs(fract(rest.y / h + 0.5) - 0.5) * h;
        let fx = abs(fract(along + 0.5) - 0.5) * 1.24;
        let w = 0.004;
        let seam = max(1.0 - smoothstep(w, w + 0.008 + px, fy), 1.0 - smoothstep(w, w + 0.008 + px, fx));
        joint = seam * wall * min(1.0, 0.03 / (px + 0.012));
        albedo *= 0.80 + 0.34 * mix(0.5, tone, wall) + 0.28 * (g2.a - 0.5) + 0.22 * (g1.a - 0.5);
        albedo = mix(albedo, albedo * vec3<f32>(1.05, 0.93, 0.78), hash11(seed * 513.0 + row));
        // Soot and age gather in the hollows.
        albedo *= mix(vec3<f32>(0.55, 0.47, 0.40), vec3<f32>(1.0), smoothstep(0.1, 0.75, ao_raw));
        albedo *= 1.0 - 0.42 * joint;
        albedo *= 1.0 + 0.35 * edge;
    } else if mat_id == 1u {
        let vv = textureSample(cells_tex, repeat_samp, rest * 0.11 + shift);
        let line = smoothstep(0.80, 0.99, vv.b);
        albedo = mix(vec3<f32>(0.030, 0.032, 0.038), vec3<f32>(0.085, 0.085, 0.095), hash11(seed * 91.0 + f32(i.ids.y % 1024u)));
        albedo += vec3<f32>(0.20, 0.18, 0.15) * line * 0.8;
        gloss = 160.0;
        f0 = vec3<f32>(0.045);
        bump *= 0.05;
        reflect_k = smoothstep(0.8, 0.98, flat_n.y);
    } else if mat_id == 2u {
        albedo = vec3<f32>(0.50, 0.30, 0.085);
        gloss = 46.0;
        f0 = vec3<f32>(0.95, 0.60, 0.20);
        bump *= 0.7;
    } else {
        let ring = 0.5 + 0.5 * sin(rest.x * 9.0 + g2.a * 14.0 + rest.y * 2.0);
        albedo = vec3<f32>(0.17, 0.082, 0.036) * (0.7 + 0.6 * ring);
        gloss = 30.0;
        f0 = vec3<f32>(0.04);
    }
    let inside = !front && mat_id != 3u;
    if inside {
        // The broken inside of the stone: rough rubble, no carving, no marbling.
        albedo = vec3<f32>(0.30, 0.25, 0.20) * (0.45 + 0.9 * g1.a);
        bump = (g1.xyz - 0.5) * 1.6 + (g2.xyz - 0.5) * 0.8;
        f0 = vec3<f32>(0.0);
        reflect_k = 0.0;
    }
    // Fresh stone along the break, lighter and rougher.
    let fresh = 1.0 - smoothstep(0.02, 0.10 + 0.16 * g1.a, to_break);
    albedo = mix(albedo, vec3<f32>(0.70, 0.62, 0.52) * (0.55 + 0.7 * g1.a), 0.75 * fresh * f32(mat_id == 0u && !inside));
    bump += (g1.xyz - 0.5) * 1.4 * fresh;
    // The look's own materials (nothing in the classic one).
    var skin = Surface(albedo, bump, gloss, f0);
    look_surface(&skin, i, nl, select(mat_id, 6u, inside), max(fresh, 0.0) * f32(mat_id == 0u), px);
    albedo = skin.albedo;
    bump = skin.bump;
    gloss = skin.gloss;
    f0 = skin.f0;
    let n = normalize(flat_n + quat_rotate(q, bump));

    // ---- light
    let keys = key_lights(p, n, flat_n, v, gloss);
    let lamps = lamp_light(piece, p, n, v, gloss, ao);
    var light = look_ambient(p, n, flat_n, rest, ao);
    light += keys.diffuse * (0.35 + 0.65 * smoothstep(0.0, 0.6, ao_raw)) + lamps.diffuse;
    // The world shines in where the walls are gone; loose stones hang right in it.
    let open = max(S.world_light.w * 0.35, loose);
    let rim = falloff(max(dot(n, v), 0.0), 3.0);
    let sky = S.world_light.rgb * (0.3 + 0.7 * max(dot(n, normalize(vec3<f32>(0.35, 0.5, -0.8))), 0.0)) * (0.4 + 0.6 * ao);
    light += sky * open * 0.9 * LOOK_SKY;
    // Neon over the stone: every edge is a tube that lights the stone beside it, and all of them the room.
    let neon = F.floor.w;
    if neon > 0.003 {
        let hue = mix(F.colors[0].rgb, F.colors[1].rgb, 0.5 + 0.5 * sin(rest.z * 0.09 + flow * 0.11 - F.stone.w * 0.25));
        let beside = max(exp(-max(off_edge, 0.0) * 3.2), 0.9 * exp(-max(off_vein, 0.0) * 2.6) * f32(i.local.w > 0.02));
        light += hue * neon * (0.95 * beside * (0.3 + 0.7 * ao_raw) + 0.16 * (0.5 + 0.5 * ao)) * select(1.0, 0.5, zone == ZONE_FLOOR);
    }
    if loose > 0.0 {
        // Flying stones are lit from within the swarm, in the theme's colours, and it beats.
        let core = vec3<f32>(0.0, 15.0, p.z * 0.75 - 9.0) - p;
        let cd = length(core);
        let inner = max(dot(n, core / max(cd, 0.1)), 0.0) / (0.6 + cd * cd * 0.004);
        let c = mix(F.colors[0].rgb, F.colors[1].rgb, 0.5 + 0.5 * sin(p.z * 0.11 + p.x * 0.07 + F.stone.w * 0.3));
        light += c * inner * loose * (0.45 + 0.8 * F.world3.y + 0.4 * F.stone.z);
    }
    var color = albedo * light;
    // Tiny polished pieces far away would sparkle.
    let shine = (keys.spec + lamps.spec) * clamp(0.012 / px, 0.08, 1.0);
    color += f0 * shine * (0.35 + 0.65 * ao);
    if mat_id == 2u {
        // Gold mirrors the whole coloured room, not just the lamps.
        let around = lamps.diffuse * 0.7 + keys.diffuse * 0.25 + F.ambient.rgb * 2.0 + S.world_light.rgb * open;
        color += f0 * around * (0.35 + rim) * ao * clamp(0.02 / px, 0.25, 1.0);
        // Trodden dull underfoot, or a key light turns the inlay into the brightest thing in the room.
        if zone == ZONE_FLOOR { color *= 0.2; }
    }
    color += S.world_light.rgb * rim * open * 0.55;
    color += look_gleam(p, n, flat_n, v, gloss, f0, ao);

    // ---- projections
    if F.skin.w > 0.001 && mat_id != 1u && !inside {
        let s = Spot(rest, unroll(rest, rest_n), rest_n, flow, vein, edge, ao_raw, px);
        // The projectors stand along the nave's axis: they rake the walls, and hardly reach the aisles, so
        // that the alcoves keep their own light.
        let to_axis = vec3<f32>(-rest.x, 6.0 - rest.y, (F.eye.z - rest.z) * 0.25);
        let facing = max(dot(normalize(rest_n + quat_rotate(pieces[piece].quat, bump)), normalize(to_axis)), 0.0);
        let transept = smoothstep(-43.0, -45.0, rest.z) * smoothstep(-54.0, -52.0, rest.z);
        let ax = abs(rest.x);
        let reach = 1.0 - 0.80 * mix(smoothstep(7.4, 9.5, ax), smoothstep(12.0, 20.0, ax) * 0.6, transept);
        let sticks = mix(albedo, vec3<f32>(luminance(albedo)), 0.7) * 1.35 + f0 * 0.25;
        color += skin_light(s) * sticks * (0.12 + 0.88 * ao) * (0.14 + 0.86 * facing) * reach * select(1.0, 0.09, zone == ZONE_FLOOR) * (1.0 - 0.5 * joint);
    }

    // ---- light inside the stone
    let theme = mix(F.colors[0].rgb, F.colors[1].rgb, 0.5 + 0.5 * sin(flow * 0.22 + rest.z * 0.07));
    if mat_id != 4u && !inside {
        let pulses = pulse_light(flow, rest.z, zone, 0.5);
        var glow = vec3<f32>(0.0);
        let floor_dim = select(1.0, 0.35, zone == ZONE_FLOOR);
        if vein > 0.004 {
            let breath = 0.65 + 0.35 * sin(flow * 0.7 - F.stone.w * 1.3 + rest.z * 0.23);
            let v2 = vein * vein;
            // Light runs in thin threads inside the stone, not as flat paint. Far off they blend.
            let at = vec3<f32>(rest.x * 3.4, flow * 0.22 - F.stone.w * 0.05, rest.z * 3.4);
            let blur = max(log2(px * 3.4 * 64.0), 0.0);
            let fibre = textureSampleLevel(grain_tex, repeat_samp, at, blur).a;
            let threads = select(0.8, mix(0.10 + 2.6 * smoothstep(0.47, 0.72, fibre), 0.9, clamp(blur * 0.4, 0.0, 1.0)) + 0.6 * edge, zone != ZONE_FLOOR);
            glow += theme * (F.stone.x * breath * v2 * 0.75 * threads);
            glow += pulses * (v2 * 2.4 * threads);
            let strength = max(pulses.r, max(pulses.g, pulses.b));
            glow += F.colors[3].rgb * (strength * strength * v2 * v2 * 0.35 * threads);
        }
        // Marbling in the plain stone: a faint net that lights up as a front passes.
        if S.counts.x > 0u || F.stone.x > 0.01 {
            let m = textureSampleLevel(cells_tex, repeat_samp, rest * 0.085, 0.0);
            let m2 = textureSampleLevel(cells_tex, repeat_samp, rest * 0.19 + 0.4, 0.0);
            let net = smoothstep(0.86, 1.0, m.b) * (0.4 + 0.6 * m2.a) + 0.5 * smoothstep(0.88, 1.0, m2.b) * m.a;
            let k = select(net, net * 0.6, mat_id == 1u);
            glow += (pulses * 0.75 + theme * F.stone.x * F.stone.x * 0.10) * k * (1.0 - vein);
            // Light seeps through the whole block behind the front.
            glow += pulses * albedo * 0.10;
        }
        color += glow * floor_dim;
    }

    // ---- cracks
    let crack = max(F.stone.y, loose * 0.35);
    if crack > 0.003 {
        let c1 = textureSampleLevel(cells_tex, repeat_samp, rest * 0.115 + seed * 0.0, 0.0);
        let w = 0.02 + 0.07 * crack;
        let d = min(c1.r, c1.g * 1.6 + 0.04);
        let reach = smoothstep(1.05 - crack, 1.3 - crack, 0.25 + 0.75 * c1.a);
        let line = 1.0 - smoothstep(w * 0.25, w * 0.5 + px * 0.25, d);
        let halo = exp(-d * (24.0 - 10.0 * crack));
        let flick = 0.75 + 0.25 * sin(F.eye.w * 9.0 + rest.y * 3.0 + rest.z * 2.0);
        let heat = mix(F.colors[1].rgb, F.colors[0].rgb, 0.4);
        let hot = max(line, joint * 0.12) * reach * flick * select(select(1.0, 0.0, mat_id == 4u), 0.35, mat_id == 1u) / (1.0 + px * 12.0);
        color *= 1.0 - 0.6 * line * reach;
        color += (heat * 2.6 + F.colors[3].rgb * 0.8) * hot * crack;
        color += heat * halo * reach * crack * 0.16 * step(0.001, hot + halo * f32(mat_id != 4u));
    }
    // Torn-off stones glow along their edges.
    if loose > 0.0 {
        color += theme * edge * loose * (0.8 + 1.2 * F.stone.z + 0.8 * F.world3.y);
    }

    // ---- floor
    if reflect_k > 0.0 {
        let nv = max(dot(flat_n, v), 0.02);
        let fres = 0.05 + 0.95 * falloff(nv, 4.0);
        if S.eye.w > 0.5 && !MIRROR && p.y < 0.35 {
            color *= 1.0 - fres;
            // Under an upscaler the floor's own comes later (floor_over.wgsl).
            if F.land3.z > 0.9 || zone != ZONE_FLOOR { color += reflection(i.clip.xy, g1, g2, dist, fres) * reflect_k; }
        } else {
            color += theme * fres * 0.03 * (F.stone.x + F.ambient.w);
        }
        // The ground of the neon world: dark glass with a fine grid.
        let sk = F.skin2.z;
        if max(sk, F.floor.y) > 0.0 && zone == ZONE_FLOOR {
            let gone = neon_floor(rest);
            let cell = abs(fract(rest.xz / 1.75 + 0.5) - 0.5) * 1.75;
            let line = max(1.0 - smoothstep(0.012, 0.022 + px * 1.3, cell.x), 1.0 - smoothstep(0.012, 0.022 + px * 2.2 / max(nv, 0.12) * 0.35, cell.y));
            let wave = 0.35 + 0.65 * pow(unit(cos(rest.z * 0.16 + F.stone.w * 0.9)), 4.0) + F.world3.y;
            let fadeout = 1.0 / (1.0 + px * 45.0);
            color = mix(color, color * GLASS + F.colors[2].rgb * 0.01, gone);
            color += gone * theme * line * wave * fadeout * (0.35 + 0.5 * max(F.skin2.w, F.floor.y));
        }
    }

    // ---- the burning rim of the dissolve
    if F.skin2.z > 0.0 && zone != ZONE_FLOOR {
        let d = clamp(to_rim, 0.0, 50.0);
        let w = 0.035 + px * 1.1;
        let burn = exp(-d * d / (w * w));
        color *= mix(0.35, 1.0, smoothstep(0.0, 1.2, d));
        color += (theme * 2.4 + F.colors[3].rgb * 1.2 * burn) * burn * (0.15 + 0.85 * g2.a) / (1.0 + px * 25.0);
        color += theme * (edge * 0.5 + 0.10 * g1.a) * exp(-d * 2.2);
    }
    // Where it broke, a last ember of the veins' light, soon out.
    if worn > 0.0 && !inside {
        let d = max(to_break, 0.0);
        color += theme * (0.10 + 0.35 * F.stone.z) * exp(-d * 9.0) * g2.a / (1.0 + px * 25.0);
    }
    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(24.0)), 1.0);
}

fn crumbled(i: VsOut) -> bool {
    let s = poses[i.ids.x].shrink;
    return s.y > 0.0 && crumble_at(i.rest.xyz, pieces[i.ids.x].zone, s.z) < s.y;
}

@fragment
fn fs_stone(i: VsOut, @builtin(front_facing) front: bool) -> StoneOut {
    let c = shade(i, front);
    // The mirror pass has no depth prepass: cut the floor plane and the dissolve here.
    if outside_mirror(i.now.y) { discard; }
    if MIRROR && F.skin2.z > 0.0 && dissolve_at(i.rest.xyz) < F.skin2.z { discard; }
    if MIRROR && crumbled(i) { discard; }
    return StoneOut(vec4<f32>(c.rgb, look_mark(i)));
}

// Glass lets the world shine through: colour + alpha x behind.
@fragment
fn fs_glass(i: VsOut, @builtin(front_facing) front: bool) -> StoneOut {
    var c = shade(i, front);
    if outside_mirror(i.now.y) { discard; }
    let sk = F.skin2.z;
    if sk > 0.0 && pieces[i.ids.x].zone != ZONE_FLOOR && dissolve_at(i.rest.xyz) < sk { discard; }
    if crumbled(i) { discard; }
    return StoneOut(c);
}

// What is left of the stone in the neon world: a breath of dark glass on glancing faces.
@fragment
fn fs_ghost(i: VsOut) -> StoneOut {
    let v = normalize(F.eye.xyz - i.now.xyz);
    let n = quat_rotate(poses[i.ids.x].quat, normalize(i.normal.xyz));
    let rim = falloff(abs(dot(n, v)), 4.0);
    let theme = mix(F.colors[2].rgb, F.colors[0].rgb, 0.3);
    let on = smoothstep(0.9, 1.0, F.skin2.z);
    return StoneOut(vec4<f32>(theme * rim * 0.028 * on, 0.0));
}
@fragment
fn fs_none() {}
