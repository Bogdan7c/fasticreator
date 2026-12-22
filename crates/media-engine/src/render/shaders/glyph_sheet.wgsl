// Лист букв: в каждой точке — расстояние до края буквы в точках листа, внутри отрицательное.
// По нему `letters.wgsl` рисует и саму букву, и обводку, и свечение, и тень.
struct Cell {
    // Место буквы на листе: левый верхний угол и размер.
    place: vec4f,
    // Первый отрезок контура, их число, предел расстояния.
    outline: vec4f,
}

@group(0) @binding(0) var linear_sampler: sampler;
// Размер листа, число букв; дальше по две ячейки на букву и отрезки контуров: начало и конец.
@group(0) @binding(1) var<storage, read> numbers: array<vec4f>;

struct CellFragment {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) index: u32,
}

fn cell_at(index: u32) -> Cell {
    return Cell(numbers[1u + index * 2u], numbers[2u + index * 2u]);
}

@vertex
fn place_cell(@builtin(vertex_index) vertex: u32) -> CellFragment {
    let place = cell_at(vertex / 6u).place;
    let at = (place.xy + quad_corner(vertex % 6u) * place.zw) / numbers[0].xy;
    return CellFragment(vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0), vertex / 6u);
}

@fragment
fn distances(input: CellFragment) -> @location(0) vec4f {
    let outline = cell_at(input.index).outline;
    let point = input.position.xy;
    let first = u32(outline.x);
    var nearest = outline.z * outline.z;
    var side = 1.0;
    for (var index = first; index < first + u32(outline.y); index++) {
        let ends = numbers[index];
        let along = ends.zw - ends.xy;
        let from_start = point - ends.xy;
        let share = clamp(dot(from_start, along) / max(dot(along, along), 1e-12), 0.0, 1.0);
        let away = from_start - along * share;
        nearest = min(nearest, dot(away, away));
        // Каждое пересечение луча с границей переводит на другую её сторону.
        if (ends.y > point.y) != (ends.w > point.y) {
            let crossing = ends.x + along.x * (point.y - ends.y) / along.y;
            if point.x < crossing { side = -side; }
        }
    }
    return vec4f(side * sqrt(nearest), 0.0, 0.0, 1.0);
}
