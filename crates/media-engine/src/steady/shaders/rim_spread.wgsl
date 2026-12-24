// Сдвиг узлов сглаживается, а туда, где сравнить было не с чем, продолжается от ближних узлов.
@group(0) @binding(0) var guess: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> found: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> field: array<vec4f>;

@compute @workgroup_size(4, 4)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= NODES) { return; }
    let own = (textureLoad(guess, vec2i(id.xy), 0).rg - 0.5) * 2.0 * FARTHEST;
    var sum = vec4f(0.0);
    var left = 1.0;
    // Окно всё шире: ближние узлы решают первыми.
    let widths = array<f32, 4>(0.9, 2.0, 5.0, 14.0);
    for (var round = 0; round < 4 && left > 0.01; round++) {
        var part = vec4f(0.0);
        var whole = 0.0;
        // Дальше трёх с половиной ширин окна узел уже ничего не весит.
        let far = vec2i(i32(ceil(3.5 * widths[round])));
        let first = vec2u(max(vec2i(id.xy) - far, vec2i(0)));
        let last = vec2u(min(vec2i(id.xy) + far, vec2i(NODES) - 1));
        for (var y = first.y; y <= last.y; y++) {
            for (var x = first.x; x <= last.x; x++) {
                let away = vec2f(vec2u(x, y)) - vec2f(id.xy);
                let near = exp(-0.5 * dot(away, away) / (widths[round] * widths[round]));
                if near < 0.002 { continue; }
                let node = found[y * NODES.x + x];
                let base = (textureLoad(guess, vec2i(vec2u(x, y)), 0).rg - 0.5) * 2.0 * FARTHEST;
                // Продолжается поправка к ожиданию: само ожидание известно в каждом узле.
                part += vec4f(node.xy - base, log(node.z), 1.0) * near * node.w;
                whole += near * node.w;
            }
        }
        if whole > 0.0 {
            let share = left * clamp(whole / 0.6, 0.0, 1.0);
            sum += part / whole * share;
            left -= share;
        }
    }
    field[id.y * NODES.x + id.x] = vec4f(own + sum.xy, exp(sum.z), sum.w);
}
