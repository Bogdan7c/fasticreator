// Резкость: усиливает отличие пикселя от четырёх соседей.
struct Params { amount: f32 }

fn area(picture: texture_2d<f32>, at: Place, p: Params) -> vec4f {
    let center = look(picture, at.uv);
    let right = vec2f(at.texel.x, 0.0);
    let down = vec2f(0.0, at.texel.y);
    let around = (look(picture, at.uv + right) + look(picture, at.uv - right)
        + look(picture, at.uv + down) + look(picture, at.uv - down)) * 0.25;
    let color = center.rgb + (center.rgb - around.rgb) * p.amount;
    return vec4f(clamp(color, vec3f(0.0), vec3f(center.a)), center.a);
}
