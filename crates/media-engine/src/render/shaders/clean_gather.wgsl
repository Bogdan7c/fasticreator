// Из картинки берётся только то, что точно предмет, и то, что точно фон. Ответ — двойной лист: слева цвет предмета,
// справа цвет фона, оба умножены на вес, а вес лежит в четвёртом числе.
struct Params {
    // Один — цвет надо перевести в шкалу, близкую к глазу: в ней сеть и училась разбирать полупрозрачность.
    is_light: f32,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var object: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> params: Params;

// Ниже этой доли точке верят едва-едва: только если рядом нет ничего лучше.
const DOUBTFUL = 0.93;
const SURE = 0.995;
const LAST_RESORT = 1e-3;

fn weight_of(share: f32) -> f32 {
    let far = share * share * share * share;
    return smoothstep(DOUBTFUL, SURE, share) + LAST_RESORT * far;
}

@fragment
fn clean_gather(input: Fragment) -> @location(0) vec4f {
    let is_ground = input.uv.x >= 0.5;
    let uv = vec2f(fract(input.uv.x * 2.0), input.uv.y);
    let point = 1.0 / vec2f(textureDimensions(picture));
    var sum = vec4f(0.0);
    for (var y = 0; y < 2; y++) {
        for (var x = 0; x < 2; x++) {
            let at = uv + (vec2f(vec2i(x, y)) - 0.5) * point;
            let share = look(object, at).r;
            let weight = weight_of(select(share, 1.0 - share, is_ground));
            let color = eye_scale(look(picture, at).rgb, params.is_light);
            sum += vec4f(color * weight, weight) / 4.0;
        }
    }
    return sum;
}
