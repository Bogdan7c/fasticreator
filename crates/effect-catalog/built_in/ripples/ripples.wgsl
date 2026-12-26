// Рябь на плитке библиотеки: круги от двух капель по готовой формуле, без расчёта.
struct Params {
    // Насколько волны сдвигают картинку, доля.
    strength: f32,
}

// Склон кругов, которые расходятся от точки `from_`.
fn rings(uv: vec2f, from_: vec2f, time: f32) -> vec2f {
    let away = uv - from_;
    let far = max(length(away), 1e-4);
    let front = time * 0.35;
    let wave = sin((far - front) * 60.0) * exp(-abs(far - front * 0.7) * 6.0) * smoothstep(front + 0.05, front, far);
    return away / far * wave;
}

fn area(picture: GradePicture, at: Place, p: Params) -> Grade {
    let time = fract(at.time * 0.5) * 2.0;
    let slope = rings(at.uv, vec2f(0.38, 0.45), time) + rings(at.uv, vec2f(0.72, 0.62), fract(at.time * 0.5 + 0.5) * 2.0);
    let own = look(picture, clamp(at.uv + slope * 0.015 * p.strength, vec2f(0.0), vec2f(1.0)));
    return Grade(own.rgb * (1.0 - dot(slope, vec2f(-0.6, -0.8)) * 0.25 * p.strength), own.a);
}
