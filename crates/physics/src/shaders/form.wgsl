// Поле расстояний одной формы: от каждой клетки до ближайшего отрезка контура, внутри — с минусом.

struct Field {
    corner: vec2f,
    cell: f32,
    width: u32,
    height: u32,
    // Где поле лежит среди остальных и где его отрезки.
    start: u32,
    segments: u32,
    count: u32,
}

@group(0) @binding(0) var<storage, read> segments: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> fields: array<f32>;
var<immediate> field: Field;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= field.width || id.y >= field.height { return; }
    let at = field.corner + vec2f(id.xy) * field.cell;
    var near = 1e12;
    var is_in = false;
    for (var number = field.segments; number < field.segments + field.count; number++) {
        let line = segments[number];
        let way = line.zw - line.xy;
        let share = clamp(dot(at - line.xy, way) / max(dot(way, way), 1e-12), 0.0, 1.0);
        let gap = at - line.xy - way * share;
        near = min(near, dot(gap, gap));
        // Луч вправо пересекает контур нечётное число раз — точка внутри. Дырки так получаются сами.
        if (line.y > at.y) != (line.w > at.y) && at.x < line.x + way.x * (at.y - line.y) / way.y { is_in = !is_in; }
    }
    fields[field.start + id.y * field.width + id.x] = sqrt(near) * select(1.0, -1.0, is_in);
}
