// Таблица цвета для обычного видео: принимает и отдаёт сигнал экрана. Лежит лентой: срезы по синему друг за другом.
struct Params {
    // Число точек по одной оси таблицы.
    side: f32,
}

fn read(table: texture_2d<f32>, cell: vec3f, side: f32) -> vec3f {
    return look(table, vec2f((cell.b * side + cell.r + 0.5) / (side * side), (cell.g + 0.5) / side)).rgb;
}

fn pixel(color: Screen, table: texture_2d<f32>, at: Place, p: Params) -> Screen {
    let last = p.side - 1.0;
    let cell = clamp(straight(color), vec3f(0.0), vec3f(1.0)) * last;
    let slice = floor(cell.b);
    let below = read(table, vec3f(cell.rg, slice), p.side);
    let above = read(table, vec3f(cell.rg, min(slice + 1.0, last)), p.side);
    return premultiplied(mix(below, above, cell.b - slice), color.a);
}
