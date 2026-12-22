// Внимание к запомненному: каждый ряд прогона — свой разговор со своей памятью ключей и
// значений. Спрашивает он один раз, поэтому группа ведёт одну голову одного ряда.
const HEAD = 64u;
var<workgroup> asked: array<vec4f, HEAD / 4u>;
var<workgroup> scores: array<f32, 64>;
var<workgroup> parts: array<array<vec4f, 2>, 64>;

fn eight(halves: vec4u) -> array<vec4f, 2> {
    return array(vec4f(unpack2x16float(halves.x), unpack2x16float(halves.y)),
                 vec4f(unpack2x16float(halves.z), unpack2x16float(halves.w)));
}

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let head = group.x % HEADS;
    let row = group.x / HEADS;
    let known = known_rows(row);
    // Память ряда: `KEPT` мест, в каждом все головы подряд, числа половинной точности.
    let memory = (row * KEPT * HEADS + head) * (HEAD / 8u);
    if local < HEAD / 4u {
        asked[local] = queries[queries_start + (row * HEADS + head) * (HEAD / 4u) + local];
    }
    workgroupBarrier();
    let place = local / 8u;
    let turn = local % 8u;
    var sums = array<vec4f, 2>();
    var weights = 0.0;
    var highest = -1e30;
    for (var start = 0u; start < known; start += 64u) {
        let key = start + local;
        var score = -1e30;
        if key < known {
            score = 0.0;
            for (var i = 0u; i < HEAD / 8u; i++) {
                let part = eight(keys[memory + key * HEADS * (HEAD / 8u) + i]);
                score += dot(part[0], asked[2u * i]) + dot(part[1], asked[2u * i + 1u]);
            }
            score *= SCALE;
        }
        scores[local] = score;
        workgroupBarrier();
        var top = highest;
        for (var i = 0u; i < 64u; i++) { top = max(top, scores[i]); }
        let fade = exp(highest - top);
        highest = top;
        weights *= fade;
        sums[0] *= fade;
        sums[1] *= fade;
        for (var i = 0u; i < 8u; i++) {
            let index = i * 8u + turn;
            if start + index >= known { break; }
            let part = eight(values[memory + (start + index) * HEADS * (HEAD / 8u) + place]);
            let weight = exp(scores[index] - highest);
            weights += weight;
            sums[0] += part[0] * weight;
            sums[1] += part[1] * weight;
        }
        workgroupBarrier();
    }
    parts[local] = sums;
    scores[local] = weights;
    workgroupBarrier();
    if turn < 2u {
        var sum = vec4f();
        var weight = 0.0;
        for (var i = 0u; i < 8u; i++) {
            sum += parts[place * 8u + i][turn];
            weight += scores[place * 8u + i];
        }
        let at = result_start + (row * HEADS + head) * HEAD + (place * 2u + turn) * 4u;
        let answer = sum / max(weight, 1e-30);
        for (var i = 0u; i < 4u; i++) { result[at + i] = answer[i]; }
    }
}
