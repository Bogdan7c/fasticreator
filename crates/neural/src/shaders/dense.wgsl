// Полносвязный слой плитками: одно вычисление ведёт сразу четыре ряда и четыре выхода, а группа —
// квадрат из таких плиток. Соседи по группе в один и тот же миг читают одни и те же ряды и веса,
// и большая таблица не гоняется из видеопамяти заново ради каждого ряда.
@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    // Группы идут вдоль выходов: их ряды при этом остаются в кеше.
    let row = (group.x / ACROSS * TALL + local / WIDE) * 4u;
    let output = (group.x % ACROSS * WIDE + local % WIDE) * 4u;
    if row >= ROWS || output >= OUTPUTS { return; }
    // Краю плитки может не хватить рядов или выходов: он повторяет последний и не пишется.
    let rows = min(vec4u(row) + vec4u(0u, 1u, 2u, 3u), vec4u(ROWS - 1u));
    let outputs = min(vec4u(output) + vec4u(0u, 1u, 2u, 3u), vec4u(OUTPUTS - 1u));
    let first = source_start + rows * (INPUTS / 4u);
    let by = outputs * (INPUTS / 8u);
    var sums = mat4x4f();
    for (var k = 0u; k < INPUTS / 8u; k++) {
        var near: mat4x4f;
        var far: mat4x4f;
        for (var i = 0u; i < 4u; i++) {
            let halves = weight[by[i] + k];
            near[i] = vec4f(unpack2x16float(halves.x), unpack2x16float(halves.y));
            far[i] = vec4f(unpack2x16float(halves.z), unpack2x16float(halves.w));
        }
        for (var i = 0u; i < 4u; i++) {
            sums[i] += source[first[i] + 2u * k] * near + source[first[i] + 2u * k + 1u] * far;
        }
    }
    for (var i = 0u; i < 4u; i++) {
        for (var j = 0u; j < 4u; j++) {
            if row + i < ROWS && output + j < OUTPUTS {
                result[result_start + (row + i) * OUTPUTS + output + j] =
                    activate(sums[i][j] + bias[output + j]);
            }
        }
    }
}
