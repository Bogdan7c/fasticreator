// Отражение.
struct Params {
    // 1 — перевернуть по этой оси, 0 — оставить.
    axes: vec2f,
}

fn area(picture: AnyPicture, at: Place, p: Params) -> AsStored {
    return look(picture, mix(at.uv, 1.0 - at.uv, p.axes));
}
