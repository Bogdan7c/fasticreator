// Приводит числа каждого места к нулевому среднему и единичному разбросу, а потом растягивает по-своему.
// Место делят между собой восемь вычислений, группа ведёт восемь мест.
const SHARE = (WIDTH / 4u + 7u) / 8u;
var<workgroup> parts: array<f32, 64>;

fn total(row: u32) -> f32 {
    var sum = 0.0;
    for (var i = 0u; i < 8u; i++) { sum += parts[row * 8u + i]; }
    return sum;
}

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let row = group.x * 8u + local / 8u;
    let start = local % 8u * SHARE;
    let end = select(0u, min(start + SHARE, WIDTH / 4u), row < ROWS);
    let base = source_start + row * (WIDTH / 4u);
    var sums = vec4f();
    for (var i = start; i < end; i++) { sums += source[base + i]; }
    parts[local] = dot(sums, vec4f(1.0));
    workgroupBarrier();
    let mean = total(local / 8u) / f32(WIDTH);
    workgroupBarrier();
    sums = vec4f();
    for (var i = start; i < end; i++) {
        let apart = source[base + i] - mean;
        sums += apart * apart;
    }
    parts[local] = dot(sums, vec4f(1.0));
    workgroupBarrier();
    let scale = inverseSqrt(total(local / 8u) / f32(WIDTH) + EPSILON);
    for (var i = start; i < end; i++) {
        let answer = (source[base + i] - mean) * scale * weight[i] + bias[i];
        let at = result_start + row * WIDTH + i * 4u;
        for (var j = 0u; j < 4u; j++) { result[at + j] = activate(answer[j]); }
    }
}
