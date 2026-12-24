// Готовый холст на чёрном фоне: картинка для экрана либо плоскости YUV для кодера.
// slots[0]: веса яркости и сдвиг. slots[1], slots[2]: то же для Cb и Cr.
fn canvas(uv: vec2f) -> vec4f {
    return vec4f(clamp(textureSampleLevel(first_input, linear_sampler, uv, 0.0).rgb, vec3f(0.0), vec3f(1.0)), 1.0);
}
@fragment
fn screen(input: Fragment) -> @location(0) vec4f { return canvas(input.uv); }
// Без чёрного фона и без обрезки: пустое остаётся пустым.
@fragment
fn copy(input: Fragment) -> @location(0) vec4f {
    return textureSampleLevel(first_input, linear_sampler, input.uv, 0.0);
}
@fragment
fn luma_plane(input: Fragment) -> @location(0) vec4f {
    return vec4f(dot(params.slots[0], canvas(input.uv)), 0.0, 0.0, 1.0);
}
@fragment
fn chroma_plane(input: Fragment) -> @location(0) vec4f {
    let color = canvas(input.uv);
    return vec4f(dot(params.slots[1], color), dot(params.slots[2], color), 0.0, 1.0);
}
