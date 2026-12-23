// Внимание, где каждому запросу видно всего несколько мест, и у каждого свои. Группа ведёт
// один запрос.
const LANES = HEAD / 4u;
var<workgroup> scores: array<f32, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let row = (FIRST + group.x) * LANES;
    if local < NEAR {
        let place = near_place(group.x, local) * LANES;
        var score = 0.0;
        for (var i = 0u; i < LANES; i++) {
            score += dot(queries[queries_start + row + i], keys[keys_start + place + i]);
        }
        scores[local] = score * SCALE;
    }
    workgroupBarrier();
    if local >= LANES { return; }
    var top = scores[0];
    for (var i = 1u; i < NEAR; i++) { top = max(top, scores[i]); }
    var sum = vec4f();
    var total = 0.0;
    for (var i = 0u; i < NEAR; i++) {
        let weight = exp(scores[i] - top);
        sum += weight * values[values_start + near_place(group.x, i) * LANES + local];
        total += weight;
    }
    let answer = sum / total;
    for (var i = 0u; i < 4u; i++) {
        result[result_start + (row + local) * 4u + i] = answer[i];
    }
}
