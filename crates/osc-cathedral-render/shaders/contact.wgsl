// Contact shadows of the new look, half size: how open the space in front of each spot is, from the
// church's depth alone. r = open 0..1, g = distance along the view.

@group(1) @binding(0) var depth_tex: DEPTH_TEXTURE;
@group(1) @binding(1) var raw_tex: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return fullscreen(i);
}
fn dist_at(px: vec2<i32>, full: vec2<i32>) -> f32 {
    return 0.05 / max(textureLoad(depth_tex, clamp(px, vec2<i32>(0), full - 1), 0), 0.0002);
}
// View space: right, up, forward.
fn spot(px: vec2<i32>, full: vec2<i32>) -> vec3<f32> {
    let d = dist_at(px, full);
    let ndc = (vec2<f32>(px) + 0.5) / vec2<f32>(full) * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return vec3<f32>(ndc * vec2<f32>(F.cam_right.w, F.cam_up.w) * d, d);
}
// The smaller step of the two sides: stays on the surface at an outline.
fn lesser(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    return select(b, a, abs(a.z) < abs(b.z));
}

@fragment
fn fs_contact(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let full = vec2<i32>(textureDimensions(depth_tex));
    let px = vec2<i32>(at.xy) * 2;
    let p = spot(px, full);
    if p.z > 140.0 { return vec4<f32>(1.0, p.z, 0.0, 1.0); }
    let dx = lesser(spot(px + vec2<i32>(1, 0), full) - p, p - spot(px - vec2<i32>(1, 0), full));
    let dy = lesser(spot(px + vec2<i32>(0, 1), full) - p, p - spot(px - vec2<i32>(0, 1), full));
    var n = normalize(cross(dx, dy));
    if dot(n, p) > 0.0 { n = -n; }
    let v = -normalize(p);
    // Look 1.3 m around, at most a sixth of the picture.
    let reach = 1.3;
    let r_px = min(reach / (p.z * F.cam_up.w) * 0.5 * f32(full.y), f32(full.y) / 6.0);
    if r_px < 1.5 { return vec4<f32>(1.0, p.z, 0.0, 1.0); }
    let noise = fract(52.9829189 * fract(dot(floor(at.xy), vec2<f32>(0.06711056, 0.00583715))));
    let noise2 = fract(noise * 7.13 + 0.37);
    var open = 0.0;
    // Horizons in three slices through the eye (ground-truth ambient occlusion).
    for (var s = 0; s < 3; s++) {
        let a = (f32(s) + noise) * PI / 3.0;
        let dir = vec2<f32>(cos(a), sin(a));
        let d3 = vec3<f32>(dir.x, -dir.y, 0.0);
        let ortho = d3 - v * dot(d3, v);
        let axis = normalize(cross(ortho, v));
        let pn = n - axis * dot(n, axis);
        let pl = max(length(pn), 1e-4);
        let tilt = sign(dot(ortho, pn)) * acos(clamp(dot(pn, v) / pl, -1.0, 1.0));
        var h = vec2<f32>(-1.0);
        for (var side = 0; side < 2; side++) {
            let sgn = f32(side) * 2.0 - 1.0;
            for (var j = 0; j < 5; j++) {
                let t = (f32(j) + noise2 + 0.15) / 5.0;
                let o = dir * (sgn * max(t * t * r_px, 1.0 + f32(j)));
                let to = spot(px + vec2<i32>(round(o)), full) - p;
                let l = length(to);
                let c = dot(to, v) / max(l, 1e-4);
                // Far things in front don't shade.
                h[side] = max(h[side], mix(-1.0, c, clamp(2.0 - 2.0 * l / reach, 0.0, 1.0)));
            }
        }
        let h0 = tilt + max(-acos(h.x) - tilt, -PI * 0.5);
        let h1 = tilt + min(acos(h.y) - tilt, PI * 0.5);
        let arc = 0.25 * (-cos(2.0 * h0 - tilt) + cos(tilt) + 2.0 * h0 * sin(tilt)) + 0.25 * (-cos(2.0 * h1 - tilt) + cos(tilt) + 2.0 * h1 * sin(tilt));
        open += pl * arc / 3.0;
    }
    return vec4<f32>(clamp(open, 0.05, 1.0), p.z, 0.0, 1.0);
}

// Average over the noise's 4 x 4 pattern, on the same surface only.
@fragment
fn fs_smooth(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(at.xy);
    let lim = vec2<i32>(textureDimensions(raw_tex)) - 1;
    let here = textureLoad(raw_tex, px, 0).xy;
    var sum = 0.0;
    var all = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let t = textureLoad(raw_tex, clamp(px + vec2<i32>(x, y), vec2<i32>(0), lim), 0).xy;
            let off = abs(t.y - here.y) / (0.04 + here.y * 0.015);
            let w = select(1.0, 0.5, abs(x) == 2) * select(1.0, 0.5, abs(y) == 2) / (1.0 + off * off * 4.0);
            sum += t.x * w;
            all += w;
        }
    }
    let o = sum / all;
    return vec4<f32>(pow(o, 1.35), here.y, 0.0, 1.0);
}
