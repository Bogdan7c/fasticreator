// Сдвиг точки: блоки сдвинуты по-разному, между ними он меняется плавно.
fn shift_at(at: vec2u, neighbour: u32) -> vec2f {
    let place = clamp((vec2f(at) + 0.5) / 16.0 - 0.5, vec2f(0.0), vec2f(GRID - 1u));
    let low = vec2u(place);
    let high = min(low + 1u, GRID - 1u);
    let past = place - vec2f(low);
    let start = neighbour * GRID.x * GRID.y;
    return mix(
        mix(shifts[start + low.y * GRID.x + low.x], shifts[start + low.y * GRID.x + high.x], past.x),
        mix(shifts[start + high.y * GRID.x + low.x], shifts[start + high.y * GRID.x + high.x], past.x),
        past.y);
}

// Доли шестнадцати точек вокруг: так сдвиг на часть точки не размывает мелочь.
fn sharp(past: f32) -> vec4f {
    let a = past * past;
    let b = a * past;
    return vec4f(-0.5 * b + a - 0.5 * past, 1.5 * b - 2.5 * a + 1.0, -1.5 * b + 2.0 * a + 0.5 * past, 0.5 * b - 0.5 * a);
}
