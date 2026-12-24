// Зерно картинки одного размера, порознь в каждой клетке кадра. Узор отличается от зерна тем, что
// соседние точки похожи: здесь остаётся только то, чего нельзя угадать по восьми соседям.
@group(0) @binding(0) var<storage, read> pyramid: array<f32>;
@group(0) @binding(1) var<storage, read_write> grain: array<vec4f>;

struct Params {
    base: vec2u,
    number: u32,
}
var<immediate> params: Params;

// Столько точек по стороне клетки берётся в счёт.
const TAKEN = 12u;

@compute @workgroup_size(4, 4)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(GRID)) { return; }
    let level = level_of(params.base, params.number);
    var sum = 0.0;
    for (var row = 0u; row < TAKEN; row++) {
        for (var column = 0u; column < TAKEN; column++) {
            let share = (vec2f(id.xy) + (vec2f(vec2u(column, row)) + 0.5) / f32(TAKEN)) / f32(GRID);
            let at = vec2i(share * vec2f(level.size));
            var rest = 0.0;
            for (var y = -1; y <= 1; y++) {
                for (var x = -1; x <= 1; x++) {
                    let weight = f32(select(1, -2, x == 0) * select(1, -2, y == 0));
                    rest += weight * pyramid[place_in(level, at + vec2i(x, y))];
                }
            }
            sum += abs(rest);
        }
    }
    // Так из средней величины остатка получается размах зерна: 1.2533 — это sqrt(pi / 2), а 6 —
    // во сколько раз эти веса усиливают независимый шум.
    let size = sum / f32(TAKEN * TAKEN) * 1.2533 / 6.0;
    grain[id.y * GRID + id.x] = vec4f(size, 0.0, 0.0, 0.0);
}
