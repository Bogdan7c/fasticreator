// Следующий размер: вдвое меньше предыдущего. Веса 1-3-3-1 не дают мелкому узору превратиться
// в ложный крупный.
@group(0) @binding(0) var<storage, read_write> pyramid: array<f32>;

struct Params {
    base: vec2u,
    number: u32,
}
var<immediate> params: Params;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let larger = level_of(params.base, params.number - 1u);
    let smaller = level_of(params.base, params.number);
    if any(id.xy >= smaller.size) { return; }
    let corner = vec2i(id.xy) * 2 - 1;
    var sum = 0.0;
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let weight = f32(select(1, 3, x == 1 || x == 2) * select(1, 3, y == 1 || y == 2)) / 64.0;
            sum += pyramid[place_in(larger, corner + vec2i(x, y))] * weight;
        }
    }
    pyramid[place_in(smaller, vec2i(id.xy))] = sum;
}
