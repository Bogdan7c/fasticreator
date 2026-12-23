// Сила слоя эффектов, ограниченного маской.
struct Params {
    amount: f32,
    // Режим наложения обработанной картинки на нетронутую.
    mode: f32,
}

fn pixel(color: Screen, untouched: Screen, mask: texture_2d<f32>, at: Place, p: Params) -> Screen {
    return strengthen(untouched, color, p.mode, p.amount * look(mask, at.uv).r);
}
