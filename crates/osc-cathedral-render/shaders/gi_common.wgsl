// The light probes of the new look: reading them. The module that uses this declares `sh_r`, `sh_g`, `sh_b`
// (x = average light from all around, yzw = its direction) and `sh_samp`. Numbers as in src/voxel.rs.

const GI_VOXEL: f32 = 0.5;
const GI_MIN: vec3<f32> = vec3<f32>(-21.5, -1.25, -78.5);
const GI_DIM: vec3<f32> = vec3<f32>(86.0, 68.0, 162.0);

struct Around {
    r: vec4<f32>,
    g: vec4<f32>,
    b: vec4<f32>,
}
fn around_at(p: vec3<f32>) -> Around {
    let u = (p - GI_MIN) / (GI_DIM * GI_VOXEL);
    return Around(
        textureSampleLevel(sh_r, sh_samp, u, 0.0),
        textureSampleLevel(sh_g, sh_samp, u, 0.0),
        textureSampleLevel(sh_b, sh_samp, u, 0.0),
    );
}
// Light on a surface that faces `n` (k = 2), or coming from `n` (k = 3).
fn toward(a: Around, n: vec3<f32>, k: f32) -> vec3<f32> {
    let flat_ = vec3<f32>(a.r.x, a.g.x, a.b.x);
    let lean = vec3<f32>(dot(a.r.yzw, n), dot(a.g.yzw, n), dot(a.b.yzw, n));
    return max(flat_ + k * lean, flat_ * 0.12);
}
// 1 inside the church's grid, 0 outside (flying stones, the camera far off).
fn in_grid(p: vec3<f32>) -> f32 {
    let u = (p - GI_MIN) / (GI_DIM * GI_VOXEL);
    let d = min(u, 1.0 - u);
    return smoothstep(0.0, 0.02, min(d.x, min(d.y, d.z)));
}
