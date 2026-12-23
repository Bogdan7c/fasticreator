// Средний цвет маленького квадрата вокруг точки: одна точка дрожала бы вместе с шумом.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> result: array<f32, 4>;

struct Params {
    at: vec2f,
    radius: i32,
}
var<immediate> params: Params;

@compute @workgroup_size(1)
fn main() {
    let last = vec2i(textureDimensions(picture)) - 1;
    let center = vec2i(params.at * vec2f(last) + 0.5);
    var sum = vec4f(0.0);
    for (var y = -params.radius; y <= params.radius; y++) {
        for (var x = -params.radius; x <= params.radius; x++) {
            let at = center + vec2i(x, y);
            if any(at < vec2i(0)) || any(at > last) { continue; }
            sum += vec4f(textureLoad(picture, at, 0).rgb, 1.0);
        }
    }
    for (var channel = 0u; channel < 3u; channel++) {
        result[channel] = sum[channel] / max(sum.a, 1.0);
    }
    result[3] = sum.a;
}
