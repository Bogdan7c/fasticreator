// Сглаживает шум, но не смешивает заметно разные цвета: контуры остаются резкими. Похожесть
// цветов — такая, какой её видно на экране, а усредняется свет.
struct Params { strength: f32 }

fn area(picture: LightPicture, at: Place, p: Params) -> Light {
    let center = light_to_screen(look(picture, at.uv), at.tone);
    let tolerance = max(p.strength * 0.12, 1e-4);
    var total = vec4f(0.0);
    var weight_sum = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let neighbour = look(picture, at.uv + vec2f(f32(x), f32(y)) * at.texel);
            let difference = distance(light_to_screen(neighbour, at.tone).rgb, center.rgb) / tolerance;
            let weight = exp(-0.5 * difference * difference - 0.125 * f32(x * x + y * y));
            total += neighbour * weight;
            weight_sum += weight;
        }
    }
    return total / weight_sum;
}
