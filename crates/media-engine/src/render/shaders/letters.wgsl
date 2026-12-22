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
    // Точка листа у левого верхнего угла, точек листа на единицу текста, пустая ли буква внутри.
    // У подложки: запас вокруг неё, радиус углов. У рисунка последнее число — силуэт ли это.
    source: vec4f,
    // На сколько раздвинуть край, ширина мягкого края, непрозрачность.
    edge: vec4f,
    // Начало и конец градиента; у ровной заливки они равны.
    color: vec4f,
    second_color: vec4f,
    // Доля градиента в точке текста: множители при x и y и сдвиг.
    gradient: vec4f,
}

struct Shapes {
    // Размер холста и размер листа.
    sizes: vec4f,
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

fn letter_cover(shape: Shape, place: vec2f) -> f32 {
    let distance = letter_distance(shape, place);
    let grow = shape.edge.x;
    // Внутри пустой буквы обводка остаётся кольцом.
    let ring = 1.0 - shape.source.w * covered(distance, 1.0);
    return covered(distance - grow, shape.edge.y) * ring;
}

@fragment
fn paint(input: ShapeFragment) -> @location(0) vec4f {
    let shape = shapes.list[input.index];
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
            picture += look(sheet, sheet_uv(shape, place)) / 4.0;
        } else {
            cover += letter_cover(shape, place) / 4.0;
        }
    }
    if shape.row_x.w == PICTURE {
        if shape.source.w < 0.5 { return picture * shape.edge.z; }
        cover = picture.a;
    }
    let share = clamp(dot(shape.gradient.xyz, vec3f(input.place, 1.0)), 0.0, 1.0);
    let color = mix(shape.color, shape.second_color, share);
    return premultiplied(color.rgb, color.a * cover * shape.edge.z);
}
