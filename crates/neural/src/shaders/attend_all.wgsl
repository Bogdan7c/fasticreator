// Внимание, где каждый ряд смотрит на все ряды прогона. Одна группа ведёт несколько соседних
// рядов одной головы, поэтому ключи и значения читаются один раз на всех.
//
// Мягкий максимум считается на ходу: по 64 ключа, с поправкой прежней суммы на новый максимум.
// Хранить таблицу «все на всех» не нужно, а она заняла бы сотни мегабайт.
const HEAD = 64u;
const LANES = HEAD / 4u;
var<workgroup> asked: array<array<vec4f, LANES>, QUERIES>;
var<workgroup> scores: array<array<f32, 64>, QUERIES>;
var<workgroup> tops: array<array<f32, 8>, QUERIES>;
var<workgroup> parts: array<array<vec4f, 2>, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    // Группы одной головы идут подряд: её ключи и значения остаются в кеше.
    const TURNS = (STEPS + QUERIES - 1u) / QUERIES;
    let head = group.x / TURNS;
    let first = group.x % TURNS * QUERIES;
    let offset = head * LANES;
    for (var i = local; i < QUERIES * LANES; i += 64u) {
        let row = min(first + i / LANES, STEPS - 1u);
        asked[i / LANES][i % LANES] =
            queries[queries_start + row * HEADS * LANES + offset + i % LANES];
    }
    workgroupBarrier();
    // Это вычисление собирает восемь чисел ответа по каждому восьмому ключу.
    let place = local / 8u * 2u;
    let turn = local % 8u;
    var sums: array<array<vec4f, 2>, QUERIES>;
    var weights: array<f32, QUERIES>;
    var highest: array<f32, QUERIES>;
    for (var q = 0u; q < QUERIES; q++) { highest[q] = -1e30; }
    for (var start = 0u; start < STEPS; start += 64u) {
        let key = start + local;
        var score: array<f32, QUERIES>;
        if key < STEPS {
            for (var i = 0u; i < LANES; i++) {
                let part = keys[keys_start + key * HEADS * LANES + offset + i];
                for (var q = 0u; q < QUERIES; q++) { score[q] += dot(part, asked[q][i]); }
            }
        }
        for (var q = 0u; q < QUERIES; q++) {
            scores[q][local] = select(-1e30, score[q] * SCALE, key < STEPS);
        }
        workgroupBarrier();
        // Максимум в два шага: каждому запросу его доли находят восемь вычислений.
        let asking = local / 8u;
        if asking < QUERIES {
            var top = -1e30;
            for (var i = 0u; i < 8u; i++) { top = max(top, scores[asking][turn * 8u + i]); }
            tops[asking][turn] = top;
        }
        workgroupBarrier();
        for (var q = 0u; q < QUERIES; q++) {
            var top = highest[q];
            for (var i = 0u; i < 8u; i++) { top = max(top, tops[q][i]); }
            let fade = exp(highest[q] - top);
            weights[q] *= fade;
            sums[q][0] *= fade;
            sums[q][1] *= fade;
            highest[q] = top;
        }
        for (var i = 0u; i < 8u; i++) {
            let index = i * 8u + turn;
            let row = start + index;
            if row >= STEPS { break; }
            let at = values_start + row * HEADS * LANES + offset + place;
            let near = values[at];
            let far = values[at + 1u];
            for (var q = 0u; q < QUERIES; q++) {
                let weight = exp(scores[q][index] - highest[q]);
                weights[q] += weight;
                sums[q][0] += near * weight;
                sums[q][1] += far * weight;
            }
        }
        workgroupBarrier();
    }
    // Сводим восемь долей каждого ответа, по одному ряду за раз.
    for (var q = 0u; q < QUERIES; q++) {
        parts[local] = sums[q];
        scores[0][local] = weights[q];
        workgroupBarrier();
        if turn < 2u && first + q < STEPS {
            var sum = vec4f();
            var weight = 0.0;
            for (var i = 0u; i < 8u; i++) {
                sum += parts[local / 8u * 8u + i][turn];
                weight += scores[0][local / 8u * 8u + i];
            }
            let at = result_start + ((first + q) * HEADS + head) * HEAD + (place + turn) * 4u;
            let answer = sum / weight;
            for (var i = 0u; i < 4u; i++) { result[at + i] = answer[i]; }
        }
        workgroupBarrier();
    }
}
