// The haze of the new look also glows with the light of the room around it. Needs gi_common.wgsl.
@group(3) @binding(1) var sh_r: texture_3d<f32>;
@group(3) @binding(2) var sh_g: texture_3d<f32>;
@group(3) @binding(3) var sh_b: texture_3d<f32>;
@group(3) @binding(4) var sh_samp: sampler;

const LOOK_AIR: bool = true;
fn look_air(p: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    // Dust throws light forwards: more of what comes from ahead.
    let near = in_grid(p);
    if near <= 0.0 { return vec3<f32>(0.0); }
    return toward(around_at(p), dir, 1.2) * (near * 0.0024);
}
