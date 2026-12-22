// Turns the world state into draw counts, so hidden worlds cost nothing.
struct Row {
    n: u32,      // vertices or indices
    first: u32,  // first index
    worlds: u32, // bit per world
    reveal: u32, // 1 = only when revealed, 2 = and only with reactive environments
    count: vec4<u32>, // instances by detail
}
@group(1) @binding(0) var<storage, read> table: array<Row>;
@group(1) @binding(1) var<storage, read_write> args: array<u32>;

// Dispatched as 1 x (detail + 1) x 1: the last row of groups writes.
@compute @workgroup_size(1)
fn cs_args(@builtin(workgroup_id) id: vec3<u32>, @builtin(num_workgroups) n: vec3<u32>) {
    if id.y + 1u != n.y {
        return;
    }
    var shown = 0u;
    if F.world.w > 0.001 {
        if F.world.z < 0.999 {
            shown |= 1u << u32(F.world.x);
        }
        if F.world.z > 0.001 {
            shown |= 1u << u32(F.world.y);
        }
    }
    for (var i = 0u; i < arrayLength(&table); i++) {
        let t = table[i];
        let on = (t.worlds & shown) != 0u && (t.reveal == 0u || F.world2.x > 0.003) && (t.reveal < 2u || F.land.w > 0.001);
        args[i * 5u] = t.n;
        args[i * 5u + 1u] = select(0u, t.count[id.y], on);
        args[i * 5u + 2u] = t.first;
        args[i * 5u + 3u] = 0u;
        args[i * 5u + 4u] = 0u;
    }
}
