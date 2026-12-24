// Местный сдвиг соседа в каждом узле: там, где оба кадра видны, ищется место, где узор сходится.
@group(0) @binding(0) var guess: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> now_luma: array<f32>;
@group(0) @binding(2) var<storage, read> donor_luma: array<f32>;
// Сдвиг, во сколько раз сосед темнее и доверие.
@group(0) @binding(3) var<storage, read_write> found: array<vec4f>;

const NOTHING = 1e9;

fn small_place(point: vec2f) -> vec2f {
    return (point / vec2f(1.0, params.shape.x) + 0.5) * vec2f(SMALL) - 0.5;
}

fn now_at(point: vec2f) -> f32 {
    let at = clamp(vec2i(round(small_place(point))), vec2i(0), vec2i(SMALL) - 1);
    return now_luma[u32(at.y) * SMALL.x + u32(at.x)];
}

fn donor_at(point: vec2f) -> f32 {
    let at = small_place(point);
    let first = floor(at);
    let share = at - first;
    var rows: array<f32, 2>;
    for (var y = 0; y < 2; y++) {
        let left = clamp(vec2i(first) + vec2i(0, y), vec2i(0), vec2i(SMALL) - 1);
        let right = clamp(vec2i(first) + vec2i(1, y), vec2i(0), vec2i(SMALL) - 1);
        rows[y] = mix(donor_luma[u32(left.y) * SMALL.x + u32(left.x)],
                      donor_luma[u32(right.y) * SMALL.x + u32(right.x)], share.x);
    }
    return mix(rows[0], rows[1], share.y);
}

struct Look { cost: f32, now: f32, donor: f32, texture: f32 }

// Насколько расходится окно вокруг узла, если соседа ещё сдвинуть на `shift`. `skip` — через сколько
// точек окна смотреть: грубому поиску хватает каждой второй.
fn look(place: vec2f, shift: vec2f, step: f32, skip: i32) -> Look {
    var count = 0.0;
    var sum = vec2f(0.0);
    var squares = vec2f(0.0);
    var product = 0.0;
    for (var y = -WINDOW; y <= WINDOW; y += skip) {
        for (var x = -WINDOW; x <= WINDOW; x += skip) {
            let point = place + vec2f(vec2i(x, y)) * step;
            let there = donor_place(point) + shift;
            if depth_in(point) < 0.002 || depth_in(there) < 0.002 { continue; }
            let pair = vec2f(now_at(point), donor_at(there));
            count += 1.0;
            sum += pair;
            squares += pair * pair;
            product += pair.x * pair.y;
        }
    }
    let side = 2 * WINDOW / skip + 1;
    let whole = f32(side * side);
    if count < 0.3 * whole { return Look(NOTHING, 1.0, 1.0, 0.0); }
    let mean = sum / count;
    let spread = max(squares / count - mean * mean, vec2f(0.0));
    let shared_part = product / count - mean.x * mean.y;
    // Свет у кадров разный, поэтому сравнивается узор, а не сама яркость.
    let cost = spread.x + spread.y - 2.0 * shared_part;
    return Look(cost, mean.x, mean.y, sqrt(spread.x));
}

@compute @workgroup_size(4, 4)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= NODES) { return; }
    let index = id.y * NODES.x + id.x;
    let place = node_place(id.xy);
    let start = (textureLoad(guess, vec2i(id.xy), 0).rg - 0.5) * 2.0 * FARTHEST;
    let pixel = 1.0 / f32(SMALL.x);
    // Глубоко в кадре сосед не нужен, а далеко снаружи сравнивать не с чем.
    let depth = depth_in(place);
    if depth > DEEPEST || depth < -f32(WINDOW * 2) / f32(SMALL.x) {
        found[index] = vec4f(start, 1.0, 0.0);
        return;
    }
    var best = start;
    var lowest = look(place, start, 2.0 * pixel, 2);
    if lowest.cost >= NOTHING {
        found[index] = vec4f(start, 1.0, 0.0);
        return;
    }
    // Сначала крупным шагом далеко, потом мелким рядом.
    let steps = array<f32, 4>(3.0, 1.0, 0.5, 0.25);
    let reaches = array<i32, 4>(4, 2, 1, 1);
    for (var round = 0; round < 4; round++) {
        let step = steps[round] * pixel;
        let spacing = select(pixel, 2.0 * pixel, round == 0);
        let skip = select(1, 2, round < 2);
        let center = best;
        lowest = look(place, center, spacing, skip);
        for (var y = -reaches[round]; y <= reaches[round]; y++) {
            for (var x = -reaches[round]; x <= reaches[round]; x++) {
                let shift = center + vec2f(vec2i(x, y)) * step;
                let seen = look(place, shift, spacing, skip);
                // Без причины далеко не уходим: на ровном месте подошёл бы любой сдвиг.
                let away = length(shift - start) / pixel;
                if seen.cost + 2e-6 * away * away < lowest.cost {
                    lowest = seen;
                    best = shift;
                }
            }
        }
    }
    let likeness = lowest.cost / max(lowest.texture * lowest.texture, 1e-5);
    let clear = clamp(lowest.texture / 0.03, 0.02, 1.0);
    let trust = clear * exp(-2.0 * likeness);
    let gain = clamp((lowest.now + 0.02) / (lowest.donor + 0.02), 0.6, 1.7);
    found[index] = vec4f(best, gain, trust);
}
