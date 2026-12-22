// Light in the air, half resolution: shafts of the key lights through their shadow maps, and the glow
// around every alcove's lamp. rgb = light, a = distance (for the upsampling).

@group(2) @binding(0) var shadow_tex: texture_depth_2d_array;
@group(2) @binding(1) var shadow_samp: sampler_comparison;
@group(3) @binding(0) var depth_tex: DEPTH_TEXTURE;

override STEPS: i32 = 16;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return fullscreen(i);
}

@fragment
fn fs_haze(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let full = vec2<i32>(textureDimensions(depth_tex));
    let px = min(vec2<i32>(at.xy) * 2, full - 1);
    let z = textureLoad(depth_tex, px, 0);
    let ndc = (vec2<f32>(px) + 0.5) / vec2<f32>(full) * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let ray = F.cam_fwd.xyz + F.cam_right.xyz * F.cam_right.w * ndc.x + F.cam_up.xyz * F.cam_up.w * ndc.y;
    let stretch = length(ray);
    let dir = ray / stretch;
    let along = 0.05 / max(z, 0.0004);
    let dist = min(along * stretch, 120.0);
    let haze = F.clock.w;
    var sum = vec3<f32>(0.0);
    if haze > 0.002 {
        let eye = F.eye.xyz;
        // Lamps: the airlight integral of each has a closed form.
        for (var i = 0u; i < NUM_ALCOVES; i++) {
            let lamp = F.alcove_color[i];
            if lamp.w < 0.005 { continue; }
            let m = F.alcove_pos[i].xyz - eye;
            let b = dot(m, dir);
            let h2 = dot(m, m) - b * b;
            let r = F.alcove_pos[i].w * 0.55;
            let win = 1.0 - h2 / (r * r);
            if win <= 0.0 { continue; }
            let h = sqrt(h2 + 0.55);
            let area = (atan((dist - b) / h) + atan(b / h)) / h;
            sum += lamp.rgb * (win * win * max(area, 0.0) * 0.075 * S.niche[i / 4u][i % 4u]);
        }
        // Keys: march through the shadow maps.
        let on = F.key_color[0].w + F.key_color[1].w;
        if on > 0.5 || LOOK_AIR {
            let reach = min(dist, 75.0);
            let jitter = fract(52.9829189 * fract(dot(floor(at.xy), vec2<f32>(0.06711056, 0.00583715))));
            for (var s = 0; s < STEPS; s++) {
                let u = (f32(s) + jitter) / f32(STEPS);
                let t = reach * u * (0.35 + 0.65 * u);
                let dt = reach * (0.35 + 1.3 * u) / f32(STEPS);
                let p = eye + dir * t;
                let smoke = textureSampleLevel(cells_tex, repeat_samp, p * 0.017 + vec3<f32>(0.0, -0.006, 0.004) * F.eye.w, 0.0).a;
                let dens = 0.35 + 1.3 * smoke * smoke * 1.6;
                sum += look_air(p, dir) * (dens * dt);
                for (var k = 0u; k < 2u; k++) {
                    if F.key_color[k].w < 0.5 { continue; }
                    let to = F.key_pos[k].xyz - p;
                    let d = length(to);
                    let l = to / d;
                    let c = dot(-l, F.key_dir[k].xyz);
                    let edge = F.key_pos[k].w;
                    if c <= edge { continue; }
                    let q = F.key_vp[k] * vec4<f32>(p, 1.0);
                    let sc = q.xy / q.w;
                    let lit = textureSampleCompareLevel(shadow_tex, shadow_samp, sc * vec2<f32>(0.5, -0.5) + 0.5, k, q.z / q.w);
                    if lit <= 0.0 { continue; }
                    let x = d * 0.1;
                    let fall = 1.0 / (0.25 + 0.75 * x * sqrt(x));
                    let spot = smoothstep(edge, mix(edge, 1.0, 0.45), c);
                    let toward = dot(dir, l);
                    let phase = 0.5 + 0.5 * toward * toward + 1.2 * pow(max(toward, 0.0), 8.0);
                    // The lamp itself never shows: no ball of light round it.
                    let clear_of = smoothstep(1.5, 9.0, d);
                    sum += F.key_color[k].rgb * (clear_of * lit * fall * spot * phase * dens * dt * 0.0105 * (1.0 - 0.95 * S.world_light.w));
                }
            }
        }
        sum *= haze;
    }
    return vec4<f32>(min(sum, vec3<f32>(16.0)), dist);
}
