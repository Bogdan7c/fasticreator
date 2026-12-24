// Ответ плитки ложится в кадр. К краю плитки вес убывает, поэтому соседи переходят друг в друга плавно.
@group(0) @binding(0) var<storage, read> answer: array<f32>;
@group(0) @binding(1) var<storage, read_write> sums: array<vec4f>;

var<immediate> corner: vec2u;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let at = corner * SCALE + id.xy;
    if any(id.xy >= TILE * SCALE) || any(at >= FRAME * SCALE) { return; }
    var color: vec3f;
    if IS_PACKED {
        // Новые точки лежат внутри старой: для каждого цвета подряд, строка за строкой.
        let small = id.xy / SCALE;
        let part = id.xy % SCALE;
        let first = (small.y * TILE.x + small.x) * CHANNELS + part.y * SCALE + part.x;
        color = vec3f(answer[first], answer[first + SCALE * SCALE], answer[first + 2u * SCALE * SCALE]);
    } else {
        let first = (id.y * TILE.x * SCALE + id.x) * CHANNELS;
        color = vec3f(answer[first], answer[first + 1u], answer[first + 2u]);
    }
    let near = vec2f(min(id.xy, TILE * SCALE - 1u - id.xy)) + 0.5;
    let weight = min(near / (OVERLAP * f32(SCALE)), vec2f(1.0));
    let share = weight.x * weight.y;
    sums[at.y * FRAME.x * SCALE + at.x] += vec4f(color * share, share);
}
