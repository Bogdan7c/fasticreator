// Полносвязный слой для прогона в несколько рядов. Почти вся работа — прочитать таблицу весов,
// поэтому группа читает её сплошным куском: восемь строк подряд, каждую ведут восемь вычислений
// и в один миг берут из неё соседние числа. Так память отдаёт данные целыми отрезками, а не
// скачет между далёкими строками.
var<workgroup> parts: array<vec4f, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let output = group.x % ACROSS * 8u + local / 8u;
    let first = group.x / ACROSS * 4u;
    let rows = min(vec4u(first) + vec4u(0u, 1u, 2u, 3u), vec4u(ROWS - 1u));
    let starts = source_start + rows * (INPUTS / 4u);
    let line = min(output, OUTPUTS - 1u) * (INPUTS / 8u);
    var sums = vec4f();
    for (var k = local % 8u; k < INPUTS / 8u; k += 8u) {
        let halves = weight[line + k];
        let near = vec4f(unpack2x16float(halves.x), unpack2x16float(halves.y));
        let far = vec4f(unpack2x16float(halves.z), unpack2x16float(halves.w));
        for (var i = 0u; i < 4u; i++) {
            sums[i] += dot(source[starts[i] + 2u * k], near)
                + dot(source[starts[i] + 2u * k + 1u], far);
        }
    }
    parts[local] = sums;
    workgroupBarrier();
    // Доли строки сводят первые четыре из её восьми вычислений: по одному на ряд.
    let i = local % 8u;
    if i >= 4u || first + i >= ROWS || output >= OUTPUTS { return; }
    var sum = bias[output];
    for (var j = 0u; j < 8u; j++) { sum += parts[local - i + j][i]; }
    result[result_start + (first + i) * OUTPUTS + output] = activate(sum);
}
