// Сумма плиток становится кадром. Общий цвет возвращается к исходнику. Света и тени за пределами обычной картинки сеть
// не видела: эту часть кадр сохраняет свою.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> sums: array<vec4f>;
@group(0) @binding(2) var<storage, read> shifts: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> points: array<vec2u>;

fn shift_at(share: vec2f) -> vec3f {
    let place = clamp(share * vec2f(CELLS) - 0.5, vec2f(0.0), vec2f(CELLS - 1u));
    let low = vec2u(place);
    let high = min(low + 1u, CELLS - 1u);
    let past = place - vec2f(low);
    return mix(
        mix(shifts[low.y * CELLS.x + low.x], shifts[low.y * CELLS.x + high.x], past.x),
        mix(shifts[high.y * CELLS.x + low.x], shifts[high.y * CELLS.x + high.x], past.x), past.y).rgb;
}

fn beyond(at: vec2u) -> vec3f {
    let given = (textureLoad(picture, at, 0).rgb - SHIFT) / GAIN;
    return given - clamp(given, vec3f(0.0), vec3f(1.0));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= TARGET) { return; }
    let index = id.y * TARGET.x + id.x;
    let share = (vec2f(id.xy) + 0.5) / vec2f(TARGET);
    let place = clamp(share * vec2f(FRAME) - 0.5, vec2f(0.0), vec2f(FRAME - 1u));
    let low = vec2u(place);
    let high = min(low + 1u, FRAME - 1u);
    let past = place - vec2f(low);
    let rest = mix(
        mix(beyond(low), beyond(vec2u(high.x, low.y)), past.x),
        mix(beyond(vec2u(low.x, high.y)), beyond(high), past.x), past.y);
    let drawn = sums[index].rgb / sums[index].a + shift_at(share);
    let color = (clamp(drawn, vec3f(0.0), vec3f(1.0)) + rest) * GAIN + SHIFT;
    points[index] = vec2u(pack2x16float(color.xy), pack2x16float(vec2f(color.z, 1.0)));
}
