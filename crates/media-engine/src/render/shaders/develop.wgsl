// Проявка: исходный кадр любого формата становится RGB BT.709 с альфой.
// slots[0..2] — строки перевода YUV в RGB, w — сдвиг.
// slots[3] — вид входа (0 YUV, 1 RGBA), передаточная функция, цветовой охват, четверть оборота.
// slots[4] — видимая доля поверхности (xy) и сдвиг выборки цветности (zw).
// slots[5] — число выборок по осям (xy) и размер выходного пикселя в uv (zw).
fn source_uv(uv: vec2f) -> vec2f {
    switch u32(params.slots[3].w) {
        case 1u: { return vec2f(uv.y, 1.0 - uv.x); }
        case 2u: { return vec2f(1.0) - uv; }
        case 3u: { return vec2f(1.0 - uv.y, uv.x); }
        default: { return uv; }
    }
}

fn read_source(uv: vec2f) -> vec4f {
    let position = source_uv(clamp(uv, vec2f(0.0), vec2f(1.0))) * params.slots[4].xy;
    let first = textureSampleLevel(first_input, linear_sampler, position, 0.0);
    if params.slots[3].x > 0.5 { return vec4f(first.rgb * first.a, first.a); }
    let chroma = textureSampleLevel(second_input, linear_sampler, position + params.slots[4].zw, 0.0).rg;
    let yuv = vec4f(first.r, chroma, 1.0);
    return vec4f(dot(params.slots[0], yuv), dot(params.slots[1], yuv), dot(params.slots[2], yuv), 1.0);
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

fn to_sdr(color: vec3f) -> vec3f {
    let transfer = u32(params.slots[3].y);
    let wide_gamut = params.slots[3].z > 0.5;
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

@fragment
fn develop(input: Fragment) -> @location(0) vec4f {
    // При уменьшении берём несколько точек: одна даёт рябь на мелких деталях.
    let taps = vec2u(params.slots[5].xy);
    var total = vec4f(0.0);
    for (var y = 0u; y < taps.y; y++) {
        for (var x = 0u; x < taps.x; x++) {
            let offset = (vec2f(vec2u(x, y)) + 0.5) / params.slots[5].xy - 0.5;
            total += read_source(input.uv + offset * params.slots[5].zw);
        }
    }
    let color = total / (params.slots[5].x * params.slots[5].y);
    if params.slots[3].x > 0.5 { return color; }
    return vec4f(clamp(to_sdr(color.rgb), vec3f(0.0), vec3f(1.0)), 1.0);
}
