// Сумма чисел и сумма их квадратов у четырёх частей каналов. Группа складывает 1024 точки одной части.
var<workgroup> parts: array<vec2f, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    var sum = vec2f();
    for (var i = 0u; i < 16u; i++) {
        let place = (group.y * 64u + local) * 16u + i;
        if place >= PLACES { break; }
        for (var quad = 0u; quad < QUADS; quad++) {
            let numbers = source[source_start + (place * PARTS + group.x) * QUADS + quad];
            sum += vec2f(dot(numbers, vec4f(1.0)), dot(numbers, numbers));
        }
    }
    parts[local] = sum;
    workgroupBarrier();
    if local != 0u { return; }
    for (var i = 1u; i < 64u; i++) { sum += parts[i]; }
    let to = result_start + (group.y * PARTS + group.x) * 2u;
    result[to] = sum.x;
    result[to + 1u] = sum.y;
}
