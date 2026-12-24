// Общее для проходов чистого цвета.
fn eye_scale(color: vec3f, is_light: f32) -> vec3f {
    if is_light == 0.0 { return color; }
    return sign(color) * pow(abs(color), vec3f(1.0 / 2.2));
}

fn from_eye_scale(color: vec3f, is_light: f32) -> vec3f {
    if is_light == 0.0 { return color; }
    return sign(color) * pow(abs(color), vec3f(2.2));
}

// Точка половины двойного листа. Соседняя половина в неё не подмешивается.
fn sheet_uv(uv: vec2f, side: f32, sheet: vec2f) -> vec2f {
    let edge = 0.5 / vec2f(sheet.x * 0.5, sheet.y);
    let inside = clamp(uv, edge, 1.0 - edge);
    return vec2f((inside.x + side) * 0.5, inside.y);
}
