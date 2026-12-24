// Первый итог, слегка размытый: с ним сверяют соседей во втором заходе.
@group(0) @binding(0) var<storage, read> merged: array<vec2u>;
@group(0) @binding(1) var<storage, read_write> soft: array<vec2u>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= SIZE) { return; }
    let last = vec2i(SIZE) - 1;
    var sum = vec3f();
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let at = vec2u(clamp(vec2i(id.xy) + vec2i(x, y), vec2i(0), last));
            let point = merged[at.y * SIZE.x + at.x];
            sum += vec3f(unpack2x16float(point.x), unpack2x16float(point.y).x) * f32((3 - abs(x)) * (3 - abs(y))) / 81.0;
        }
    }
    let left = unpack2x16float(merged[id.y * SIZE.x + id.x].y).y;
    soft[id.y * SIZE.x + id.x] = vec2u(pack2x16float(sum.xy), pack2x16float(vec2f(sum.z, left)));
}
