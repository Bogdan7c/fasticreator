// Оставляет только то, что ярче белого листа бумаги.
fn pixel(color: Light, at: Place) -> Light {
    let light = straight(color);
    return premultiplied(light * smoothstep(0.6, 1.0, luminance(light)), color.a);
}
