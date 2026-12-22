// A volume of tileable noise: r = soft fbm, g = billows, b = another fbm, a = ridges. About 0..1 each.
@group(0) @binding(0) var out: texture_storage_3d<rgba16float, write>;

fn h3(p: vec3<i32>) -> vec3<f32> {
    var v = vec3<u32>(p) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v & vec3<u32>(0xffffu)) / 65535.0;
}
fn wrap(p: vec3<i32>, n: i32) -> vec3<i32> {
    return ((p % n) + n) % n;
}
fn grad(c: vec3<i32>, n: i32, seed: i32, f: vec3<f32>, o: vec3<i32>) -> f32 {
    let g = h3(wrap(c + o, n) + vec3<i32>(seed)) * 2.0 - 1.0;
    return dot(g, f - vec3<f32>(o));
}
fn perlin(x: vec3<f32>, n: i32, seed: i32) -> f32 {
    let p = x * f32(n);
    let c = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = mix(grad(c, n, seed, f, vec3<i32>(0, 0, 0)), grad(c, n, seed, f, vec3<i32>(1, 0, 0)), u.x);
    let b = mix(grad(c, n, seed, f, vec3<i32>(0, 1, 0)), grad(c, n, seed, f, vec3<i32>(1, 1, 0)), u.x);
    let d = mix(grad(c, n, seed, f, vec3<i32>(0, 0, 1)), grad(c, n, seed, f, vec3<i32>(1, 0, 1)), u.x);
    let e = mix(grad(c, n, seed, f, vec3<i32>(0, 1, 1)), grad(c, n, seed, f, vec3<i32>(1, 1, 1)), u.x);
    return mix(mix(a, b, u.y), mix(d, e, u.y), u.z);
}
fn billow(x: vec3<f32>, n: i32, seed: i32) -> f32 {
    let p = x * f32(n);
    let c = vec3<i32>(floor(p));
    let f = fract(p);
    var best = 9.0;
    for (var k = -1; k <= 1; k++) {
        for (var j = -1; j <= 1; j++) {
            for (var i = -1; i <= 1; i++) {
                let o = vec3<i32>(i, j, k);
                let d = vec3<f32>(o) + h3(wrap(c + o, n) + vec3<i32>(seed)) - f;
                best = min(best, dot(d, d));
            }
        }
    }
    return 1.0 - sqrt(min(best, 1.0));
}

@compute @workgroup_size(4, 4, 4)
fn cs_noise(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = (vec3<f32>(id) + 0.5) / vec3<f32>(textureDimensions(out));
    var r = 0.0;
    var b = 0.0;
    var a = 0.0;
    var amp = 0.5;
    var n = 4;
    for (var o = 0; o < 4; o++) {
        r += amp * perlin(x, n, 100 + o * 31);
        b += amp * perlin(x, n, 900 + o * 37);
        let q = 1.0 - abs(perlin(x, n, 500 + o * 41)) * 2.2;
        a += amp * q * q;
        amp *= 0.5;
        n *= 2;
    }
    let g = billow(x, 5, 7) * 0.6 + billow(x, 11, 17) * 0.28 + billow(x, 23, 27) * 0.12;
    textureStore(out, id, vec4<f32>(r * 0.85 + 0.5, g, b * 0.85 + 0.5, a));
}
