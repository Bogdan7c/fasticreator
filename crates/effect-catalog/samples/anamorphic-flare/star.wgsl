// Лучи по числу лепестков диафрагмы.
struct Params {
    shape: f32,
    blades: f32,
    soften: f32,
    roundness: f32,
}

fn area(picture: LightPicture, at: Place, p: Params) -> Light {
    let center = look(picture, at.uv);
    if p.shape != SHAPE_BLADES { return center; }
    var total = center.rgb;
    for (var blade = 0.0; blade < p.blades; blade += 1.0) {
        let angle = 6.2831853 * blade / p.blades;
        for (var step = 1.0; step <= 8.0; step += 1.0) {
            let shift = vec2f(cos(angle), sin(angle)) * step * at.texel;
            total += look(picture, at.uv + shift).rgb * 0.1 / step;
        }
    }
    let rounded = mix(total, center.rgb, p.soften * p.roundness);
    return vec4f(rounded, center.a);
}
