// Спектр → звук: вторая половина прошлого окна складывается с первой половиной нынешнего.
fn sample(row_at: u32, n: u32) -> f32 {
    // Крайние частоты входят один раз, остальные — вместе со своим отражением.
    var sum = spectrum[row_at].x
        + select(1.0, -1.0, (n & 1u) == 1u) * spectrum[row_at + BINS - 1u].x;
    var turn = n;
    for (var bin = 1u; bin < BINS - 1u; bin++) {
        let wave = waves[turn];
        let value = spectrum[row_at + bin];
        sum += 2.0 * (value.x * wave.x - value.y * wave.y);
        turn += n;
        turn -= select(0u, WINDOW, turn >= WINDOW);
    }
    return sum * window[n];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let row_at = spectrum_start + id.x / HOP * BINS;
    let n = id.x % HOP;
    sound[sound_start + id.x] = sample(row_at, n) + sample(row_at - BINS, n + HOP);
}
