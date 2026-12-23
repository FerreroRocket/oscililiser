// Clouds of stone dust (new look), drawn into the half-size haze: they billow out of the breaks, hang, and
// show the light that falls through them, shadows and all. Appended to haze.wgsl.

struct PuffOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) at: vec3<f32>,
    @location(2) @interpolate(flat) more: vec4<f32>, // seed, thickness, radius, age
}

@vertex
fn vs_puff(
    @builtin(vertex_index) i: u32,
    @location(0) from_: vec4<f32>, // xyz, time it rose
    @location(1) vel: vec4<f32>,   // m/s, final radius (m)
    @location(2) more: vec4<f32>,  // seed, life (s), thickness
) -> PuffOut {
    var o: PuffOut;
    let age = F.eye.w - from_.w;
    if vel.w <= 0.0 || age < 0.0 || age > more.y {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    // Air stops dust at once; after that it only spreads and sinks.
    let r = vel.w * (0.22 + 0.78 * (1.0 - exp(-age * 0.9)));
    var p = from_.xyz + vel.xyz * (1.0 - exp(-age * 1.8)) / 1.8;
    p.y -= 0.22 * age;
    if abs(p.x) < 15.5 { p.y = max(p.y, 0.25 * r); }
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    o.uv = corner;
    o.at = p + (F.cam_right.xyz * corner.x + F.cam_up.xyz * corner.y) * r;
    let life = age / more.y;
    o.more = vec4<f32>(more.x, more.z * smoothstep(0.0, 0.18, age) * (1.0 - life) * (1.0 - life), r, age);
    o.clip = F.view_proj * vec4<f32>(o.at, 1.0);
    return o;
}

@fragment
fn fs_puff(i: PuffOut) -> @location(0) vec4<f32> {
    let d2 = dot(i.uv, i.uv);
    if d2 >= 1.0 { discard; }
    let to = i.at - F.eye.xyz;
    let far = length(to);
    let dir = to / far;
    let r = i.more.z;
    // It ends softly on the stone behind it, and never slaps the visitor in the face.
    let full = vec2<i32>(textureDimensions(depth_tex));
    let z = textureLoad(depth_tex, min(vec2<i32>(i.clip.xy) * 2, full - 1), 0);
    let wall = 0.05 / max(z, 0.0004) / max(dot(dir, F.cam_fwd.xyz + F.cam_right.xyz * F.formation.z), 0.1);
    let soft = clamp((wall - far) / r + 0.5, 0.0, 1.0) * smoothstep(0.6, 4.0, far);
    if soft <= 0.0 { discard; }
    // Billows: eaten away by noise that turns over slowly.
    let q = i.at * 0.11 + i.more.x * vec3<f32>(7.0, 3.0, 5.0) + vec3<f32>(0.0, -0.035, 0.02) * i.more.w;
    let big = textureSampleLevel(cells_tex, repeat_samp, q, 0.0).a;
    let small = textureSampleLevel(grain_tex, repeat_samp, q * 2.7, 0.0).a;
    let body = 1.0 - d2;
    // The noise shapes the edge: no two clouds, and none of them round.
    let torn = (big - 0.5) * 2.2 + (small - 0.5) * 0.9 + body * 1.25 - 0.45;
    let thick = smoothstep(0.0, 1.0, torn) * smoothstep(0.0, 0.35, body);
    let dens = thick * soft * i.more.y;
    if dens < 0.002 { discard; }
    var light = toward(around_at(i.at), dir, 1.0) * in_grid(i.at) * 0.75 + S.world_light.rgb * 0.10;
    for (var k = 0u; k < 2u; k++) {
        if F.key_color[k].w < 0.5 { continue; }
        let kd = F.key_pos[k].xyz - i.at;
        let d = length(kd);
        let l = kd / d;
        let c = dot(-l, F.key_dir[k].xyz);
        let edge = F.key_pos[k].w;
        if c <= edge { continue; }
        let sp = F.key_vp[k] * vec4<f32>(i.at, 1.0);
        let lit = textureSampleCompareLevel(shadow_tex, shadow_samp, sp.xy / sp.w * vec2<f32>(0.5, -0.5) + 0.5, k, sp.z / sp.w);
        let x = d * 0.1;
        let ahead = max(dot(dir, l), 0.0);
        light += F.key_color[k].rgb * (lit * smoothstep(edge, mix(edge, 1.0, 0.45), c) / (0.25 + 0.75 * x * sqrt(x)) * (0.30 + 0.6 * ahead * ahead * ahead));
    }
    return vec4<f32>(min(light * vec3<f32>(1.0, 0.95, 0.88) * dens, vec3<f32>(4.0)), 0.0);
}
