// Broken stone in the air (new look): bricks, grit and splinters thrown off by src/debris.rs. Each flies a
// closed-form path from the moment it broke off, so nothing is simulated.

struct ChunkOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec3<f32>,
    @location(1) @interpolate(flat) seed: f32,
}

// A cube, two triangles a side.
fn cube(i: u32) -> vec3<f32> {
    let quad = array<vec2<f32>, 6>(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0));
    let q = quad[i % 6u];
    let side = i / 6u;
    let s = select(-1.0, 1.0, side % 2u == 0u);
    switch side / 2u {
        case 0u: { return vec3<f32>(s, q.x, q.y); }
        case 1u: { return vec3<f32>(q.x, s, q.y); }
        default: { return vec3<f32>(q.x, q.y, s); }
    }
}

const GRAVITY: f32 = 9.8;

@vertex
fn vs_chunk(
    @builtin(vertex_index) i: u32,
    @location(0) from_: vec4<f32>, // xyz, time it broke off
    @location(1) vel: vec4<f32>,   // m/s, size (m)
    @location(2) more: vec4<f32>,  // seed, life (s)
) -> ChunkOut {
    var o: ChunkOut;
    let age = F.eye.w - from_.w;
    let size = vel.w;
    o.seed = more.x;
    if size <= 0.0 || age < 0.0 || age > more.y {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    // Up, down, one small bounce, a slide, rest.
    let ground = size * 0.35;
    let drop = max(from_.y - ground, 0.0);
    let hit = (vel.y + sqrt(vel.y * vel.y + 2.0 * GRAVITY * drop)) / GRAVITY;
    var p = from_.xyz + vel.xyz * age;
    p.y -= 0.5 * GRAVITY * age * age;
    var spun = age;
    let where_ = from_.xz + vel.xz * hit;
    let floored = abs(where_.x) < 15.5 && where_.y < 7.0 && where_.y > -76.0 && F.floor.x < 0.5;
    if floored && age > hit {
        let up = 0.24 * abs(GRAVITY * hit - vel.y);
        let again = 2.0 * up / GRAVITY;
        let t = age - hit;
        let slide = min(t, again) + 0.12 * (1.0 - exp(-max(t - again, 0.0) * 5.0));
        p = vec3<f32>(where_.x + vel.x * 0.35 * slide, ground, where_.y + vel.z * 0.35 * slide);
        if t < again { p.y += up * t - 0.5 * GRAVITY * t * t; }
        spun = hit + slide * 0.7;
    }
    let h = hash33(vec3<f32>(more.x * 311.0, more.x * 97.0 + 3.0, more.x * 733.0));
    let axis = normalize(h - 0.5 + vec3<f32>(0.001, 0.0, 0.0));
    let a = h.x * TAU + spun * (1.5 + 7.0 * h.y) / (1.0 + size * 4.0);
    let q = vec4<f32>(axis * sin(a * 0.5), cos(a * 0.5));
    // No two alike: every corner is knocked in by its own amount.
    let c = cube(i);
    let knocked = 0.55 + 0.45 * hash33(c * 3.0 + 5.0 + more.x * 191.0);
    let shape = c * knocked * vec3<f32>(1.0, 0.45 + 0.4 * h.z, 0.55 + 0.45 * h.x) * size * 0.5;
    let fade = 1.0 - smoothstep(0.8, 1.0, age / more.y);
    o.at = p + quat_rotate(q, shape * fade);
    o.clip = F.view_proj * vec4<f32>(o.at, 1.0);
    return o;
}

@fragment
fn fs_chunk(i: ChunkOut) -> StoneOut {
    pixel = i.clip.xy;
    let v = normalize(F.eye.xyz - i.at);
    var n = normalize(cross(dpdx(i.at), dpdy(i.at)));
    if dot(n, v) < 0.0 { n = -n; }
    let keys = key_lights(i.at, n, n, v, 6.0);
    let light = keys.diffuse + look_ambient(i.at, n, n, i.at, 1.0) + S.world_light.rgb * (0.10 + 0.10 * n.y);
    let tone = 0.55 + 0.6 * hash11(i.seed * 517.0);
    return StoneOut(vec4<f32>(min(vec3<f32>(0.52, 0.48, 0.43) * tone * light, vec3<f32>(12.0)), 1.0));
}
