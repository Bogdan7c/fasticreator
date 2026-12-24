// Внимание по площади: каждое место смотрит на все места своего окна и знает, насколько они правее и ниже.
// Окно бывает и во весь кадр. Группа ведёт восемь запросов одной головы, поэтому ключи и значения
// читаются один раз на восьмерых.
//
// Окна не всегда делят кадр нацело. За его краем сеть видит пустые места: их ключ и значение
// одинаковы и лежат в `empty`.
//
// Мягкий максимум считается на ходу, по 64 ключа, как в `attend.wgsl`.
const LANES = HEAD / 4u;
const QUADS = 2u;
const QUERIES = QUADS * 4u;
const KEYS = SIDE * SIDE;
const ACROSS = (GRID + SIDE - 1u) / SIDE;
const WINDOWS = ACROSS * ACROSS;
const TURNS = (KEYS + QUERIES - 1u) / QUERIES;
const NEVER = -1e30;
// Столбец матрицы — четвёрка чисел одного запроса.
var<workgroup> asked: array<array<mat4x4f, LANES>, QUADS>;
// Прибавка к похожести за то, что ключ стоит в этой строке окна и в этом столбце.
var<workgroup> by_row: array<array<vec4f, QUADS>, SIDE>;
var<workgroup> by_column: array<array<vec4f, QUADS>, SIDE>;
var<workgroup> weights: array<array<vec4f, QUADS>, 64>;
var<workgroup> tops: array<array<vec4f, 8>, QUADS>;

fn seat(window: u32, inner: u32) -> vec2u {
    let corner = vec2u(window % ACROSS, window / ACROSS) * SIDE;
    return corner + vec2u(inner % SIDE, inner / SIDE);
}

fn is_real(at: vec2u) -> bool { return all(at < vec2u(GRID)); }

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let head = group.x / (WINDOWS * TURNS);
    let window = group.x / TURNS % WINDOWS;
    let first = group.x % TURNS * QUERIES;
    let offset = head * LANES;
    var any_real = false;
    for (var q = 0u; q < QUERIES; q++) {
        any_real = any_real || (first + q < KEYS && is_real(seat(window, first + q)));
    }
    if !any_real { return; }
    for (var i = local; i < QUERIES * LANES; i += 64u) {
        let query = i / LANES;
        let at = seat(window, min(first + query, KEYS - 1u));
        var part = vec4f();
        if is_real(at) {
            part = queries[queries_start + (at.y * GRID + at.x) * HEADS * LANES + offset + i % LANES];
        }
        asked[query / 4u][i % LANES][query % 4u] = part;
    }
    workgroupBarrier();
    for (var turn = 0u; turn < 2u * SIDE; turn += 64u) {
        let line = turn + local;
        if line >= 2u * SIDE { break; }
        let key = line % SIDE;
        for (var q = 0u; q < QUERIES; q++) {
            let inner = min(first + q, KEYS - 1u);
            let own = select(inner % SIDE, inner / SIDE, line < SIDE);
            let away = (own + SIDE - 1u - key) * LANES;
            var pull = 0.0;
            for (var i = 0u; i < LANES; i++) {
                let known = select(aside[away + i], below[away + i], line < SIDE);
                pull += dot(asked[q / 4u][i][q % 4u], known);
            }
            if line < SIDE { by_row[key][q / 4u][q % 4u] = pull; }
            else { by_column[key][q / 4u][q % 4u] = pull; }
        }
    }
    workgroupBarrier();
    var sums: array<vec4f, QUERIES>;
    var totals: array<vec4f, QUADS>;
    var highest: array<vec4f, QUADS>;
    for (var quad = 0u; quad < QUADS; quad++) { highest[quad] = vec4f(NEVER); }
    for (var start = 0u; start < KEYS; start += 64u) {
        let key = start + local;
        var score: array<vec4f, QUADS>;
        if key < KEYS {
            let at = seat(window, key);
            let base = keys_start + (at.y * GRID + at.x) * HEADS * LANES + offset;
            for (var i = 0u; i < LANES; i++) {
                var part = empty[offset + i];
                if is_real(at) { part = keys[base + i]; }
                for (var quad = 0u; quad < QUADS; quad++) { score[quad] += part * asked[quad][i]; }
            }
            for (var quad = 0u; quad < QUADS; quad++) {
                score[quad] = score[quad] * SCALE
                    + by_row[key / SIDE][quad] + by_column[key % SIDE][quad];
            }
        } else {
            for (var quad = 0u; quad < QUADS; quad++) { score[quad] = vec4f(NEVER); }
        }
        weights[local] = score;
        workgroupBarrier();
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
                let at = seat(window, start + i);
                value = empty[HEADS * LANES + offset + local];
                if is_real(at) {
                    value = values[values_start + (at.y * GRID + at.x) * HEADS * LANES + offset + local];
                }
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
        if first + q >= KEYS { return; }
        let at = seat(window, first + q);
        if !is_real(at) { continue; }
        let answer = sums[q] / totals[q / 4u][q % 4u];
        let to = result_start + ((at.y * GRID + at.x) * HEADS + head) * HEAD + local * 4u;
        for (var i = 0u; i < 4u; i++) { result[to + i] = answer[i]; }
    }
}
