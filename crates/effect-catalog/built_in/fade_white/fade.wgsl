// Первая половина уводит картинку в цвет, вторая выводит из него следующую.
struct Params {
    color: vec3f,
}

fn pixel(outgoing: Screen, incoming: Screen, at: Place, p: Params) -> Screen {
    let is_first_half = at.progress < 0.5;
    let shown = select(incoming, outgoing, is_first_half);
    let amount = select(2.0 - at.progress * 2.0, at.progress * 2.0, is_first_half);
    return mix(shown, premultiplied(p.color, shown.a), amount);
}
