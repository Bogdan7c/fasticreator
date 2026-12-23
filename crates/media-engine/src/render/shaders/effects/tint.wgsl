// Тонировка: картинка в оттенках одного цвета.
struct Params { color: vec3f, strength: f32 }

fn pixel(color: Grade, at: Place, p: Params) -> Grade {
    let plain = straight(color);
    return premultiplied(mix(plain, luminance(plain) * p.color, p.strength), color.a);
}
