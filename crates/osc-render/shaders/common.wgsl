// Shared by every osc-render shader: prepended to each .wgsl file before compilation.
// Must match `FrameUniform` in src/gpu.rs field for field.

struct Frame {
    beam_color: vec4<f32>,   // palette beam colour, linear
    flash_tint: vec4<f32>,   // fast phosphor component colour, linear
    background: vec4<f32>,   // unlit glass, linear
    strobe: vec4<f32>,       // rgb = strobe colour, a = 1 if edge-only
    size: vec2<f32>,         // render target, px
    inv_size: vec2<f32>,
    time: f32,               // stream time, s
    dt: f32,                 // s
    decay_fast: f32,         // exp(-dt / tau_fast)
    decay_slow: f32,         // exp(-dt / tau_slow)
    slow_mix: f32,           // share of light in the slow component
    beam_sigma: f32,         // px (already resolution-scaled)
    min_seg: f32,            // epsilon of k / max(len, eps), px
    exposure: f32,
    bloom: f32,
    bloom_radius: f32,
    curvature: f32,
    scanlines: f32,
    mask: f32,
    halation: f32,
    vignette: f32,
    grain: f32,
    chroma: f32,             // px at the target resolution
    haze: f32,
    encode_srgb: f32,        // 1 = target is not an sRGB format: encode in shader
        strobe_level: f32,       // 0..1, already through the FlashLimiter
    edge_overlay: f32,       // 1 = edge mode on a transparent overlay: only a frame band, premultiplied alpha
    stage_bloom: f32,        // share of the Phase 14 stage light that feeds the bloom chain
    origin_x: f32,           // where this picture is in the window (3D: one for each eye), px
    origin_y: f32,
};
@group(0) @binding(0) var<uniform> F: Frame;

struct FsIn {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,   // 0..1, y down
};

// One oversized triangle covering the target.
@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> FsIn {
    let x = f32((vi << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vi & 2u) * 2.0 - 1.0;
    var out: FsIn;
    out.pos = vec4(x, y, 0.0, 1.0);
    out.uv = vec2(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

fn max3(c: vec3<f32>) -> f32 {
    return max(max(c.r, c.g), c.b);
}
