// Превращает номер слога и его место в ряд чисел.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= STEPS * (WIDTH / 8u) { return; }
    let row = id.x / (WIDTH / 8u);
    let inside = id.x % (WIDTH / 8u);
    let token = u32(tokens[tokens_start + row]);
    let place = u32(places[places_start + row]);
    let word = words[token * (WIDTH / 8u) + inside];
    let spot = spots[place * (WIDTH / 8u) + inside];
    let at = result_start + id.x * 8u;
    for (var i = 0u; i < 4u; i++) {
        let sum = unpack2x16float(word[i]) + unpack2x16float(spot[i]);
        result[at + 2u * i] = sum.x;
        result[at + 2u * i + 1u] = sum.y;
    }
}
