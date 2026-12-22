// Ответ сети относится к ряду LOOKAHEAD назад: столько она заглядывала вперёд.
fn times(a: vec2f, b: vec2f) -> vec2f {
    return vec2f(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let bin = id.x % BINS;
    let row = id.x / BINS;
    let now = spectrum_start + id.x;
    var value = vec2f(0.0);
    if bin < DEEP_BINS {
        // Соседние ряды: от самого старого до нынешнего.
        let taps_at = taps_start + (row * DEEP_BINS + bin) * TAPS;
        for (var tap = 0u; tap < TAPS; tap++) {
            value += times(spectrum[now - (TAPS - 1u - tap) * BINS], taps[taps_at + tap]);
        }
    } else {
        value = spectrum[now - LOOKAHEAD * BINS] * mask[mask_start + row * BANDS + bands[bin]];
    }
    let at = clean_start + id.x * 2u;
    clean[at] = value.x;
    clean[at + 1u] = value.y;
}
