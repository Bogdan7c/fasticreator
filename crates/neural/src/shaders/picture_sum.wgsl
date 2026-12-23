// Сумма подряд идущих точек. Группа ведёт одну четвёрку каналов, вычисление — SHARE точек.
var<workgroup> parts: array<vec4f, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let quad = group.x % CHANNELS;
    let run = group.x / CHANNELS;
    var sum = vec4f();
    for (var i = 0u; i < SHARE; i++) {
        let place = (run * 64u + local) * SHARE + i;
        if place < PLACES { sum += source[source_start + place * CHANNELS + quad]; }
    }
    parts[local] = sum;
    workgroupBarrier();
    if local != 0u { return; }
    for (var i = 1u; i < 64u; i++) { sum += parts[i]; }
    for (var i = 0u; i < 4u; i++) {
        result[result_start + group.x * 4u + i] = sum[i] * SCALE;
    }
}
