// Проявка: исходный кадр любого формата становится светом в основных цветах экрана, без верхней границы.
struct Params {
    // Строки перевода YUV в RGB, w — сдвиг.
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    // 1 — на входе уже RGBA, 0 — яркость и цветность отдельными картинками.
    rgba: f32,
    // 0 — обычный сигнал, 1 — PQ, 2 — HLG.
    transfer: f32,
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

fn read_source(first: texture_2d<f32>, second: texture_2d<f32>, uv: vec2f, p: Params) -> vec4f {
    let position = source_uv(uv, p.quarter_turns) * p.visible;
    if p.rgba > 0.5 { return look(first, position); }
    let yuv = vec4f(look(first, position).r, look(second, position + p.chroma_shift).rg, 1.0);
    return vec4f(dot(p.red, yuv), dot(p.green, yuv), dot(p.blue, yuv), 1.0);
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

// Сигнал файла в свет. Обычное видео получает обратно запас яркости, который у него отнимет
// показ на экране: поэтому без правок оно не меняется.
fn to_light(signal: vec3f, transfer: u32, tone: Tone) -> vec3f {
    switch transfer {
        case 1u: { return pq_to_nits(signal) / REFERENCE_WHITE_NITS; }
        case 2u: { return hlg_to_nits(signal) / REFERENCE_WHITE_NITS; }
        // Невозможные сочетания яркости и цветности экран всё равно обрезал бы.
        default: { return restore(decode(clamp(signal, vec3f(0.0), vec3f(1.0))), tone); }
    }
}

fn area(first: texture_2d<f32>, second: texture_2d<f32>, at: Place, p: Params) -> Light {
    // При уменьшении берём несколько точек: одна даёт рябь на мелких деталях.
    let taps = vec2u(p.taps);
    var total = vec4f(0.0);
    for (var y = 0u; y < taps.y; y++) {
        for (var x = 0u; x < taps.x; x++) {
            let offset = (vec2f(vec2u(x, y)) + 0.5) / p.taps - 0.5;
            let point = read_source(first, second, at.uv + offset * at.texel, p);
            // Усредняется свет, а не сигнал: иначе яркие мелочи темнеют.
            total += premultiplied(to_light(point.rgb, u32(p.transfer), at.tone), point.a);
        }
    }
    let light = total / (p.taps.x * p.taps.y);
    return vec4f(dot(p.working_red, light.rgb), dot(p.working_green, light.rgb), dot(p.working_blue, light.rgb), light.a);
}
