// Проявка обычного видео один к одному. Его числа — уже сигнал экрана, поэтому клип без правок
// обходится без перевода в свет и обратно; эффекту, которому нужен свет, его переведёт сборка.
struct Params {
    // Строки перевода отсчётов в сигнал, w — сдвиг.
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    // Раскладка исходного кадра, см. `read_planes`.
    planes: f32,
    // Множитель непрозрачности: у 10 и 12 бит она не дотягивает до единицы сама.
    alpha_gain: f32,
    quarter_turns: f32,
    // Видимая доля поверхности.
    visible: vec2f,
    // Сдвиг выборки цветности.
    chroma_shift: vec2f,
}

fn area(
    first: texture_2d<f32>, second: texture_2d<f32>, third: texture_2d<f32>, fourth: texture_2d<f32>,
    at: Place, p: Params,
) -> Screen {
    let position = source_uv(at.uv, p.quarter_turns) * p.visible;
    let point = read_planes(first, second, third, fourth, p.planes, position, p.chroma_shift);
    let samples = vec4f(point.rgb, 1.0);
    let signal = vec3f(dot(p.red, samples), dot(p.green, samples), dot(p.blue, samples));
    return premultiplied(clamp(signal, vec3f(0.0), vec3f(1.0)), point.a * p.alpha_gain);
}
