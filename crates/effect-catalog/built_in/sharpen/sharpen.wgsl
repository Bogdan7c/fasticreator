// Резкость: усиливает отличие пикселя от четырёх соседей. В шкале глаза светлая и тёмная кромки
// выглядят одинаково сильными.
struct Params { strength: f32 }

fn area(picture: GradePicture, at: Place, p: Params) -> Grade {
    let center = look(picture, at.uv);
    let right = vec2f(at.texel.x, 0.0);
    let down = vec2f(0.0, at.texel.y);
    let around = (look(picture, at.uv + right) + look(picture, at.uv - right)
        + look(picture, at.uv + down) + look(picture, at.uv - down)) * 0.25;
    let color = center.rgb + (center.rgb - around.rgb) * p.strength;
    return vec4f(max(color, vec3f(0.0)), center.a);
}
