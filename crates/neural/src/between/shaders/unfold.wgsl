// Увеличивает картинку вдвое окном 4 × 4 и, если SHUFFLE равен двум, ещё вдвое раскладывает каналы по точкам. Одно
// вычисление — четыре числа готовой точки.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let quad = id.x % QUADS;
    let place = id.x / QUADS;
    let row = WIDTH * 2u * SHUFFLE;
    let fine = vec2u(place % row, place / row);
    let point = fine.y % SHUFFLE * SHUFFLE + fine.x % SHUFFLE;
    let doubled = fine / SHUFFLE;
    let half = doubled % 2u;
    let own = vec2i(doubled / 2u);
    // Вторая точка окна стоит перед своей у чётных и после неё у нечётных.
    let other = vec2i(half) * 2 - 1;
    let table = (((half.y * 2u + half.x) * SHUFFLE * SHUFFLE + point) * QUADS + quad) * INPUTS * 16u;
    var sum = bias[point * QUADS + quad];
    for (var tap = 0u; tap < 4u; tap++) {
        let at = own + other * vec2i(vec2u(tap % 2u, tap / 2u));
        if any(at < vec2i(0)) || at.x >= i32(WIDTH) || at.y >= i32(HEIGHT) { continue; }
        let seen = source_start + (u32(at.y) * WIDTH + u32(at.x)) * INPUTS;
        for (var input = 0u; input < INPUTS; input++) {
            let by = table + (tap * INPUTS + input) * 4u;
            sum += mat4x4f(weight[by], weight[by + 1u], weight[by + 2u], weight[by + 3u]) * source[seen + input];
        }
    }
    for (var i = 0u; i < 4u; i++) { result[result_start + id.x * 4u + i] = sum[i]; }
}
