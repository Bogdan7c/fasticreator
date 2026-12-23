// Таблица цвета, которая проявляет Log сама: свет клипа снова упаковывается в сигнал камеры.
struct Params {
    // Ступени таблицы, см. `lut.wgsl`.
    curve_points: f32,
    curve_low: vec3f,
    curve_scale: vec3f,
    cube_side: f32,
    cube_low: vec3f,
    cube_scale: vec3f,
    strength: f32,
    // Перевод света из рабочих основных цветов в цвета камеры, по строкам.
    camera_red: vec3f,
    camera_green: vec3f,
    camera_blue: vec3f,
    // Кривая Log, см. `develop.wgsl`; w — свет, ниже которого идут тени.
    log_light: vec4f,
    log_shadows: vec3f,
}

// Повторяет `LogCurve::encode` крейта `color`.
fn light_to_log(light: vec3f, p: Params) -> vec3f {
    let signal = (log(max(light + p.log_light.z, vec3f(1e-9))) - p.log_light.y) / p.log_light.x;
    let bent = light - p.log_shadows.y;
    let shadows = select(pow(max(bent, vec3f(0.0)), vec3f(1.0 / p.log_shadows.z)), bent, p.log_shadows.z == 1.0);
    return select(shadows / p.log_shadows.x, signal, light > vec3f(p.log_light.w));
}

fn pixel(color: Light, curve: texture_2d<f32>, cube: texture_2d<f32>, at: Place, p: Params) -> Screen {
    let light = straight(color);
    let camera = vec3f(dot(p.camera_red, light), dot(p.camera_green, light), dot(p.camera_blue, light));
    let bent = along_curve(curve, light_to_log(camera, p), p.curve_low, p.curve_scale, p.curve_points);
    let after = inside_cube(cube, bent, p.cube_low, p.cube_scale, p.cube_side);
    let before = straight(light_to_screen(color, at.tone));
    return premultiplied(mix(before, after, p.strength), color.a);
}
