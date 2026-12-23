// Сила слоя эффектов: смешивает обработанную картинку с нетронутой, как прозрачность клипа.
struct Params {
    amount: f32,
    // Режим наложения обработанной картинки на нетронутую.
    mode: f32,
}

fn pixel(color: Screen, untouched: Screen, at: Place, p: Params) -> Screen {
    return strengthen(untouched, color, p.mode, p.amount);
}
