// Нижние частоты, делённые на корень из привычной громкости. Участник группы — частота.
@compute @workgroup_size(DEEP_BINS)
fn main(@builtin(local_invocation_index) bin: u32) {
    var amplitude = usual[bin];
    for (var row = 0u; row < STEPS; row++) {
        let value = spectrum[spectrum_start + row * BINS + bin];
        amplitude = length(value) * (1.0 - MEMORY) + amplitude * MEMORY;
        let even = value / sqrt(amplitude);
        let at = deep_start + (row * DEEP_BINS + bin) * 2u;
        deep[at] = even.x;
        deep[at + 1u] = even.y;
    }
    usual[bin] = amplitude;
}
