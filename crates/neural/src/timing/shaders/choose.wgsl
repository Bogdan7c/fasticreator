// Из оценок всего словаря оставляет логарифмы вероятности нужных букв, а последним числом —
// самой вероятной. Остальные десять тысяч процессору не понадобятся.
var<workgroup> parts: array<f32, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let base = scores_start + group.x * VOCABULARY;
    var top = -1e30;
    for (var i = local; i < VOCABULARY; i += 64u) { top = max(top, scores[base + i]); }
    parts[local] = top;
    workgroupBarrier();
    top = -1e30;
    for (var i = 0u; i < 64u; i++) { top = max(top, parts[i]); }
    workgroupBarrier();
    var sum = 0.0;
    for (var i = local; i < VOCABULARY; i += 64u) { sum += exp(scores[base + i] - top); }
    parts[local] = sum;
    workgroupBarrier();
    sum = 0.0;
    for (var i = 0u; i < 64u; i++) { sum += parts[i]; }
    let whole = top + log(sum);
    for (var i = local; i < COLUMNS; i += 64u) {
        var score = top;
        if i + 1u < COLUMNS { score = scores[base + u32(wanted[wanted_start + i])]; }
        result[result_start + group.x * COLUMNS + i] = score - whole;
    }
}
