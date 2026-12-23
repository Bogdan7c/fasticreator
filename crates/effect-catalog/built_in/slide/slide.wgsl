// Следующий клип выталкивает нынешний.
struct Params {
    direction: f32,
}

fn heading(direction: f32) -> vec2f {
    if direction == DIRECTION_RIGHT { return vec2f(1.0, 0.0); }
    if direction == DIRECTION_UP { return vec2f(0.0, -1.0); }
    if direction == DIRECTION_DOWN { return vec2f(0.0, 1.0); }
    return vec2f(-1.0, 0.0);
}

fn area(outgoing: ScreenPicture, incoming: ScreenPicture, at: Place, p: Params) -> Screen {
    let ahead = heading(p.direction);
    let gone = look_inside(outgoing, at.uv - ahead * at.progress);
    let coming = look_inside(incoming, at.uv - ahead * (at.progress - 1.0));
    return gone + coming;
}
