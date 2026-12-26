// Насколько точка близка к источнику: единица — середина, ноль — вне его.
fn source_at(uv: vec2f, from_: vec2f, width: f32, aspect: f32) -> f32 {
    let away = length((uv - from_) * vec2f(aspect, 1.0)) / max(width, 1e-4) * 2.0;
    return 1.0 - smoothstep(0.35, 1.0, away);
}
