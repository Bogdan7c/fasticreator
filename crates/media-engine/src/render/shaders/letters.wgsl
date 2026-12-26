// Буквы титра и подложка под ними. Каждая фигура — четырёхугольник со своим местом и цветом.
const LETTER = 0.0;
const PLATE = 1.0;
// Цветной рисунок, например эмодзи. Вместо листа на входе сам рисунок.
const PICTURE = 2.0;

// Поля те же, что у `Shape` в `render/letters/shapes.rs`.
struct Shape {
    // Строки перевода места в тексте в пиксели холста; w — вид фигуры.
    row_x: vec4f,
    // w — пикселей холста в точке листа; у подложки — в единице текста.
    row_y: vec4f,
    // Место в тексте вместе с запасом на обводку и свечение.
    area: vec4f,
    // Точка листа у левого верхнего угла, точек листа на единицу текста, непрозрачность заливки
    // внутри обводки.
    // У подложки: запас вокруг неё, радиус углов. У рисунка последнее число — силуэт ли это.
    source: vec4f,
    // На сколько раздвинуть край, ширина мягкого края, непрозрачность. Последнее число — где начинается сетка, которая
    // фигуру гнёт, считая с единицы.
    edge: vec4f,
    // Начало и конец градиента; у ровной заливки они равны.
    color: vec4f,
    second_color: vec4f,
    // Доля градиента в точке текста: множители при x и y и сдвиг. У обводки, которая сама ровная,
    // это градиент заливки. Последнее число — непрозрачность заливки на его конце.
    gradient: vec4f,
}

struct Shapes {
    // Размер холста и размер листа.
    sizes: vec4f,
    // Пикселей холста в единице текста, сдвиг текста на холсте и гнутся ли фигуры, у которых есть поза.
    ground: vec4f,
    list: array<Shape>,
}

@group(0) @binding(0) var sheet: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<storage, read> shapes: Shapes;

struct ShapeFragment {
    @builtin(position) position: vec4f,
    @location(0) place: vec2f,
    @location(1) @interpolate(flat) index: u32,
}

@vertex
fn place_shape(@builtin(vertex_index) vertex: u32) -> ShapeFragment {
    let shape = shapes.list[vertex / 6u];
    let place = mix(shape.area.xy, shape.area.zw, quad_corner(vertex % 6u));
    let at = vec2f(dot(shape.row_x.xyz, vec3f(place, 1.0)), dot(shape.row_y.xyz, vec3f(place, 1.0)));
    let clip = at / shapes.sizes.xy * 2.0 - 1.0;
    return ShapeFragment(vec4f(clip.x, -clip.y, 0.0, 1.0), place, vertex / 6u);
}

fn sheet_uv(shape: Shape, place: vec2f) -> vec2f {
    return (shape.source.xy + (place - shape.area.xy) * shape.source.z) / shapes.sizes.zw;
}

// Расстояние до края буквы в пикселях холста.
fn letter_distance(shape: Shape, place: vec2f) -> f32 {
    return look(sheet, sheet_uv(shape, place)).r * shape.row_y.w;
}

fn plate_distance(shape: Shape, place: vec2f) -> f32 {
    let half_size = (shape.area.zw - shape.area.xy) / 2.0 - shape.source.x;
    let radius = shape.source.y;
    let corner = abs(place - (shape.area.xy + shape.area.zw) / 2.0) - half_size + radius;
    return (length(max(corner, vec2f(0.0))) + min(max(corner.x, corner.y), 0.0) - radius) * shape.row_y.w;
}

// Какая часть точки закрыта. Резкий край считается по четверти точки: тонкие штрихи мелкого
// текста не толстеют. Мягкий — плавной кривой.
fn covered(distance: f32, softness: f32) -> f32 {
    if softness <= 1.0 { return clamp(0.5 - distance * 2.0, 0.0, 1.0); }
    return 1.0 - smoothstep(-0.5, 0.5, distance / softness);
}

// Доля градиента в точке текста.
fn gradient_share(shape: Shape, place: vec2f) -> f32 {
    return clamp(dot(shape.gradient.xyz, vec3f(place, 1.0)), 0.0, 1.0);
}

// Проб рисунка в мягком пятне: спираль из них ложится ровно.
const PICTURE_TAPS = 32u;
const GOLDEN_ANGLE = 2.39996323;

// Рисунок в точке текста; за его краем пусто. Края у рисунка нет, поэтому размывается он сам.
fn picture_at(shape: Shape, place: vec2f) -> vec4f {
    let softness = shape.edge.y;
    let center = sheet_uv(shape, place);
    if softness <= 1.0 { return inside_picture(center); }
    // Радиус пятна: пиксели холста — в точки рисунка, а те — в его доли.
    let radius = softness / 2.0 / shape.row_y.w / shapes.sizes.zw;
    var sum = vec4f(0.0);
    for (var tap = 0u; tap < PICTURE_TAPS; tap++) {
        let away = sqrt((f32(tap) + 0.5) / f32(PICTURE_TAPS));
        let turn = f32(tap) * GOLDEN_ANGLE;
        sum += inside_picture(center + vec2f(cos(turn), sin(turn)) * away * radius);
    }
    return sum / f32(PICTURE_TAPS);
}

fn inside_picture(uv: vec2f) -> vec4f {
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) { return vec4f(0.0); }
    return look(sheet, uv);
}

fn letter_cover(shape: Shape, place: vec2f) -> f32 {
    let distance = letter_distance(shape, place);
    let grow = shape.edge.x;
    // Под плотной заливкой обводка сплошная, иначе на стыке была бы видна щель. Сквозь
    // прозрачную она не просвечивает: остаётся кольцо.
    let fill = mix(shape.source.w, shape.gradient.w, gradient_share(shape, place));
    let hollow = 1.0 - fill * fill * fill * fill;
    let ring = 1.0 - hollow * covered(distance, 1.0);
    return covered(distance - grow, shape.edge.y) * ring;
}

@fragment
fn paint(input: ShapeFragment) -> @location(0) vec4f {
    var shape = shapes.list[input.index];
    if shape.edge.w > 0.5 && shapes.ground.w > 0.5 {
        // Согнутая фигура местами растянута: пикселей холста на единицу текста везде по-своему.
        let laid = length(vec2f(shape.row_x.x, shape.row_y.x));
        let here = 2.0 / max(length(dpdx(input.place)) + length(dpdy(input.place)), 1e-6);
        // Сильнее четверти не ужимают: иначе пустое поле вокруг буквы, сплющенное в линию, само стало бы её краем.
        shape.row_y.w *= max(here / max(laid, 1e-6), 0.25);
    }
    let across = dpdx(input.place) / 4.0;
    let down = dpdy(input.place) / 4.0;
    var cover = 0.0;
    var picture = vec4f(0.0);
    for (var tap = 0u; tap < 4u; tap++) {
        let step = vec2f(vec2u(tap & 1u, tap >> 1u)) * 2.0 - 1.0;
        let place = input.place + across * step.x + down * step.y;
        if shape.row_x.w == PLATE {
            cover += covered(plate_distance(shape, place), shape.edge.y) / 4.0;
        } else if shape.row_x.w == PICTURE {
            picture += picture_at(shape, place) / 4.0;
        } else {
            cover += letter_cover(shape, place) / 4.0;
        }
    }
    if shape.row_x.w == PICTURE {
        if shape.source.w < 0.5 { return picture * shape.edge.z; }
        cover = picture.a;
    }
    let color = mix(shape.color, shape.second_color, gradient_share(shape, input.place));
    return premultiplied(color.rgb, color.a * cover * shape.edge.z);
}
