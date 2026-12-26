// The photosensitivity guard. Every frame, however it was made, passes through here just before output:
// at most 3 of 16 tiles (under a quarter of the screen) may get brighter faster than `max_rise`.

struct Post {
    strobe: vec4<f32>,
    guard: vec4<f32>, // max rise per second, dt, 1 = off, 0
    out: vec4<f32>,
}
struct Sums {
    light: array<atomic<u32>, 16>,
    count: array<atomic<u32>, 16>,
}
@group(0) @binding(0) var<uniform> P: Post;
@group(0) @binding(1) var frame: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> sums: Sums;
// 0..16: what each tile showed last frame; 16: gain; 17: 1 once a frame has been shown.
@group(0) @binding(3) var<storage, read_write> guard: array<f32, 20>;

const FINE: f32 = 1024.0;

// Relative luminance, saturated red counting extra.
fn weigh(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)) + 0.25 * max(c.r - c.g - c.b, 0.0);
}

// One invocation adds up 4x4 pixels.
@compute @workgroup_size(8, 8)
fn measure(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(frame);
    let base = id.xy * 4u;
    if base.x >= size.x || base.y >= size.y { return; }
    var s = 0.0;
    var n = 0u;
    for (var y = 0u; y < 4u; y++) {
        for (var x = 0u; x < 4u; x++) {
            let p = base + vec2<u32>(x, y);
            if p.x < size.x && p.y < size.y {
                let c = textureLoad(frame, p, 0).rgb;
                s += weigh(c * c);
                n += 1u;
            }
        }
    }
    let tile = min((base + 2u) * 4u / size, vec2<u32>(3u));
    let t = tile.y * 4u + tile.x;
    atomicAdd(&sums.light[t], u32(s * FINE + 0.5));
    atomicAdd(&sums.count[t], n);
}

@compute @workgroup_size(1)
fn decide() {
    var now: array<f32, 16>;
    var ratio: array<f32, 16>;
    let step_ = P.guard.x * P.guard.y;
    let free = P.guard.z > 0.5 || guard[17] < 0.5;
    for (var t = 0u; t < 16u; t++) {
        let n = max(f32(atomicExchange(&sums.count[t], 0u)), 1.0);
        let l = f32(atomicExchange(&sums.light[t], 0u)) / (n * FINE);
        now[t] = l;
        let allowed = guard[t] + step_;
        ratio[t] = select(1.0, allowed / max(l, 1e-6), l > allowed);
    }
    // The 4th smallest ratio.
    for (var k = 0u; k < 4u; k++) {
        for (var j = k + 1u; j < 16u; j++) {
            if ratio[j] < ratio[k] {
                let x = ratio[k];
                ratio[k] = ratio[j];
                ratio[j] = x;
            }
        }
    }
    let gain = select(clamp(ratio[3], 0.0, 1.0), 1.0, free);
    for (var t = 0u; t < 16u; t++) { guard[t] = now[t] * gain; }
    guard[16] = gain;
    guard[17] = 1.0;
}
