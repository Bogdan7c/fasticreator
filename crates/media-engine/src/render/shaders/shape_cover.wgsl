// Какую долю каждой точки занимает фигура. Отрезок края закрашивает всё справа от себя: идёт вниз —
// прибавляет, вверх — вычитает. Внутри фигуры остаётся единица, снаружи ноль, а на краю — точная
// площадь.
struct Edge {
    // Начало и конец в пикселях картинки.
    ends: vec4f,
    // Правый край фигуры; чья это область: 0 — заливка, 1 — обводка.
    reach: vec4f,
}

struct Edges {
    // Размер картинки.
    size: vec4f,
    list: array<Edge>,
}

@group(0) @binding(0) var linear_sampler: sampler;
@group(0) @binding(1) var<storage, read> edges: Edges;

struct EdgeFragment {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) index: u32,
}

@vertex
fn place_edge(@builtin(vertex_index) vertex: u32) -> EdgeFragment {
    let edge = edges.list[vertex / 6u];
    let left = floor(min(edge.ends.x, edge.ends.z));
    let right = ceil(edge.reach.x) + 1.0;
    let top = floor(min(edge.ends.y, edge.ends.w));
    let bottom = ceil(max(edge.ends.y, edge.ends.w));
    let at = mix(vec2f(left, top), vec2f(right, bottom), quad_corner(vertex % 6u)) / edges.size.xy;
    return EdgeFragment(vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0), vertex / 6u);
}

// Сколько точки шириной в единицу накопится справа от черты, пока та проходит через неё.
fn gathered(ahead: f32) -> f32 {
    let inside = clamp(ahead, 0.0, 1.0);
    return inside * inside / 2.0 + max(ahead - 1.0, 0.0);
}

@fragment
fn cover(input: EdgeFragment) -> @location(0) vec4f {
    let edge = edges.list[input.index];
    let corner = floor(input.position.xy);
    let along = edge.ends.zw - edge.ends.xy;
    // Часть отрезка, которая идёт через эту строку точек.
    let upper = clamp(edge.ends.y, corner.y, corner.y + 1.0);
    let lower = clamp(edge.ends.w, corner.y, corner.y + 1.0);
    let height = lower - upper;
    if height == 0.0 { return vec4f(0.0); }
    let slope = along.x / along.y;
    let ahead = corner.x + 1.0 - edge.ends.x;
    let start = ahead - slope * (upper - edge.ends.y);
    let end = ahead - slope * (lower - edge.ends.y);
    // Средняя доля точки справа от отрезка. У почти отвесного делить не на что.
    var share = clamp((start + end) / 2.0, 0.0, 1.0);
    if abs(end - start) > 1e-3 { share = (gathered(end) - gathered(start)) / (end - start); }
    let area = height * share;
    return select(vec4f(area, 0.0, 0.0, 0.0), vec4f(0.0, area, 0.0, 0.0), edge.reach.y > 0.5);
}
