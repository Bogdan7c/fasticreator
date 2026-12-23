// Яркость кадра, уменьшенная вдвое несколько раз подряд; все размеры лежат в одном буфере.
// Точка (0.5, 0.5) — середина первого пикселя, поэтому координата другого размера получается
// простым делением.
struct Level {
    start: u32,
    size: vec2u,
}

fn level_of(base: vec2u, number: u32) -> Level {
    var start = 0u;
    var size = base;
    for (var passed = 0u; passed < number; passed++) {
        start += size.x * size.y;
        size = max(size / 2u, vec2u(1u));
    }
    return Level(start, size);
}

fn place_in(level: Level, at: vec2i) -> u32 {
    let inside = vec2u(clamp(at, vec2i(0), vec2i(level.size) - 1));
    return level.start + inside.y * level.size.x + inside.x;
}
