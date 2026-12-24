fn PICTURE_at(place: vec2f) -> vec4f {
    let last = vec2f(f32(WIDTH), f32(HEIGHT)) - 1.0;
    let near = clamp(place, vec2f(0.0), last);
    let low = vec2u(near);
    let high = min(low + 1u, vec2u(WIDTH, HEIGHT) - 1u);
    let past = near - vec2f(low);
    let start = PICTURE_start;
    return mix(
        mix(PICTURE[start + low.y * WIDTH + low.x], PICTURE[start + low.y * WIDTH + high.x], past.x),
        mix(PICTURE[start + high.y * WIDTH + low.x], PICTURE[start + high.y * WIDTH + high.x], past.x),
        past.y);
}
