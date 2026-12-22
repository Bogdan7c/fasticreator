// Ставит рядом NEAR соседних моментов: свёртка по времени превращается в полносвязный слой.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= RESULTS * NEAR * (CHANNELS / 4u) { return; }
    let lane = id.x % (CHANNELS / 4u);
    let near = id.x / (CHANNELS / 4u);
    // Сдвиг на BEFORE: момент раньше начала даёт ноль, а не переполнение.
    let after = near / NEAR * STRIDE + near % NEAR;
    var part = vec4f();
    if after >= BEFORE && after < MOMENTS + BEFORE {
        part = source[source_start + (after - BEFORE) * (CHANNELS / 4u) + lane];
    }
    for (var i = 0u; i < 4u; i++) { result[result_start + id.x * 4u + i] = part[i]; }
}
