// Кубический B-сплайн четырьмя обычными выборками: поле мельче холста, и между его точками край был бы ломаным.
fn curved(field: texture_2d<f32>, uv: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(field));
    let at = uv * size - 0.5;
    let base = floor(at);
    let part = at - base;
    let w0 = (1.0 - part) * (1.0 - part) * (1.0 - part) / 6.0;
    let w1 = (4.0 - 6.0 * part * part + 3.0 * part * part * part) / 6.0;
    let w2 = (1.0 + 3.0 * part + 3.0 * part * part - 3.0 * part * part * part) / 6.0;
    let w3 = part * part * part / 6.0;
    let low = w0 + w1;
    let high = w2 + w3;
    let first = (base - 0.5 + w1 / low) / size;
    let second = (base + 1.5 + w3 / high) / size;
    let top = mix(sampled(field, vec2f(second.x, first.y)), sampled(field, first), low.x);
    let bottom = mix(sampled(field, second), sampled(field, vec2f(first.x, second.y)), low.x);
    return mix(bottom, top, low.y);
}

fn sampled(field: texture_2d<f32>, uv: vec2f) -> vec4f { return textureSampleLevel(field, linear_sampler, uv, 0.0); }
