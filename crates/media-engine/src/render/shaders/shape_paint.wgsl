// Красит фигуру по готовым долям заливки и обводки.
const MOST_STOPS = 16u;

const EMPTY = 0.0;
const ROUND = 2.0;

struct Ink {
    // Середина фигуры и её стороны, в пикселях картинки.
    area: vec4f,
    // Вид заливки, число цветов, направление градиента: косинус и синус.
    fill: vec4f,
    line: vec4f,
    // 1 — обводка лежит на заливке, 0 — рядом с ней.
    line_place: vec4f,
    colors: array<vec4f, MOST_STOPS>,
    places: array<vec4f, MOST_STOPS>,
}

@group(0) @binding(0) var cover: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<storage, read> ink: Ink;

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

fn fill_color(point: vec2f) -> vec4f {
    let count = u32(ink.fill.y);
    if count < 2u { return ink.colors[0]; }
    let at = along_gradient(point);
    var next = 0u;
    while next < count && ink.places[next].x <= at { next++; }
    if next == 0u { return ink.colors[0]; }
    if next == count { return ink.colors[count - 1u]; }
    let start = ink.places[next - 1u].x;
    let share = (at - start) / (ink.places[next].x - start);
    return mix(ink.colors[next - 1u], ink.colors[next], share);
}

@fragment
fn paint_shape(input: Fragment) -> @location(0) vec4f {
    let shares = textureLoad(cover, vec2i(input.position.xy), 0).rg;
    // Сумма многих отрезков чуть не доходит до единицы: сплошная фигура не должна просвечивать.
    let covered = clamp((abs(shares) - 0.5) * 1.004 + 0.5, vec2f(0.0), vec2f(1.0));
    let line = premultiplied(ink.line.rgb, ink.line.a);
    var fill = vec4f(0.0);
    if ink.fill.x != EMPTY {
        let color = fill_color(input.position.xy);
        fill = premultiplied(color.rgb, color.a);
    }
    // Точка на краю делится на три части: только заливка, только обводка и обводка поверх заливки.
    // Иначе из-под внутренней обводки по краю выглядывал бы цвет заливки.
    let both = min(covered.x, covered.y) * ink.line_place.x;
    return fill * (covered.x - both) + line * (covered.y - both)
        + (line + fill * (1.0 - line.a)) * both;
}
