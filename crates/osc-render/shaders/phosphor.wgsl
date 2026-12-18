// Phosphor persistence: scale both accumulators by exp(-dt / tau) each frame.
// Blend state is (src: Zero, dst: OneMinusSrcAlpha), so outputting alpha = 1 - decay multiplies
// the stored light by `decay`. Each accumulator has its own time constant.

struct Phosphors {
    @location(0) fast: vec4<f32>,
    @location(1) slow: vec4<f32>,
};

@fragment
fn fs_decay(in: FsIn) -> Phosphors {
    var out: Phosphors;
    out.fast = vec4(0.0, 0.0, 0.0, 1.0 - F.decay_fast);
    out.slow = vec4(0.0, 0.0, 0.0, 1.0 - F.decay_slow);
    return out;
}
