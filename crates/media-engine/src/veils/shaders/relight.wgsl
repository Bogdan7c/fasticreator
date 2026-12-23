// Возвращает кадру свет чистой поверхности: после этого одна и та же точка во всех кадрах одного
// цвета, и её узнают по самому частому повторению.
@group(0) @binding(0) var<storage, read_write> views: array<u32>;
@group(0) @binding(1) var<storage, read> light: array<vec4f>;

struct Params {
    start: u32,
    half: u32,
}
var<immediate> params: Params;

fn light_of(cell: vec2u) -> vec3f {
    return light[params.half * CELLS * CELLS + cell.y * CELLS + cell.x].rgb;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= SIDE * SIDE { return; }
    let point = vec2f(f32(id.x % SIDE), f32(id.x / SIDE)) + 0.5;
    let at = clamp(point / f32(SIDE) * f32(CELLS) - 0.5, vec2f(0.0), vec2f(f32(CELLS - 1u)));
    let first = vec2u(floor(at));
    let next = min(first + 1u, vec2u(CELLS - 1u));
    let share = at - floor(at);
    let top = mix(light_of(first), light_of(vec2u(next.x, first.y)), share.x);
    let low = mix(light_of(vec2u(first.x, next.y)), light_of(next), share.x);
    let color = unpack4x8unorm(views[params.start + id.x]);
    let even = clamp(color.rgb - mix(top, low, share.y), vec3f(0.0), vec3f(1.0));
    views[params.start + id.x] = pack4x8unorm(vec4f(even, color.a));
}
