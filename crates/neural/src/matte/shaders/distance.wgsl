// Далеко ли от клетки до края грубой формы, в долях ширины полосы. Единица — край дальше полосы.
@group(0) @binding(0) var<storage, read> rough: array<f32>;
@group(0) @binding(1) var<storage, read_write> distances: array<f32>;

struct Params {
    // Половина ширины полосы в клетках: по горизонтали и по вертикали.
    reach: vec2f,
}
var<immediate> params: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= SIDE * SIDE { return; }
    let at = vec2i(vec2u(id.x % SIDE, id.x / SIDE));
    let own = rough[id.x] > 0.0;
    let reach = vec2i(ceil(params.reach));
    var nearest = 1.0;
    for (var y = -reach.y; y <= reach.y; y++) {
        for (var x = -reach.x; x <= reach.x; x++) {
            let other = at + vec2i(x, y);
            if any(other < vec2i(0)) || any(other >= vec2i(i32(SIDE))) { continue; }
            if (rough[u32(other.y) * SIDE + u32(other.x)] > 0.0) != own {
                nearest = min(nearest, length(vec2f(vec2i(x, y)) / max(params.reach, vec2f(0.5))));
            }
        }
    }
    distances[id.x] = nearest;
}
