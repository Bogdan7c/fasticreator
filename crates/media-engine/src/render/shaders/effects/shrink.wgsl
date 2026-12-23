// Уменьшает картинку, усредняя всё, что попало в новый пиксель.
struct Params {
    // Число выборок по каждой оси.
    taps: f32,
}

fn area(picture: LightPicture, at: Place, p: Params) -> Light {
    let taps = u32(p.taps);
    var total = vec4f(0.0);
    for (var y = 0u; y < taps; y++) {
        for (var x = 0u; x < taps; x++) {
            let offset = (vec2f(vec2u(x, y)) + 0.5) / p.taps - 0.5;
            total += look(picture, at.uv + offset * at.texel);
        }
    }
    return total / (p.taps * p.taps);
}
