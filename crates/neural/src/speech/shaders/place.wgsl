// Добавляет к каждому ряду таблицу его места.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= STEPS * (WIDTH / 8u) { return; }
    let halves = places[id.x];
    let near = source[source_start + id.x * 2u] +
        vec4f(unpack2x16float(halves.x), unpack2x16float(halves.y));
    let far = source[source_start + id.x * 2u + 1u] +
        vec4f(unpack2x16float(halves.z), unpack2x16float(halves.w));
    let at = result_start + id.x * 8u;
    for (var i = 0u; i < 4u; i++) {
        result[at + i] = near[i];
        result[at + 4u + i] = far[i];
    }
}
