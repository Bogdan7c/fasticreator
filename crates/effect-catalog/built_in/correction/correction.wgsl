// Правка цвета: экспозиция, баланс белого, контраст, четыре круга и насыщенность.
// Всё считается в свете, а яркость меряется ступенями: ступень — это вдвое больше света.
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
}

const MIDDLE_GRAY = 0.18;
// Темнее этого яркость в ступенях не считается: у чёрного их бесконечно много.
const DARKEST = 1e-5;
// Настолько в обе стороны от границы одна зона переходит в другую, в ступенях.
const SOFTNESS = 1.5;
// Сколько ступеней даёт край круга на единицу цветности.
const WHEEL_STRENGTH = 0.6;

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

fn pixel(color: Light, at: Place, p: Params) -> Light {
    let exposed = straight(color) * exp2(p.exposure);
    let toned = contrasted(balanced(exposed, p.temperature, p.tint), p.contrast);
    return premultiplied(saturated(zoned(toned, p), p.saturation), color.a);
}
