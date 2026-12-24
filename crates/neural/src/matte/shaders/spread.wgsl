// Ответ сети ложится на кадр. У своего края кусок знает меньше и весит меньше, поэтому соседние
// куски переходят друг в друга без шва. На каждую точку — сумма долей и сумма весов.
@group(0) @binding(0) var<storage, read> shares: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> sums: array<vec2f>;

struct Params {
    corner: vec2u,
}
var<immediate> params: Params;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let at = params.corner + id.xy;
    if any(id.xy >= vec2u(PIECE)) || any(at >= vec2u(WIDTH, HEIGHT)) { return; }
    let inside = min(id.xy, PIECE - 1u - id.xy) + 1u;
    let near = min(vec2f(inside) / f32(MARGIN), vec2f(1.0));
    let weight = max(near.x * near.y, 1e-4);
    let share = shares[id.y * PIECE + id.x].x;
    sums[at.y * WIDTH + at.x] += vec2f(share * weight, weight);
}
