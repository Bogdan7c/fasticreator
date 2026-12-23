// Попадает ли цвет в диапазон. Числа те же, что на приборах: направление и длина на векторскопе и
// яркость на волне. Одна формула рисует и маску, и штриховку выделенного на приборе.

struct ColorRange {
    // Середина дуги в оборотах, половина её ширины, мягкость по оттенку, мягкость по остальному.
    hue: vec4f,
    // Насыщенность от и до, яркость от и до.
    limits: vec4f,
}

// Слабее этого цвет не отличить от серого: направление у него случайное, это шум матрицы.
const COLORLESS: f32 = 0.006;
const COLORED: f32 = 0.02;
const TURN: f32 = 6.283185307;

// Цветность сигнала: синяя и красная, от -0,5 до 0,5. Так цвет лежит на векторскопе.
fn chroma(color: vec3f) -> vec2f {
    let luma = dot(color, LUMA);
    return vec2f(color.b - luma, color.r - luma) / vec2f(1.8556, 1.5748);
}

// 1 внутри отрезка, а за его концами плавно до нуля.
fn within_limits(value: f32, low: f32, high: f32, softness: f32) -> f32 {
    return smoothstep(low - softness, low, value) * (1.0 - smoothstep(high, high + softness, value));
}

// Насколько сигнал экрана `color` принадлежит диапазону, от 0 до 1.
fn share_in_range(color: vec3f, range: ColorRange) -> f32 {
    let place = chroma(color);
    let strength = length(place);
    var hue = 1.0;
    // Полукруг в обе стороны — это любой оттенок, и у серого тоже.
    if range.hue.y < 0.5 {
        let away = abs(fract(atan2(place.y, place.x) / TURN - range.hue.x + 0.5) - 0.5);
        hue = 1.0 - smoothstep(range.hue.y, range.hue.y + range.hue.z, away);
        hue *= smoothstep(COLORLESS, COLORED, strength);
    }
    // Окружность векторскопа — половина размаха цветности.
    return hue
        * within_limits(strength * 2.0, range.limits.x, range.limits.y, range.hue.w)
        * within_limits(dot(color, LUMA), range.limits.z, range.limits.w, range.hue.w);
}
