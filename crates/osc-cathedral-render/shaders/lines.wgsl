// The neon skeleton: every segment a camera-facing quad with a hot core, laid over the scene (the brighter wins).

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    // Linear on the screen, whatever clipping does: px from the centre line x w, half-width of the core
    // (px) x w, w.
    @location(0) screen: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) flow_z: vec2<f32>,
    @location(4) @interpolate(flat) zone: u32,
    @location(5) rest: vec3<f32>,
    @location(6) @interpolate(flat) worn: vec2<f32>, // crumbled, role
}

const WORLD_HALF: f32 = 0.016; // half-width of a tube, m

@vertex
fn vs_line(@builtin(vertex_index) vi: u32, @location(5) piece: u32) -> LineOut {
    var o: LineOut;
    o.clip = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    let seg = segs[vi / 6u];
    let corner = vi % 6u;
    let end = f32(corner == 1u || corner == 2u || corner == 4u);
    let side = select(-1.0, 1.0, corner == 2u || corner == 4u || corner == 5u);
    let pa = place(piece, seg.a.xyz);
    let pb = place(piece, seg.b.xyz);
    var ca = F.view_proj * vec4<f32>(pa.now, 1.0);
    var cb = F.view_proj * vec4<f32>(pb.now, 1.0);
    let near = 0.06;
    if ca.w < near && cb.w < near { return o; }
    var ta = 0.0;
    var tb = 1.0;
    if ca.w < near { ta = (near - ca.w) / (cb.w - ca.w); }
    if cb.w < near { tb = (near - ca.w) / (cb.w - ca.w); }
    let full_a = ca;
    let full_b = cb;
    ca = mix(full_a, full_b, ta);
    cb = mix(full_a, full_b, tb);
    let half_px = F.size.xy * 0.5;
    let sa = ca.xy / ca.w * half_px;
    let sb = cb.xy / cb.w * half_px;
    var dir = sb - sa;
    let l = length(dir);
    dir = select(vec2<f32>(1.0, 0.0), dir / max(l, 1e-4), l > 1e-3);
    let nrm = vec2<f32>(-dir.y, dir.x);
    var c = select(ca, cb, end > 0.5);
    let t = select(ta, tb, end > 0.5);

    // Tubes have a real width, but never less than about 1.2 px: farther ones get dimmer instead.
    let px_per_m = half_px.y / F.cam_up.w / c.w;
    let want = WORLD_HALF * px_per_m;
    let cap = max(F.size.y * 0.0019, 1.2);
    let half = clamp(want, 0.6, cap);
    // Lines right in front of you stay slim and step back.
    let close = clamp(cap / want, 0.35, 1.0);
    let thin = clamp(want / 0.6, 0.12, 1.0);
    let reach = half * 1.0 + 1.2;
    let off = (nrm * side + dir * (end * 2.0 - 1.0) * 0.3) * reach;
    c = vec4<f32>(c.xy + off / half_px * c.w, c.z * 1.012, c.w);
    o.clip = c;
    o.screen = vec3<f32>(side * reach, half, 1.0) * c.w;
    let p = pieces[piece];
    let flow = p.scale.w + p.flow_scale * mix(seg.a.w, seg.b.w, t);
    let rest = mix(pa.rest, pb.rest, t);
    o.flow_z = vec2<f32>(flow, rest.z);
    o.zone = p.zone;
    o.rest = rest;
    o.worn = poses[piece].shrink.yz;

    // Steady colour drifts from the main to the accent colour up the building.
    let hue = 0.5 + 0.5 * sin(rest.z * 0.09 + flow * 0.11 - F.stone.w * 0.25);
    let tint = mix(F.colors[0].rgb, F.colors[1].rgb, hue);
    let depth = 1.0 / (1.0 + c.w * 0.03);
    o.color = tint * thin * depth * close * select(1.0, 0.55, p.zone == ZONE_FLOOR);
    // Loose stones flicker like bad tubes.
    let loose = poses[piece].pos.w;
    if loose > 0.0 {
        let f = hash21(vec2<f32>(p.pos.w * 91.0, floor(F.eye.w * 11.0)));
        o.color *= 1.0 - 0.5 * loose * step(0.86, f);
    }
    return o;
}

@fragment
fn fs_line(i: LineOut) -> @location(0) vec4<f32> {
    return line_light(i);
}
fn line_light(i: LineOut) -> vec4<f32> {
    if i.worn.x > 0.0 && crumble_at(i.rest, i.zone, i.worn.y) < i.worn.x { discard; }
    let skeleton = F.skin2.z;
    var level = F.skin2.w;
    if skeleton > 0.0 {
        // Lines take over where the stone has dissolved, brightest at the front.
        let d = skeleton - dissolve_at(i.rest);
        let full = smoothstep(0.985, 1.0, skeleton);
        level += 0.95 * max(smoothstep(-0.02, 0.05, d), full);
        level += 0.8 * exp(-abs(d) * 30.0) * (1.0 - full);
    }
    if i.zone == ZONE_FLOOR {
        // Rings of light run out over the neon floor.
        let d = length(i.rest.xz + vec2<f32>(0.0, 34.0));
        level += F.floor.y * (0.45 + 1.3 * pow(unit(cos(d * 0.35 - F.stone.w * 1.6)), 4.0) + 0.6 * F.world3.y);
    }
    // Packets of light always wander through the wires.
    let run = fract(i.flow_z.x * 0.055 - F.stone.w * 0.12 + i.flow_z.y * 0.021);
    level *= 0.72 + 0.7 * pow(run, 6.0);
    let pulses = pulse_light(i.flow_z.x, i.flow_z.y, i.zone, 0.4);
    let glow = i.color * level * 1.5 + pulses * (0.25 + min(level, 1.0)) * 1.6 * (0.3 + 0.7 * min(length(i.color), 1.0));
    let w = max(i.screen.z, 1e-4);
    let x = abs(i.screen.x) / w;
    let half = max(i.screen.y / w, 0.1);
    let core = 1.0 - smoothstep(half - 0.5, half + 0.7, x);
    let hot = exp(-x * x / (half * half * 0.22 + 0.05));
    let strength = max(glow.r, max(glow.g, glow.b));
    let white = F.colors[3].rgb * min(strength, 2.0) * hot * hot * 0.22;
    return vec4<f32>(min((glow * core + white * core) * 1.1, vec3<f32>(24.0)), 0.0);
}
