// Phase 14A stage light: the rig's fixtures shining through animated haze in front of the scope.
// One fullscreen pass at reduced resolution. Per pixel, a camera ray crosses the haze volume
// (z from -3 to the screen at 0) and gathers single scattering from:
// - cones (moving heads, washes): equiangular samples along the ray-cone interval, so the 1/r² hot spot
//   near the lens is sampled densely; each sample reads the haze noise, so beams reveal the billows;
// - laser rays: closed-form closest approach between the camera ray and the beam, a Gaussian core and a
//   soft halo, a haze sample (and sparkle) at the closest point;
// - lenses and laser apertures seen by the camera (a hot disc, and glare when aimed at the viewer);
// - spill: beams lighting the screen glass where they hit z = 0.
// Output is HDR linear light, added over the scope before bloom (see crt.wgsl / bloom.wgsl).

struct Stage {
    cam_pos: vec4<f32>,    // xyz eye, w tan(fov/2)
    cam_right: vec4<f32>,  // xyz, w aspect
    cam_up: vec4<f32>,     // xyz, w time (s)
    cam_fwd: vec4<f32>,    // xyz, w master
    haze: vec4<f32>,       // density, puff, steps per cone, frame
    off1: vec4<f32>,       // billow noise offset (m), w cone count
    off2: vec4<f32>,       // detail noise offset (m), w ray count
    gains: vec4<f32>,      // beam, laser, lens, spill
    look: vec4<f32>,       // glare, sparkle, HG g, laser core radius (m)
    misc: vec4<f32>,       // haze contrast, edge, target height px, -
    off3: vec4<f32>,       // wisp noise offset (lookup space)
};

struct Cone {
    pos: vec4<f32>,    // xyz lens, w kind (1 head, 2 wash)
    dir: vec4<f32>,    // xyz aim, w cos(outer half-angle)
    color: vec4<f32>,  // rgb × intensity, w cos(inner half-angle)
    extra: vec4<f32>,  // beam normalisation, softness, hash, lens radius (m)
};

struct Ray {
    origin: vec4<f32>, // xyz aperture, w length (m)
    dir: vec4<f32>,    // xyz, w hash
    color: vec4<f32>,  // rgb × intensity, w 1 = ends on the screen
};

@group(1) @binding(0) var<uniform> S: Stage;
@group(1) @binding(1) var<storage, read> cones: array<Cone>;
@group(1) @binding(2) var<storage, read> rays: array<Ray>;
@group(1) @binding(3) var noise_t: texture_3d<f32>;
@group(1) @binding(4) var noise_s: sampler;

const PI: f32 = 3.14159265;
const NOISE_TILE: f32 = 6.0;     // metres per noise tile (NOISE_TILE_M in stage.rs)
const NEAR_Z: f32 = -3.0;
// Calibration: radiance scales so gain 1 gives a beam of ~1-3 HDR units through medium haze.
const BEAM_K: f32 = 20.0;
const LASER_K: f32 = 0.0035;
const LENS_K: f32 = 3.0;
const SPILL_K: f32 = 0.35;
// Phase 14E contrast: the glare's wide veil (strength, falloff per radian) and the haze density left in
// the voids (was 0.08 · e^(−4θ) and 0.04: together they lifted the whole picture).
const GLARE_VEIL: f32 = 0.03;
const GLARE_VEIL_FALLOFF: f32 = 10.0;
const HAZE_VOID: f32 = 0.015;
// Phase 14G blinders: lamp face, tight eye halo, starburst (length in lens radii per unit flash level),
// the in-scattered fog glow and its reach (m), the isotropic spill share, and the edge-mode reductions
// (glint and fog, on top of rig.master = show.edge_intensity).
const BLINDER_LENS_K: f32 = 5.0;
const BLINDER_HALO_K: f32 = 0.5;
const BLINDER_STAR_K: f32 = 2.0;
const BLINDER_STAR_LEN: f32 = 4.5;
const BLINDER_FOG_K: f32 = 1.6;
const BLINDER_REACH: f32 = 0.65;
const BLINDER_SPILL: f32 = 0.06;
// Share of the lamp (disc, halo, glint) that feeds the bloom; its fog glow never does.
const BLINDER_BLOOM: f32 = 0.3;
const BLINDER_EDGE_GLINT: f32 = 0.5;
const BLINDER_EDGE_FOG: f32 = 0.35;

// Interleaved gradient noise (Jimenez): a well-spread per-pixel jitter.
fn ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

// Haze density at a world point: billows (domain-warped fBm drifting with the air), denser near the
// floor, a turbulent puff on top, faded out at the near end of the volume.
fn haze_at(p: vec3<f32>) -> f32 {
    return haze_lod(p, true);
}

// `fine` false skips the wisp octave (one texture fetch fewer): for the blinders' soft fog glow, where
// the wisps don't show.
fn haze_lod(p: vec3<f32>, fine: bool) -> f32 {
    // Three octaves, each drifting at its own speed (offsets from stage.rs, in lookup space):
    // patches (~1.5 m) ride the air and domain-warp the billows (~0.5 m) and the wisps (~0.2 m).
    let n1 = textureSampleLevel(noise_t, noise_s, (p + S.off1.xyz) * (1.0 / NOISE_TILE), 0.0);
    let warp = (n1.gba - vec3(0.5)) * 1.4;
    let n2 = textureSampleLevel(noise_t, noise_s, (p * 3.0 + S.off2.xyz + warp) * (1.0 / NOISE_TILE), 0.0);
    var n3 = 0.5;
    if (fine) {
        n3 = textureSampleLevel(noise_t, noise_s, (p * 7.0 + S.off3.xyz + warp * 2.0) * (1.0 / NOISE_TILE), 0.0).r;
    }
    // The fBm is concentrated around 0.5: stretch it, then threshold into clumps and voids.
    let billow = (n1.r - 0.5) * 0.9 + (n2.r - 0.5) * 1.3 + (n3 - 0.5) * 0.6;
    let clump = smoothstep(-0.28, 0.32, billow);
    let structured = HAZE_VOID + 3.4 * clump * clump * clump;
    var d = mix(1.0, structured, S.misc.x);
    // Denser low down, plus (Phase 14G) a ground-fog layer below y ≈ -0.3: floor heads start in thick
    // haze and their beams thin out as they rise.
    d *= 1.0 + 0.35 * clamp(-p.y * 0.6, 0.0, 1.0) + 0.45 * (1.0 - smoothstep(-1.1, -0.3, p.y));
    // The puff: a dense, turbulent cloud rolling out at floor level.
    let puff = S.haze.y * (0.3 + 3.0 * smoothstep(0.4, 0.85, n2.g * 0.6 + n3 * 0.5)) * (1.0 - 0.5 * clamp(p.y, 0.0, 1.0));
    let fade = smoothstep(NEAR_Z, NEAR_Z + 1.3, p.z);
    return (S.haze.x * d + puff) * fade;
}

// Henyey-Greenstein phase, normalised so isotropic = 1.
fn phase(cos_t: f32) -> f32 {
    let g = S.look.z;
    let den = 1.0 + g * g - 2.0 * g * cos_t;
    return (1.0 - g * g) / (den * sqrt(den));
}

// Angular beam profile: 1 inside the inner cone, a soft shoulder to 0 at the outer cone, and a hotter core.
fn profile(c: Cone, cos_a: f32) -> f32 {
    let edge = smoothstep(c.dir.w, c.color.w, cos_a);
    // Hot centre: real beams peak on axis. Narrower for a hard beam.
    let a = acos(clamp(cos_a, -1.0, 1.0));
    let half_in = acos(clamp(c.color.w, -1.0, 1.0)) + 1e-4;
    let core = exp(-2.5 * (a / half_in) * (a / half_in));
    return edge * (0.55 + 0.45 * core * (1.5 - c.extra.y));
}

fn inside_cone(c: Cone, x: vec3<f32>) -> bool {
    let v = x - c.pos.xyz;
    return dot(v, c.dir.xyz) > c.dir.w * length(v);
}

// The interval of the camera ray (t in [t0, t1]) inside the cone's forward nappe. A cone narrower than
// 90° is convex, so the interval is a single piece. Returns (ta, tb) with tb <= ta when missed.
fn cone_interval(c: Cone, ro: vec3<f32>, rd: vec3<f32>, t0: f32, t1: f32) -> vec2<f32> {
    let d = c.dir.xyz;
    let co = ro - c.pos.xyz;
    let c2 = c.dir.w * c.dir.w;
    let dv = dot(rd, d);
    let cv = dot(co, d);
    var a = dv * dv - c2;
    if (abs(a) < 1e-6) {
        a = select(-1e-6, 1e-6, a >= 0.0);
    }
    let b = 2.0 * (dv * cv - c2 * dot(rd, co));
    let cc = cv * cv - c2 * dot(co, co);
    let disc = b * b - 4.0 * a * cc;
    if (disc < 0.0) {
        if (inside_cone(c, ro + rd * (0.5 * (t0 + t1)))) {
            return vec2(t0, t1);
        }
        return vec2(1.0, 0.0);
    }
    let sq = sqrt(disc);
    let ra = (-b - sq) / (2.0 * a);
    let rb = (-b + sq) / (2.0 * a);
    let r1 = min(ra, rb);
    let r2 = max(ra, rb);
    // Candidate pieces: [t0, r1], [r1, r2], [r2, t1] (clipped); keep the one inside.
    let p0 = vec2(t0, min(r1, t1));
    let p1 = vec2(max(r1, t0), min(r2, t1));
    let p2 = vec2(max(r2, t0), t1);
    if (p1.y > p1.x && inside_cone(c, ro + rd * (0.5 * (p1.x + p1.y)))) {
        return p1;
    }
    if (p0.y > p0.x && inside_cone(c, ro + rd * (0.5 * (p0.x + p0.y)))) {
        return p0;
    }
    if (p2.y > p2.x && inside_cone(c, ro + rd * (0.5 * (p2.x + p2.y)))) {
        return p2;
    }
    return vec2(1.0, 0.0);
}

// Light this pixel gathered from wide, diffuse fog glow (the blinders' halo). It is kept out of the bloom
// (the output alpha says how much of the pixel may bloom): blooming large hot fog areas veils the picture.
var<private> diffuse: vec3<f32>;

fn hash11(x: f32) -> f32 {
    return fract(sin(x * 127.1 + 311.7) * 43758.5453);
}

// Phase 14G blinder: a hot lamp facing the viewer (the old twinkly straight-on spotlight, in 3D).
// - the lamp face: a disc sized by perspective (BLINDER lens radius / distance) with a soft rim and a hot core;
// - a 4- or 6-point diffraction glint, rotating slowly (seeded per lamp), its length ∝ the flash level,
//   with a tiny deterministic per-frame sparkle (±10 %, the glint only: never large-area);
// - a short, wide cone of light through the haze towards the camera plus a gentle isotropic spill, both
//   gathered from the real haze (equiangular samples inside a sphere around the lamp), so the fog around
//   the lamp glows with its billows instead of a flat sprite.
fn blinder_light(c: Cone, ro: vec3<f32>, rd: vec3<f32>, t0: f32, t1: f32, jit: f32, pix: f32) -> vec3<f32> {
    let p = c.pos.xyz;
    let d = c.dir.xyz;
    let col = c.color.rgb;
    let level = c.extra.x;
    let seed = c.extra.z;
    let edge_k = select(1.0, BLINDER_EDGE_GLINT, S.misc.y > 0.5);
    var L = vec3(0.0);

    let to_lens = p - ro;
    let dl = length(to_lens);
    let vl = to_lens / dl;
    let facing = dot(d, -vl);
    // How directly the lamp faces the eye: 1 inside the inner cone, 0 beyond the outer one.
    let view = smoothstep(c.dir.w, c.color.w, facing);
    let fwd = dot(rd, vl);
    if (view > 0.0 && fwd > 0.0) {
        let aa = max(pix, 1e-5);
        // Offset from the lamp centre in the image plane (radians, small-angle).
        let o = rd / fwd - vl;
        let ox = dot(o, S.cam_right.xyz);
        let oy = dot(o, S.cam_up.xyz);
        let ang = sqrt(ox * ox + oy * oy);
        let r_ang = c.extra.w / dl;
        // Lamp face: a soft-rimmed disc (never thinner than a pixel) with a white-hot core.
        let rr = max(r_ang, aa * 0.8);
        let disc = 1.0 - smoothstep(rr * 0.8, rr + aa, ang);
        let core = exp(-ang * ang / (2.0 * rr * rr * 0.12));
        let hot = mix(col, vec3(max3(col)), 0.5);   // the filament burns towards white
        L += (col * disc * 0.6 + hot * core) * S.gains.z * BLINDER_LENS_K * view;
        // Glare in the eye: a tight halo (the fog cone below gives the wide glow).
        let x = ang / rr;
        // Bounded (it ends ~14 lens radii out): a 1/θ² tail summed over a row of lamps veils the screen.
        L += col * S.look.x * BLINDER_HALO_K * view * view / (1.0 + x * x * 0.8) * (1.0 - smoothstep(4.0, 14.0, x)) * edge_k;
        // Starburst: 2 or 3 lines through the centre (4 or 6 points), rotating slowly, length ∝ level.
        let lines = select(2.0, 3.0, seed > 0.4);
        let spin = (seed - 0.5) * 0.5 + select(0.08, -0.08, seed > 0.7);
        let rot = seed * 6.2831 + S.cam_up.w * spin;
        let len = rr * (1.5 + BLINDER_STAR_LEN * clamp(level, 0.0, 1.5)) + aa * 3.0;
        if (ang < len * 1.3) {
            // Per-frame sparkle: ±10 % on the glint only, deterministic from the frame time and the lamp.
            let tick = floor(S.cam_up.w * 30.0);
            let tw = 1.0 + 0.1 * (2.0 * hash11(tick + seed * 977.0) - 1.0);
            var star = 0.0;
            for (var k = 0.0; k < lines; k += 1.0) {
                let a = rot + k * PI / lines;
                let ax = vec2(cos(a), sin(a));
                let along = abs(dot(vec2(ox, oy), ax));
                let perp = abs(dot(vec2(ox, oy), vec2(-ax.y, ax.x)));
                // Spikes taper towards their tips; each one a little different.
                let gain = 0.75 + 0.5 * hash11(seed * 53.0 + k);
                let wdt = max(aa * 0.6, rr * 0.16) * (1.0 - 0.6 * clamp(along / len, 0.0, 1.0)) + 1e-6;
                let tip = 1.0 - smoothstep(0.0, len * gain, along);
                star += gain * exp(-perp * perp / (2.0 * wdt * wdt)) * tip * tip;
            }
            L += hot * star * tw * S.look.x * BLINDER_STAR_K * view * view * edge_k;
        }
    }

    // Only part of the lamp feeds the bloom: a row of hot lamps blooming in full lifts the whole screen.
    diffuse += L * (1.0 - BLINDER_BLOOM);

    // --- the fog around the lamp: a short wide cone towards the camera and a gentle spill all round.
    let tp = dot(p - ro, rd);
    let hv = length(ro + rd * tp - p);
    let rs = BLINDER_REACH;
    if (hv >= rs) {
        return L;
    }
    let half_len = sqrt(rs * rs - hv * hv);
    let ta = max(t0, tp - half_len);
    let tb = min(t1, tp + half_len);
    if (tb <= ta) {
        return L;
    }
    let h = max(hv, 0.015);
    let th_a = atan((ta - tp) / h);
    let th_b = atan((tb - tp) / h);
    // The glow is soft and short: two samples fewer than a beam (equiangular samples crowd the lamp anyway).
    let n = max(S.haze.z - 2.0, 2.0);
    var sum = 0.0;
    for (var i = 0.0; i < n; i += 1.0) {
        let th = mix(th_a, th_b, (i + jit) / n);
        let x = ro + rd * (tp + h * tan(th));
        let v = x - p;
        let r = length(v);
        let w = v / max(r, 1e-4);
        let cone = smoothstep(c.dir.w, c.color.w, dot(w, d));
        let reach = 1.0 - smoothstep(rs * 0.25, rs, r);
        let near = r * r / (r * r + 0.004);
        let wgt = reach * near * (cone * phase(dot(w, -rd)) + BLINDER_SPILL);
        if (wgt > 1e-3) {
            sum += haze_lod(x, false) * wgt;
        }
    }
    let fog = col * (sum / n) * (th_b - th_a) / h * S.gains.x * BLINDER_FOG_K * mix(1.0, BLINDER_EDGE_FOG, S.misc.y);
    diffuse += fog;
    return L + fog;
}

fn cone_light(c: Cone, ro: vec3<f32>, rd: vec3<f32>, t0: f32, t1: f32, jit: f32, pix: f32,
              screen_pt: vec3<f32>, has_screen: bool) -> vec3<f32> {
    if (c.pos.w > 2.5) {
        return blinder_light(c, ro, rd, t0, t1, jit, pix);
    }
    let p = c.pos.xyz;
    let d = c.dir.xyz;
    let col = c.color.rgb;
    var L = vec3(0.0);

    // --- lens: a hot disc where the camera sees it, glare when the camera stands in the beam.
    let to_lens = p - ro;
    let dl = length(to_lens);
    let vl = to_lens / dl;
    let facing = dot(d, -vl);
    if (facing > 0.0 && dot(vl, S.cam_fwd.xyz) > 0.0) {
        let ang = length(rd - vl * dot(rd, vl)) ;      // ≈ angle from the lens centre (small angles)
        let behind = dot(rd, vl) <= 0.0;
        let r_ang = c.extra.w / dl * sqrt(facing);    // foreshortened disc
        let aa = max(pix, 1e-5);
        let disc = 1.0 - smoothstep(r_ang - aa, r_ang + aa, ang);
        let on_axis = profile(c, facing);
        let lens = col * S.gains.z * LENS_K * (0.25 * facing + 5.0 * on_axis);
        if (!behind) {
            L += lens * disc;
            // Glare: a 1/θ² halo plus a soft wide veil, both only when aimed at the viewer.
            let x = ang / max(r_ang, aa);
            // Phase 14E: the wide veil is tighter (it used to span the whole view and lift the picture).
            let glare = on_axis * on_axis * S.look.x * (0.6 / (1.0 + x * x) + GLARE_VEIL * exp(-ang * GLARE_VEIL_FALLOFF));
            // Faint starburst along the camera axes.
            let lx = abs(dot(rd - vl, S.cam_right.xyz));
            let ly = abs(dot(rd - vl, S.cam_up.xyz));
            let star = on_axis * S.look.x * 0.25 * exp(-min(lx, ly) / (aa * 1.2)) * exp(-max(lx, ly) / (r_ang * 12.0 + aa));
            L += col * S.gains.z * LENS_K * (glare + star);
            // Even off-axis a lit lens leaks a little glow.
            L += col * S.gains.z * 0.25 * facing / (1.0 + x * x * 0.5);
        }
    }

    // --- spill on the screen where the cone lands.
    if (has_screen) {
        let v = screen_pt - p;
        let r2 = dot(v, v);
        let cos_a = dot(v, d) * inverseSqrt(max(r2, 1e-6));
        if (cos_a > c.dir.w) {
            L += col * c.extra.x * profile(c, cos_a) * S.gains.w * SPILL_K / (r2 + 0.05);
        }
    }

    // --- in-scattering along the ray inside the cone.
    let iv = cone_interval(c, ro, rd, t0, t1);
    if (iv.y <= iv.x) {
        return L;
    }
    // Equiangular sampling about the lens (Kulla & Fajardo 2012): t = tp + h·tan(θ).
    let tp = dot(p - ro, rd);
    let h = max(length(ro + rd * tp - p), 0.02);
    let th_a = atan((iv.x - tp) / h);
    let th_b = atan((iv.y - tp) / h);
    let n = max(S.haze.z, 1.0);
    var acc = vec3(0.0);
    var sum = 0.0;
    for (var i = 0.0; i < n; i += 1.0) {
        let th = mix(th_a, th_b, (i + jit) / n);
        let t = tp + h * tan(th);
        let x = ro + rd * t;
        let v = x - p;
        let r = length(v);
        let w = v / max(r, 1e-4);
        let cos_a = dot(w, d);
        let prof = profile(c, cos_a);
        if (prof > 0.0) {
            // Near the lens the beam hasn't spread yet: soften 1/r² inside ~10 cm.
            let near = r * r / (r * r + 0.01);
            sum += prof * haze_at(x) * phase(dot(w, -rd)) * near;
        }
    }
    // ∫ f(t)/r² dt ≈ (θb − θa)/h · mean(f) with equiangular samples.
    acc = col * (sum / n) * (th_b - th_a) / h;
    L += acc * c.extra.x * S.gains.x * BEAM_K;
    return L;
}

fn laser_light(r: Ray, ro: vec3<f32>, rd: vec3<f32>, t_end: f32, pix: f32,
               screen_pt: vec3<f32>, has_screen: bool) -> vec3<f32> {
    let o = r.origin.xyz;
    let d = r.dir.xyz;
    let len = r.origin.w;
    // Closest approach between the camera ray and the beam segment.
    let w0 = ro - o;
    let b = dot(rd, d);
    let dd = dot(rd, w0);
    let e = dot(d, w0);
    let den = max(1.0 - b * b, 1e-6);
    var s = clamp((e - b * dd) / den, 0.0, len);
    let t = clamp(dot(o + d * s - ro, rd), 0.0, t_end);
    s = clamp(dot(ro + rd * t - o, d), 0.0, len);
    let x = ro + rd * t;
    let hv = x - (o + d * s);
    let h2 = dot(hv, hv);
    // The core's on-screen width never drops below a pixel: thin lines stay anti-aliased, and their
    // energy (∝ 1/width) is conserved so far beams don't vanish.
    let fp = max(t, 0.05) * pix;
    let wc = max(S.look.w, fp * 0.55);
    let wh = wc * 7.0 + 0.01;
    var L = vec3(0.0);
    // Dot where the beam burns onto the screen.
    if (has_screen && r.color.w > 0.5) {
        let hit = o + d * len;
        let ds = screen_pt - hit;
        let fs = max(length(screen_pt - ro), 0.05) * pix;
        let ws = max(0.006, fs * 0.6);
        let q = dot(ds, ds);
        L += r.color.rgb * S.gains.y * (2.5 * exp(-q / (2.0 * ws * ws)) + 0.25 * exp(-q / (2.0 * 0.04 * 0.04)));
    }
    if (h2 > wh * wh * 9.0) {
        return L;
    }
    let sin_a = sqrt(den);
    let path = 1.0 / max(sin_a, 0.25);
    let dens = haze_at(x);
    // Sparkle: fine noise peaks along the beam twinkle as the haze moves.
    let sp = textureSampleLevel(noise_t, noise_s, (x * 3.1 + S.off2.zxy * 1.7) * (1.0 / NOISE_TILE), 0.0).a;
    let spark = 1.0 + S.look.y * 6.0 * pow(sp, 6.0) * smoothstep(0.2, 0.6, dens);
    let core = exp(-h2 / (2.0 * wc * wc)) / wc;
    let halo = 0.012 * exp(-h2 / (2.0 * wh * wh)) / wh;
    let ph = phase(dot(d, -rd));
    L += r.color.rgb * S.gains.y * LASER_K * dens * ph * path * (core * spark + halo);
    // Aperture: a bright point where the projector is, flaring when a beam points at the viewer.
    let to_o = o - ro;
    let dl = length(to_o);
    let vo = to_o / dl;
    let aim = dot(d, -vo);
    if (aim > 0.0 && dot(rd, vo) > 0.0) {
        let ang = length(rd - vo * dot(rd, vo));
        let a_px = max(pix, 1e-5);
        let in_eye = exp(-(1.0 - aim) * 4000.0);   // within ~1.3° of the eye
        let src = exp(-ang * ang / (2.0 * a_px * a_px)) * (0.15 + 6.0 * in_eye);
        let x2 = ang / (a_px * 2.0);
        L += r.color.rgb * S.gains.y * (src + in_eye * S.look.x * 0.5 / (1.0 + x2 * x2));
    }
    return L;
}

@fragment
fn fs_stage(in: FsIn) -> @location(0) vec4<f32> {
    let ndc = vec2(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    // Edge mode: only the frame band is shown (crt.wgsl masks it); don't spend time inside.
    if (S.misc.y > 0.5 && max(abs(ndc.x), abs(ndc.y)) < 0.5) {
        return vec4(0.0);
    }
    let th = S.cam_pos.w;
    let ro = S.cam_pos.xyz;
    let rd = normalize(S.cam_fwd.xyz + S.cam_right.xyz * (ndc.x * th * S.cam_right.w) + S.cam_up.xyz * (ndc.y * th));
    // The haze slab: z from NEAR_Z to the screen.
    var t0 = 0.0;
    var t1 = 40.0;
    var has_screen = false;
    if (abs(rd.z) > 1e-5) {
        let ta = (NEAR_Z - ro.z) / rd.z;
        let tb = (0.0 - ro.z) / rd.z;
        t0 = max(0.0, min(ta, tb));
        t1 = min(max(ta, tb), 40.0);
        has_screen = tb > 0.0;
    } else if (ro.z < NEAR_Z || ro.z > 0.0) {
        return vec4(0.0);
    }
    let t_screen = select(40.0, (0.0 - ro.z) / rd.z, has_screen);
    let screen_pt = ro + rd * t_screen;
    let pix = 2.0 * th / S.misc.z;
    let jit = ign(in.pos.xy + vec2(5.588238 * S.haze.w, 3.2 * S.haze.w));

    var L = vec3(0.0);
    diffuse = vec3(0.0);
    let nc = u32(S.off1.w);
    for (var i = 0u; i < nc; i++) {
        L += cone_light(cones[i], ro, rd, t0, t1, jit, pix, screen_pt, has_screen);
    }
    let nr = u32(S.off2.w);
    for (var j = 0u; j < nr; j++) {
        L += laser_light(rays[j], ro, rd, t_screen, pix, screen_pt, has_screen);
    }
    // Alpha: the share of this pixel's light that may feed the bloom (all but the diffuse fog glow).
    let bloom_share = clamp(1.0 - max3(diffuse) / max(max3(L), 1e-6), 0.0, 1.0);
    L *= S.cam_fwd.w;
    // Guard the HDR target against inf/NaN from degenerate geometry.
    L = clamp(L, vec3(0.0), vec3(6.0e4));
    return vec4(L, bloom_share);
}

// Luminance report: each texel of the small grid is the mean (r) tone-mapped luminance and the share of
// bright samples (g) over its block of the stage target. Uses the same exposure and tone curve as crt.wgsl.
@group(1) @binding(5) var stage_in: texture_2d<f32>;
@group(1) @binding(6) var lin_s: sampler;

@fragment
fn fs_lum(in: FsIn) -> @location(0) vec4<f32> {
    let cell = vec2<f32>(1.0 / 32.0, 1.0 / 18.0);
    let base = floor(in.uv / cell) * cell;
    var m = 0.0;
    var bright = 0.0;
    // Phase 14G: the hot stage light (lenses, blinder lamps and glints) also blooms, which spreads its
    // energy over the screen. Count that energy too, as an upper bound: the bloom chain's total gain (each
    // deeper level adds w× the one above, plus halation and haze from a deep level) times the linear
    // luminance fed in. Linear ≥ its tone-mapped increment (the curve's slope is ≤ 1), so it never
    // under-reports.
    let w = mix(0.35, 1.0, clamp(F.bloom_radius, 0.0, 1.0));
    let chain = min(1.0 / max(1.0 - w, 1e-3), 8.0);
    let bloom_gain = F.stage_bloom * (F.bloom * chain + F.halation + F.haze);
    for (var y = 0.0; y < 4.0; y += 1.0) {
        for (var x = 0.0; x < 4.0; x += 1.0) {
            let uv = base + cell * (vec2(x, y) + 0.5) / 4.0;
            let s = textureSampleLevel(stage_in, lin_s, uv, 0.0);
            let c = max(s.rgb, vec3(0.0)) * F.exposure;
            let peak = max3(c);
            let t = c * ((1.0 - exp(-peak)) / max(peak, 1e-6));
            let l = dot(t, vec3(0.2126, 0.7152, 0.0722));
            let hot = max(s.rgb, vec3(0.0)) * clamp(s.a, 0.0, 1.0);
            let glow = hot * smoothstep(0.6, 2.5, max3(hot)) * bloom_gain * F.exposure;
            m += l + dot(glow, vec3(0.2126, 0.7152, 0.0722));
            bright += select(0.0, 1.0, l > 0.5);
        }
    }
    return vec4(min(m / 16.0, 1.0), bright / 16.0, 0.0, 1.0);
}
