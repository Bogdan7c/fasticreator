// Картинка вдвое меньше: в каждом канале остаётся наибольшее из четырёх чисел.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let quad = id.x % CHANNELS;
    let place = id.x / CHANNELS;
    let row = place / WIDTH * 2u * WIDTH * 2u;
    let first = source_start + (row + place % WIDTH * 2u) * CHANNELS + quad;
    let below = first + WIDTH * 2u * CHANNELS;
    let upper = max(source[first], source[first + CHANNELS]);
    let lower = max(source[below], source[below + CHANNELS]);
    let found = max(upper, lower);
    for (var i = 0u; i < 4u; i++) {
        result[result_start + id.x * 4u + i] = found[i];
    }
}
