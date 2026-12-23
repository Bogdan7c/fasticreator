// Цвет по яркости. Всё, что ярче белого, получает последний цвет.
struct Params {
    colors: Gradient,
}

fn pixel(color: Grade, at: Place, p: Params) -> Grade {
    let shade = luminance(straight(color));
    return premultiplied(gradient_at(p.colors, shade).rgb, color.a);
}
