// Полносвязный слой: каждый выход — сумма входов своей группы с весами.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let channel = id.x % (GROUPS * OUTPUTS);
    let cell = id.x / (GROUPS * OUTPUTS);
    let input_at = source_start + (cell * GROUPS + channel / OUTPUTS) * (INPUTS / 4u);
    let weight_at = channel * (INPUTS / 8u);
    var sum = bias[channel];
    for (var k = 0u; k < INPUTS / 8u; k++) {
        let halves = weight[weight_at + k];
        sum += dot(source[input_at + 2u * k],
                   vec4f(unpack2x16float(halves.x), unpack2x16float(halves.y)));
        sum += dot(source[input_at + 2u * k + 1u],
                   vec4f(unpack2x16float(halves.z), unpack2x16float(halves.w)));
    }
    result[result_start + id.x] = activate(sum);
}
