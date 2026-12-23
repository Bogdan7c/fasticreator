// Наезд на картинку, из которой появляется следующая.
struct Params {
    zoom: f32,
}

fn area(outgoing: ScreenPicture, incoming: ScreenPicture, at: Place, p: Params) -> Screen {
    let closer = look_inside(outgoing, (at.uv - 0.5) / (1.0 + p.zoom * at.progress) + 0.5);
    return mix(closer, look(incoming, at.uv), smoothstep(0.3, 1.0, at.progress));
}
