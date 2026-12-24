// Чем отличаются на вид одинаковые клетки соседних кадров: там, где движение угадано, разница и есть шум.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var calm: texture_2d<f32>;
@group(0) @binding(2) var other: texture_2d<f32>;
@group(0) @binding(3) var<storage, read> shifts: array<vec2f>;
@group(0) @binding(4) var<storage, read_write> cells: array<vec4f>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let across = SIZE / 8u;
    if any(id.xy >= across) { return; }
    var sum = vec3f();
    var squares = vec3f();
    var luma = 0.0;
    for (var i = 0u; i < 64u; i++) {
        let at = id.xy * 8u + vec2u(i % 8u, i / 8u);
        let own = to_ycc(unpacked(textureLoad(picture, at, 0).rgb));
        let away = own - to_ycc(unpacked(taken(other, at, shift_at(at, 0u))));
        sum += away;
        squares += away * away;
        luma += textureLoad(calm, at, 0).x;
    }
    // Шум есть в обоих кадрах, поэтому пополам.
    let spread = (squares - sum * sum / 64.0) / 63.0 / 2.0;
    cells[id.y * across.x + id.x] = vec4f(max(spread, vec3f(0.0)), luma / 64.0);
}
