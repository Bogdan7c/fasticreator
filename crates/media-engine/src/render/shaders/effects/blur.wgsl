// Размытие вдоль одной оси. Полное размытие — два таких шага: по горизонтали и по вертикали.
struct Params {
    // Расстояние между выборками в долях картинки.
    direction: vec2f,
    // Ширина колокола и дальность, обе в шагах.
    sigma: f32,
    radius: f32,
}

fn area(picture: texture_2d<f32>, at: Place, p: Params) -> vec4f {
    let sigma = max(p.sigma, 0.01);
    let radius = i32(p.radius);
    var total = vec4f(0.0);
    var weight_sum = 0.0;
    for (var step = -radius; step <= radius; step++) {
        let weight = exp(-0.5 * f32(step * step) / (sigma * sigma));
        total += look(picture, at.uv + p.direction * f32(step)) * weight;
        weight_sum += weight;
    }
    return total / weight_sum;
}
