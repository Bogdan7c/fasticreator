// Ответ плитки ложится в готовый кадр сразу в его размере: сеть увеличивает только в своё число раз, а кадр бывает
// нужен меньше. К краю плитки вес убывает, поэтому соседи переходят друг в друга плавно.
@group(0) @binding(0) var<storage, read> answer: array<f32>;
@group(0) @binding(1) var<storage, read_write> sums: array<vec4f>;

struct Place { corner: vec2u, first: vec2u }
var<immediate> place: Place;

// Сторона плитки в точках ответа сети.
const SIDES = TILE * SCALE;
// Сколько точек ответа приходится на одну точку готового кадра.
const STEP = vec2f(FRAME * SCALE) / vec2f(TARGET);

fn color_at(at: vec2u) -> vec3f {
    if IS_PACKED {
        // Новые точки лежат внутри старой: для каждого цвета подряд, строка за строкой.
        let small = at / SCALE;
        let part = at % SCALE;
        let first = (small.y * TILE.x + small.x) * CHANNELS + part.y * SCALE + part.x;
        return vec3f(answer[first], answer[first + SCALE * SCALE], answer[first + 2u * SCALE * SCALE]);
    }
    let first = (at.y * SIDES.x + at.x) * CHANNELS;
    return vec3f(answer[first], answer[first + 1u], answer[first + 2u]);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let at = place.first + id.xy;
    if any(at >= TARGET) { return; }
    let center = (vec2f(at) + 0.5) * STEP - vec2f(place.corner * SCALE);
    let near = min(center, vec2f(SIDES) - center) / (OVERLAP * f32(SCALE));
    if any(near <= vec2f(0.0)) { return; }
    // Уменьшение собирает все точки, которые накрывает новая: иначе мелкий узор дал бы рябь.
    let reach = max(STEP, vec2f(1.0));
    let first = vec2i(floor(center - reach));
    let last = vec2i(ceil(center + reach));
    var sum = vec3f();
    var whole = 0.0;
    for (var y = first.y; y < last.y; y++) {
        for (var x = first.x; x < last.x; x++) {
            let away = abs(vec2f(f32(x), f32(y)) + 0.5 - center) / reach;
            let share = max(1.0 - away.x, 0.0) * max(1.0 - away.y, 0.0);
            sum += color_at(vec2u(clamp(vec2i(x, y), vec2i(0), vec2i(SIDES) - 1))) * share;
            whole += share;
        }
    }
    let weight = min(near, vec2f(1.0));
    let share = weight.x * weight.y;
    sums[at.y * TARGET.x + at.x] += vec4f(sum / whole * share, share);
}
