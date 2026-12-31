// Снимок картинки: каждая его точка — среднее всех точек исходной картинки, которые в неё попали. Точки лежат подряд,
// строками сверху вниз.
struct Order {
    // Размер снимка. Больше исходной картинки он не бывает.
    size: vec2u,
    // Чем писать точку: 0 — четыре байта, 1 — четыре половинных числа, 2 — одно половинное.
    pixel: u32,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> points: array<u32>;
var<immediate> order: Order;

fn averaged(at: vec2u) -> vec4f {
    let whole = textureDimensions(picture);
    // Клетки идут встык: каждая точка исходной картинки посчитана один раз.
    let first = at * whole / order.size;
    let end = max((at + 1u) * whole / order.size, first + 1u);
    var sum = vec4f(0.0);
    for (var y = first.y; y < end.y; y += 1u) {
        for (var x = first.x; x < end.x; x += 1u) {
            sum += textureLoad(picture, vec2u(x, y), 0);
        }
    }
    let count = (end - first).x * (end - first).y;
    return sum / f32(count);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) at: vec3u) {
    if any(at.xy >= order.size) { return; }
    let color = averaged(at.xy);
    let place = at.y * order.size.x + at.x;
    if order.pixel == 1u {
        points[place * 2u] = pack2x16float(color.rg);
        points[place * 2u + 1u] = pack2x16float(color.ba);
    } else if order.pixel == 2u {
        points[place] = pack2x16float(vec2f(color.r, 0.0));
    } else {
        points[place] = pack4x8unorm(color);
    }
}
