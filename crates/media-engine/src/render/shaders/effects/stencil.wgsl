// Одноцветная заливка: форма картинки остаётся, цвет пропадает.
struct Params { level: f32 }

fn pixel(color: Screen, at: Place, p: Params) -> Screen {
    return premultiplied(vec3f(p.level), color.a);
}
