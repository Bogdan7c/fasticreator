// Таблица цвета для готовой картинки: принимает и отдаёт сигнал экрана.
struct Params {
    // Кривая: число точек (ноль — её нет), начало входного отрезка и множитель до 0..1.
    curve_points: f32,
    curve_low: vec3f,
    curve_scale: vec3f,
    // То же у куба: число точек по одной оси.
    cube_side: f32,
    cube_low: vec3f,
    cube_scale: vec3f,
    // Сколько от ответа таблицы попадает в картинку.
    strength: f32,
}

fn pixel(color: Screen, curve: texture_2d<f32>, cube: texture_2d<f32>, at: Place, p: Params) -> Screen {
    let before = straight(color);
    let bent = along_curve(curve, before, p.curve_low, p.curve_scale, p.curve_points);
    let after = inside_cube(cube, bent, p.cube_low, p.cube_scale, p.cube_side);
    return premultiplied(mix(before, after, p.strength), color.a);
}
