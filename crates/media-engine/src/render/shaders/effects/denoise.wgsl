// Сглаживает шум, но не смешивает заметно разные цвета: контуры остаются резкими.
struct Params { strength: f32 }

fn area(picture: texture_2d<f32>, at: Place, p: Params) -> vec4f {
    let center = look(picture, at.uv);
    let tolerance = max(p.strength * 0.12, 1e-4);
    var total = vec4f(0.0);
    var weight_sum = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let neighbour = look(picture, at.uv + vec2f(f32(x), f32(y)) * at.texel);
            let difference = distance(neighbour.rgb, center.rgb) / tolerance;
            let weight = exp(-0.5 * difference * difference - 0.125 * f32(x * x + y * y));
            total += neighbour * weight;
            weight_sum += weight;
        }
    }
    return total / weight_sum;
}
