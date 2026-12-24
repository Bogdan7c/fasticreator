// Выправленный кадр. first_input — картинка файла, second_input — сдвиг узлов сетки. slots[0..1] —
// обратное движение всего кадра, slots[3] — высота картинки в её ширинах, самый большой сдвиг узла и во
// сколько раз первая картинка шире и выше кадра: вокруг него могут стоять достроенные края.
// Единица длины — ширина картинки, ноль — её середина. Арифметика та же, что в `steady/grid.rs`.

// Середина шкалы, на которой записан сдвиг, и сколько в ней ступеней.
const MIDDLE = 32767.0 / 65535.0;

fn spline(share: f32) -> vec4f {
    let rest = 1.0 - share;
    let square = share * share;
    let cube = square * share;
    return vec4f(
        rest * rest * rest,
        3.0 * cube - 6.0 * square + 4.0,
        -3.0 * cube + 3.0 * square + 3.0 * share + 1.0,
        cube,
    ) / 6.0;
}

fn bend_at(point: vec2f) -> vec2f {
    let count = vec2i(textureDimensions(second_input));
    let share = clamp(point / vec2f(1.0, params.slots[3].x) + 0.5, vec2f(0.0), vec2f(1.0));
    let place = share * vec2f(count - 1);
    let start = vec2i(floor(place));
    let across = spline(fract(place.x));
    let down = spline(fract(place.y));
    var sum = vec2f(0.0);
    for (var row = 0; row < 4; row++) {
        for (var column = 0; column < 4; column++) {
            let node = clamp(start + vec2i(column, row) - 1, vec2i(0), count - 1);
            sum += textureLoad(second_input, node, 0).rg * across[column] * down[row];
        }
    }
    return (sum / MIDDLE - 1.0) * params.slots[3].y;
}

// Чтение между точками без потери резкости: кривая Катмулла — Рома за девять обращений.
fn sharp(uv: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(first_input));
    let spot = uv * size;
    let center = floor(spot - 0.5) + 0.5;
    let f = spot - center;
    let before = f * (-0.5 + f * (1.0 - 0.5 * f));
    let here = 1.0 + f * f * (-2.5 + 1.5 * f);
    let next = f * (0.5 + f * (2.0 - 1.5 * f));
    let after = f * f * (-0.5 + 0.5 * f);
    let both = here + next;
    let columns = array<vec2f, 3>(center - 1.0, center + next / both, center + 2.0);
    let weights = array<vec2f, 3>(before, both, after);
    var sum = vec4f(0.0);
    var least = vec4f(1e9);
    var most = vec4f(-1e9);
    for (var row = 0; row < 3; row++) {
        for (var column = 0; column < 3; column++) {
            let at = vec2f(columns[column].x, columns[row].y) / size;
            let color = look(first_input, at);
            sum += color * weights[column].x * weights[row].y;
            least = min(least, color);
            most = max(most, color);
        }
    }
    // Резкость не должна рисовать кайму ярче и темнее того, что вокруг.
    return clamp(sum, least, most);
}

@fragment
fn steady(input: Fragment) -> @location(0) vec4f {
    let shape = vec2f(1.0, params.slots[3].x);
    let shown = vec3f((input.uv - 0.5) * shape, 1.0);
    let bent = vec2f(dot(params.slots[0].xyz, shown), dot(params.slots[1].xyz, shown));
    let near = bent - bend_at(bent);
    let point = bent - bend_at(near);
    let uv = point / shape / params.slots[3].zw + 0.5;
    // За краем картинки пусто; сам край сглажен на один пиксель.
    let inside = min(uv, 1.0 - uv) * vec2f(textureDimensions(first_input)) + 0.5;
    let visible = clamp(min(inside.x, inside.y), 0.0, 1.0);
    return sharp(uv) * visible;
}
