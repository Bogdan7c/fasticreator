struct Params { color: vec3f }

fn pixel(color: Grade, at: Place, now: Now, p: Params) -> Grade {
    let thick = smoke_look(at.uv);
    let step_ = 1.5 / vec2f(smoke_size);
    // Свет сверху слева: освещённый бок клуба светлее.
    let slope = smoke_look(at.uv + step_) - smoke_look(at.uv - step_);
    let shade = clamp(1.0 + slope * 0.35, 0.55, 1.25);
    let cover = 1.0 - exp(-thick * 1.4);
    return color * (1.0 - cover) + vec4f(p.color * shade * cover, cover);
}
