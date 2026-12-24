// Что подсказка говорит о точке кадра: 0 — фон, ½ — неизвестно, 1 — предмет.
fn hint(at: vec2u) -> f32 {
    let cell = min(at * SIDE / vec2u(WIDTH, HEIGHT), vec2u(SIDE - 1u));
    let place = cell.y * SIDE + cell.x;
    return f32(cells[place / 16u] >> (place % 16u * 2u) & 3u) * 0.5;
}
