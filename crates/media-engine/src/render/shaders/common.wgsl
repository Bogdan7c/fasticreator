// Общая часть всех шейдеров: полноэкранный треугольник и помощники для работы с цветом.
struct Fragment {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn fullscreen(@builtin(vertex_index) index: u32) -> Fragment {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return Fragment(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

// Углы четырёхугольника из двух треугольников, от 0 до 1.
fn quad_corner(vertex: u32) -> vec2f {
    return vec2f(f32(vertex == 1u || vertex == 3u || vertex == 4u), f32(vertex == 2u || vertex >= 4u));
}

// Куда тело унесло точку кадра. Точка умножена на глубину `depth`; `turn` — косинус и синус поворота, `way` — середина
// тела, когда его отпустили, и она же сейчас.
fn ridden(point: vec2f, depth: f32, turn: vec4f, way: vec4f) -> vec2f {
    let own = point - way.xy * depth;
    return vec2f(turn.x * own.x - turn.y * own.y, turn.y * own.x + turn.x * own.y) + way.zw * depth;
}

// Обратно: откуда приехала точка, которая теперь здесь.
fn unridden(point: vec2f, turn: vec4f, way: vec4f) -> vec2f {
    let own = point - way.zw;
    return vec2f(turn.x * own.x + turn.y * own.y, turn.x * own.y - turn.y * own.x) + way.xy;
}

// Вид цвета. Эффект называет им, что принимает и что отдаёт, а переводы между видами рендер
// ставит сам и только там, где соседние эффекты просят разное.
// Свет: 1 — белый лист, лампы и блики ярче. В нём усредняют и размывают.
alias Light = vec4f;
// Тот же свет в шкале глаза, тоже без верхней границы. В нём правят цвет; умножение на число
// здесь — точное изменение экспозиции.
alias Grade = vec4f;
// Сигнал обычного экрана от 0 до 1. В нём записаны холст, титры и таблицы цвета.
alias Screen = vec4f;
// Картинки, которые эффект читает сам, с тем же смыслом.
alias LightPicture = texture_2d<f32>;
alias GradePicture = texture_2d<f32>;
alias ScreenPicture = texture_2d<f32>;
// Для эффекта, который только переставляет точки: цвет любого вида остаётся каким был.
alias AnyPicture = texture_2d<f32>;
alias AsStored = vec4f;

fn luminance(color: vec3f) -> f32 { return dot(color, LUMA); }

// Как свет источника укладывается в экран: у обычного видео и у HDR по-разному.
struct Tone {
    // Свет, который становится самым белым на экране.
    peak: f32,
    // Что считать яркостью цвета: 0 — его сильнейший канал, 1 — настоящую яркость.
    luminance_share: f32,
    // 1 — съёмка в Log: сжимаются и света, и тени; 0 — только яркое.
    film: f32,
}

// Цвет хранится умноженным на альфу; поканальные эффекты работают с чистым цветом.
fn straight(color: vec4f) -> vec3f { return color.rgb / max(color.a, 1e-5); }
fn premultiplied(color: vec3f, alpha: f32) -> vec4f { return vec4f(color * alpha, alpha); }

// Формулы ниже повторяют крейт `color`, постоянные приходят из него же.
// Кривая экрана. Знак сохраняется: отрицательные числа — это цвета вне охвата.
fn encode(light: vec3f) -> vec3f { return sign(light) * pow(abs(light), vec3f(1.0 / SCREEN_GAMMA)); }
fn decode(signal: vec3f) -> vec3f { return sign(signal) * pow(abs(signal), vec3f(SCREEN_GAMMA)); }

// Насколько цвет яркий для кривой показа: между сильнейшим каналом и настоящей яркостью.
fn brightness(color: vec3f, tone: Tone) -> f32 {
    return mix(max(max(color.r, color.g), color.b), luminance(color), tone.luminance_share);
}

// Кривая показа для съёмки в Log и обратная ей.
fn film(light: vec3f) -> vec3f {
    let bent = pow(light, vec3f(FILM_CONTRAST));
    return pow(bent / (bent + FILM_MIDDLE), vec3f(FILM_POWER));
}
fn unfilm(shown: vec3f) -> vec3f {
    let share = pow(shown, vec3f(1.0 / FILM_POWER));
    return pow(FILM_MIDDLE * share / (1.0 - share), vec3f(1.0 / FILM_CONTRAST));
}

// Насколько каждый канал слабее самого сильного сверх предела FILM_VIVID.
fn vividness(color: vec3f, strongest: f32) -> vec3f { return (strongest - color) / strongest - FILM_VIVID; }

// Возвращает каналам насыщенность, где она больше предела; остальные не трогает.
fn with_vividness(color: vec3f, strongest: f32, over: vec3f, bent: vec3f) -> vec3f {
    return select(color, strongest * (1.0 - FILM_VIVID - bent), over > vec3f(0.0));
}

// Слишком насыщенные цвета съёмки плавно помещаются в охват экрана. Обрезка дала бы рябь.
fn calm(color: vec3f) -> vec3f {
    let strongest = max(max(color.r, color.g), color.b);
    if strongest <= 0.0 { return color; }
    let over = vividness(color, strongest);
    let safe = max(over, vec3f(0.0));
    return with_vividness(color, strongest, over, safe / (1.0 + safe / FILM_VIVID_BEND));
}

// Обратна `calm`.
fn uncalm(color: vec3f) -> vec3f {
    let strongest = max(max(color.r, color.g), color.b);
    if strongest <= 0.0 { return color; }
    let over = vividness(color, strongest);
    let safe = clamp(over, vec3f(0.0), vec3f(1.0 - FILM_VIVID));
    return with_vividness(color, strongest, over, safe / (1.0 - safe / FILM_VIVID_BEND));
}

// Укладывает свет в видимый предел. У готового видео меняется только сила яркого, а у съёмки в
// Log — каждый канал сам по себе, поэтому самый яркий цветной свет уходит в белый.
fn compress(color: vec3f, tone: Tone) -> vec3f {
    if tone.film > 0.5 {
        let wide = TO_FILM * color;
        let shown = film(min(abs(wide), vec3f(tone.peak))) / film(vec3f(tone.peak));
        return calm(FROM_FILM * (sign(wide) * shown));
    }
    let top = brightness(color, tone);
    if top <= KNEE { return color; }
    let bend = (tone.peak - KNEE) / (1.0 - KNEE);
    let over = min((top - KNEE) / (tone.peak - KNEE), 1.0);
    return color * ((KNEE + (1.0 - KNEE) * over * bend / (1.0 + over * (bend - 1.0))) / top);
}

// Обратна `compress`: возвращает цвету запас яркости.
fn restore(color: vec3f, tone: Tone) -> vec3f {
    if tone.film > 0.5 {
        let wide = TO_FILM * uncalm(color);
        let light = unfilm(min(abs(wide), vec3f(1.0)) * film(vec3f(tone.peak)));
        return FROM_FILM * (sign(wide) * light);
    }
    let top = brightness(color, tone);
    if top <= KNEE { return color; }
    let bend = (tone.peak - KNEE) / (1.0 - KNEE);
    let share = min((top - KNEE) / (1.0 - KNEE), 1.0);
    return color * ((KNEE + (tone.peak - KNEE) * share / (bend - share * (bend - 1.0))) / top);
}

// Цвет, которого экран показать не может, помещается в 0..1: слишком насыщенный бледнеет,
// слишком яркий темнеет без потери оттенка.
fn fit_screen(color: vec3f) -> vec3f {
    let lowest = min(min(color.r, color.g), color.b);
    var fitted = color;
    if lowest < 0.0 {
        let gray = max(luminance(color), 0.0);
        fitted = max(mix(vec3f(gray), color, gray / (gray - lowest)), vec3f(0.0));
    }
    return fitted / max(max(max(fitted.r, fitted.g), fitted.b), 1.0);
}

// Цвет так, как его различает глаз: яркость, ось к красному, ось к жёлтому. Оттенок и насыщенность
// в нём не зависят от того, в тени предмет или на солнце.
fn to_oklab(light: vec3f) -> vec3f {
    let cones = LIGHT_TO_CONES * light;
    return CONES_TO_OKLAB * (sign(cones) * pow(abs(cones), vec3f(1.0 / 3.0)));
}
fn from_oklab(lab: vec3f) -> vec3f {
    let cones = OKLAB_TO_CONES * lab;
    return CONES_TO_LIGHT * (cones * cones * cones);
}
// Место на круге оттенков от 0 до 1, красный — ноль. У серого оттенка нет, ему достаётся любой.
fn hue_of(lab: vec3f) -> f32 {
    if all(abs(lab.yz) < vec2f(1e-6)) { return 0.0; }
    return fract(atan2(lab.z, lab.y) / 6.283185307 - RED_TURN);
}

fn light_to_grade(color: Light) -> Grade { return premultiplied(encode(straight(color)), color.a); }
fn grade_to_light(color: Grade) -> Light { return premultiplied(decode(straight(color)), color.a); }
fn light_to_screen(color: Light, tone: Tone) -> Screen {
    return premultiplied(encode(fit_screen(compress(straight(color), tone))), color.a);
}
fn screen_to_light(color: Screen, tone: Tone) -> Light {
    return premultiplied(restore(decode(max(straight(color), vec3f(0.0))), tone), color.a);
}
fn grade_to_screen(color: Grade, tone: Tone) -> Screen { return light_to_screen(grade_to_light(color), tone); }
fn screen_to_grade(color: Screen, tone: Tone) -> Grade { return light_to_grade(screen_to_light(color, tone)); }

// Отсчёты исходного кадра: яркость, Cb, Cr и непрозрачность, а у готовых цветов — сами цвета.
// Раскладка: 0 — цветность одной картинкой, 1 — порознь, 2 — порознь и с непрозрачностью, 3 — RGBA.
fn read_planes(
    first: texture_2d<f32>, second: texture_2d<f32>, third: texture_2d<f32>, fourth: texture_2d<f32>,
    planes: f32, position: vec2f, chroma_shift: vec2f,
) -> vec4f {
    let whole = look(first, position);
    if planes > 2.5 { return whole; }
    let chroma = look(second, position + chroma_shift).rg;
    if planes < 0.5 { return vec4f(whole.r, chroma, 1.0); }
    let samples = vec3f(whole.r, chroma.r, look(third, position + chroma_shift).r);
    if planes < 1.5 { return vec4f(samples, 1.0); }
    return vec4f(samples, look(fourth, position).r);
}

// Читает картинку с плавным переходом между пикселями; за краем повторяется крайний.
fn look(picture: texture_2d<f32>, uv: vec2f) -> vec4f { return textureSampleLevel(picture, linear_sampler, uv, 0.0); }
// То же, но за краем картинки пусто, а не продолжение её крайних точек.
fn look_inside(picture: texture_2d<f32>, uv: vec2f) -> vec4f {
    let is_inside = all(uv >= vec2f(0.0)) && all(uv <= vec2f(1.0));
    return select(vec4f(0.0), look(picture, uv), is_inside);
}

// Ступени таблицы цвета, повторяют `Lut::apply` крейта `color`. Без точек ступени нет.
fn curve_point(table: texture_2d<f32>, index: f32) -> vec3f {
    let row = textureDimensions(table).x;
    let point = u32(index);
    return textureLoad(table, vec2u(point % row, point / row), 0).rgb;
}

fn along_curve(table: texture_2d<f32>, signal: vec3f, low: vec3f, scale: vec3f, points: f32) -> vec3f {
    if points < 2.0 { return signal; }
    let place = clamp((signal - low) * scale, vec3f(0.0), vec3f(1.0)) * (points - 1.0);
    let start = min(floor(place), vec3f(points - 2.0));
    let before = vec3f(curve_point(table, start.r).r, curve_point(table, start.g).g, curve_point(table, start.b).b);
    let next = start + 1.0;
    let after = vec3f(curve_point(table, next.r).r, curve_point(table, next.g).g, curve_point(table, next.b).b);
    return mix(before, after, place - start);
}

// Куб лежит лентой: срезы по синему друг за другом.
fn cube_point(table: texture_2d<f32>, cell: vec3f, side: f32) -> vec3f {
    return textureLoad(table, vec2u(vec2f(cell.b * side + cell.r, cell.g)), 0).rgb;
}

// Цвет берётся из четырёх точек пирамиды вокруг серой диагонали: серое остаётся серым.
fn inside_cube(table: texture_2d<f32>, signal: vec3f, low: vec3f, scale: vec3f, side: f32) -> vec3f {
    if side < 2.0 { return signal; }
    let place = clamp((signal - low) * scale, vec3f(0.0), vec3f(1.0)) * (side - 1.0);
    let cell = min(floor(place), vec3f(side - 2.0));
    let rest = place - cell;
    let most = max(rest.r, max(rest.g, rest.b));
    let least = min(rest.r, min(rest.g, rest.b));
    let middle = rest.r + rest.g + rest.b - most - least;
    // Первый шаг — по оси с наибольшим остатком, второй добавляет среднюю.
    var first = vec3f(0.0, 0.0, 1.0);
    if rest.r == most { first = vec3f(1.0, 0.0, 0.0); } else if rest.g == most { first = vec3f(0.0, 1.0, 0.0); }
    var second = vec3f(1.0, 1.0, 0.0);
    if rest.r == least { second = vec3f(0.0, 1.0, 1.0); } else if rest.g == least { second = vec3f(1.0, 0.0, 1.0); }
    return (1.0 - most) * cube_point(table, cell, side)
        + (most - middle) * cube_point(table, cell + first, side)
        + (middle - least) * cube_point(table, cell + second, side)
        + least * cube_point(table, cell + 1.0, side);
}

// Место на кадре файла, который надо показать повёрнутым на четверти оборота.
fn source_uv(uv: vec2f, quarter_turns: f32) -> vec2f {
    let place = clamp(uv, vec2f(0.0), vec2f(1.0));
    switch u32(quarter_turns) {
        case 1u: { return vec2f(place.y, 1.0 - place.x); }
        case 2u: { return vec2f(1.0) - place; }
        case 3u: { return vec2f(1.0 - place.y, place.x); }
        default: { return place; }
    }
}

// Место пикселя, который сейчас рисуется.
struct Place {
    // Положение на картинке: от 0 у левого верхнего угла до 1 у правого нижнего.
    uv: vec2f,
    // Расстояние до соседнего пикселя в тех же единицах.
    texel: vec2f,
    // Как показывается на экране свет этой картинки.
    tone: Tone,
    // Сколько секунд идёт клип. Нужно всему, что движется само: зерну, помехам, мерцанию.
    time: f32,
    // Доля пройденного пути перехода: 0 — виден уходящий клип, 1 — приходящий. У остальных
    // эффектов всегда 1.
    progress: f32,
}

// Режимы наложения; номера те же, что в `render/layers.rs`.
fn blend_colors(below: vec3f, above: vec3f, mode: f32) -> vec3f {
    if mode == 0.0 { return above; }
    // Пересвет за пределами 0..1 ломает формулы режимов.
    let b = clamp(below, vec3f(0.0), vec3f(1.0));
    let a = clamp(above, vec3f(0.0), vec3f(1.0));
    switch u32(mode) {
        case 1u: { return min(b, a); }
        case 2u: { return b * a; }
        case 3u: { return color_burn(b, a); }
        case 4u: { return max(b, a); }
        case 5u: { return screen_colors(b, a); }
        case 6u: { return b + a; }
        case 7u: { return color_dodge(b, a); }
        case 8u: { return hard_light(a, b); }
        case 9u: { return soft_light(b, a); }
        case 10u: { return hard_light(b, a); }
        default: { return abs(b - a); }
    }
}

fn screen_colors(b: vec3f, a: vec3f) -> vec3f { return b + a - b * a; }

fn color_burn(b: vec3f, a: vec3f) -> vec3f {
    let burnt = 1.0 - min(vec3f(1.0), (1.0 - b) / max(a, vec3f(1e-5)));
    return select(burnt, vec3f(1.0), b >= vec3f(1.0));
}

fn color_dodge(b: vec3f, a: vec3f) -> vec3f {
    let dodged = min(vec3f(1.0), b / max(1.0 - a, vec3f(1e-5)));
    return select(dodged, vec3f(0.0), b <= vec3f(0.0));
}

fn hard_light(b: vec3f, a: vec3f) -> vec3f {
    return select(screen_colors(b, 2.0 * a - 1.0), b * 2.0 * a, a <= vec3f(0.5));
}

fn soft_light(b: vec3f, a: vec3f) -> vec3f {
    let curve = select(sqrt(b), ((16.0 * b - 12.0) * b + 4.0) * b, b <= vec3f(0.25));
    let darker = b - (1.0 - 2.0 * a) * b * (1.0 - b);
    return select(b + (2.0 * a - 1.0) * (curve - b), darker, a <= vec3f(0.5));
}

// Обработанная картинка поверх нетронутой в сигнале экрана: `amount` 0 — обработки не видно.
fn strengthen(untouched: Screen, processed: Screen, mode: f32, amount: f32) -> Screen {
    if mode == 0.0 { return mix(untouched, processed, amount); }
    let color = blend_colors(straight(untouched), straight(processed), mode);
    return mix(untouched, premultiplied(color, processed.a), amount);
}
