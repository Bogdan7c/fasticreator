// Куда сдвинулся каждый кусочек кадра. От мелкой картинки, где виден большой сдвиг, к крупной: узел берёт догадки
// у узлов прошлого размера, проверяет их и уточняет лучшую.
@group(0) @binding(0) var<storage, read> now: array<f32>;
@group(0) @binding(1) var<storage, read> other: array<f32>;
// Сдвиги всех размеров подряд, в точках полного кадра; размеры лежат от крупного к мелкому.
@group(0) @binding(2) var<storage, read_write> shifts: array<vec2f>;

struct Params {
    base: vec2u,
    // Размер картинки, на которой ищут сейчас; ноль — полная.
    number: u32,
}
var<immediate> params: Params;

// Половина окна, которое сравнивают.
const RADIUS = 3;
// Узел стоит посередине клетки из стольких точек своей картинки.
const CELL = 4u;
const NOTHING = 1e9;
// Насколько каждая точка отхода от догадки дороже: на ровном месте подошёл бы любой сдвиг.
const LAZINESS = 2e-6;

struct Nodes {
    start: u32,
    size: vec2u,
}

fn nodes_of(number: u32) -> Nodes {
    var start = 0u;
    var size = (level_of(params.base, FINEST).size + CELL - 1u) / CELL;
    for (var passed = FINEST; passed < number; passed++) {
        start += size.x * size.y;
        size = (level_of(params.base, passed + 1u).size + CELL - 1u) / CELL;
    }
    return Nodes(start, size);
}

fn other_at(level: Level, point: vec2f) -> f32 {
    let at = point - 0.5;
    let first = floor(at);
    let share = at - first;
    let corner = vec2i(first);
    let top = mix(other[place_in(level, corner)], other[place_in(level, corner + vec2i(1, 0))], share.x);
    let low = mix(other[place_in(level, corner + vec2i(0, 1))], other[place_in(level, corner + 1)], share.x);
    return mix(top, low, share.y);
}

// Насколько расходятся окна. Сравнивается узор, а не яркость: свет между кадрами мог дрогнуть.
fn cost(level: Level, middle: vec2f, shift: vec2f) -> f32 {
    var sum = 0.0;
    var squares = 0.0;
    for (var y = -RADIUS; y <= RADIUS; y++) {
        for (var x = -RADIUS; x <= RADIUS; x++) {
            let step = vec2i(x, y);
            let own = now[place_in(level, vec2i(floor(middle)) + step)];
            let apart = other_at(level, floor(middle) + 0.5 + vec2f(step) + shift) - own;
            sum += apart;
            squares += apart * apart;
        }
    }
    let count = f32((2 * RADIUS + 1) * (2 * RADIUS + 1));
    return max(squares / count - (sum / count) * (sum / count), 0.0);
}

// Место самого низа параболы между соседями, в долях шага.
fn lowest(before: f32, here: f32, after: f32) -> f32 {
    let bend = before + after - 2.0 * here;
    if bend <= 1e-9 { return 0.0; }
    return clamp(0.5 * (before - after) / bend, -0.5, 0.5);
}

@compute @workgroup_size(4, 4)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let nodes = nodes_of(params.number);
    if any(id.xy >= nodes.size) { return; }
    let level = level_of(params.base, params.number);
    let scale = f32(1u << params.number);
    let middle = min((vec2f(id.xy) + 0.5) * f32(CELL), vec2f(level.size) - 0.5);
    var best = vec2f(0.0);
    var best_cost = cost(level, middle, best);
    var reach = 4;
    if params.number < COARSEST {
        reach = 1;
        // Догадки: свой узел прошлого размера и его соседи. Край предмета едет вместе с одним из них.
        let parents = nodes_of(params.number + 1u);
        let parent = vec2i(id.xy / 2u);
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let beside = vec2u(clamp(parent + vec2i(x, y), vec2i(0), vec2i(parents.size) - 1));
                let guess = shifts[parents.start + beside.y * parents.size.x + beside.x] / scale;
                let seen = cost(level, middle, guess);
                if seen < best_cost {
                    best_cost = seen;
                    best = guess;
                }
            }
        }
    }
    let start = best;
    for (var round = 0; round < 2; round++) {
        let center = best;
        for (var y = -reach; y <= reach; y++) {
            for (var x = -reach; x <= reach; x++) {
                let shift = center + vec2f(vec2i(x, y));
                let away = shift - start;
                let seen = cost(level, middle, shift) + LAZINESS * dot(away, away);
                if seen < best_cost {
                    best_cost = seen;
                    best = shift;
                }
            }
        }
        if reach > 1 { break; }
    }
    // Доли точки: дважды мельче шагом, потом по параболе.
    var step = 0.5;
    for (var round = 0; round < 2; round++) {
        let sides = vec4f(
            cost(level, middle, best - vec2f(step, 0.0)),
            cost(level, middle, best + vec2f(step, 0.0)),
            cost(level, middle, best - vec2f(0.0, step)),
            cost(level, middle, best + vec2f(0.0, step)),
        );
        let here = cost(level, middle, best);
        best += step * vec2f(lowest(sides.x, here, sides.y), lowest(sides.z, here, sides.w));
        step *= 0.5;
    }
    shifts[nodes.start + id.y * nodes.size.x + id.x] = best * scale;
}
