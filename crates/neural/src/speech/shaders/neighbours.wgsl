// Ставит рядом три соседних момента: свёртка по времени превращается в полносвязный слой.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= MOMENTS / STRIDE * 3u * (CHANNELS / 4u) { return; }
    let lane = id.x % (CHANNELS / 4u);
    let near = id.x / (CHANNELS / 4u);
    // Сдвиг на единицу: момент раньше начала даёт ноль, а не переполнение.
    let after = near / 3u * STRIDE + near % 3u;
    var part = vec4f();
    if after >= 1u && after <= MOMENTS {
        part = source[source_start + (after - 1u) * (CHANNELS / 4u) + lane];
    }
    for (var i = 0u; i < 4u; i++) { result[result_start + id.x * 4u + i] = part[i]; }
}
