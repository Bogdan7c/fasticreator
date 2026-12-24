// Сумма плиток становится кадром. Света и тени за пределами обычной картинки сеть не видела: эту часть кадр
// сохраняет свою.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> sums: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> points: array<vec2u>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= FRAME * SCALE) { return; }
    let index = id.y * FRAME.x * SCALE + id.x;
    let given = (textureLoad(picture, id.xy / SCALE, 0).rgb - SHIFT) / GAIN;
    let beyond = given - clamp(given, vec3f(0.0), vec3f(1.0));
    let clean = clamp(sums[index].rgb / sums[index].a, vec3f(0.0), vec3f(1.0));
    let color = (clean + beyond) * GAIN + SHIFT;
    points[index] = vec2u(pack2x16float(color.xy), pack2x16float(vec2f(color.z, 1.0)));
}
