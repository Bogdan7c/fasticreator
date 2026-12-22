// Память GRU. Группа — одна последовательность, участник группы — одна клетка памяти. Время
// идёт внутри шейдера: клетки обмениваются прошлым рядом через общую память группы.
var<workgroup> cells: array<f32, CELLS>;

struct Gate { input: f32, own: f32 }

// Вклад входа и прошлых клеток в один из трёх затворов.
fn gate(number: u32, cell: u32, row: u32) -> Gate {
    var sum = Gate(0.0, 0.0);
    let input_at = source_start + row * (INPUTS / 4u);
    let input_weights = (number * CELLS + cell) * (INPUTS / 8u);
    for (var k = 0u; k < INPUTS / 8u; k++) {
        let halves = from_input[input_weights + k];
        sum.input += dot(source[input_at + 2u * k],
                         vec4f(unpack2x16float(halves.x), unpack2x16float(halves.y)));
        sum.input += dot(source[input_at + 2u * k + 1u],
                         vec4f(unpack2x16float(halves.z), unpack2x16float(halves.w)));
    }
    let own_weights = (number * CELLS + cell) * (CELLS / 8u);
    for (var k = 0u; k < CELLS / 8u; k++) {
        let halves = from_cells[own_weights + k];
        let at = 8u * k;
        sum.own += dot(vec4f(cells[at], cells[at + 1u], cells[at + 2u], cells[at + 3u]),
                       vec4f(unpack2x16float(halves.x), unpack2x16float(halves.y)));
        sum.own += dot(vec4f(cells[at + 4u], cells[at + 5u], cells[at + 6u], cells[at + 7u]),
                       vec4f(unpack2x16float(halves.z), unpack2x16float(halves.w)));
    }
    sum.input += bias_at(number * CELLS + cell);
    sum.own += bias_at((3u + number) * CELLS + cell);
    return sum;
}

fn bias_at(index: u32) -> f32 {
    return unpack2x16float(bias[index / 2u])[index % 2u];
}

fn sigmoid(x: f32) -> f32 {
    return 1.0 / (1.0 + exp(-x));
}

@compute @workgroup_size(CELLS)
fn main(@builtin(local_invocation_index) cell: u32) {
    var own = kept[cell];
    for (var row = 0u; row < STEPS; row++) {
        workgroupBarrier();
        cells[cell] = own;
        workgroupBarrier();
        let update = gate(0u, cell, row);
        let reset = gate(1u, cell, row);
        let fresh = gate(2u, cell, row);
        let keep = sigmoid(update.input + update.own);
        let candidate = tanh(clamp(
            fresh.input + sigmoid(reset.input + reset.own) * fresh.own, -20.0, 20.0));
        own = mix(candidate, own, keep);
        result[result_start + row * CELLS + cell] = own;
    }
    kept[cell] = own;
}
