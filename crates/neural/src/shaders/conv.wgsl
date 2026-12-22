// Свёртка окном WINDOW_ROWS × WINDOW_PLACES. По времени окно кончается текущим рядом, по
// местам стоит по центру; за краями — нули.
fn weight_at(index: u32) -> f32 {
    return unpack2x16float(weight[index / 2u])[index % 2u];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let channel = id.x % OUTPUTS;
    let place = i32(id.x / OUTPUTS % RESULT_PLACES);
    let row = id.x / (OUTPUTS * RESULT_PLACES);
    let first_input = channel / OUTPUTS_PER_GROUP * INPUTS;
    // Самый старый ряд окна лежит в хвосте прошлого прогона.
    let rows_start = source_start + (row + 1u) * PLACES * CHANNELS - WINDOW_ROWS * PLACES * CHANNELS;
    let reach = i32(WINDOW_PLACES / 2u);
    var sum = bias[channel];
    for (var p = 0i; p < i32(WINDOW_PLACES); p++) {
        var from_place = place * STRIDE + p - reach;
        if DOUBLES {
            // Обратная свёртка: между местами входа стоят нули, а окно перевёрнуто.
            let spread = place + reach - p;
            if (spread & 1i) != 0i { continue; }
            from_place = spread >> 1u;
        }
        if from_place < 0i || from_place >= i32(PLACES) { continue; }
        for (var i = 0u; i < INPUTS; i++) {
            for (var r = 0u; r < WINDOW_ROWS; r++) {
                let input_at = rows_start + (r * PLACES + u32(from_place)) * CHANNELS
                    + first_input + i;
                let index = ((channel * INPUTS + i) * WINDOW_ROWS + r) * WINDOW_PLACES + u32(p);
                sum += source[input_at] * weight_at(index);
            }
        }
    }
    result[result_start + id.x] = activate(sum);
}
