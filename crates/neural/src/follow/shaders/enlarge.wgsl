// Предмет, увеличенный до размера кадра, в тех числах, к которым привыкла память: −10 — точно
// нет, 10 — точно да.
fn share(at: vec2i) -> f32 {
    let inside = vec2u(clamp(at, vec2i(0), vec2i(i32(SIDE) - 1)));
    return source[source_start + inside.y * SIDE + inside.x];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let wide = SIDE * LARGER;
    let at = (vec2f(vec2u(id.x % wide, id.x / wide)) + 0.5) / f32(LARGER) - 0.5;
    let corner = vec2i(floor(at));
    let rest = at - floor(at);
    let above = mix(share(corner), share(corner + vec2i(1, 0)), rest.x);
    let below = mix(share(corner + vec2i(0, 1)), share(corner + vec2i(1, 1)), rest.x);
    let mark = mix(above, below, rest.y);
    // Слишком большие числа экспонента переполнила бы, а ответ уже равен нулю или единице.
    let soft = 1.0 / (1.0 + exp(-clamp(mark, -80.0, 80.0)));
    let is_inside = select(soft, select(0.0, 1.0, mark > 0.0), is_told[is_told_start] > 0.5);
    result[result_start + id.x] = is_inside * 20.0 - 10.0;
}
