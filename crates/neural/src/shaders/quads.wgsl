// Простое действие над четвёрками чисел; само действие — в `quad`.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let answer = quad(id.x);
    for (var i = 0u; i < 4u; i++) { result[result_start + id.x * 4u + i] = answer[i]; }
}
