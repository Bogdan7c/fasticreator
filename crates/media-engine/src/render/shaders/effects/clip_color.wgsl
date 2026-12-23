// Экспозиция и насыщенность самого клипа. Нейтральное значение обеих — 1.
struct Params { gain: f32, saturation: f32 }

fn pixel(color: Grade, at: Place, p: Params) -> Grade {
    let exposed = straight(color) * p.gain;
    return premultiplied(mix(vec3f(luminance(exposed)), exposed, p.saturation), color.a);
}
