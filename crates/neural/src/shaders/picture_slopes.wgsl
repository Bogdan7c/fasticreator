// Прибавляет к каждой точке числа, которые ровно меняются вдоль картинки и поперёк неё.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let quad = id.x % CHANNELS;
    let place = id.x / CHANNELS;
    let at = ORIGIN + STEP * vec2f(f32(place % WIDTH), f32(place / WIDTH));
    let slope = quad * 3u;
    let sum = source[source_start + id.x] + slopes[slope] * at.x + slopes[slope + 1u] * at.y
        + slopes[slope + 2u];
    for (var i = 0u; i < 4u; i++) { result[result_start + id.x * 4u + i] = sum[i]; }
}
