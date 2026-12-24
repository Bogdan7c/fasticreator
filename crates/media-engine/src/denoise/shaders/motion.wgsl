// Откуда приехал каждый блок: перебор сдвигов вокруг того, что нашли на картинке помельче.
@group(0) @binding(0) var<storage, read> own: array<f32>;
@group(0) @binding(1) var<storage, read> other: array<f32>;
// Сдвиги до более близкого соседа: по ним угадывают, где искать дальнего.
@group(0) @binding(2) var<storage, read> hint: array<vec2f>;
@group(0) @binding(3) var<storage, read_write> found: array<vec2f>;

struct Level {
    size: vec2u,
    grid: vec2u,
    coarse_grid: vec2u,
    hint_grid: vec2u,
    start: u32,
    grid_start: u32,
    coarse_start: u32,
    hint_start: u32,
    // Во сколько раз дальше, чем подсказка; ноль — подсказки нет.
    farther: f32,
    is_top: u32,
    is_last: u32,
}
var<immediate> level: Level;

const BLOCK = 8i;

fn point(at: vec2i) -> f32 {
    let place = vec2u(clamp(at, vec2i(0), vec2i(level.size) - 1));
    return other[level.start + place.y * level.size.x + place.x];
}

fn between(at: vec2f) -> f32 {
    let low = floor(at);
    let past = at - low;
    let corner = vec2i(low);
    return mix(mix(point(corner), point(corner + vec2i(1, 0)), past.x),
        mix(point(corner + vec2i(0, 1)), point(corner + 1), past.x), past.y);
}

// Чем не похожи блок и место со сдвигом. Окно вдвое шире блока, берётся каждая вторая точка в шахматном порядке.
fn miss(cell: vec2i, shift: vec2f) -> f32 {
    let last = vec2i(level.size) - 1;
    var sum = 0.0;
    for (var y = 0; y < 8; y++) {
        for (var x = 0; x < 8; x++) {
            let at = clamp(cell * BLOCK - 4 + vec2i(x * 2 + (y & 1), y * 2), vec2i(0), last);
            sum += abs(own[level.start + u32(at.y) * level.size.x + u32(at.x)] - between(vec2f(at) + shift));
        }
    }
    return sum / 64.0;
}

fn sorted(pair: vec2f) -> vec2f { return vec2f(min(pair.x, pair.y), max(pair.x, pair.y)); }

fn median(values: array<f32, 9>) -> f32 {
    var v = values;
    for (var i = 0; i < 5; i++) {
        for (var j = i + 1; j < 9; j++) { let pair = sorted(vec2f(v[i], v[j])); v[i] = pair.x; v[j] = pair.y; }
    }
    return v[4];
}

// Одинокий сдвиг среди других — ошибка, поэтому берётся середина девяти соседей.
fn start_of(cell: vec2i) -> vec2f {
    let near = cell / 2;
    var xs: array<f32, 9>;
    var ys: array<f32, 9>;
    for (var i = 0; i < 9; i++) {
        let at = vec2u(clamp(near + vec2i(i % 3, i / 3) - 1, vec2i(0), vec2i(level.coarse_grid) - 1));
        let shift = found[level.coarse_start + at.y * level.coarse_grid.x + at.x];
        xs[i] = shift.x;
        ys[i] = shift.y;
    }
    return vec2f(median(xs), median(ys)) * 2.0;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= level.grid) { return; }
    let cell = vec2i(id.xy);
    var best = vec2f();
    var least = 1e9;
    if level.is_top != 0u {
        var guesses = array<vec2f, 2>(vec2f(), vec2f());
        var count = 1;
        if level.farther > 0.0 {
            let share = (vec2f(id.xy) + 0.5) / vec2f(level.grid);
            let at = min(vec2u(share * vec2f(level.hint_grid)), level.hint_grid - 1u);
            // Подсказка дана в точках первого размера, а этот мельче.
            guesses[1] = hint[level.hint_start + at.y * level.hint_grid.x + at.x] * level.farther;
            count = 2;
        }
        for (var guess = 0; guess < count; guess++) {
            for (var i = 0; i < 49; i++) {
                let step = vec2f(f32(i % 7 - 3), f32(i / 7 - 3));
                let shift = guesses[guess] + step;
                let cost = miss(cell, shift) + 0.0004 * (abs(step.x) + abs(step.y));
                if cost < least { least = cost; best = shift; }
            }
        }
    } else {
        best = start_of(cell);
    }
    var steps = array<f32, 4>(1.0, 1.0, 0.0, 0.0);
    if level.is_last != 0u { steps = array<f32, 4>(1.0, 0.5, 0.25, 0.125); }
    for (var round = 0; round < 4; round++) {
        let size = steps[round];
        if size == 0.0 { break; }
        let center = best;
        least = miss(cell, center);
        for (var i = 0; i < 9; i++) {
            if i == 4 { continue; }
            let step = vec2f(f32(i % 3 - 1), f32(i / 3 - 1)) * size;
            let cost = miss(cell, center + step) + 0.0004 * (abs(step.x) + abs(step.y));
            if cost < least { least = cost; best = center + step; }
        }
    }
    found[level.grid_start + id.y * level.grid.x + id.x] = best;
}
