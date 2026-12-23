// Тонировка: картинка в оттенках одного тёплого цвета.
struct Params { strength: f32 }

const WARM = vec3f(1.25, 1.0, 0.72);

fn pixel(color: Grade, at: Place, p: Params) -> Grade {
    let plain = straight(color);
    return premultiplied(mix(plain, luminance(plain) * WARM, p.strength), color.a);
}
