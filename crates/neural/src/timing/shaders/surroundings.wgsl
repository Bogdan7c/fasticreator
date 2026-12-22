// Добавляет к каждому ряду то, что вокруг него: свёртка окном в KERNEL рядов, где каждая часть
// каналов видит только себя. Плитки те же, что у полносвязного слоя: одно вычисление ведёт
// четыре ряда и четыре выхода, соседи читают одни и те же числа.
@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let row = (group.x / ACROSS * 8u + local / 8u) * 4u;
    let output = (group.x % ACROSS * 8u + local % 8u) * 4u;
    if row >= STEPS || output >= WIDTH { return; }
    let rows = vec4u(row) + vec4u(0u, 1u, 2u, 3u);
    let by = (vec4u(output) + vec4u(0u, 1u, 2u, 3u)) * (KERNEL * PART / 8u);
    let lane = output / PART * (PART / 4u);
    var sums = mat4x4f();
    for (var k = 0u; k < KERNEL; k++) {
        // Ряд раньше начала даёт огромный номер и тоже не проходит проверку.
        let near_rows = rows + k - BEFORE;
        let is_inside = near_rows < vec4u(STEPS);
        if !any(is_inside) { continue; }
        let first = source_start + min(near_rows, vec4u(STEPS - 1u)) * (WIDTH / 4u) + lane;
        let share = select(vec4f(), vec4f(1.0), is_inside);
        for (var p = 0u; p < PART / 8u; p++) {
            var near: mat4x4f;
            var far: mat4x4f;
            for (var i = 0u; i < 4u; i++) {
                let halves = weight[by[i] + k * (PART / 8u) + p];
                near[i] = vec4f(unpack2x16float(halves.x), unpack2x16float(halves.y));
                far[i] = vec4f(unpack2x16float(halves.z), unpack2x16float(halves.w));
            }
            for (var i = 0u; i < 4u; i++) {
                let at = first[i] + 2u * p;
                sums[i] += (source[at] * near + source[at + 1u] * far) * share[i];
            }
        }
    }
    for (var i = 0u; i < 4u; i++) {
        if row + i >= STEPS { break; }
        let own = source[source_start + (row + i) * (WIDTH / 4u) + output / 4u];
        for (var j = 0u; j < 4u; j++) {
            result[result_start + (row + i) * WIDTH + output + j] =
                own[j] + activate(sums[i][j] + bias[output + j]);
        }
    }
}
