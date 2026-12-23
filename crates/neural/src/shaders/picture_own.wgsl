// Свёртка по картинке, где каждый канал видит только себя. Одно вычисление — четыре канала.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let quad = id.x % OUTPUTS;
    let place = id.x / OUTPUTS;
    let corner = vec2i(vec2u(place % RESULT_WIDTH, place / RESULT_WIDTH) * STRIDE)
        - i32(SIDE / 2u);
    var sum = bias[quad];
    for (var point = 0u; point < SIDE * SIDE; point++) {
        let at = corner + vec2i(vec2u(point % SIDE, point / SIDE));
        if any(at < vec2i(0)) || at.x >= i32(WIDTH) || at.y >= i32(HEIGHT) { continue; }
        sum += weight[quad * SIDE * SIDE + point] * input(u32(at.y) * WIDTH + u32(at.x), quad);
    }
    for (var i = 0u; i < 4u; i++) {
        result[result_start + id.x * 4u + i] = activate(sum[i]);
    }
}
