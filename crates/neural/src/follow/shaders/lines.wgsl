// Сколько точек строки уверенно принадлежит предмету по первому ответу и сколько хоть как-то.
const EDGE = 0.05;
var<workgroup> parts: array<vec2f, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    var sum = vec2f();
    for (var column = local; column < WIDTH; column += 64u) {
        let share = answers[answers_start + (group.x * WIDTH + column) * ANSWERS];
        sum += select(vec2f(), vec2f(1.0), vec2f(share) > vec2f(EDGE, -EDGE));
    }
    parts[local] = sum;
    workgroupBarrier();
    if local != 0u { return; }
    for (var i = 1u; i < 64u; i++) { sum += parts[i]; }
    result[result_start + group.x * 2u] = sum.x;
    result[result_start + group.x * 2u + 1u] = sum.y;
}
