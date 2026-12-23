// Эффект действует там, где его пускает маска: снаружи остаётся нетронутая картинка.
fn pixel(color: Grade, untouched: Grade, mask: texture_2d<f32>, at: Place) -> Grade {
    return mix(untouched, color, look(mask, at.uv).r);
}
