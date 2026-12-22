// Rectangles on the finished picture: the pixels of the frame-rate display's letters, and its backing.
struct V {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) c: vec4<f32>,
}
@vertex
fn vs_text(@builtin(vertex_index) v: u32, @location(0) rect: vec4<f32>, @location(1) c: vec4<f32>) -> V {
    let k = vec2<f32>(f32(v & 1u), f32(v >> 1u));
    return V(vec4<f32>(mix(rect.xy, rect.zw, k), 0.0, 1.0), c);
}
@fragment
fn fs_text(v: V) -> @location(0) vec4<f32> {
    return v.c;
}
