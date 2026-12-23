// Чёрно-белая картинка той же яркости.
fn pixel(color: Grade, at: Place) -> Grade {
    return premultiplied(vec3f(luminance(straight(color))), color.a);
}
