// Сравнивает два кадра по клеткам: средний цвет клетки нового кадра и насколько в среднем изменилась её точка.
// Одно вычисление — одна клетка.
@group(0) @binding(0) var last: texture_2d<f32>;
@group(0) @binding(1) var next: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> cells: array<vec4f>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= ACROSS || id.y >= DOWN { return; }
    let size = textureDimensions(next);
    let grid = vec2u(ACROSS, DOWN);
    let start = id.xy * size / grid;
    let end = max((id.xy + 1u) * size / grid, start + 1u);
    var color = vec3f();
    var change = 0.0;
    var count = 0.0;
    for (var y = start.y; y < min(end.y, size.y); y++) {
        for (var x = start.x; x < min(end.x, size.x); x++) {
            let own = textureLoad(next, vec2u(x, y), 0).rgb;
            let away = abs(own - textureLoad(last, vec2u(x, y), 0).rgb);
            color += own;
            change += max(away.r, max(away.g, away.b));
            count += 1.0;
        }
    }
    cells[id.y * ACROSS + id.x] = vec4f(color, change) / max(count, 1.0);
}
