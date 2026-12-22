// Сила слоя эффектов: смешивает обработанную картинку с нетронутой.
struct Params { amount: f32 }

fn pixel(color: vec4f, untouched: texture_2d<f32>, at: Place, p: Params) -> vec4f {
    return mix(look(untouched, at.uv), color, p.amount);
}
