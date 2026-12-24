// Подсказка после взгляда на весь кадр: открытыми остаются лишь клетки, рядом с которыми край есть на самом деле.
@group(0) @binding(0) var<storage, read> shares: array<vec4f>;
@group(0) @binding(1) var<storage, read> before: array<u32>;
@group(0) @binding(2) var<storage, read> rough: array<f32>;
// Что велел человек: клетку, на которую он показал, взгляд издалека не закрывает.
@group(0) @binding(3) var<storage, read> orders: array<u32>;
@group(0) @binding(4) var<storage, read_write> cells: array<u32>;

// На столько клеток вокруг смотрим: тонкую прядь взгляд издалека мог сдвинуть.
const REACH = 2;
// Ближе к нулю и единице доля неотличима от фона и предмета.
const CLEAR = 0.02;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= SIDE * SIDE / 16u { return; }
    var word = 0u;
    for (var i = 0u; i < 16u; i++) {
        let place = id.x * 16u + i;
        var state = before[id.x] >> (i * 2u) & 3u;
        let is_ordered = (orders[id.x] >> (i * 2u) & 3u) != 0u;
        if state == 1u && !is_ordered {
            let at = vec2i(vec2u(place % SIDE, place / SIDE));
            let start = vec2u(max(at - REACH, vec2i(0))) * PIECE / SIDE;
            let end = min(vec2u(at + REACH + 1) * PIECE / SIDE, vec2u(PIECE));
            var least = 1.0;
            var most = 0.0;
            for (var y = start.y; y < end.y; y++) {
                for (var x = start.x; x < end.x; x++) {
                    let share = shares[y * PIECE + x].x;
                    least = min(least, share);
                    most = max(most, share);
                }
            }
            // Закрыть вопрос можно, только когда согласен и трекер: рука на краю кадра издалека похожа на фон.
            let is_object = rough[place] > 0.0;
            if most < CLEAR && !is_object { state = 0u; }
            if least > 1.0 - CLEAR && is_object { state = 2u; }
        }
        word |= state << (i * 2u);
    }
    cells[id.x] = word;
}
