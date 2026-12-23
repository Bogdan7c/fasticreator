// Эффект действует там, где его пускает маска, и вполсилы, если так просили: остальное занимает
// нетронутая картинка.
struct Params { amount: f32 }

fn pixel(color: Grade, untouched: Grade, mask: texture_2d<f32>, at: Place, p: Params) -> Grade {
    return mix(untouched, color, p.amount * look(mask, at.uv).r);
}
