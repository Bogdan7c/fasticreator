// Сила слоя эффектов: смешивает обработанную картинку с нетронутой.
struct Params {
    amount: f32,
    // Режим наложения обработанной картинки на нетронутую.
    mode: f32,
}

fn pixel(color: vec4f, untouched: texture_2d<f32>, at: Place, p: Params) -> vec4f {
    return strengthen(look(untouched, at.uv), color, p.mode, p.amount);
}
