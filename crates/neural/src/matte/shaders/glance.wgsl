// Весь кадр одним куском, сжатый в квадрат: так сеть видит предмет целиком, прежде чем разбирать край.
@group(0) @binding(0) var<storage, read> points: array<vec4f>;
@group(0) @binding(1) var<storage, read> cells: array<u32>;
@group(0) @binding(2) var<storage, read_write> piece: array<vec4f>;

// Больше отсчётов на сторону точке не нужно.
const MOST = 8u;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(PIECE)) { return; }
    let frame = vec2u(WIDTH, HEIGHT);
    // Середина всего, что накрыла точка куска.
    let start = id.xy * frame / PIECE;
    let end = max((id.xy + 1u) * frame / PIECE, start + 1u);
    let count = min(end - start, vec2u(MOST));
    var sum = vec3f(0.0);
    for (var y = 0u; y < count.y; y++) {
        for (var x = 0u; x < count.x; x++) {
            let at = start + (vec2u(x, y) * 2u + 1u) * (end - start) / (count * 2u);
            sum += points[at.y * WIDTH + at.x].rgb;
        }
    }
    let middle = min((start + end) / 2u, frame - 1u);
    piece[id.y * PIECE + id.x] = vec4f(sum / f32(count.x * count.y), hint(middle));
}
