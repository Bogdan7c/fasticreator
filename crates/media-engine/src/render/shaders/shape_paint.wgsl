// Красит фигуру по готовым долям заливки и обводки.
const MOST_STOPS = 16u;

const EMPTY = 0.0;
const ROUND = 2.0;

struct Ink {
    // Середина фигуры и её стороны, в пикселях картинки.
    area: vec4f,
    // Вид заливки, число цветов, направление градиента: косинус и синус.
    fill: vec4f,
    // Первое число: 1 — обводка лежит на заливке, 0 — рядом с ней. Второе — сколько у неё цветов.
    line: vec4f,
    // Сначала цвета заливки, за ними цвета линии.
    colors: array<vec4f, 2u * MOST_STOPS>,
    places: array<vec4f, 2u * MOST_STOPS>,
}

@group(0) @binding(0) var cover: texture_2d<f32>;
// Какая доля линии пройдена в этой точке. Нужна, только когда у линии много цветов.
@group(0) @binding(1) var course: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> ink: Ink;

// Где точка лежит на пути градиента, от нуля до единицы.
fn along_gradient(point: vec2f) -> f32 {
    let from_middle = point - ink.area.xy;
    if ink.fill.x == ROUND {
        return clamp(length(from_middle / max(ink.area.zw / 2.0, vec2f(1e-3))), 0.0, 1.0);
    }
    let toward = ink.fill.zw;
    // На краях фигуры — ровно первый и последний цвет, под каким бы углом она ни стояла.
    let whole = max(dot(abs(toward), ink.area.zw), 1e-3);
    return clamp(dot(from_middle, toward) / whole + 0.5, 0.0, 1.0);
}

// Цвет градиента, чьи `count` цветов лежат в списке с места `first`.
fn color_at(at: f32, first: u32, count: u32) -> vec4f {
    var next = 0u;
    while next < count && ink.places[first + next].x <= at { next++; }
    if next == 0u { return ink.colors[first]; }
    if next == count { return ink.colors[first + count - 1u]; }
    let start = ink.places[first + next - 1u].x;
    let share = (at - start) / (ink.places[first + next].x - start);
    return mix(ink.colors[first + next - 1u], ink.colors[first + next], share);
}

fn fill_color(point: vec2f) -> vec4f {
    let count = u32(ink.fill.y);
    if count < 2u { return ink.colors[0]; }
    return color_at(along_gradient(point), 0u, count);
}

fn line_color(place: vec2i) -> vec4f {
    let count = u32(ink.line.y);
    if count < 2u { return ink.colors[MOST_STOPS]; }
    return color_at(textureLoad(course, place, 0).r, MOST_STOPS, count);
}

@fragment
fn paint_shape(input: Fragment) -> @location(0) vec4f {
    let shares = textureLoad(cover, vec2i(input.position.xy), 0).rg;
    // Сумма многих отрезков чуть не доходит до единицы: сплошная фигура не должна просвечивать.
    let covered = clamp((abs(shares) - 0.5) * 1.004 + 0.5, vec2f(0.0), vec2f(1.0));
    let line_ink = line_color(vec2i(input.position.xy));
    let line = premultiplied(line_ink.rgb, line_ink.a);
    var fill = vec4f(0.0);
    if ink.fill.x != EMPTY {
        let color = fill_color(input.position.xy);
        fill = premultiplied(color.rgb, color.a);
    }
    // Точка на краю делится на три части: только заливка, только обводка и обводка поверх заливки.
    // Иначе из-под внутренней обводки по краю выглядывал бы цвет заливки.
    let both = min(covered.x, covered.y) * ink.line.x;
    return fill * (covered.x - both) + line * (covered.y - both)
        + (line + fill * (1.0 - line.a)) * both;
}
