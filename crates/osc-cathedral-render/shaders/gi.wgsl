// Bounced light. `light` lights the church's voxels (lamps, key lights, glowing windows and veins, and what
// the probes saw last frame, so light bounces on and on); `gather` lets every probe look around a little
// each frame and blends what it sees into what it knows.

struct Surfel {
    pos: vec4<f32>,    // xyz, how filled the voxel is
    normal: vec4<f32>, // average, flow
    albedo: vec4<f32>, // rgb, vein
    glow: vec4<f32>,   // share of glass, of flame, pane id, 0
    ids: vec4<u32>,    // voxel (10 bits each), stone, its lamps
}
struct Gi {
    counts: vec4<u32>, // surfels, rays per probe, frame, 0
    tune: vec4<f32>,   // share of the new, 0, 0, 0
}
@group(2) @binding(0) var<uniform> G: Gi;
@group(2) @binding(1) var<storage, read> surfels: array<Surfel>;
@group(2) @binding(2) var<storage, read> probes: array<vec4<f32>>;
@group(2) @binding(3) var shadow_tex: texture_depth_2d_array;
@group(2) @binding(4) var shadow_samp: sampler_comparison;
@group(2) @binding(5) var lit_out: texture_storage_3d<rgba16float, write>;
@group(2) @binding(6) var sh_r: texture_3d<f32>;
@group(2) @binding(7) var sh_g: texture_3d<f32>;
@group(2) @binding(8) var sh_b: texture_3d<f32>;
@group(2) @binding(9) var sh_samp: sampler;
@group(2) @binding(10) var lit_tex: texture_3d<f32>; // rgb, 1 = stone
@group(2) @binding(14) var<storage, read> filled: array<u32>; // a bit per voxel that has stone at rest (voxel.rs)
@group(2) @binding(11) var out_r: texture_storage_3d<rgba16float, write>;
@group(2) @binding(12) var out_g: texture_storage_3d<rgba16float, write>;
@group(2) @binding(13) var out_b: texture_storage_3d<rgba16float, write>;

fn pane(cell: f32) -> vec3<f32> {
    // The average of glass_color in stone.wgsl over the panes near this one.
    let h = hash11(cell + 0.37);
    let theme = F.colors[0].rgb * 0.45 + F.colors[1].rgb * 0.25 + F.colors[2].rgb * 0.36 + F.colors[3].rgb * 0.10;
    let a = h * TAU;
    let pure = vec3<f32>(0.42) + 0.36 * cos(vec3<f32>(a, a - 2.09, a + 2.09));
    return mix(theme, pure, 0.30);
}

@compute @workgroup_size(64)
fn light(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = id.x + id.y * groups.x * 64u;
    if i >= G.counts.x { return; }
    let s = surfels[i];
    let at = vec3<u32>(s.ids.x & 1023u, (s.ids.x >> 10u) & 1023u, s.ids.x >> 20u);
    let p = s.pos.xyz;
    let piece = s.ids.y;
    let zone = pieces[piece].zone;
    let pose = poses[piece];
    // Gone: broken off, flown away or dissolved.
    let crumbled = pose.shrink.y > 0.0 && crumble_at(p, zone, pose.shrink.z) < pose.shrink.y;
    let dissolved = F.skin2.z > 0.0 && zone != ZONE_FLOOR && dissolve_at(p) < F.skin2.z;
    if crumbled || dissolved || pose.shrink.x < 0.5 || (pose.pos.w > 0.12 && zone != ZONE_FLOOR) {
        textureStore(lit_out, at, vec4<f32>(0.0));
        return;
    }
    let len = length(s.normal.xyz);
    let sided = smoothstep(0.15, 0.5, len); // 0: a thin wall, lit from either side
    let n = s.normal.xyz / max(len, 1e-3);
    let base = p + n * (0.55 * sided);

    var sum = toward(around_at(base), n * sided, 2.0) * in_grid(p);
    for (var k = 0u; k < 2u; k++) {
        if F.key_color[k].w < 0.5 { continue; }
        let to = F.key_pos[k].xyz - p;
        let d = length(to);
        let l = to / d;
        let nl = mix(0.4, max(dot(n, l), 0.0), sided);
        let c = dot(-l, F.key_dir[k].xyz);
        let edge = F.key_pos[k].w;
        if nl <= 0.0 || c <= edge { continue; }
        let q = F.key_vp[k] * vec4<f32>(p + (n + l) * 0.22, 1.0);
        let z = textureSampleCompareLevel(shadow_tex, shadow_samp, q.xy / q.w * vec2<f32>(0.5, -0.5) + 0.5, k, q.z / q.w);
        let x = d * 0.1;
        sum += F.key_color[k].rgb * 1.45 * (nl * z * smoothstep(edge, mix(edge, 1.0, 0.45), c) / (0.25 + 0.75 * x * sqrt(x)));
    }
    for (var k = 0u; k < 8u; k++) {
        let j = (s.ids[2u + k / 4u] >> ((k % 4u) * 8u)) & 255u;
        if j >= NUM_ALCOVES { break; }
        let lamp = F.alcove_color[j];
        if lamp.w <= 0.002 { continue; }
        let to = F.alcove_pos[j].xyz - p;
        let r = F.alcove_pos[j].w;
        let d2 = dot(to, to);
        let win = 1.0 - d2 / (r * r);
        if win <= 0.0 { continue; }
        let l = to / max(sqrt(d2), 0.05);
        let front = smoothstep(-0.75, 0.25, dot(-l, F.alcove_facing[j].xyz)) * 0.8 + 0.2;
        let ahead = -dot(to, F.alcove_facing[j].xyz);
        let aside = sqrt(max(d2 - ahead * ahead, 0.0)) / (5.5 + 0.8 * max(ahead, 0.0));
        let nl = mix(0.4, max(dot(n, l), 0.0), sided);
        sum += lamp.rgb * (win * win / (0.12 + d2 * 0.105) * front * (1.0 - smoothstep(0.65, 1.0, aside)) * nl * 1.5);
    }
    // A little more than the stone gives back: light should travel far in here.
    var c = min(s.albedo.rgb * 1.25, vec3<f32>(0.85)) * sum;
    // What shines by itself.
    c += pane(s.glow.z) * s.glow.x * (F.ambient.w * 1.1 + 1.3 * S.world_light.rgb);
    c += vec3<f32>(1.0, 0.50, 0.14) * (4.0 * s.glow.y);
    let theme = mix(F.colors[0].rgb, F.colors[1].rgb, 0.5 + 0.5 * sin(s.normal.w * 0.22 + p.z * 0.07));
    let quiet = select(1.0, 0.35, zone == ZONE_FLOOR) * (1.0 - s.glow.x);
    c += theme * (F.stone.x * s.albedo.w * 0.5 * quiet);
    if S.counts.x > 0u { c += pulse_light(s.normal.w, p.z, zone, 0.8) * ((s.albedo.w * 1.2 + 0.08) * quiet); }
    // Projections, and neon over the stone.
    c += (F.colors[0].rgb + F.colors[1].rgb + F.colors[2].rgb) * s.albedo.rgb * (F.skin.w * 0.12 * quiet);
    c += theme * (F.floor.w * 0.10 * quiet);
    textureStore(lit_out, at, vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(8.0)) * mix(0.6, 1.0, s.pos.w), 1.0));
}

// What a ray sees.
fn look(from_: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let o = (from_ - GI_MIN) / GI_VOXEL;
    var cell = floor(o);
    let away = select(vec3<f32>(-1.0), vec3<f32>(1.0), dir >= vec3<f32>(0.0));
    let inv = 1.0 / max(abs(dir), vec3<f32>(1e-5));
    var next = select(o - cell, cell + 1.0 - o, dir >= vec3<f32>(0.0)) * inv;
    var word = 0xffffffffu;
    var bits = 0u;
    for (var i = 0; i < 90; i++) {
        let m = min(next.x, min(next.y, next.z));
        let pick = vec3<f32>(next <= vec3<f32>(m));
        cell += away * pick;
        next += inv * pick;
        if any(cell < vec3<f32>(0.0)) || any(cell >= GI_DIM) { break; }
        // Most of the way is air: ask the light only where there can be stone.
        let c = vec3<u32>(cell);
        let w = (c.x >> 2u) + 22u * ((c.y >> 2u) + 17u * (c.z >> 1u));
        if w != word {
            word = w;
            bits = filled[w];
        }
        if ((bits >> ((c.x & 3u) + 4u * (c.y & 3u) + 16u * (c.z & 1u))) & 1u) == 0u { continue; }
        let hit = textureLoad(lit_tex, vec3<i32>(cell), 0);
        if hit.a > 0.5 { return hit.rgb; }
    }
    // Out into the world.
    return S.world_light.rgb * (0.7 + 0.5 * dir.y) + F.ambient.rgb * 0.4;
}

@compute @workgroup_size(4, 4, 4)
fn gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let dim = vec3<u32>(GI_DIM * 0.5);
    if any(id >= dim) { return; }
    let i = id.x + dim.x * (id.y + dim.y * id.z);
    let probe = probes[i];
    let at = vec3<i32>(id);
    var r = textureLoad(sh_r, at, 0);
    var g = textureLoad(sh_g, at, 0);
    var b = textureLoad(sh_b, at, 0);
    if probe.w < 0.5 {
        // Walled in: pass on what the neighbours see, for smooth blending at walls.
        r = vec4<f32>(0.0);
        g = r;
        b = r;
        for (var k = 0; k < 6; k++) {
            var o = vec3<i32>(0);
            o[k / 2] = select(-1, 1, k % 2 == 0);
            let c = clamp(at + o, vec3<i32>(0), vec3<i32>(dim) - 1);
            r += textureLoad(sh_r, c, 0) / 6.0;
            g += textureLoad(sh_g, c, 0) / 6.0;
            b += textureLoad(sh_b, c, 0) / 6.0;
        }
    } else {
        let turn = hash33(vec3<f32>(f32(i % 1021u), f32(i / 1021u), f32(G.counts.z % 1024u)));
        var nr = vec4<f32>(0.0);
        var ng = nr;
        var nb = nr;
        let rays = G.counts.y;
        for (var k = 0u; k < rays; k++) {
            // An even spiral over the sphere, turned at random.
            let z = 1.0 - 2.0 * (f32(k) + turn.x) / f32(rays);
            let a = f32(k) * 2.3999632 + turn.y * TAU;
            let q = sqrt(max(1.0 - z * z, 0.0));
            let flat_ = vec3<f32>(q * cos(a), z, q * sin(a));
            // Tip it over every other time, so the poles move about.
            let dir = select(flat_, flat_.yzx, turn.z > 0.5);
            let c = look(probe.xyz, dir);
            nr += vec4<f32>(1.0, dir) * c.r;
            ng += vec4<f32>(1.0, dir) * c.g;
            nb += vec4<f32>(1.0, dir) * c.b;
        }
        let k = G.tune.x;
        r = mix(r, nr / f32(rays), k);
        g = mix(g, ng / f32(rays), k);
        b = mix(b, nb / f32(rays), k);
    }
    textureStore(out_r, at, r);
    textureStore(out_g, at, g);
    textureStore(out_b, at, b);
}
