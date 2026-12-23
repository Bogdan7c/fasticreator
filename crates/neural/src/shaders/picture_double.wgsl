// Картинка вдвое больше плюс та, что рядом. Каждая точка становится четырьмя.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let quad = id.x % CHANNELS;
    let place = id.x / CHANNELS;
    let at = vec2u(place % (WIDTH * 2u), place / (WIDTH * 2u));
    let small = at.y / 2u * WIDTH + at.x / 2u;
    var part = quad;
    // Наборы каналов идут по строкам: левый верхний, правый верхний и так далее.
    if IS_PACKED { part += (at.y % 2u * 2u + at.x % 2u) * CHANNELS; }
    let sum = source[source_start + small * PACKED + part] + beside[beside_start + id.x];
    for (var i = 0u; i < 4u; i++) {
        result[result_start + id.x * 4u + i] = activate(sum[i]);
    }
}
