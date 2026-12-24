// Собирает вход блока. Одно вычисление — все числа одной точки уменьшенной картинки. Уменьшение в чётное число раз
// берёт середину клетки, а она лежит ровно между четырьмя точками.
fn write(at: u32, numbers: vec4f) {
    for (var i = 0u; i < 4u; i++) { result[at + i] = numbers[i]; }
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let small = vec2u(id.x % SMALL_WIDTH, id.x / SMALL_WIDTH);
    let side = select(2u, 1u, SCALE == 1u);
    let corner = small * SCALE + (max(SCALE, 2u) / 2u - 1u);
    var sums = array<vec4f, 5>();
    for (var point = 0u; point < side * side; point++) {
        let at = corner + vec2u(point % side, point / side);
        let shift = moved(at.y * WIDTH + at.x);
        let to_first = vec2f(at) + shift.xy;
        let to_second = vec2f(at) + shift.zw;
        sums[0] += first_at(to_first);
        sums[1] += second_at(to_second);
        sums[2] += seen_first_at(to_first);
        sums[3] += seen_second_at(to_second);
        sums[4] += shift;
    }
    let share = 1.0 / f32(side * side);
    let start = result_start + id.x * QUADS * 4u;
    write(start, vec4f(sums[0].rgb, sums[1].r) * share);
    write(start + 4u, vec4f(sums[1].gb, sums[2].xy) * share);
    write(start + 8u, vec4f(sums[2].zw, sums[3].xy) * share);
    write_known(start, small, moment[moment_start].x, sums[3].zw * share, sums[4] * share);
}
