// Сетка узелков, которая переставляет точки картинки. Сам список `knots` объявляет тот, кто его читает.
//
// Сетка записана так: узелков в ряду, рядов и ничего; прямоугольник картинки; потом места узелков по рядам.

fn knot_at(head: u32, size: vec2i, cell: vec2i) -> vec3f {
    let own = clamp(cell, vec2i(0), size - 1);
    return knots[head + 2u + u32(own.y * size.x + own.x)].xyz;
}

// Сосед за краем сетки или по ту сторону разрыва: вместо него берут продолжение прямой.
fn beyond(own: vec3f, inner: vec3f, found: vec3f, is_missing: bool) -> vec3f {
    let step = own - inner;
    if is_missing || distance(found, own) > 3.0 * length(step) + 1e-3 { return own + step; }
    return found;
}

// Гладкая кривая через два средних места.
fn smooth_through(before: vec3f, from_: vec3f, to: vec3f, after: vec3f, part: f32) -> vec3f {
    let square = part * part;
    let cube = square * part;
    return 0.5 * (2.0 * from_ + (to - before) * part + (2.0 * before - 5.0 * from_ + 4.0 * to - after) * square
        + (3.0 * from_ - before - 3.0 * to + after) * cube);
}

fn along_row(head: u32, size: vec2i, cell: vec2i, part: f32) -> vec3f {
    let own = knot_at(head, size, cell);
    let next = knot_at(head, size, cell + vec2i(1, 0));
    let before = beyond(own, next, knot_at(head, size, cell - vec2i(1, 0)), cell.x < 1);
    let after = beyond(next, own, knot_at(head, size, cell + vec2i(2, 0)), cell.x + 2 >= size.x);
    return smooth_through(before, own, next, after, part);
}

// Где сейчас точка клетки. `part` за её краями продолжает клетку прямой: у свечения и обводки край дальше сетки.
fn bent_in(head: u32, cell: vec2i, part: vec2f) -> vec3f {
    let size = vec2i(knots[head].xy);
    let inside = clamp(part, vec2f(0.0), vec2f(1.0));
    let own = along_row(head, size, cell, inside.x);
    let next = along_row(head, size, cell + vec2i(0, 1), inside.x);
    let above = beyond(own, next, along_row(head, size, cell - vec2i(0, 1), inside.x), cell.y < 1);
    let below = beyond(next, own, along_row(head, size, cell + vec2i(0, 2), inside.x), cell.y + 2 >= size.y);
    let place = smooth_through(above, own, next, below, inside.y);
    let across = knot_at(head, size, cell + vec2i(1, 0)) - knot_at(head, size, cell);
    let down = knot_at(head, size, cell + vec2i(0, 1)) - knot_at(head, size, cell);
    let past = part - inside;
    return place + across * past.x + down * past.y;
}

// Где сейчас точка картинки.
fn bent_point(head: u32, point: vec2f) -> vec3f {
    let window = knots[head + 1u];
    let cells = knots[head].xy - 1.0;
    let at = (point - window.xy) / (window.zw - window.xy) * cells;
    let cell = clamp(floor(at), vec2f(0.0), cells - 1.0);
    return bent_in(head, vec2i(cell), at - cell);
}
