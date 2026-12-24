// Общее для краёв кадра. Единица длины — ширина картинки, ноль — её середина. Холст шире кадра на
// MARGIN с каждой стороны, поверх него лежит сетка узлов NODES.
struct Params {
    // Точка нынешнего кадра → точка соседа: две строки перевода.
    across: vec4f,
    down: vec4f,
    // Высота картинки в её ширинах, вес соседа, остальное пусто.
    shape: vec4f,
}
var<immediate> params: Params;

fn node_place(node: vec2u) -> vec2f {
    let share = vec2f(node) / vec2f(NODES - 1u);
    return (share - 0.5) * (1.0 + 2.0 * MARGIN) * vec2f(1.0, params.shape.x);
}

// Сосед до местной поправки.
fn donor_place(point: vec2f) -> vec2f {
    let spot = vec3f(point, 1.0);
    return vec2f(dot(params.across.xyz, spot), dot(params.down.xyz, spot));
}

// На сколько точка внутри кадра. Меньше нуля — снаружи.
fn depth_in(point: vec2f) -> f32 {
    let room = vec2f(0.5, 0.5 * params.shape.x) - abs(point);
    return min(room.x, room.y);
}
