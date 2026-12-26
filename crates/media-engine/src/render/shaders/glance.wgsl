// Короткий ответ окну: край того, что стоит в видеопамяти. Размер ответа от числа тел и узелков не зависит.
@group(0) @binding(0) var<storage, read> places: array<vec4f>;
// Для точки — её место в позе. Для рамки — первое место части и сколько их.
@group(0) @binding(1) var<storage, read> wanted: array<vec2u>;
// Рамка: первая её часть среди `wanted` и сколько их.
@group(0) @binding(2) var<storage, read> groups: array<vec2u>;
@group(0) @binding(3) var<storage, read_write> answer: array<vec4f>;
struct Order {
    count: u32,
    // У твёрдой части место лежит в последних двух числах.
    is_rigid: u32,
}
var<immediate> order: Order;

fn spot_at(slot: u32) -> vec2f {
    let place = places[slot];
    return select(place.xy, place.zw, order.is_rigid == 1u);
}

@compute @workgroup_size(64)
fn point_out(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.count { return; }
    answer[id.x] = vec4f(spot_at(wanted[id.x].x), 0.0, 0.0);
}

@compute @workgroup_size(1)
fn enclose(@builtin(global_invocation_id) id: vec3u) {
    let own = groups[id.x];
    var low = vec2f(1e30);
    var high = vec2f(-1e30);
    for (var part = own.x; part < own.x + own.y; part++) {
        for (var slot = wanted[part].x; slot < wanted[part].x + wanted[part].y; slot++) {
            low = min(low, spot_at(slot));
            high = max(high, spot_at(slot));
        }
    }
    answer[id.x] = vec4f(low, high);
}
