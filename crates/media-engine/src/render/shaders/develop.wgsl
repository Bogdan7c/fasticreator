// Проявка: исходный кадр любого формата становится светом в основных цветах экрана, без верхней границы.
struct Params {
    // Строки перевода отсчётов в сигнал, w — сдвиг.
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    // Раскладка исходного кадра, см. `read_planes`.
    planes: f32,
    // Множитель непрозрачности: у 10 и 12 бит она не дотягивает до единицы сама.
    alpha_gain: f32,
    // 0 — обычный сигнал, 1 — PQ, 2 — HLG, 3 — Log.
    transfer: f32,
    // Кривая Log: множитель, сдвиг и подъём логарифма, затем сигнал, ниже которого идут тени.
    log_light: vec4f,
    // Множитель, сдвиг и степень теней.
    log_shadows: vec3f,
    quarter_turns: f32,
    // Перевод света из основных цветов файла в рабочие, по строкам.
    working_red: vec3f,
    working_green: vec3f,
    working_blue: vec3f,
    // Видимая доля поверхности.
    visible: vec2f,
    // Сдвиг выборки цветности.
    chroma_shift: vec2f,
    // Число выборок по осям.
    taps: vec2f,
}

fn pq_to_nits(signal: vec3f) -> vec3f {
    let p = pow(max(signal, vec3f(0.0)), vec3f(1.0 / 78.84375));
    return 10000.0 * pow(max(p - 0.8359375, vec3f(0.0)) / (18.8515625 - 18.6875 * p), vec3f(1.0 / 0.1593017578125));
}

fn hlg_to_nits(signal: vec3f) -> vec3f {
    let low = signal * signal / 3.0;
    let high = (exp((signal - 0.55991073) / 0.17883277) + 0.28466892) / 12.0;
    let scene = select(high, low, signal <= vec3f(0.5));
    let scene_luma = dot(scene, vec3f(0.2627, 0.6780, 0.0593));
    return HDR_PEAK_NITS * scene * pow(max(scene_luma, 1e-6), 0.2);
}

// Повторяет `LogCurve::decode` крейта `color`.
fn log_to_light(signal: vec3f, p: Params) -> vec3f {
    let light = exp(p.log_light.x * signal + p.log_light.y) - p.log_light.z;
    let bent = p.log_shadows.x * signal;
    // Прямая продолжается и ниже нуля, у степени там уже чёрный.
    let shadows = select(pow(max(bent, vec3f(0.0)), vec3f(p.log_shadows.z)), bent, p.log_shadows.z == 1.0);
    return select(shadows + p.log_shadows.y, light, signal > vec3f(p.log_light.w));
}

// Сигнал файла в свет. Обычное видео получает обратно запас яркости, который у него отнимет
// показ на экране: поэтому без правок оно не меняется.
fn to_light(signal: vec3f, p: Params, tone: Tone) -> vec3f {
    switch u32(p.transfer) {
        case 1u: { return pq_to_nits(signal) / REFERENCE_WHITE_NITS; }
        case 2u: { return hlg_to_nits(signal) / REFERENCE_WHITE_NITS; }
        case 3u: { return log_to_light(signal, p); }
        // Невозможные сочетания яркости и цветности экран всё равно обрезал бы.
        default: { return restore(decode(clamp(signal, vec3f(0.0), vec3f(1.0))), tone); }
    }
}

fn area(
    first: texture_2d<f32>, second: texture_2d<f32>, third: texture_2d<f32>, fourth: texture_2d<f32>,
    at: Place, p: Params,
) -> Light {
    // При уменьшении берём несколько точек: одна даёт рябь на мелких деталях.
    let taps = vec2u(p.taps);
    var total = vec4f(0.0);
    for (var y = 0u; y < taps.y; y++) {
        for (var x = 0u; x < taps.x; x++) {
            let offset = (vec2f(vec2u(x, y)) + 0.5) / p.taps - 0.5;
            let position = source_uv(at.uv + offset * at.texel, p.quarter_turns) * p.visible;
            let point = read_planes(first, second, third, fourth, p.planes, position, p.chroma_shift);
            let samples = vec4f(point.rgb, 1.0);
            let signal = vec3f(dot(p.red, samples), dot(p.green, samples), dot(p.blue, samples));
            // Усредняется свет, а не сигнал: иначе яркие мелочи темнеют.
            total += premultiplied(to_light(signal, p, at.tone), point.a * p.alpha_gain);
        }
    }
    let light = total / (p.taps.x * p.taps.y);
    return vec4f(dot(p.working_red, light.rgb), dot(p.working_green, light.rgb), dot(p.working_blue, light.rgb), light.a);
}
