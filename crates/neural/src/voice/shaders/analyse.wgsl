// Звук → спектр прямой суммой: 960 — не степень двойки, а сумма на видеокарте и так занимает
// доли миллисекунды на секунду звука.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let bin = id.x % BINS;
    // Окно начинается предыдущим рядом.
    let start = sound_start + id.x / BINS * HOP - HOP;
    var sum = vec2f(0.0);
    var turn = 0u;
    for (var n = 0u; n < WINDOW; n++) {
        let wave = waves[turn];
        sum += sound[start + n] * window[n] * vec2f(wave.x, -wave.y);
        turn += bin;
        turn -= select(0u, WINDOW, turn >= WINDOW);
    }
    sum /= f32(WINDOW);
    let at = spectrum_start + id.x * 2u;
    spectrum[at] = sum.x;
    spectrum[at + 1u] = sum.y;
}
