// Вытягивает блики в горизонтальные полосы. Длина считается от ширины кадра.
struct Params {
    length: f32,
    samples: f32,
    tint: vec3f,
    center: vec2f,
    seed: f32,
}

// Каждой строке своя сила, чтобы полоса не выглядела нарисованной по линейке.
fn row_strength(row: f32, seed: f32) -> f32 {
    return 0.8 + 0.2 * sin(row * 57.0 + seed);
}

fn area(picture: LightPicture, at: Place, p: Params) -> Light {
    var total = vec3f(0.0);
    var weights = 0.0;
    for (var number = -p.samples; number <= p.samples; number += 1.0) {
        let share = number / p.samples;
        let weight = exp(-4.0 * abs(share));
        let shift = vec2f(share * p.length * 0.5, 0.0);
        total += look(picture, at.uv + shift).rgb * weight;
        weights += weight;
    }
    // Чем ближе к точке, на которую смотрят полосы, тем они ярче.
    let near = 1.0 - 0.5 * min(distance(at.uv, p.center), 1.0);
    let light = total / weights * p.tint * near * row_strength(at.uv.y, p.seed);
    return vec4f(light, look(picture, at.uv).a);
}
