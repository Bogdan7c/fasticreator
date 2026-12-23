// Кладёт блики на нетронутую картинку: свет складывается.
fn pixel(flare: Light, original: Light, at: Place) -> Light {
    return vec4f(original.rgb + flare.rgb, original.a);
}
