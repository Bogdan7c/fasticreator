// Решение: номер ответа, метка для примет, видно ли предмет, уверенность в ответе и оценка
// того, что предмет в кадре.
const STEADY = 0.98;

@compute @workgroup_size(1)
fn main() {
    var best = 1u;
    for (var answer = 2u; answer < ANSWERS; answer++) {
        if quality[quality_start + answer] > quality[quality_start + best] { best = answer; }
    }
    var token = best;
    // На ясный вопрос отвечает первый ответ, но только если его край не дрожит.
    if rules[rules_start] < 0.5 {
        var sum = vec2f();
        for (var line = 0u; line < LINES; line++) { sum += lines[lines_start + line]; }
        token = 0u;
        if sum.y == 0.0 || sum.x / sum.y >= STEADY { best = 0u; }
    }
    // Человек уже видел ответы и выбрал сам.
    let chosen = rules[rules_start + 2u];
    if chosen >= 0.0 {
        best = min(u32(chosen), ANSWERS - 1u);
        token = best;
    }
    let seen = presence[presence_start];
    result[result_start] = f32(best);
    result[result_start + 1u] = f32(token);
    result[result_start + 2u] = select(0.0, 1.0, seen > 0.0);
    result[result_start + 3u] = quality[quality_start + best];
    result[result_start + 4u] = seen;
}
