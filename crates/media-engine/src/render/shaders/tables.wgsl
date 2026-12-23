// Кривые, градиенты и сетки. Их числа лежат в конце буфера программы, а ручка хранит только место
// начала, поэтому передавать её в функции ничего не стоит.
struct Curve { curve: f32 }
struct Gradient { gradient: f32 }
struct Grid { grid: f32 }

fn curve_sample(start: u32, index: u32) -> f32 {
    return program.tables[start + index / 4u][index % 4u];
}

// Высота кривой. За краями 0..1 она идёт дальше прямо: яркое не обрезается.
fn curve_at(curve: Curve, x: f32) -> f32 {
    let start = u32(curve.curve);
    let place = x * (CURVE_SAMPLES - 1.0);
    let left = u32(clamp(place, 0.0, CURVE_SAMPLES - 2.0));
    let before = curve_sample(start, left);
    return before + (curve_sample(start, left + 1u) - before) * (place - f32(left));
}

// Одна кривая для каждого канала.
fn curve_of(curve: Curve, color: vec3f) -> vec3f {
    return vec3f(curve_at(curve, color.r), curve_at(curve, color.g), curve_at(curve, color.b));
}

// Цвет и непрозрачность в точке градиента от 0 до 1. На прозрачность цвет не умножен.
fn gradient_at(gradient: Gradient, place: f32) -> vec4f {
    let start = u32(gradient.gradient);
    let count = min(u32(program.tables[start].x), GRADIENT_STOPS);
    // Строка с цветом, за ней строка с его местом.
    var color = program.tables[start + 1u];
    var at = program.tables[start + 2u].x;
    for (var stop = 1u; stop < count; stop += 1u) {
        let row = start + 1u + stop * 2u;
        let next = program.tables[row];
        let next_at = program.tables[row + 1u].x;
        if place < next_at {
            return mix(color, next, clamp((place - at) / (next_at - at), 0.0, 1.0));
        }
        color = next;
        at = next_at;
    }
    return color;
}

fn grid_node(start: u32, size: vec2i, node: vec2i) -> vec2f {
    let inside = clamp(node, vec2i(0), size - 1);
    return program.tables[start + 1u + u32(inside.y * size.x + inside.x)].xy;
}

// Доли четырёх соседних узлов: сплайн Катмулла — Рома проходит через сами узлы.
fn grid_weights(along: f32) -> vec4f {
    let square = along * along;
    let cube = square * along;
    return 0.5 * vec4f(
        2.0 * square - along - cube,
        2.0 - 5.0 * square + 3.0 * cube,
        along + 4.0 * square - 3.0 * cube,
        cube - square,
    );
}

// Узел сетки, свёрнутой в круг: столбцы идут по кругу, строки — от середины к краю. Сама
// середина неподвижна.
fn ring_node(start: u32, size: vec2i, column: i32, ring: i32) -> vec2f {
    if ring < 0 { return vec2f(0.0); }
    let around = (column + size.x) % size.x;
    return program.tables[start + 1u + u32(min(ring, size.y - 1) * size.x + around)].xy;
}

// Насколько сдвинута точка круга `place`: середина круга в нуле, край на единице. Первый столбец
// смотрит по оси x, дальше узлы идут к оси y. За краем сдвиг такой же, как на краю.
fn grid_around(grid: Grid, place: vec2f) -> vec2f {
    let start = u32(grid.grid);
    let reach = length(place);
    if program.tables[start].z == 0.0 || reach < 1e-6 { return vec2f(0.0); }
    let size = vec2i(program.tables[start].xy);
    let turn = fract(atan2(place.y, place.x) / 6.283185307) * f32(size.x);
    let column = min(i32(turn), size.x - 1);
    // Нулевое кольцо — середина.
    let depth = min(reach, 1.0) * f32(size.y);
    let ring = min(i32(depth), size.y - 1);
    let across = grid_weights(turn - f32(column));
    let along = grid_weights(depth - f32(ring));
    var shift = vec2f(0.0);
    for (var step = 0; step < 4; step += 1) {
        for (var side = 0; side < 4; side += 1) {
            shift += ring_node(start, size, column + side - 1, ring + step - 2) * across[side] * along[step];
        }
    }
    return shift;
}

// Насколько сдвинута точка картинки `uv`: плавно между узлами.
fn grid_at(grid: Grid, uv: vec2f) -> vec2f {
    let start = u32(grid.grid);
    let size = vec2i(program.tables[start].xy);
    let place = clamp(uv, vec2f(0.0), vec2f(1.0)) * vec2f(size - 1);
    let cell = min(vec2i(place), size - 2);
    let across = grid_weights(place.x - f32(cell.x));
    let down = grid_weights(place.y - f32(cell.y));
    var shift = vec2f(0.0);
    for (var row = 0; row < 4; row += 1) {
        for (var column = 0; column < 4; column += 1) {
            let node = grid_node(start, size, cell + vec2i(column, row) - 1);
            shift += node * across[column] * down[row];
        }
    }
    return shift;
}
