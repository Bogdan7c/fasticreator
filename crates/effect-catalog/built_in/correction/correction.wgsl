// Правка цвета. Инструменты работают в том порядке, в каком стоят их вкладки: круги с балансом и
// контрастом, кривые, кривые по оттенку, диапазоны, сетка цвета.
// Яркость меряется ступенями: ступень — это вдвое больше света.
struct Params {
    exposure: f32,
    contrast: f32,
    temperature: f32,
    tint: f32,
    saturation: f32,
    // Круги: к синему, к красному, ступени яркости.
    whole: vec3f,
    shadows: vec3f,
    midtones: vec3f,
    highlights: vec3f,
    // Где кончаются тени и начинаются света, в ступенях от среднего серого.
    borders: vec2f,

    // Кривые в шкале глаза: общая, только яркость и по каналам.
    master: Curve,
    luma: Curve,
    red: Curve,
    green: Curve,
    blue: Curve,

    // Кривые по оттенку, яркости и насыщенности. Ноль — цвет не меняется.
    hue_turn: Curve,
    hue_saturation: Curve,
    hue_brightness: Curve,
    tone_saturation: Curve,
    vivid_saturation: Curve,

    // Диапазоны: середина на круге оттенков, затем оттенок, насыщенность и яркость.
    range_red: vec4f,
    range_skin: vec4f,
    range_yellow: vec4f,
    range_green: vec4f,
    range_cyan: vec4f,
    range_blue: vec4f,
    range_magenta: vec4f,

    warper: Grid,
}

const MIDDLE_GRAY = 0.18;
// Темнее этого яркость в ступенях не считается: у чёрного их бесконечно много.
const DARKEST = 1e-5;
// Настолько в обе стороны от границы одна зона переходит в другую, в ступенях.
const SOFTNESS = 1.5;
// Сколько ступеней даёт край круга на единицу цветности.
const WHEEL_STRENGTH = 0.6;

// На какую долю круга поворачивает оттенок край его кривой и край ползунка диапазона.
const CURVE_TURN = 1.0 / 6.0;
const RANGE_TURN = 1.0 / 8.0;
// Сколько ступеней даёт край кривой «оттенок — яркость» и ползунка яркости диапазона.
const HUE_STOPS = 2.0;
const RANGE_STOPS = 1.5;
// Правый край оси насыщенности: таков в Oklab чистый красный экрана.
const VIVID = 0.42;
// С этой насыщенности у цвета есть оттенок. У почти серого он случаен, и правка яркости по нему
// раскрасила бы шум.
const COLORLESS = 0.01;
const COLORED = 0.06;
// Сильнее этого кривая яркости цвет не умножает: дальше она добавляет серое, иначе шум в чёрном
// стал бы цветным.
const MOST_GAIN = 6.0;

// Колбочки глаза (CAT16): в них белое меняет оттенок так же, как при другом освещении.
const TO_CONES = mat3x3f(
    vec3f(0.302745, 0.153784, 0.027976),
    vec3f(0.602344, 0.777333, 0.147873),
    vec3f(0.070447, 0.085367, 0.909137),
);
const FROM_CONES = mat3x3f(
    vec3f(5.447028, -1.078469, 0.007796),
    vec3f(-4.215835, 2.144549, -0.219084),
    vec3f(-0.026217, -0.117802, 1.119912),
);
// Усиление колбочек в ступенях на полный ход ручки. Температура идёт по линии дневного света,
// ±60 майред: от 6500 К это 4700 К или 10700 К. Оттенок — поперёк неё, на 0,02 Duv.
const WARMER = vec3f(0.034, -0.027, -0.48);
const MORE_MAGENTA = vec3f(0.052, -0.027, 0.257);

// Во сколько раз меняется каждый канал, чтобы цвет ушёл в сторону, куда потянули круг.
// Яркость серого при этом прежняя.
fn pull(wheel: vec2f) -> vec3f {
    let red = 1.5748 * wheel.y;
    let blue = 1.8556 * wheel.x;
    return WHEEL_STRENGTH * vec3f(red, -(LUMA.r * red + LUMA.b * blue) / LUMA.g, blue);
}

fn balanced(color: vec3f, temperature: f32, tint: f32) -> vec3f {
    if temperature == 0.0 && tint == 0.0 { return color; }
    let gain = exp2(WARMER * temperature + MORE_MAGENTA * tint);
    // Делим на яркость нового белого: баланс не должен делать картинку светлее.
    let white = FROM_CONES * (gain * (TO_CONES * vec3f(1.0)));
    return FROM_CONES * (gain * (TO_CONES * color)) / luminance(white);
}

// Раздвигает яркости вокруг среднего серого. Знак сохраняется: отрицательный канал — это цвет
// вне охвата экрана.
fn contrasted(color: vec3f, contrast: f32) -> vec3f {
    if contrast == 0.0 { return color; }
    return MIDDLE_GRAY * sign(color) * pow(abs(color) / MIDDLE_GRAY, vec3f(exp2(contrast)));
}

fn stops_of(color: vec3f) -> f32 {
    return log2(max(luminance(color), DARKEST) / MIDDLE_GRAY);
}

// Доля следующей зоны: 0 — ещё ниже границы, 1 — уже выше.
fn above(border: f32, softness: f32, stops: f32) -> f32 {
    return smoothstep(border - softness, border + softness, stops);
}

// Насколько мягкой обязана быть граница, если за ней темнее на `drop` ступеней: при резкой
// светлое место стало бы темнее соседнего тёмного.
fn safe_softness(drop: f32) -> f32 { return max(SOFTNESS, 1.5 * drop); }

fn zoned(color: vec3f, p: Params) -> vec3f {
    let stops = stops_of(color);
    let past_shadows = above(p.borders.x, SOFTNESS, stops);
    let in_highlights = above(p.borders.y, SOFTNESS, stops);
    let tint = pull(p.whole.xy)
        + pull(p.shadows.xy) * (1.0 - past_shadows)
        + pull(p.midtones.xy) * (past_shadows - in_highlights)
        + pull(p.highlights.xy) * in_highlights;
    let to_midtones = p.midtones.z - p.shadows.z;
    let to_highlights = p.highlights.z - p.midtones.z;
    let brightness = p.whole.z + p.shadows.z
        + to_midtones * above(p.borders.x, safe_softness(-to_midtones), stops)
        + to_highlights * above(p.borders.y, safe_softness(-to_highlights), stops);
    return color * exp2(tint + brightness);
}

fn saturated(color: vec3f, saturation: f32) -> vec3f {
    if saturation == 0.0 { return color; }
    // В шкале глаза: в чистом свете тёмные цвета насыщались бы сильнее ярких.
    let seen = encode(color);
    return decode(mix(vec3f(luminance(seen)), seen, 1.0 + saturation));
}

// Кривая яркости: цвет темнеет и светлеет, не меняя оттенка и насыщенности.
fn relit(signal: vec3f, luma: Curve) -> vec3f {
    let before = dot(signal, LUMA);
    let wanted = curve_at(luma, before);
    // Считаем от изменения: у цвета вне охвата экрана яркость сигнала бывает отрицательной, и
    // нетронутая кривая всё равно обязана дать единицу.
    let gain = clamp(1.0 + (wanted - before) / max(before, 1e-4), 0.0, MOST_GAIN);
    return signal * gain + (wanted - before * gain);
}

fn curved(signal: vec3f, p: Params) -> vec3f {
    let bent = curve_of(p.master, signal);
    let channels = vec3f(curve_at(p.red, bent.r), curve_at(p.green, bent.g), curve_at(p.blue, bent.b));
    return relit(channels, p.luma);
}

// Правка диапазонов для этого места на круге: между серединами соседей она плавно переходит от
// одного к другому. Отдаёт оттенок, насыщенность и яркость.
fn ranged(hue: f32, p: Params) -> vec3f {
    let ranges = array<vec4f, 7>(
        p.range_red, p.range_skin, p.range_yellow, p.range_green, p.range_cyan, p.range_blue, p.range_magenta,
    );
    for (var index = 0u; index < 7u; index += 1u) {
        let near = ranges[index];
        let next = ranges[(index + 1u) % 7u];
        let width = fract(next.x - near.x);
        let along = fract(hue - near.x);
        if along <= width { return mix(near.yzw, next.yzw, smoothstep(0.0, width, along)); }
    }
    return vec3f(0.0);
}

fn turned(axes: vec2f, turn: f32) -> vec2f {
    let angle = 6.283185307 * turn;
    return vec2f(axes.x * cos(angle) - axes.y * sin(angle), axes.x * sin(angle) + axes.y * cos(angle));
}

// Правка по оттенку. `light` — цвет, `signal` — он же в шкале глаза.
fn by_hue(light: vec3f, signal: vec3f, p: Params) -> vec3f {
    let lab = to_oklab(light);
    let hue = hue_of(lab);
    let vivid = length(lab.yz) / max(lab.x, 1e-3);
    let colored = smoothstep(COLORLESS, COLORED, vivid);

    let turn = CURVE_TURN * curve_at(p.hue_turn, hue);
    let ranges = ranged(fract(hue + turn), p);
    let gain = (1.0 + curve_at(p.hue_saturation, hue))
        * (1.0 + curve_at(p.tone_saturation, clamp(dot(signal, LUMA), 0.0, 1.0)))
        * (1.0 + curve_at(p.vivid_saturation, min(vivid / VIVID, 1.0)))
        * (1.0 + ranges.y);
    let stops = colored * (HUE_STOPS * curve_at(p.hue_brightness, hue) + RANGE_STOPS * ranges.z);
    let axes = turned(lab.yz, turn + RANGE_TURN * ranges.x) * max(gain, 0.0);
    return from_oklab(vec3f(lab.x, axes)) * exp2(stops);
}

// Сетка цвета: точка на векторскопе едет вместе с узлами, яркость прежняя.
fn warped(signal: vec3f, grid: Grid) -> vec3f {
    let luma = dot(signal, LUMA);
    let chroma = vec2f((signal.b - luma) / 1.8556, (signal.r - luma) / 1.5748);
    let shift = WARPER_REACH * grid_around(grid, chroma / WARPER_REACH);
    let red = 1.5748 * shift.y;
    let blue = 1.8556 * shift.x;
    return signal + vec3f(red, -(LUMA.r * red + LUMA.b * blue) / LUMA.g, blue);
}

fn pixel(color: Light, at: Place, p: Params) -> Light {
    let exposed = straight(color) * exp2(p.exposure);
    let toned = contrasted(balanced(exposed, p.temperature, p.tint), p.contrast);
    let wheels = saturated(zoned(toned, p), p.saturation);
    let signal = curved(encode(wheels), p);
    let hued = by_hue(decode(signal), signal, p);
    return premultiplied(decode(warped(encode(hued), p.warper)), color.a);
}
