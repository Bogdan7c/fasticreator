// Находит края следа в каждом столбце волны: по ним рисуется пунктир «до правки».
@group(0) @binding(0) var<storage, read_write> bins: array<u32>;

// Столько точек столбца с каждого края — отдельный шум, линию он не двигает.
const STRAY = 0.01;

@compute @workgroup_size(8, 4)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let column = id.x;
    let plane = id.y;
    let place = edge_place(plane, column);
    var total = 0u;
    for (var level = 0u; level < LEVELS; level++) {
        total += bins[wave_bin(plane, column, level)];
    }
    if total == 0u {
        bins[place] = bitcast<u32>(NO_EDGE);
        bins[place + 1u] = bitcast<u32>(NO_EDGE);
        return;
    }
    let stray = u32(f32(total) * STRAY);
    var low = 0u;
    var below = bins[wave_bin(plane, column, 0u)];
    while below <= stray && low < LEVELS - 1u {
        low += 1u;
        below += bins[wave_bin(plane, column, low)];
    }
    var high = LEVELS - 1u;
    var above = bins[wave_bin(plane, column, high)];
    while above <= stray && high > 0u {
        high -= 1u;
        above += bins[wave_bin(plane, column, high)];
    }
    bins[place] = bitcast<u32>(f32(low) / 255.0);
    bins[place + 1u] = bitcast<u32>(f32(high) / 255.0);
}
