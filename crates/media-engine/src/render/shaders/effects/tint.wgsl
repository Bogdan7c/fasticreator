// Тонировка: картинка в оттенках одного цвета.
struct Params { color: vec3f, strength: f32 }

fn pixel(color: vec4f, at: Place, p: Params) -> vec4f {
    let plain = straight(color);
    return premultiplied(mix(plain, luminance(plain) * p.color, p.strength), color.a);
}
