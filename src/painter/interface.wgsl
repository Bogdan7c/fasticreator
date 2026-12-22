// Рисует треугольники egui: вершины в точках экрана, цвет уже умножен на прозрачность.
// Смешивание идёт в обычном (гамма) пространстве, как того ждёт egui.

struct Params {
    // Размер экрана в точках egui.
    screen: vec2f,
    // 1: лёгкий шум против полос на плавных переходах цвета.
    dithering: u32,
    // 1: сглаживание текстур считаем сами, чтобы снимки проверок не зависели от драйвера.
    manual_filtering: u32,
}

var<immediate> params: Params;
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;

struct Corner {
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @builtin(position) position: vec4f,
}

// Цвет приходит одним числом: по байту на красный, зелёный, синий и прозрачность.
fn unpack_color(color: u32) -> vec4f {
    return vec4f(
        f32(color & 255u),
        f32((color >> 8u) & 255u),
        f32((color >> 16u) & 255u),
        f32((color >> 24u) & 255u),
    ) / 255.0;
}

@vertex
fn corner(
    @location(0) position: vec2f,
    @location(1) uv: vec2f,
    @location(2) color: u32,
) -> Corner {
    var out: Corner;
    out.uv = uv;
    out.color = unpack_color(color);
    out.position = vec4f(
        2.0 * position.x / params.screen.x - 1.0,
        1.0 - 2.0 * position.y / params.screen.y,
        0.0,
        1.0,
    );
    return out;
}

// Шум с ровным распределением: Jimenez 2014, "Next Generation Post-Processing".
fn noise(at: vec2f) -> f32 {
    return fract(52.9829189 * fract(0.06711056 * at.x + 0.00583715 * at.y));
}

// Взвешенная сумма четырёх соседних пикселей.
fn sample_by_hand(uv: vec2f) -> vec4f {
    let size = vec2i(textureDimensions(picture, 0));
    let at = uv * vec2f(size) - 0.5;
    let part = fract(at);
    let first = vec2i(floor(at));
    let last = size - vec2i(1, 1);
    let top_left = textureLoad(picture, clamp(first, vec2i(0, 0), last), 0);
    let top_right = textureLoad(picture, clamp(first + vec2i(1, 0), vec2i(0, 0), last), 0);
    let bottom_left = textureLoad(picture, clamp(first + vec2i(0, 1), vec2i(0, 0), last), 0);
    let bottom_right = textureLoad(picture, clamp(first + vec2i(1, 1), vec2i(0, 0), last), 0);
    return mix(
        mix(top_left, top_right, part.x),
        mix(bottom_left, bottom_right, part.x),
        part.y,
    );
}

@fragment
fn fill(in: Corner) -> @location(0) vec4f {
    // Чтение стоит до ветвления: так видеокарте известен соседний пиксель и нужный фильтр.
    var texel = textureSample(picture, picture_sampler, in.uv);
    if params.manual_filtering == 1u {
        texel = sample_by_hand(in.uv);
    }
    var color = in.color * texel;
    if params.dithering == 1u {
        // Чуть меньше одной ступени из 255: ровная заливка остаётся ровной.
        let shift = (noise(in.position.xy) - 0.5) * 0.95 / 255.0;
        color = vec4f(color.rgb + shift, color.a);
    }
    return color;
}
