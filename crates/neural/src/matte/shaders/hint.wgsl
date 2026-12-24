// Подсказка для сети по грубой форме: клетка точно внутри предмета, точно снаружи или у края.
// Клетка у края, если в пределах полосы есть и предмет, и фон. Ответ — по шестнадцать клеток в числе.
@group(0) @binding(0) var<storage, read> rough: array<f32>;
@group(0) @binding(1) var<storage, read_write> cells: array<u32>;

struct Params {
    // Половина ширины полосы в клетках: по горизонтали и по вертикали.
    reach: vec2f,
}
var<immediate> params: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= SIDE * SIDE / 16u { return; }
    let reach = vec2i(ceil(params.reach));
    var word = 0u;
    for (var i = 0u; i < 16u; i++) {
        let place = id.x * 16u + i;
        let at = vec2i(vec2u(place % SIDE, place / SIDE));
        let own = rough[place] > 0.0;
        var is_near = false;
        for (var y = -reach.y; y <= reach.y && !is_near; y++) {
            for (var x = -reach.x; x <= reach.x; x++) {
                let away = vec2f(vec2i(x, y)) / max(params.reach, vec2f(0.5));
                let other = at + vec2i(x, y);
                if dot(away, away) > 1.0 || any(other < vec2i(0)) || any(other >= vec2i(i32(SIDE))) { continue; }
                if (rough[u32(other.y) * SIDE + u32(other.x)] > 0.0) != own { is_near = true; break; }
            }
        }
        word |= select(select(0u, 2u, own), 1u, is_near) << (i * 2u);
    }
    cells[id.x] = word;
}
