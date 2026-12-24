// Готовит последний шаг: сколько шума осталось в каждой точке, и всё то же в половинном размере для цвета.
@group(0) @binding(0) var calm: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> merged: array<vec2u>;
@group(0) @binding(2) var<storage, read> curve: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> spread: array<vec2u>;
@group(0) @binding(4) var<storage, read_write> half_points: array<vec2u>;
@group(0) @binding(5) var<storage, read_write> half_spread: array<vec2u>;

fn written(value: vec3f) -> vec2u { return vec2u(pack2x16float(value.xy), pack2x16float(vec2f(value.z, 0.0))); }

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= HALF) { return; }
    var color = vec3f();
    var noise = vec3f();
    for (var i = 0u; i < 4u; i++) {
        let at = min(id.xy * 2u + vec2u(i & 1u, i >> 1u), SIZE - 1u);
        let number = at.y * SIZE.x + at.x;
        let point = merged[number];
        let rest = unpack2x16float(point.y);
        let own = noise_of(textureLoad(calm, at, 0).x) * rest.y;
        spread[number] = written(sqrt(own));
        color += vec3f(unpack2x16float(point.x), rest.x) / 4.0;
        noise += own / 4.0;
    }
    let number = id.y * HALF.x + id.x;
    half_points[number] = written(color);
    // От усреднения четырёх точек шум слабеет, но не вчетверо: у соседних он общий.
    half_spread[number] = written(sqrt(noise * vec3f(0.45, 0.75, 0.75)));
}
