// Маска кадра вместе с масками соседних кадров: край, который дрогнул на один кадр, возвращается на место.
struct Params {
    // Узлов сетки по сторонам.
    nodes: vec2f,
    // Самый большой сдвиг в долях сторон кадра.
    longest: vec2f,
    // Сила: ноль — маска как есть.
    strength: f32,
}

@group(0) @binding(0) var own: texture_2d<f32>;
@group(0) @binding(1) var before: texture_2d<f32>;
@group(0) @binding(2) var after: texture_2d<f32>;
// Сдвиги к прошлому кадру и к следующему. Ноль — края рядом нет, у концов шкалы — сдвиг длиннее, чем хранится.
@group(0) @binding(3) var moves: texture_2d<f32>;
@group(0) @binding(4) var linear_sampler: sampler;
@group(0) @binding(5) var<storage, read> params: Params;

const HALF = 32768.0 / 65535.0;
const SCALE = 65535.0 / 32767.0;

// Дальше этой доли шкалы сдвиг обрезан, и верить ему нельзя.
const CUT = 0.999;

struct Move {
    shift: vec2f,
    // Какая часть соседних узлов знает сдвиг, которому можно верить, или честно говорит, что края рядом нет.
    trust: f32,
}

// Между узлами сдвиг меняется плавно. Узел без края молчит, и решают остальные: иначе на границе клеток успокоенный
// край обрывался бы квадратами.
fn move_at(uv: vec2f, is_after: bool) -> Move {
    let place = uv * params.nodes - 0.5;
    let first = floor(place);
    let share = place - first;
    let last = vec2i(params.nodes) - 1;
    var sum = vec2f(0.0);
    var known = 0.0;
    var lost = 0.0;
    for (var y = 0; y < 2; y++) {
        for (var x = 0; x < 2; x++) {
            let node = clamp(vec2i(first) + vec2i(x, y), vec2i(0), last);
            let codes = textureLoad(moves, node, 0);
            let code = select(codes.xy, codes.zw, is_after);
            let sides = mix(1.0 - share, share, vec2f(vec2i(x, y)));
            let weight = sides.x * sides.y;
            if any(code == vec2f(0.0)) { continue; }
            let shift = (code - HALF) * SCALE;
            if any(abs(shift) >= vec2f(CUT)) {
                lost += weight;
                continue;
            }
            sum += shift * weight;
            known += weight;
        }
    }
    return Move(sum / max(known, 1e-6) * params.longest, 1.0 - lost);
}

@fragment
fn quiet_edge(input: Fragment) -> @location(0) vec4f {
    let now = look(own, input.uv).r;
    let back = move_at(input.uv, false);
    let forth = move_at(input.uv, true);
    let earlier = look(before, input.uv + back.shift).r;
    let later = look(after, input.uv + forth.shift).r;
    // Среднее по величине из трёх: лишнее на одном кадре исчезает, а настоящее движение остаётся как было.
    let middle = max(min(earlier, later), min(max(earlier, later), now));
    return vec4f(mix(now, middle, params.strength * back.trust * forth.trust), 0.0, 0.0, 1.0);
}
