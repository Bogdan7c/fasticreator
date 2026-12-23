// Размытие вдоль одной оси. Смешивается свет, как в объективе: огни дают яркие пятна. Полное размытие — два таких шага: по горизонтали и по вертикали.
struct Params {
    // Расстояние до соседнего пикселя вдоль оси в долях картинки.
    direction: vec2f,
    // Ширина колокола и дальность, обе в пикселях.
    sigma: f32,
    radius: f32,
}

fn bell(distance: f32, sigma: f32) -> f32 {
    return exp(-0.5 * distance * distance / (sigma * sigma));
}

fn area(picture: LightPicture, at: Place, p: Params) -> Light {
    let sigma = max(p.sigma, 0.01);
    var total = look(picture, at.uv);
    var weight_sum = 1.0;
    // Выборка между двумя пикселями отдаёт их смесь, поэтому за раз читаются оба.
    for (var near = 1.0; near <= p.radius; near += 2.0) {
        let near_weight = bell(near, sigma);
        let far_weight = select(0.0, bell(near + 1.0, sigma), near + 1.0 <= p.radius);
        let weight = near_weight + far_weight;
        let shift = p.direction * (near + far_weight / max(weight, 1e-20));
        total += (look(picture, at.uv + shift) + look(picture, at.uv - shift)) * weight;
        weight_sum += 2.0 * weight;
    }
    return total / weight_sum;
}
