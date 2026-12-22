// Громкость каждой полосы слуха в децибелах за вычетом привычной. Участник группы — полоса:
// привычка копится ряд за рядом, поэтому время идёт внутри шейдера.
const DECIBELS: f32 = 3.0102999566; // десять десятичных логарифмов через двоичный

@compute @workgroup_size(BANDS)
fn main(@builtin(local_invocation_index) band: u32) {
    let first = edges[band];
    let last = edges[band + 1u];
    var level = usual[band];
    for (var row = 0u; row < STEPS; row++) {
        var power = 0.0;
        for (var bin = first; bin < last; bin++) {
            let value = spectrum[spectrum_start + row * BINS + bin];
            power += dot(value, value);
        }
        let now = DECIBELS * log2(power / f32(last - first) + 1e-10);
        level = now * (1.0 - MEMORY) + level * MEMORY;
        levels[levels_start + row * BANDS + band] = (now - level) / 40.0;
    }
    usual[band] = level;
}
