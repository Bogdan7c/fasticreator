// Проявка: исходный кадр любого формата становится RGB BT.709 с альфой.
struct Params {
    // Строки перевода YUV в RGB, w — сдвиг.
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    // 1 — на входе уже RGBA, 0 — яркость и цветность отдельными картинками.
    rgba: f32,
    // 0 — обычный сигнал, 1 — PQ, 2 — HLG.
    transfer: f32,
    // 1 — широкий охват BT.2020.
    wide_gamut: f32,
    quarter_turns: f32,
    // Видимая доля поверхности.
    visible: vec2f,
    // Сдвиг выборки цветности.
    chroma_shift: vec2f,
    // Число выборок по осям.
    taps: vec2f,
}

fn source_uv(uv: vec2f, quarter_turns: u32) -> vec2f {
    switch quarter_turns {
        case 1u: { return vec2f(uv.y, 1.0 - uv.x); }
        case 2u: { return vec2f(1.0) - uv; }
        case 3u: { return vec2f(1.0 - uv.y, uv.x); }
        default: { return uv; }
    }
}

fn read_source(first: texture_2d<f32>, second: texture_2d<f32>, uv: vec2f, p: Params) -> vec4f {
    let position = source_uv(clamp(uv, vec2f(0.0), vec2f(1.0)), u32(p.quarter_turns)) * p.visible;
    let color = look(first, position);
    if p.rgba > 0.5 { return vec4f(color.rgb * color.a, color.a); }
    let yuv = vec4f(color.r, look(second, position + p.chroma_shift).rg, 1.0);
    return vec4f(dot(p.red, yuv), dot(p.green, yuv), dot(p.blue, yuv), 1.0);
}

// Яркость белого листа по BT.2408: столько нит в HDR соответствует белому SDR.
const REFERENCE_WHITE_NITS = 203.0;
const HDR_PEAK_NITS = 1000.0;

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

// Сжимает яркость выше белого, не трогая средние тона и оттенок.
fn tone_map(linear: vec3f) -> vec3f {
    let peak = HDR_PEAK_NITS / REFERENCE_WHITE_NITS;
    let brightest = max(max(linear.r, linear.g), max(linear.b, 1e-6));
    let knee = 0.6;
    if brightest <= knee { return linear; }
    let over = (brightest - knee) / (peak - knee);
    let compressed = knee + (1.0 - knee) * (over * (1.0 + 4.0)) / (1.0 + over * 4.0);
    return linear * (min(compressed, 1.0) / brightest);
}

fn bt2020_to_709(color: vec3f) -> vec3f {
    return vec3f(
        dot(color, vec3f(1.6605, -0.5876, -0.0728)),
        dot(color, vec3f(-0.1246, 1.1329, -0.0083)),
        dot(color, vec3f(-0.0182, -0.1006, 1.1187)));
}

fn to_sdr(color: vec3f, transfer: u32, wide_gamut: bool) -> vec3f {
    if transfer == 0u && !wide_gamut { return color; }
    var linear: vec3f;
    switch transfer {
        case 1u: { linear = tone_map(pq_to_nits(color) / REFERENCE_WHITE_NITS); }
        case 2u: { linear = tone_map(hlg_to_nits(color) / REFERENCE_WHITE_NITS); }
        default: { linear = pow(max(color, vec3f(0.0)), vec3f(2.4)); }
    }
    if wide_gamut { linear = bt2020_to_709(linear); }
    return pow(clamp(linear, vec3f(0.0), vec3f(1.0)), vec3f(1.0 / 2.4));
}

fn area(first: texture_2d<f32>, second: texture_2d<f32>, at: Place, p: Params) -> vec4f {
    // При уменьшении берём несколько точек: одна даёт рябь на мелких деталях.
    let taps = vec2u(p.taps);
    var total = vec4f(0.0);
    for (var y = 0u; y < taps.y; y++) {
        for (var x = 0u; x < taps.x; x++) {
            let offset = (vec2f(vec2u(x, y)) + 0.5) / p.taps - 0.5;
            total += read_source(first, second, at.uv + offset * at.texel, p);
        }
    }
    let color = total / (p.taps.x * p.taps.y);
    if p.rgba > 0.5 { return color; }
    return vec4f(clamp(to_sdr(color.rgb, u32(p.transfer), p.wide_gamut > 0.5), vec3f(0.0), vec3f(1.0)), 1.0);
}
