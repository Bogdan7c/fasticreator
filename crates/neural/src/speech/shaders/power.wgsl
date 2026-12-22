// Сила каждой частоты в окне 25 мс. Ряд прогона — 20 мс, в нём два окна.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= STEPS * 2u * BINS { return; }
    let bin = id.x % BINS;
    let first = i32(id.x / BINS * HOP) - i32(WINDOW / 2u);
    var sum = vec2f();
    for (var i = 0u; i < WINDOW; i++) {
        // За краями звук отражается: так его видел Whisper, когда учился.
        var at = abs(first + i32(i));
        if at >= SAMPLES { at = 2 * (SAMPLES - 1) - at; }
        let turn = bin * i % WINDOW;
        sum += sound[sound_start + u32(at)] * window[i] * wave[turn];
    }
    result[result_start + id.x] = dot(sum, sum);
}
