// Эффект вполсилы: сквозь него видна нетронутая картинка.
struct Params { amount: f32 }

fn pixel(color: Grade, untouched: Grade, at: Place, p: Params) -> Grade {
    return mix(untouched, color, p.amount);
}
