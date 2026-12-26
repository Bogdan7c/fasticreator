// Вещество на холсте: общие числа и место крупинки. Поля те же, что у `Parameters` в `render/matter.rs`.
struct Look {
    // Половины холста в точках проекта, сколько точек холста в точке проекта и вдоль чего размывать поле.
    canvas: vec4f,
    // Где сетка расчёта: угол и стороны в точках проекта.
    basin: vec4f,
    // Первая крупинка до и после, сколько их, гладкое вещество или видны зёрна.
    grains: vec4u,
    // Пройденная доля пути, радиус пятна в поле, радиус зерна, секунд между записями.
    sizes: vec4f,
    // Цвет без умножения на прозрачность.
    color: vec4f,
    // Блик, пена, насколько зёрна разные, клетка расчёта в точках проекта.
    light: vec4f,
}

const EMPTY = 0xffffffffu;
// Поле, на котором проходит край: внутри вещества оно около единицы.
const EDGE = 0.35;
// Насколько поле размывают, в клетках.
const SMOOTH = 0.65;

struct Shown { is_there: bool, place: vec2f, speed: vec2f }

fn unpacked(word: u32, basin: vec4f) -> vec2f {
    return basin.xy + vec2f(f32(word & 0xffffu), f32(word >> 16u)) / 65534.0 * basin.zw;
}

fn shown_between(before: u32, after: u32, kind: Look) -> Shown {
    if after == EMPTY { return Shown(false, vec2f(0.0), vec2f(0.0)); }
    let end = unpacked(after, kind.basin);
    // Только что появилась: пути за ней ещё нет.
    if before == EMPTY { return Shown(kind.sizes.x > 0.0, end, vec2f(0.0)); }
    let start = unpacked(before, kind.basin);
    return Shown(true, mix(start, end, kind.sizes.x), (end - start) / kind.sizes.w);
}

// Число от нуля до единицы, у каждой крупинки своё.
fn luck_of(number: u32) -> f32 {
    var mixed = number * 747796405u + 2891336453u;
    mixed = ((mixed >> ((mixed >> 28u) + 4u)) ^ mixed) * 277803737u;
    return f32(((mixed >> 22u) ^ mixed) & 0xffffu) / 65535.0;
}
