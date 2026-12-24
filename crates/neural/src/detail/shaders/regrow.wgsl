// Большая картинка из маленькой. Каналы поделены на четыре части, и сеть для каждой новой точки говорит, откуда взять
// каждую часть. Потом каналы складываются в цвет.
fn channel(place: vec2u, at: u32) -> f32 {
    return offsets[offsets_start + (place.y * WIDTH + place.x) * OFFSETS + at];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let large = vec2u(id.x % (WIDTH * SCALE), id.x / (WIDTH * SCALE));
    let small = large / SCALE;
    let part = large % SCALE;
    let last = vec2f(f32(WIDTH), f32(HEIGHT)) - 1.0;
    // Где новая точка стоит внутри старой.
    let inside = (vec2f(part) - (f32(SCALE) - 1.0) / 2.0) / f32(SCALE);
    var color = shift[0];
    for (var group = 0u; group < GROUPS; group++) {
        let at = (group * SCALE + part.y) * SCALE + part.x;
        let moved = vec2f(channel(small, at), channel(small, at + OFFSETS / 2u)) * 0.5;
        let place = clamp(vec2f(small) + inside + moved, vec2f(0.0), last);
        let low = vec2u(place);
        let high = min(low + 1u, vec2u(last));
        let past = place - vec2f(low);
        for (var quad = 0u; quad < QUADS; quad++) {
            let k = group * QUADS + quad;
            let numbers = mix(
                mix(seen(low, k), seen(vec2u(high.x, low.y), k), past.x),
                mix(seen(vec2u(low.x, high.y), k), seen(high, k), past.x), past.y);
            color += mat4x4f(weight[k * 4u], weight[k * 4u + 1u], weight[k * 4u + 2u], weight[k * 4u + 3u]) * numbers;
        }
    }
    for (var lane = 0u; lane < 4u; lane++) { result[result_start + id.x * 4u + lane] = color[lane]; }
}

fn seen(place: vec2u, quad: u32) -> vec4f {
    return source[source_start + (place.y * WIDTH + place.x) * GROUPS * QUADS + quad];
}
