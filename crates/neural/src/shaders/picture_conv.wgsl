// Свёртка по картинке: каждый выход видит все каналы. Одно вычисление — четыре выхода точки.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let output = id.x % OUTPUTS;
    let place = id.x / OUTPUTS;
    let corner = vec2i(vec2u(place % RESULT_WIDTH, place / RESULT_WIDTH) * STRIDE)
        - i32(SIDE / 2u);
    var sum = bias[output];
    for (var point = 0u; point < SIDE * SIDE; point++) {
        let at = corner + vec2i(vec2u(point % SIDE, point / SIDE));
        if any(at < vec2i(0)) || at.x >= i32(WIDTH) || at.y >= i32(HEIGHT) { continue; }
        let seen = u32(at.y) * WIDTH + u32(at.x);
        let table = (output * SIDE * SIDE + point) * INPUTS * 4u;
        for (var quad = 0u; quad < INPUTS; quad++) {
            let by = table + quad * 4u;
            sum += mat4x4f(weight[by], weight[by + 1u], weight[by + 2u], weight[by + 3u])
                * input(seen, quad);
        }
    }
    for (var i = 0u; i < 4u; i++) {
        result[result_start + id.x * 4u + i] = activate(sum[i]);
    }
}
