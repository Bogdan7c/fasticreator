// Отражение.
struct Params {
    // 1 — перевернуть по этой оси, 0 — оставить.
    axes: vec2f,
}

fn area(picture: texture_2d<f32>, at: Place, p: Params) -> vec4f {
    return look(picture, mix(at.uv, 1.0 - at.uv, p.axes));
}
