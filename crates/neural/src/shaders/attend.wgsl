// Внимание: ASKING мест смотрят на KEYS других. Группа ведёт восемь запросов одной головы,
// поэтому ключи и значения читаются один раз на восьмерых.
//
// Мягкий максимум считается на ходу, по 64 ключа: прежние суммы поправляются на новый максимум.
// В каждом шаге вычисление сначала оценивает свой ключ, а потом собирает свою четвёрку ответа.
const LANES = HEAD / 4u;
const QUADS = 2u;
const QUERIES = QUADS * 4u;
const TURNS = (ASKING + QUERIES - 1u) / QUERIES;
const NEVER = -1e30;
// Столбец матрицы — четвёрка чисел одного запроса.
var<workgroup> asked: array<array<mat4x4f, LANES>, QUADS>;
var<workgroup> weights: array<array<vec4f, QUADS>, 64>;
var<workgroup> tops: array<array<vec4f, 8>, QUADS>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let head = group.x / TURNS;
    let first = FIRST + group.x % TURNS * QUERIES;
    let offset = head * LANES;
    for (var i = local; i < QUERIES * LANES; i += 64u) {
        let query = i / LANES;
        let row = min(first + query, FIRST + ASKING - 1u);
        asked[query / 4u][i % LANES][query % 4u] =
            queries[queries_start + row * HEADS * LANES + offset + i % LANES];
    }
    workgroupBarrier();
    var sums: array<vec4f, QUERIES>;
    var totals: array<vec4f, QUADS>;
    var highest: array<vec4f, QUADS>;
    for (var quad = 0u; quad < QUADS; quad++) { highest[quad] = vec4f(NEVER); }
    for (var start = 0u; start < KEYS; start += 64u) {
        let key = start + local;
        var score: array<vec4f, QUADS>;
        if key < KEYS && is_open(key) {
            for (var i = 0u; i < LANES; i++) {
                let part = keys[keys_start + key * HEADS * LANES + offset + i];
                for (var quad = 0u; quad < QUADS; quad++) { score[quad] += part * asked[quad][i]; }
            }
            for (var quad = 0u; quad < QUADS; quad++) { score[quad] *= SCALE; }
        } else {
            for (var quad = 0u; quad < QUADS; quad++) { score[quad] = vec4f(NEVER); }
        }
        weights[local] = score;
        workgroupBarrier();
        // Максимум в два шага: каждой четвёрке запросов его доли находят восемь вычислений.
        let asking = local / 8u;
        if asking < QUADS {
            var top = vec4f(NEVER);
            for (var i = 0u; i < 8u; i++) { top = max(top, weights[local % 8u * 8u + i][asking]); }
            tops[asking][local % 8u] = top;
        }
        workgroupBarrier();
        for (var quad = 0u; quad < QUADS; quad++) {
            var top = highest[quad];
            for (var i = 0u; i < 8u; i++) { top = max(top, tops[quad][i]); }
            let fade = exp(highest[quad] - top);
            totals[quad] *= fade;
            for (var i = 0u; i < 4u; i++) { sums[quad * 4u + i] *= fade[i]; }
            highest[quad] = top;
            weights[local][quad] = exp(score[quad] - top);
        }
        workgroupBarrier();
        for (var i = 0u; i < min(64u, KEYS - start); i++) {
            var value = vec4f();
            if local < LANES {
                value = values[values_start + (start + i) * HEADS * LANES + offset + local];
            }
            for (var quad = 0u; quad < QUADS; quad++) {
                let weight = weights[i][quad];
                totals[quad] += weight;
                for (var q = 0u; q < 4u; q++) { sums[quad * 4u + q] += value * weight[q]; }
            }
        }
        workgroupBarrier();
    }
    if local >= LANES { return; }
    for (var q = 0u; q < QUERIES; q++) {
        let row = first + q;
        if row >= FIRST + ASKING { return; }
        let answer = sums[q] / totals[q / 4u][q % 4u];
        let at = result_start + (row * HEADS + head) * HEAD + local * 4u;
        for (var i = 0u; i < 4u; i++) { result[at + i] = answer[i]; }
    }
}
