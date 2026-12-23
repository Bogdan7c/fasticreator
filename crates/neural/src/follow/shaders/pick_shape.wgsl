// Выбранный ответ; невидимому предмету не принадлежит ничего.
const NOWHERE = -1024.0;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let answer = u32(verdict[verdict_start]);
    let share = answers[answers_start + id.x * ANSWERS + answer];
    result[result_start + id.x] = select(NOWHERE, share, verdict[verdict_start + 2u] > 0.5);
}
