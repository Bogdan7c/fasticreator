// Цветокоррекция. Нейтральные значения: gain, contrast и saturation — 1, остальные — 0.
struct Params {
    gain: f32,
    contrast: f32,
    saturation: f32,
    temperature: f32,
    highlights: f32,
    shadows: f32,
    tint: f32,
}

fn adjust(source: vec3f, p: Params) -> vec3f {
    var color = source * p.gain;
    color *= vec3f(1.0 + 0.25 * p.temperature, 1.0, 1.0 - 0.25 * p.temperature);
    color *= vec3f(1.0 + 0.1 * p.tint, 1.0 - 0.1 * p.tint, 1.0 + 0.1 * p.tint);
    let luma = clamp(luminance(color), 0.0, 1.0);
    let shadows = (1.0 - smoothstep(0.0, 0.6, luma)) * p.shadows * 0.35;
    let highlights = smoothstep(0.4, 1.0, luma) * p.highlights * 0.35;
    color = color + color * (highlights + shadows) + vec3f(shadows * 0.1);
    color = (color - 0.5) * p.contrast + 0.5;
    return mix(vec3f(luminance(color)), color, p.saturation);
}

// Ничего не обрезает: ушедшее за белое или чёрное вернёт следующая правка.
fn pixel(color: Grade, at: Place, p: Params) -> Grade {
    return premultiplied(adjust(straight(color), p), color.a);
}
