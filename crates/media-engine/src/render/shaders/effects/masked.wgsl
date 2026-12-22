// Эффект действует там, где его пускает маска: снаружи остаётся нетронутая картинка.
struct Params {
    amount: f32,
    // Режим наложения обработанной картинки на нетронутую.
    mode: f32,
}

fn pixel(color: vec4f, untouched: texture_2d<f32>, mask: texture_2d<f32>, at: Place, p: Params) -> vec4f {
    return strengthen(look(untouched, at.uv), color, p.mode, p.amount * look(mask, at.uv).r);
}
