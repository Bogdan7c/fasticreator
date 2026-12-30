// Снимок расчёта: слова подряд, как они лежат у физики.
struct Order {
    first: u32,
    words: u32,
}

@group(0) @binding(0) var<storage, read> numbers: array<u32>;
@group(0) @binding(1) var<storage, read_write> taken: array<u32>;
var<immediate> order: Order;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) at: vec3u) {
    if at.x < order.words { taken[at.x] = numbers[order.first + at.x]; }
}
