// Рамка бьющегося предмета для окна: пока он цел — его углы, потом — прямоугольник вокруг всех его осколков.
@group(0) @binding(0) var<storage, read> places: array<vec4f>;
// То же, что рисуют: начало части, место осколка в позе, его запись среди клеток, 0 — целое, 1 — осколок.
@group(0) @binding(1) var<storage, read> items: array<vec4f>;
@group(0) @binding(2) var<storage, read> shards: array<vec4f>;
// По две записи на часть: четыре угла.
@group(0) @binding(3) var<storage, read_write> answer: array<vec4f>;
struct Order {
    items: f32,
    pixels: f32,
}
var<immediate> order: Order;

// То же, что в `shards.wgsl`.
const SIZE = 3u;
const BOUNDS = 4u;
const WHOLE = 5u;
const SIDES = 15u;
const FAR = 1e30;

fn put(place: vec4f, own: vec2f, scale: f32) -> vec2f {
    let c = cos(place.z);
    let s = sin(place.z);
    return place.xy + vec2f(c * own.x - s * own.y, s * own.x + c * own.y) * scale;
}

@compute @workgroup_size(1)
fn surround(@builtin(global_invocation_id) id: vec3u) {
    var part = 0u;
    var low = vec2f(FAR);
    var high = vec2f(-FAR);
    for (var item = 0u; item < u32(order.items); item++) {
        let own = items[item];
        let head = u32(own.x);
        let scale = order.pixels * places[head + SIZE].x;
        if own.w < 0.5 {
            // Части идут подряд, и каждую открывает её целое.
            part++;
            if part != id.x + 1u { continue; }
            let whole = places[head + WHOLE];
            if whole.w == 0.0 {
                let bounds = places[head + BOUNDS];
                answer[id.x * 2u] = vec4f(put(whole, bounds.xy, scale), put(whole, bounds.zy, scale));
                answer[id.x * 2u + 1u] = vec4f(put(whole, bounds.zw, scale), put(whole, bounds.xw, scale));
                return;
            }
            continue;
        }
        let place = places[u32(own.y)];
        if part != id.x + 1u || place.w == 0.0 { continue; }
        let count = u32(shards[u32(own.z)].z) & SIDES;
        for (var side = 0u; side < count; side++) {
            let corner = put(place, shards[u32(own.z) + 1u + side].zw, scale);
            low = min(low, corner);
            high = max(high, corner);
        }
    }
    answer[id.x * 2u] = vec4f(low, high.x, low.y);
    answer[id.x * 2u + 1u] = vec4f(high, low.x, high.y);
}
