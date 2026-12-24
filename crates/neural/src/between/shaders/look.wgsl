// Кадр в размере, в котором на него смотрит сеть. Уменьшение собирает все точки, которые накрывает новая: иначе
// мелкий узор дал бы рябь. За краем кадра тянется крайняя точка.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> points: array<vec4f>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= WHOLE) { return; }
    let size = vec2f(textureDimensions(picture));
    let step = size / vec2f(FRAME);
    let reach = max(step, vec2f(1.0));
    let center = (vec2f(min(id.xy, FRAME - 1u)) + 0.5) * step;
    let first = vec2i(max(floor(center - reach), vec2f(0.0)));
    let last = vec2i(min(ceil(center + reach), size));
    var sum = vec3f();
    var whole = 0.0;
    for (var y = first.y; y < last.y; y++) {
        for (var x = first.x; x < last.x; x++) {
            let away = abs(vec2f(f32(x), f32(y)) + 0.5 - center) / reach;
            let near = max(1.0 - away, vec2f(0.0));
            let weight = near.x * near.y;
            sum += textureLoad(picture, vec2i(x, y), 0).rgb * weight;
            whole += weight;
        }
    }
    points[id.y * WHOLE.x + id.x] = vec4f(clamp(sum / whole, vec3f(0.0), vec3f(1.0)), 0.0);
}
