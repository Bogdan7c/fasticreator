// Порядок клеток гибкой картинки: дальние рисуются первыми, и у ткани, которая легла сама на себя, видна верхняя.
struct Order {
    count: u32,
}

@group(0) @binding(0) var<storage, read> knots: array<vec4f>;
// Начало сетки, столбец и ряд.
@group(0) @binding(1) var<storage, read> cells: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> depths: array<f32>;
@group(0) @binding(3) var<storage, read_write> ordered: array<vec4f>;
var<immediate> order: Order;

// Глубина клетки, которой уже нет.
const GONE = -1e30;

@compute @workgroup_size(64)
fn measure(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.count { return; }
    let cell = vec3u(cells[id.x].xyz);
    let columns = u32(knots[cell.x].x);
    let own = cell.x + 2u + cell.z * columns + cell.y;
    let near = knots[own].z + knots[own + 1u].z + knots[own + columns].z + knots[own + columns + 1u].z;
    depths[id.x] = select(near, GONE, knots[own].w > 0.5);
}

// Место клетки — сколько клеток дальше неё; у равных порядок прежний.
@compute @workgroup_size(64)
fn arrange(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.count { return; }
    let own = depths[id.x];
    var before = 0u;
    for (var other = 0u; other < order.count; other++) {
        let near = depths[other];
        if near < own || (near == own && other < id.x) { before++; }
    }
    // Последнее число говорит, что рисовать нечего.
    ordered[before] = vec4f(cells[id.x].xyz, select(0.0, 1.0, own == GONE));
}
