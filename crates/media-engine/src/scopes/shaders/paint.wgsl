// Рисует прибор по счётчикам. Цвет умножен на непрозрачность, как ждёт интерфейс.
@group(0) @binding(0) var<storage, read> bins: array<u32>;
// Счётчики второго следа: того же кадра до правки, а на векторскопе — образца.
@group(0) @binding(1) var<storage, read> before: array<u32>;
@group(0) @binding(2) var<storage, read_write> result: array<u32>;

struct Params {
    size: vec2u,
    kind: u32,
    columns: u32,
    // Во сколько раз растянута середина векторскопа.
    zoom: f32,
    // 1 — провести пунктир по второму следу.
    has_before: u32,
    // Сколько точек посчитали бы без ограничения.
    whole: f32,
    // Чернила красного, зелёного и синего следа.
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    dashes: vec4f,
}
var<immediate> params: Params;

const WAVEFORM = 0u;
const PARADE = 1u;
const VECTORSCOPE = 2u;

// Сколько точек кадра посчитано.
fn points() -> f32 {
    return max(f32(bins[TOTALS + 2u]), 1.0);
}

fn ink(plane: u32) -> vec3f {
    if plane == 0u { return params.red.rgb; }
    if plane == 1u { return params.green.rgb; }
    return params.blue.rgb;
}

// Меньше этого следа не бывает, в счётчиках: у восьмибитного кадра есть пропущенные ступени.
const SOFTNESS = 1.6;

// Среднее число точек в прямоугольнике счётчиков вокруг `at`. На крупном приборе след сглажен,
// на мелком ни одна строка не пропадает.
fn average(first: u32, row: u32, limits: vec2u, at: vec2f, step: vec2f) -> f32 {
    let half_step = max(step, vec2f(SOFTNESS)) * 0.5;
    let low = max(at - half_step, vec2f(0.0));
    let high = min(at + half_step, vec2f(limits));
    var sum = 0.0;
    for (var y = u32(low.y); f32(y) < high.y; y++) {
        let height = min(high.y, f32(y) + 1.0) - max(low.y, f32(y));
        for (var x = u32(low.x); f32(x) < high.x; x++) {
            let width = min(high.x, f32(x) + 1.0) - max(low.x, f32(x));
            sum += f32(bins[first + y * row + x]) * width * height;
        }
    }
    return sum / (4.0 * half_step.x * half_step.y);
}

// `across` и `up` — место на приборе от 0 до 1.
fn wave(plane: u32, across: f32, up: f32, width: f32) -> f32 {
    let at = vec2f(up * f32(LEVELS), across * f32(params.columns));
    let step = vec2f(f32(LEVELS) / f32(params.size.y), f32(params.columns) / width);
    let first = wave_bin(plane, 0u, 0u);
    let count = average(first, LEVELS, vec2u(LEVELS, params.columns), at, step);
    // От всего кадра: под маленькой маской след иначе залило бы белым.
    let expected = params.whole / f32(params.columns * LEVELS);
    // Плотность растёт медленно: видны и одинокая точка, и ровное небо.
    return 1.0 - exp(-0.35 * pow(count / expected, 0.6));
}

fn vectorscope(at: vec2f) -> vec4f {
    let size = vec2f(params.size);
    let side = min(size.x, size.y);
    // От -0.5 до 0.5 вверх и вправо.
    let tint = (at - size * 0.5) / side * vec2f(1.0, -1.0) / params.zoom;
    if any(abs(tint) > vec2f(0.5)) { return vec4f(0.0); }
    let levels = f32(LEVELS);
    let step = vec2f(TINT_STEPS / side / params.zoom);
    let count = average(VECTOR, LEVELS, vec2u(LEVELS), (tint + 0.5) * TINT_STEPS + 0.5, step);
    let expected = points() / (levels * levels);
    let strength = 1.0 - exp(-0.3 * pow(count / expected, 0.5));
    // След окрашен тем цветом, который он означает.
    let luma = 0.62;
    let red = luma + 1.5748 * tint.y * 1.4;
    let blue = luma + 1.8556 * tint.x * 1.4;
    let green = (luma - LUMA.r * red - LUMA.b * blue) / LUMA.g;
    return vec4f(clamp(vec3f(red, green, blue), vec3f(0.0), vec3f(1.0)) * strength, strength);
}

// Настолько сглажен след образца, в счётчиках: контур обводит цвета, а не отдельные точки.
const SAMPLE_BLUR = 5.0;
// Плотность следа образца, по которой идёт контур, в долях средней.
const SAMPLE_EDGE = 0.35;

// Плотность следа образца в месте `at` счётчиков.
fn sample_density(at: vec2f) -> f32 {
    let low = max(at - SAMPLE_BLUR, vec2f(0.0));
    let high = min(at + SAMPLE_BLUR, vec2f(f32(LEVELS)));
    var sum = 0.0;
    for (var y = u32(low.y); f32(y) < high.y; y++) {
        for (var x = u32(low.x); f32(x) < high.x; x++) {
            let away = length(vec2f(f32(x), f32(y)) + 0.5 - at) / SAMPLE_BLUR;
            sum += f32(before[VECTOR + y * LEVELS + x]) * max(1.0 - away, 0.0);
        }
    }
    let counted = max(f32(before[TOTALS + 2u]), 1.0);
    // Объём конуса, которым сглажен след.
    let weight = 3.14159 * SAMPLE_BLUR * SAMPLE_BLUR / 3.0;
    return sum / weight * f32(LEVELS * LEVELS) / counted;
}

// Контур следа образца на векторскопе.
fn sample_outline(at: vec2f) -> f32 {
    let size = vec2f(params.size);
    let side = min(size.x, size.y);
    let place = (at - size * 0.5) * vec2f(1.0, -1.0);
    let tint = place / side / params.zoom;
    if any(abs(tint) > vec2f(0.5)) { return 0.0; }
    // Пунктир идёт по кругу: иначе он пропадал бы там, где контур совпал с его направлением.
    if (atan2(place.y, place.x) + 3.2) * side * 0.2 % DASH_STEP > DASH { return 0.0; }
    let step = TINT_STEPS / side / params.zoom;
    let bin = (tint + 0.5) * TINT_STEPS + 0.5;
    // Логарифм: у края следа плотность падает во много раз, и линия стала бы то толще, то тоньше.
    let here = log2(sample_density(bin) + 0.01);
    let right = log2(sample_density(bin + vec2f(step, 0.0)) + 0.01);
    let above = log2(sample_density(bin + vec2f(0.0, step)) + 0.01);
    let slope = length(vec2f(right, above) - here);
    if slope == 0.0 { return 0.0; }
    return clamp(1.4 - abs(here - log2(SAMPLE_EDGE)) / slope, 0.0, 1.0);
}

fn histogram(plane: u32, across: f32, up: f32) -> f32 {
    let place = clamp(across * f32(LEVELS) - 0.5, 0.0, f32(LEVELS - 1u));
    let left = u32(place);
    let right = min(left + 1u, LEVELS - 1u);
    let first = HISTOGRAM + plane * LEVELS;
    let count = mix(f32(bins[first + left]), f32(bins[first + right]), fract(place));
    // Высота считается от всего кадра, а не от самого высокого столбца: при проигрывании
    // график не прыгает.
    let height = sqrt(count * f32(LEVELS) / points() / 8.0);
    let edge = 1.0 / f32(params.size.y);
    return smoothstep(-edge, edge, height - up) * 0.45;
}

// Длина чёрточки и шаг пунктира в точках прибора.
const DASH = 5.0;
const DASH_STEP = 9.0;
// Столько столбцов в обе стороны сглаживают края следа: иначе линия дрожала бы от шума.
const EDGE_BLUR = 3;

// Край следа до правки в столбце `across`: 0 — нижний, 1 — верхний.
fn edge(plane: u32, across: f32, side: u32) -> f32 {
    let middle = i32(across * f32(params.columns));
    var sum = 0.0;
    var found = 0.0;
    for (var step = -EDGE_BLUR; step <= EDGE_BLUR; step++) {
        let column = middle + step;
        if column < 0 || column >= i32(params.columns) { continue; }
        let level = bitcast<f32>(before[edge_place(plane, u32(column)) + side]);
        if level == NO_EDGE { continue; }
        sum += level;
        found += 1.0;
    }
    return select(sum / found, NO_EDGE, found == 0.0);
}

fn histogram_height(plane: u32, across: f32) -> f32 {
    let place = clamp(across * f32(LEVELS), 0.0, f32(LEVELS - 1u));
    let first = HISTOGRAM + plane * LEVELS;
    let left = u32(max(place - 2.0, 0.0));
    let right = min(u32(place) + 2u, LEVELS - 1u);
    var sum = 0.0;
    for (var level = left; level <= right; level++) { sum += f32(before[first + level]); }
    let counted = max(f32(before[TOTALS + 2u]), 1.0);
    let count = sum / f32(right - left + 1u);
    return min(sqrt(count * f32(LEVELS) / counted / 8.0), 1.0);
}

// Насколько точка лежит на линии. `ahead` — высота линии через одну точку вправо.
fn on_line(height: f32, ahead: f32, up: f32) -> f32 {
    if height < 0.0 || ahead < 0.0 { return 0.0; }
    let tall = f32(params.size.y);
    let slope = (ahead - height) * tall;
    let away = abs(up - height) * tall / sqrt(1.0 + slope * slope);
    return clamp(1.4 - away, 0.0, 1.0);
}

// Пунктир по следу до правки. `width` — ширина графика в точках.
fn dashes(plane: u32, across: f32, up: f32, width: f32, x: f32) -> f32 {
    if x % DASH_STEP > DASH { return 0.0; }
    let ahead = across + 1.0 / width;
    if params.kind != WAVEFORM && params.kind != PARADE {
        return on_line(histogram_height(plane, across), histogram_height(plane, ahead), up);
    }
    let low = on_line(edge(plane, across, 0u), edge(plane, ahead, 0u), up);
    let high = on_line(edge(plane, across, 1u), edge(plane, ahead, 1u), up);
    return max(low, high);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= params.size) { return; }
    let at = vec2f(id.xy) + 0.5;
    let place = at / vec2f(params.size);
    let up = 1.0 - place.y;
    let has_dashes = params.has_before == 1u;
    // Яркость: у волны и гистограммы пунктир один на все цвета.
    let luma = 3u;
    var dash = 0.0;
    var color = vec4f(0.0);
    if params.kind == VECTORSCOPE {
        color = vectorscope(at);
        if has_dashes { dash = sample_outline(at); }
    } else if params.kind == PARADE {
        let part = place.x * 3.0;
        let plane = min(u32(part), 2u);
        let across = (fract(part) - PARADE_MARGIN) / (1.0 - 2.0 * PARADE_MARGIN);
        if across >= 0.0 && across <= 1.0 {
            let strength = wave(plane, across, up, f32(params.size.x) / 3.0);
            color = vec4f(ink(plane) * strength, strength);
            if has_dashes {
                dash = dashes(plane, across, up, f32(params.size.x) / 3.0, at.x);
            }
        }
    } else {
        for (var plane = 0u; plane < 3u; plane++) {
            var strength = 0.0;
            if params.kind == WAVEFORM {
                strength = wave(plane, place.x, up, f32(params.size.x));
            } else {
                strength = histogram(plane, place.x, up);
            }
            color += vec4f(ink(plane) * strength, 0.0);
            color.a = max(color.a, strength);
        }
        color = min(color, vec4f(1.0));
        if has_dashes {
            dash = dashes(luma, place.x, up, f32(params.size.x), at.x);
        }
    }
    color = mix(color, vec4f(params.dashes.rgb, 1.0), dash);
    result[id.y * params.size.x + id.x] = pack4x8unorm(color);
}
