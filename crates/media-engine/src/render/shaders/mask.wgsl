// Одна маска: насколько каждая точка видна, от 0 до 1. Прежние маски списка уже сложены
// в картинку `previous`.
const MAX_SEGMENTS = 256u;

const ELLIPSE = 0.0;
const RECTANGLE = 1.0;
const LINE = 2.0;
const CONTOUR = 3.0;
// Готовая маска в `field`: по цвету или вырезанный предмет.
const READY = 4.0;

const SUBTRACT = 1.0;
const INTERSECT = 2.0;

struct Params {
    // Строки перевода uv картинки в координаты фигуры: середина в нуле, поворот снят. Первые две
    // умножены на глубину, третья — сама глубина: у картинки без наклона она всюду единица.
    to_shape_x: vec4f,
    to_shape_y: vec4f,
    to_depth: vec4f,
    // Половина ширины, половина высоты, радиус углов, вид фигуры.
    shape: vec4f,
    // Мягкость, расширение, сила.
    edge: vec4f,
    // Наоборот (0 или 1), действие с прежними масками (0 — сложение), число отрезков контура, во сколько раз
    // точка грубой карты больше точки картинки.
    mode: vec4f,
    // Насколько видна сама фигура, ширина и высота картинки.
    presence: vec4f,
    // Отрезки контура: начало и конец.
    segments: array<vec4f, MAX_SEGMENTS>,
}

@group(0) @binding(0) var previous: texture_2d<f32>;
// Грубая карта расстояний до контура, а у маски по цвету и вырезанного предмета — они сами. Остальным не нужна.
@group(0) @binding(1) var field: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> params: Params;

// Расстояние до эллипса. Точное ищется перебором; это приближение верно у самого края.
fn ellipse(point: vec2f, radii: vec2f) -> f32 {
    let scaled = length(point / radii);
    let slope = length(point / (radii * radii));
    // В самой середине наклона нет: до края там короткая полуось.
    if slope < 1e-6 { return -min(radii.x, radii.y); }
    return scaled * (scaled - 1.0) / slope;
}

fn rectangle(point: vec2f, half_size: vec2f, radius: f32) -> f32 {
    let corner = abs(point) - half_size + radius;
    return length(max(corner, vec2f(0.0))) + min(max(corner.x, corner.y), 0.0) - radius;
}

// До ближайшего отрезка; знак меняется на каждом пересечении луча с контуром.
fn contour(point: vec2f) -> f32 {
    var nearest = 1e20;
    var side = 1.0;
    let count = u32(params.mode.z);
    for (var index = 0u; index < count; index++) {
        let ends = params.segments[index];
        let along = ends.zw - ends.xy;
        let from_start = point - ends.xy;
        let share = clamp(dot(from_start, along) / max(dot(along, along), 1e-12), 0.0, 1.0);
        let away = from_start - along * share;
        nearest = min(nearest, dot(away, away));
        if (ends.y > point.y) != (ends.w > point.y) {
            let crossing = ends.x + along.x * (point.y - ends.y) / along.y;
            if point.x < crossing { side = -side; }
        }
    }
    return side * sqrt(nearest);
}

// Перебирать все отрезки в каждой точке большого кадра дорого. Точное расстояние нужно только
// у самого контура, а вдали хватает грубой карты.
fn quick_contour(point: vec2f, uv: vec2f) -> f32 {
    let rough = look(field, uv).r;
    // Карта ошибается меньше чем на свою точку, поэтому дальше точки от края она надёжна.
    if abs(rough) > params.mode.w * pixel_size(uv) { return rough; }
    return contour(point);
}

// Глубина точки. За горизонтом наклонённой плоскости её картинки нет: там важно лишь не делить на ноль.
fn shape_depth(uv: vec2f) -> f32 {
    return max(dot(params.to_depth.xyz, vec3f(uv, 1.0)), 1e-6);
}

fn shape_point(uv: vec2f) -> vec2f {
    let place = vec3f(uv, 1.0);
    let point = vec2f(dot(params.to_shape_x.xyz, place), dot(params.to_shape_y.xyz, place));
    return point / shape_depth(uv);
}

// Размер точки картинки в единицах фигуры. У наклонённой плоскости вдали он больше, чем вблизи.
fn pixel_size(uv: vec2f) -> f32 {
    let point = shape_point(uv);
    let depth = shape_depth(uv);
    let x = (params.to_shape_x.xy - point.x * params.to_depth.xy) / depth;
    let y = (params.to_shape_y.xy - point.y * params.to_depth.xy) / depth;
    let across = length(vec2f(x.x, y.x)) / params.presence.y;
    let down = length(vec2f(x.y, y.y)) / params.presence.z;
    return max(across, down);
}

@fragment
fn contour_field(input: Fragment) -> @location(0) vec4f {
    return vec4f(contour(shape_point(input.uv)), 0.0, 0.0, 1.0);
}

// Расстояние до края: внутри фигуры отрицательное.
fn distance_to_edge(point: vec2f, uv: vec2f) -> f32 {
    let kind = params.shape.w;
    if kind == ELLIPSE { return ellipse(point, params.shape.xy); }
    if kind == RECTANGLE { return rectangle(point, params.shape.xy, params.shape.z); }
    if kind == LINE { return point.y; }
    return quick_contour(point, uv);
}

// Насколько точка внутри фигуры, от 0 до 1.
fn inside(uv: vec2f) -> f32 {
    if params.shape.w == READY { return look(field, uv).r; }
    // Край не бывает резче точки картинки, иначе на нём видны ступеньки.
    let softness = max(params.edge.x, pixel_size(uv));
    let outside = (distance_to_edge(shape_point(uv), uv) - params.edge.y) / softness + 0.5;
    return 1.0 - smoothstep(0.0, 1.0, outside);
}

@fragment
fn mask(input: Fragment) -> @location(0) vec4f {
    let shape = inside(input.uv) * params.presence.x;
    let covered = mix(shape, 1.0 - shape, params.mode.x);
    let amount = covered * params.edge.z;
    let before = look(previous, input.uv).r;
    var after = before + amount - before * amount;
    if params.mode.y == SUBTRACT {
        after = before * (1.0 - amount);
    } else if params.mode.y == INTERSECT {
        // Маска нулевой силы ничего не отрезает.
        after = before * mix(1.0, covered, params.edge.z);
    }
    return vec4f(after, 0.0, 0.0, 1.0);
}
