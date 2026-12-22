// Складывает частоты в полосы слуха и берёт десятичный логарифм.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= STEPS * 2u * BANDS { return; }
    let band = id.x % BANDS;
    let frame = id.x / BANDS;
    var sum = 0.0;
    for (var bin = 0u; bin < BINS; bin++) {
        sum += power[power_start + frame * BINS + bin] * filters[band * BINS + bin];
    }
    result[result_start + id.x] = log(max(sum, 1e-10)) * 0.43429448;
}
