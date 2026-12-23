// Из оценок всего словаря оставляет логарифмы вероятности нужных букв, а двумя последними числами —
// номер самой вероятной буквы и её оценку. Остальные десять тысяч процессору не понадобятся.
var<workgroup> parts: array<f32, 64>;
var<workgroup> letters: array<u32, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let base = scores_start + group.x * VOCABULARY;
    var top = -1e30;
    var letter = 0u;
    for (var i = local; i < VOCABULARY; i += 64u) {
        let score = scores[base + i];
        if score > top {
            top = score;
            letter = i;
        }
    }
    parts[local] = top;
    letters[local] = letter;
    workgroupBarrier();
    top = -1e30;
    for (var i = 0u; i < 64u; i++) {
        if parts[i] > top {
            top = parts[i];
            letter = letters[i];
        }
    }
    workgroupBarrier();
    var sum = 0.0;
    for (var i = local; i < VOCABULARY; i += 64u) { sum += exp(scores[base + i] - top); }
    parts[local] = sum;
    workgroupBarrier();
    sum = 0.0;
    for (var i = 0u; i < 64u; i++) { sum += parts[i]; }
    let whole = top + log(sum);
    for (var i = local; i < COLUMNS; i += 64u) {
        var answer = top - whole;
        if i + 2u < COLUMNS {
            answer = scores[base + u32(wanted[wanted_start + i])] - whole;
        } else if i + 1u < COLUMNS {
            answer = f32(letter);
        }
        result[result_start + group.x * COLUMNS + i] = answer;
    }
}
