// Газ: дым и огонь. Работает после того, как тела прошли шаг: тела толкают газ, а газ их — нет, он почти ничего не весит.
// Читается вместе с `shape.wgsl`, `bodies.wgsl` и `near.wgsl`.
//
// Газ — это две сетки. На крупной живёт скорость воздуха: у каждой клетки своя скорость сквозь левую и верхнюю грань. На мелкой, вдвое
// подробнее, живёт сам дым: сколько в клетке копоти и жара. У каждого клипа свой слой дыма, а воздух на всех один.
//
// Шаг: найти, где стенки (`wall_up`); перенести скорость ею самой (`carry_air`, `mend_air`); почувствовать дым (`feel`) и добавить подъём,
// ветер и завихрения (`stir`); поправить скорость так, чтобы воздух нигде не копился (`gather` … `release`); перенести дым
// (`carry_gas`, `mend_gas`); добавить новый и остудить старый (`breathe`); записать на ленту (`tell`).
//
// Внутри всё в клетках крупной сетки: место — в клетках, скорость — в клетках за шаг. Записи шага — в единицах расчёта, их
// переводят на месте.

struct Gas {
    clip: u32,
    // Каких краёв кадра касается: по биту на край.
    edges: u32,
    // Откуда берётся: 0 — струя, 1 — прямоугольник, 2 — форма.
    origin: u32,
    form: u32,
    // Где источник в начале и в конце шага: место, поворот и во сколько раз он больше.
    from_: vec4f,
    to: vec4f,
    // Ширина струи и её скорость, единиц в секунду; половины сторон прямоугольника.
    spout: vec2f,
    half: vec2f,
    // До какой густоты и жара источник наполняет своё место. Ноль — он закрыт.
    soot: f32,
    heat: f32,
    // С каким ускорением жар поднимает воздух, а копоть тянет его вниз, единиц в секунду за секунду.
    rise: f32,
    sink: f32,
    // Сила завихрений.
    swirl: f32,
    // Какая доля копоти остаётся после шага и сколько жара за шаг уходит.
    keeps: f32,
    cools: f32,
    // Сколько копоти даёт остывающее пламя.
    fumes: f32,
    // Насколько пламя раздвигает воздух.
    swells: f32,
    // Насколько газ слушается ветра.
    windage: f32,
    // Горит ли он: у пламени на ленте есть место и жару.
    burns: u32,
    is_gone: u32,
    seed: u32,
    // Тело, на котором стоит источник. `NOBODY` — ни на каком.
    carrier: u32,
    // Сбивает ли его то, что на него льётся и сыплется, и через сколько секунд сбитый источник снова горит.
    is_quenched: u32,
    relights: f32,
}

struct Order {
    step: u32,
    moments: u32,
    words: u32,
    bodies: u32,
    gases: u32,
    // Которой записью ленты станет шаг.
    told: u32,
    width: u32,
    height: u32,
    corner: vec2f,
    cell: f32,
    // Номер шага от начала мира: по нему меняется узор завихрений.
    age: f32,
    // Какие клетки мелкой сетки попадают на ленту: первая и сколько их.
    shown: vec4u,
    // Этаж решателя давления: ширина, высота, где он начинается, и какие клетки обновляют — чётные или нечётные.
    floor_: vec4u,
    // Сетка вещества: левый верхний угол, сторона клетки, стороны в клетках. Ноль клеток — вещества нет.
    basin: vec4f,
    basin_size: vec4u,
}

@group(0) @binding(0) var<storage, read> forms: array<Form>;
@group(0) @binding(1) var<storage, read> fields: array<f32>;
@group(0) @binding(2) var<storage, read> cells: array<vec4f>;
@group(0) @binding(3) var<storage, read> bodies: array<Body>;
@group(0) @binding(4) var<storage, read> steps: array<Step>;
@group(0) @binding(5) var<storage, read> moments: array<Now>;
@group(0) @binding(6) var<storage, read> strangers: array<u32>;
@group(0) @binding(7) var<storage, read> fates: array<u32>;
@group(0) @binding(8) var<storage, read> states: array<State>;
@group(0) @binding(9) var<storage, read> before: array<State>;
@group(0) @binding(10) var<storage, read> gases: array<Gas>;
// Какие тела рядом с каждым квадратом сетки: сколько их и номера.
@group(0) @binding(11) var<storage, read_write> near: array<u32>;
// Насколько открыты левая и верхняя грань клетки и с какой скоростью едет стенка, которая их закрыла.
@group(0) @binding(12) var<storage, read_write> gates: array<vec4f>;
// Скорость воздуха: та, которую меняют, и та, которой переносят.
@group(0) @binding(13) var<storage, read_write> air: array<vec2f>;
@group(0) @binding(14) var<storage, read_write> old_air: array<vec2f>;
// Дым всех слоёв, копоть и жар: какой он сейчас, каким его принёс воздух и каким он станет.
@group(0) @binding(15) var<storage, read_write> old_gas: array<vec2f>;
@group(0) @binding(16) var<storage, read_write> gas: array<vec2f>;
@group(0) @binding(20) var<storage, read_write> next_gas: array<vec2f>;
// Что воздух чувствует в клетке: подъём, расширение, сила завихрений и сама закрутка.
@group(0) @binding(17) var<storage, read_write> felt: array<vec4f>;
// Этажи решателя: открытость левой и верхней грани, давление и сколько воздуха лишнего.
@group(0) @binding(18) var<storage, read_write> floors: array<vec4f>;
@group(0) @binding(19) var<storage, read_write> tape: array<u32>;
// Сетка вещества после этого же шага: скорость и масса в узле.
@group(0) @binding(21) var<storage, read> matter: array<vec4f>;
// Когда клетку дыма последний раз залило: номер шага плюс один. Ноль — ни разу.
@group(0) @binding(22) var<storage, read_write> soaked: array<f32>;
var<immediate> order: Order;

const DT = 1.0 / 60.0;
// На сколько частей делят шаг, когда спрашивают, насколько вырос силуэт: см. `swelling`.
const SHARES = 20u;
const SPOUT = 0u;
const BOX = 1u;
// Быстрее, в клетках за шаг, воздух не идёт: это защита от взрыва, а не свойство дыма.
const FASTEST = 14.0;
// Грань, открытая меньше этого, закрыта: сквозь волосяную щель решатель качал бы воздух с огромной скоростью.
const SLIT = 0.06;
// Гуще этого дым на ленту не пишут: глазу он уже непрозрачен.
const THICKEST = 4.0;

// ---- Что `near.wgsl` спрашивает у газа ----

fn roams() -> f32 { return 2.5; }
fn gained(body: u32) -> vec3f { return vec3f(0.0); }
// Воздух на всех один, поэтому помеха ему — всякое тело, с которым встречается хоть один дым.
fn is_ghost(body: u32) -> bool {
    for (var number = 0u; number < order.gases; number++) {
        let own = own_gas(number);
        if own.is_gone == 0u && !misses(own.clip, body) { return false; }
    }
    return true;
}

fn own_gas(number: u32) -> Gas { return gases[order.step * order.gases + number]; }

// Дым вместе с местом источника: отпущенное тело везёт его само.
fn sourced_gas(number: u32) -> Gas {
    var own = own_gas(number);
    if own.carrier != NOBODY && now(order.step, own.carrier).motion == 2u {
        let size = size_of(order.step, own.carrier);
        own.from_ = vec4f(ride_of(own.carrier, 0.0).place, size);
        own.to = vec4f(ride_of(own.carrier, 1.0).place, size);
    }
    return own;
}
fn paced(speed: vec2f) -> vec2f { return speed * DT / order.cell; }

// ---- Сетки ----

fn is_in(at: vec2i) -> bool { return all(at >= vec2i(0)) && all(at < vec2i(vec2u(order.width, order.height))); }
fn cell_at(at: vec2i) -> u32 {
    let near_ = clamp(at, vec2i(0), vec2i(vec2u(order.width, order.height)) - 1);
    return u32(near_.y) * order.width + u32(near_.x);
}
fn fine_size() -> vec2i { return vec2i(vec2u(order.width, order.height)) * 2; }
fn fine_at(layer: u32, at: vec2i) -> u32 {
    let size = vec2u(fine_size());
    return (layer * size.y + u32(at.y)) * size.x + u32(at.x);
}

// Скорость в точке: каждую её половину меряют на своих гранях. За краем сетки она такая же, как у края.
fn across_at(at: vec2f) -> f32 {
    let low = floor(at - vec2f(0.0, 0.5));
    let part = at - vec2f(0.0, 0.5) - low;
    let i = vec2i(low);
    return mix(
        mix(old_air[cell_at(i)].x, old_air[cell_at(i + vec2i(1, 0))].x, part.x),
        mix(old_air[cell_at(i + vec2i(0, 1))].x, old_air[cell_at(i + vec2i(1, 1))].x, part.x),
        part.y,
    );
}
fn down_at(at: vec2f) -> f32 {
    let low = floor(at - vec2f(0.5, 0.0));
    let part = at - vec2f(0.5, 0.0) - low;
    let i = vec2i(low);
    return mix(
        mix(old_air[cell_at(i)].y, old_air[cell_at(i + vec2i(1, 0))].y, part.x),
        mix(old_air[cell_at(i + vec2i(0, 1))].y, old_air[cell_at(i + vec2i(1, 1))].y, part.x),
        part.y,
    );
}
fn wind_at(at: vec2f) -> vec2f { return vec2f(across_at(at), down_at(at)); }

// Откуда приехало то, что сейчас в `at` (`way` — минус единица), или куда оно уедет (`way` — единица).
fn led(at: vec2f, way: f32) -> vec2f {
    let half_way = at + wind_at(at) * way * 0.5;
    return at + wind_at(half_way) * way;
}

// ---- Стенки ----

// Ближайшая стенка: расстояние до неё в клетках и её скорость в клетках за шаг.
struct Wall { away: f32, speed: vec2f }

fn wall_at(at: vec2f, list: u32, edges: u32) -> Wall {
    var best = Wall(NOWHERE, vec2f(0.0));
    for (var edge = 0u; edge < 4u; edge++) {
        if (edges >> edge & 1u) == 0u { continue; }
        best.away = min(best.away, beyond_edge(order.step, EDGE + edge, on_world(at)).z / order.cell);
    }
    for (var number = 0u; number < near[list]; number++) {
        let body = near[list + 1u + number];
        let ride = ride_of(body, 1.0);
        let arm = on_world(at) - ride.place.xy;
        let local = turned(-ride.place.z, arm);
        let gap = away(form_of(order.step, body), local) / order.cell;
        if gap >= best.away { continue; }
        best.away = gap;
        best.speed = vec2f(f32(body), 1.0);
    }
    if best.speed.y == 1.0 {
        // Скорость нужна только у ближайшего.
        let body = u32(best.speed.x);
        let ride = ride_of(body, 1.0);
        let arm = on_world(at) - ride.place.xy;
        let local = turned(-ride.place.z, arm);
        let side = outside(form_of(order.step, body), local);
        let grows = swelling(order.step, body, local) * f32(SHARES) / DT;
        best.speed = paced(at_arm(ride.speed, arm) + turned(ride.place.z, side.xy) * grows);
    }
    return best;
}

// Какая доля отрезка между точками с такими расстояниями до стенки открыта.
fn open_part(one: f32, two: f32) -> f32 {
    if one <= 0.0 && two <= 0.0 { return 0.0; }
    if one > 0.0 && two > 0.0 { return 1.0; }
    let part = max(one, two) / (max(one, two) - min(one, two));
    return select(part, 0.0, part < SLIT);
}

fn all_edges() -> u32 {
    var edges = 0u;
    for (var number = 0u; number < order.gases; number++) { edges |= own_gas(number).edges; }
    return edges;
}

// Стоит ли между двумя точками что-нибудь, даже тоньше клетки.
fn is_cut(list: u32, from_: vec2f, to: vec2f) -> bool {
    for (var number = 0u; number < near[list]; number++) {
        if blocks(near[list + 1u + number], 1.0, from_, to, 1.0) { return true; }
    }
    return false;
}

@compute @workgroup_size(8, 8)
fn wall_up(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height { return; }
    let at = vec2f(id.xy);
    let list = tile_at(at);
    let edges = all_edges();
    let slot = id.y * order.width + id.x;
    if near[list] == 0u && edges == 0u {
        gates[slot] = vec4f(1.0, 1.0, 0.0, 0.0);
        return;
    }
    let own = wall_at(at, list, edges);
    let below = wall_at(at + vec2f(0.0, 1.0), list, edges);
    let right = wall_at(at + vec2f(1.0, 0.0), list, edges);
    var open = vec2f(open_part(own.away, below.away), open_part(own.away, right.away));
    if open.x > 0.0 && is_cut(list, at + vec2f(-0.5, 0.5), at + vec2f(0.5, 0.5)) { open.x = 0.0; }
    if open.y > 0.0 && is_cut(list, at + vec2f(0.5, -0.5), at + vec2f(0.5, 0.5)) { open.y = 0.0; }
    var speed = vec2f(0.0);
    if open.x < 1.0 { speed.x = wall_at(at + vec2f(0.0, 0.5), list, edges).speed.x; }
    if open.y < 1.0 { speed.y = wall_at(at + vec2f(0.5, 0.0), list, edges).speed.y; }
    gates[slot] = vec4f(open, speed);
}

// ---- Перенос скорости ----

@compute @workgroup_size(8, 8)
fn carry_air(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height { return; }
    let at = vec2f(id.xy);
    let slot = id.y * order.width + id.x;
    air[slot] = vec2f(
        across_at(led(at + vec2f(0.0, 0.5), -1.0)),
        down_at(led(at + vec2f(0.5, 0.0), -1.0)),
    );
}

// Самое малое и самое большое из четырёх чисел, между которыми лежит точка: поправка за них не выходит, иначе она бы взорвалась.
fn across_bounds(at: vec2f) -> vec2f {
    let i = vec2i(floor(at - vec2f(0.0, 0.5)));
    let all_ = vec4f(old_air[cell_at(i)].x, old_air[cell_at(i + vec2i(1, 0))].x, old_air[cell_at(i + vec2i(0, 1))].x, old_air[cell_at(i + vec2i(1, 1))].x);
    return vec2f(min(min(all_.x, all_.y), min(all_.z, all_.w)), max(max(all_.x, all_.y), max(all_.z, all_.w)));
}
fn down_bounds(at: vec2f) -> vec2f {
    let i = vec2i(floor(at - vec2f(0.5, 0.0)));
    let all_ = vec4f(old_air[cell_at(i)].y, old_air[cell_at(i + vec2i(1, 0))].y, old_air[cell_at(i + vec2i(0, 1))].y, old_air[cell_at(i + vec2i(1, 1))].y);
    return vec2f(min(min(all_.x, all_.y), min(all_.z, all_.w)), max(max(all_.x, all_.y), max(all_.z, all_.w)));
}

// Перенесённая скорость, прочитанная ещё раз: по ней видно, сколько перенос размыл.
fn carried_across(at: vec2f) -> f32 {
    let low = floor(at - vec2f(0.0, 0.5));
    let part = at - vec2f(0.0, 0.5) - low;
    let i = vec2i(low);
    return mix(
        mix(air[cell_at(i)].x, air[cell_at(i + vec2i(1, 0))].x, part.x),
        mix(air[cell_at(i + vec2i(0, 1))].x, air[cell_at(i + vec2i(1, 1))].x, part.x),
        part.y,
    );
}
fn carried_down(at: vec2f) -> f32 {
    let low = floor(at - vec2f(0.5, 0.0));
    let part = at - vec2f(0.5, 0.0) - low;
    let i = vec2i(low);
    return mix(
        mix(air[cell_at(i)].y, air[cell_at(i + vec2i(1, 0))].y, part.x),
        mix(air[cell_at(i + vec2i(0, 1))].y, air[cell_at(i + vec2i(1, 1))].y, part.x),
        part.y,
    );
}

// Возвращает скорости половину того, что размыл перенос. Ответ пишется в `felt`: и `air`, и `old_air` здесь ещё читают соседи.
@compute @workgroup_size(8, 8)
fn mend_air(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height { return; }
    let slot = id.y * order.width + id.x;
    let side = vec2f(id.xy) + vec2f(0.0, 0.5);
    let top = vec2f(id.xy) + vec2f(0.5, 0.0);
    let own = air[slot];
    let was = old_air[slot];
    let x = own.x + 0.5 * (was.x - carried_across(led(side, 1.0)));
    let y = own.y + 0.5 * (was.y - carried_down(led(top, 1.0)));
    let along = across_bounds(led(side, -1.0));
    let down = down_bounds(led(top, -1.0));
    felt[slot] = vec4f(clamp(x, along.x, along.y), clamp(y, down.x, down.y), 0.0, 0.0);
}

@compute @workgroup_size(8, 8)
fn settle_air(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height { return; }
    let slot = id.y * order.width + id.x;
    air[slot] = felt[slot].xy;
}

// ---- Что воздух чувствует ----

@compute @workgroup_size(8, 8)
fn feel(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height { return; }
    let at = vec2i(id.xy);
    var lift = 0.0;
    var swells = 0.0;
    var swirl = 0.0;
    for (var number = 0u; number < order.gases; number++) {
        let own = own_gas(number);
        let corner = at * 2;
        let mean = 0.25 * (old_gas[fine_at(number, corner)] + old_gas[fine_at(number, corner + vec2i(1, 0))]
            + old_gas[fine_at(number, corner + vec2i(0, 1))] + old_gas[fine_at(number, corner + vec2i(1, 1))]);
        lift += mean.y * own.rise - mean.x * own.sink;
        swells += mean.y * own.swells;
        swirl += own.swirl * min(mean.x + mean.y, 1.0);
    }
    let round_ = air[cell_at(at + vec2i(1, 0))].y - air[cell_at(at - vec2i(1, 0))].y
        - air[cell_at(at + vec2i(0, 1))].x + air[cell_at(at - vec2i(0, 1))].x;
    felt[id.y * order.width + id.x] = vec4f(lift, swells, swirl, round_ * 0.5);
}

fn hashed(at: vec3i) -> f32 {
    var mixed = u32(at.x) * 747796405u + u32(at.y) * 2891336453u + u32(at.z) * 277803737u + 1u;
    mixed = ((mixed >> ((mixed >> 28u) + 4u)) ^ mixed) * 277803737u;
    mixed = ((mixed >> 22u) ^ mixed) * 2654435769u;
    return f32((mixed ^ (mixed >> 16u)) >> 8u) / 16777216.0;
}

// Плавный шум: третья координата — время.
fn noise(at: vec3f) -> f32 {
    let low = floor(at);
    let part = at - low;
    let soft = part * part * part * (part * (part * 6.0 - 15.0) + 10.0);
    let i = vec3i(low);
    var sum = 0.0;
    for (var corner = 0; corner < 8; corner++) {
        let side = vec3i(corner & 1, corner >> 1 & 1, corner >> 2 & 1);
        let share = select(1.0 - soft, soft, side == vec3i(1));
        sum += hashed(i + side) * share.x * share.y * share.z;
    }
    return sum * 2.0 - 1.0;
}

// Закрученные толчки разного размера: сами воздуха не копят. В единицах расчёта, чтобы узор не зависел от мелкости сетки.
fn gusts(at: vec2f, seed: f32) -> vec2f {
    let time = order.age * DT;
    var push = vec2f(0.0);
    var size = 0.9;
    for (var octave = 0; octave < 3; octave++) {
        let place = vec3f(at / size + seed * 17.3, time * 0.7 / size + f32(octave) * 31.7);
        let step = 0.05;
        let here = noise(place);
        push += vec2f(noise(place + vec3f(0.0, step, 0.0)) - here, here - noise(place + vec3f(step, 0.0, 0.0))) / step * sqrt(size);
        size *= 0.5;
    }
    return push;
}

// Толчок, который не даёт вихрю размыться: вбок от самого закрученного места.
fn tightened(at: vec2i) -> vec2f {
    let own = felt[cell_at(at)];
    if own.z <= 0.0 { return vec2f(0.0); }
    let slope = vec2f(
        abs(felt[cell_at(at + vec2i(1, 0))].w) - abs(felt[cell_at(at - vec2i(1, 0))].w),
        abs(felt[cell_at(at + vec2i(0, 1))].w) - abs(felt[cell_at(at - vec2i(0, 1))].w),
    );
    let long = length(slope);
    if long < 1e-5 { return vec2f(0.0); }
    return vec2f(slope.y, -slope.x) / long * own.w * own.z;
}

const TIGHTENS = 0.14;
const GUSTS = 5.0;
// Сопротивление воздуха, на единицу пути.
const BRAKES = 0.35;
// Насколько быстро воздух подхватывает ветер, долей за секунду при обычной парусности.
const CATCHES = 2.5;

// Ускорение воздуха в клетке, единиц в секунду за секунду, и толчок завихрений в клетках за шаг.
@compute @workgroup_size(8, 8)
fn stir(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height { return; }
    let at = vec2i(id.xy);
    let slot = id.y * order.width + id.x;
    let weather = steps[order.step];
    let place = on_world(vec2f(id.xy) + 0.5);
    let here = felt[slot];
    let left = felt[cell_at(at - vec2i(1, 0))];
    let above = felt[cell_at(at - vec2i(0, 1))];
    var speed = air[slot];
    // Поднимается против тяжести: повернули её — дым пойдёт в другую сторону. Обычная тяжесть — десять.
    let up = -weather.gravity / 10.0;
    let lift = vec2f(here.x + left.x, here.x + above.x) * 0.5;
    var pull = up * lift;
    pull += pushed(order.step, place, speed * order.cell / DT);
    let restless = vec2f(here.z + left.z, here.z + above.z) * 0.5;
    if any(restless > vec2f(0.0)) { pull += gusts(place, f32(own_gas(0u).seed)) * restless * GUSTS; }
    speed += paced(pull) * DT;
    let own = tightened(at);
    speed += vec2f(own.x + tightened(at - vec2i(1, 0)).x, own.y + tightened(at - vec2i(0, 1)).y) * 0.5 * TIGHTENS;
    if weather.drag > 0.0 {
        speed = mix(speed, paced(weather.wind), 1.0 - exp(-CATCHES * weather.drag * own_gas(0u).windage * DT));
    }
    // Из сопла воздух выходит уже с его скоростью.
    for (var number = 0u; number < order.gases; number++) {
        let source = sourced_gas(number);
        if source.origin != SPOUT || source.soot + source.heat <= 0.0 { continue; }
        let way = vec2f(cos(source.to.z), sin(source.to.z));
        let blown = paced(way * source.spout.y + (source.to.xy - source.from_.xy) / DT);
        let side = covered(source, on_world(vec2f(id.xy) + vec2f(0.0, 0.5)));
        let top = covered(source, on_world(vec2f(id.xy) + vec2f(0.5, 0.0)));
        speed = mix(speed, blown, vec2f(side, top));
    }
    // В плоскости струе не с чем смешаться по сторонам, и она разгонялась бы без конца. Настоящую тормозит воздух вокруг.
    speed /= 1.0 + BRAKES * length(speed) * order.cell;
    let long = length(speed);
    if long > FASTEST { speed *= FASTEST / long; }
    air[slot] = speed;
}

// ---- Давление ----

fn floor_cell(at: vec2i) -> u32 { return order.floor_.z + u32(at.y) * order.floor_.x + u32(at.x); }

// Открытость четырёх граней клетки: левой, верхней, правой и нижней. Край сетки всегда открыт: за ним пусто.
fn sides_of(at: vec2i) -> vec4f {
    let own = floors[floor_cell(at)];
    let size = vec2i(order.floor_.xy);
    var right = 1.0;
    var below = 1.0;
    if at.x + 1 < size.x { right = floors[floor_cell(at + vec2i(1, 0))].x; }
    if at.y + 1 < size.y { below = floors[floor_cell(at + vec2i(0, 1))].y; }
    return vec4f(own.xy, right, below);
}

// Давление вокруг: у соседей слева, сверху, справа и снизу. За краем сетки оно ноль.
fn around_of(at: vec2i) -> vec4f {
    let size = vec2i(order.floor_.xy);
    var sum = vec4f(0.0);
    if at.x > 0 { sum.x = floors[floor_cell(at - vec2i(1, 0))].z; }
    if at.y > 0 { sum.y = floors[floor_cell(at - vec2i(0, 1))].z; }
    if at.x + 1 < size.x { sum.z = floors[floor_cell(at + vec2i(1, 0))].z; }
    if at.y + 1 < size.y { sum.w = floors[floor_cell(at + vec2i(0, 1))].z; }
    return sum;
}

fn passing(at: vec2i, axis: u32) -> f32 {
    let slot = cell_at(at);
    let gate = gates[slot];
    let speed = air[slot];
    if axis == 0u { return gate.x * speed.x + (1.0 - gate.x) * gate.z; }
    return gate.y * speed.y + (1.0 - gate.y) * gate.w;
}

// Сколько воздуха в клетке лишнего.
@compute @workgroup_size(8, 8)
fn gather(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height { return; }
    let at = vec2i(id.xy);
    let slot = id.y * order.width + id.x;
    let gate = gates[slot];
    var right = 0.0;
    var below = 0.0;
    // У последней клетки правой грани нет в записях: воздух там идёт дальше, как шёл.
    right = select(passing(at + vec2i(1, 0), 0u), air[slot].x, id.x + 1u == order.width);
    below = select(passing(at + vec2i(0, 1), 1u), air[slot].y, id.y + 1u == order.height);
    let leaves = right - passing(at, 0u) + below - passing(at, 1u);
    floors[slot] = vec4f(gate.xy, 0.0, leaves - felt[slot].y * DT);
}

// Один обход клеток одного цвета: их соседи другого цвета сейчас не меняются.
@compute @workgroup_size(8, 8)
fn relax(@builtin(global_invocation_id) id: vec3u) {
    let at = vec2i(vec2u(id.x * 2u + ((id.y + order.floor_.w) & 1u), id.y));
    if any(vec2u(at) >= order.floor_.xy) { return; }
    let open = sides_of(at);
    let whole = open.x + open.y + open.z + open.w;
    if whole < 1e-4 { return; }
    let slot = floor_cell(at);
    floors[slot].z = (dot(open, around_of(at)) - floors[slot].w) / whole;
}

// Что решатель ещё не исправил, уходит этажом выше, на сетку вдвое крупнее. `floor_` — нижний этаж, верхний начинается сразу за ним.
@compute @workgroup_size(8, 8)
fn climb(@builtin(global_invocation_id) id: vec3u) {
    let size = order.floor_.xy / 2u;
    if any(id.xy >= size) { return; }
    var left = 0.0;
    let corner = vec2i(id.xy) * 2;
    for (var number = 0; number < 4; number++) {
        let at = corner + vec2i(number & 1, number >> 1);
        let open = sides_of(at);
        let own = floors[floor_cell(at)];
        let whole = open.x + open.y + open.z + open.w;
        if whole < 1e-4 { continue; }
        left += own.w - (dot(open, around_of(at)) - whole * own.z);
    }
    let one = floors[floor_cell(corner)];
    let open = vec2f(
        one.x + floors[floor_cell(corner + vec2i(0, 1))].x,
        one.y + floors[floor_cell(corner + vec2i(1, 0))].y,
    ) * 0.5;
    let above = order.floor_.z + order.floor_.x * order.floor_.y;
    floors[above + id.y * size.x + id.x] = vec4f(open, 0.0, left);
}

// Поправка с верхнего этажа возвращается вниз, плавно между его клетками.
@compute @workgroup_size(8, 8)
fn descend(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= order.floor_.xy) { return; }
    let open = sides_of(vec2i(id.xy));
    if open.x + open.y + open.z + open.w < 1e-4 { return; }
    let size = vec2i(order.floor_.xy / 2u);
    let above = order.floor_.z + order.floor_.x * order.floor_.y;
    let base = vec2i(id.xy) / 2;
    let side = vec2i(id.xy & vec2u(1u)) * 2 - 1;
    var sum = 0.0;
    var whole = 0.0;
    for (var number = 0; number < 4; number++) {
        let step = vec2i(number & 1, number >> 1);
        let share = select(0.75, 0.25, step.x == 1) * select(0.75, 0.25, step.y == 1);
        let at = base + side * step;
        if any(at < vec2i(0)) || any(at >= size) {
            // За краем сетки давление ноль, и тянет оно туда же.
            whole += share;
            continue;
        }
        let own = floors[above + u32(at.y * size.x + at.x)];
        // Сквозь стенку поправка не идёт.
        if number != 0 && own.x + own.y < 1e-4 { continue; }
        sum += own.z * share;
        whole += share;
    }
    let slot = floor_cell(vec2i(id.xy));
    floors[slot].z += sum / max(whole, 1e-6);
}

// Скорость без лишнего воздуха. Закрытая грань едет вместе со стенкой.
@compute @workgroup_size(8, 8)
fn release(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height { return; }
    let slot = id.y * order.width + id.x;
    let own = floors[slot].z;
    var left = 0.0;
    var above = 0.0;
    if id.x > 0u { left = floors[slot - 1u].z; }
    if id.y > 0u { above = floors[slot - order.width].z; }
    let gate = gates[slot];
    let speed = air[slot] - vec2f(own - left, own - above);
    let kept = clamp(speed, vec2f(-FASTEST), vec2f(FASTEST));
    air[slot] = select(gate.zw, kept, gate.xy > vec2f(0.0));
}

// ---- Перенос дыма ----

// Дым в точке крупной сетки. Рядом с телом соседей за стенкой не слушают: сквозь тонкое стекло он не просачивается.
struct Taps { sum: vec2f, low: vec2f, high: vec2f }

fn gas_at(layer: u32, at: vec2f, is_new: bool) -> Taps {
    let fine = at * 2.0 - 0.5;
    let low = floor(fine);
    let part = fine - low;
    let list = tile_at(at);
    let is_walled = near[list] > 0u;
    var sum = vec2f(0.0);
    var whole = 0.0;
    var least = vec2f(1e9);
    var most = vec2f(0.0);
    for (var number = 0; number < 4; number++) {
        let step = vec2i(number & 1, number >> 1);
        let tap = vec2i(low) + step;
        let share = mix(1.0 - part.x, part.x, f32(step.x)) * mix(1.0 - part.y, part.y, f32(step.y));
        if is_walled && share > 0.0 && is_cut(list, at, (vec2f(tap) + 0.5) * 0.5) { continue; }
        var own = vec2f(0.0);
        if all(tap >= vec2i(0)) && all(tap < fine_size()) {
            let slot = fine_at(layer, tap);
            own = select(old_gas[slot], gas[slot], is_new);
        }
        sum += own * share;
        whole += share;
        least = min(least, own);
        most = max(most, own);
    }
    if whole <= 1e-4 { return Taps(vec2f(0.0), vec2f(0.0), vec2f(0.0)); }
    return Taps(sum / whole, least, most);
}

// Точка, из которой дым приехал. Стенку путь не пересекает.
fn born_at(at: vec2f, way: f32) -> vec2f {
    let end = led(at, way);
    let list = tile_at(at);
    if near[list] == 0u || !is_cut(list, at, end) { return end; }
    return at;
}

@compute @workgroup_size(8, 8)
fn carry_gas(@builtin(global_invocation_id) id: vec3u) {
    if any(vec2i(id.xy) >= fine_size()) || id.z >= order.gases { return; }
    let at = (vec2f(id.xy) + 0.5) * 0.5;
    gas[fine_at(id.z, vec2i(id.xy))] = gas_at(id.z, born_at(at, -1.0), false).sum;
}

// ---- Источник ----

// Насколько точка внутри источника. Край мягкий, в клетку.
fn covered(source: Gas, at: vec2f) -> f32 {
    let local = turned(-source.to.z, at - source.to.xy) / source.to.w;
    let soft = order.cell / source.to.w;
    var gap = 0.0;
    switch source.origin {
        case SPOUT: {
            // Щель поперёк струи: у круга под струёй висела бы капля.
            let half = vec2f(max(source.spout.x * 0.12, soft), source.spout.x * 0.5);
            let far = length(local / half);
            gap = (far - 1.0) * far / max(length(local / (half * half)), 1e-6);
        }
        case BOX: {
            let out = abs(local) - source.half;
            gap = max(out.x, out.y);
        }
        default: {
            // Предмет, который сам стоит на пути у дыма, дымит краем: внутри него места нет.
            gap = away_one(forms[source.form], 1.0, local) - soft;
        }
    }
    return smoothstep(0.5, -0.5, gap / soft);
}

// Источник дышит клубами: ровная струя выглядела бы нарисованной.
fn breath(at: vec2f, source: Gas) -> f32 {
    let size = 0.35 * max(source.to.w, 0.1);
    let place = vec3f(at / size + f32(source.seed) * 7.7, order.age * DT * 4.0);
    let luck = noise(place) + 0.5 * noise(place * 2.1 + 5.3);
    return clamp(0.62 + 0.75 * luck, 0.0, 1.0);
}

// ---- Вода против огня ----

// Масса вещества в узле, где оно лежит сплошь. То же число — в `matter.wgsl`.
const FULL = 4.0;
// С такой доли вещества место считается залитым: одна капля на клетку — это уже много.
const SOAKS = 0.12;
// Какую долю жара сбивает за шаг сплошная вода.
const QUENCH = 0.5;
// За столько секунд сбитый источник разгорается снова.
const KINDLES = 0.6;

fn poured_on(at: vec2f) -> f32 {
    if order.basin_size.x == 0u { return 0.0; }
    let node = (at - order.basin.xy) / order.basin.z;
    let low = floor(node);
    let part = node - low;
    var sum = 0.0;
    for (var number = 0; number < 4; number++) {
        let step = vec2i(number & 1, number >> 1);
        let tap = vec2i(low) + step;
        if any(tap < vec2i(0)) || any(tap >= vec2i(order.basin_size.xy)) { continue; }
        let share = mix(1.0 - part.x, part.x, f32(step.x)) * mix(1.0 - part.y, part.y, f32(step.y));
        sum += matter[u32(tap.y) * order.basin_size.x + u32(tap.x)].z * share;
    }
    return sum / FULL;
}

// Горит ли ещё источник в этой клетке: единица — как ни в чём не бывало, ноль — залит.
fn alight(slot: u32, relights: f32) -> f32 {
    if soaked[slot] == 0.0 { return 1.0; }
    let dry = (order.age + 1.0 - soaked[slot]) * DT;
    return smoothstep(relights, relights + KINDLES, dry);
}

// Поправляет размытое переносом, остужает и рассеивает старое, добавляет новое из источника.
@compute @workgroup_size(8, 8)
fn breathe(@builtin(global_invocation_id) id: vec3u) {
    if any(vec2i(id.xy) >= fine_size()) || id.z >= order.gases { return; }
    let slot = fine_at(id.z, vec2i(id.xy));
    let source = sourced_gas(id.z);
    let at = (vec2f(id.xy) + 0.5) * 0.5;
    let list = tile_at(at);
    if source.is_gone == 1u || (near[list] > 0u && wall_at(at, list, 0u).away < 0.0) {
        next_gas[slot] = vec2f(0.0);
        return;
    }
    let back = gas_at(id.z, born_at(at, -1.0), false);
    let again = gas_at(id.z, born_at(at, 1.0), true).sum;
    var own = clamp(gas[slot] + 0.5 * (old_gas[slot] - again), back.low, back.high);
    // Жар уходит сам и светом: горячее остывает намного быстрее.
    let heat = own.y;
    var cooled = heat * exp(-0.25 * source.cools) * pow(1.0 + 3.0 * source.cools * heat * heat * heat, -1.0 / 3.0);
    let place = on_world(at);
    var burning = 1.0;
    if source.is_quenched == 1u {
        let wet = poured_on(place);
        if wet > SOAKS { soaked[slot] = order.age + 1.0; }
        // Сбитый жар уходит в копоть и пар, как и всякий потерянный.
        cooled *= 1.0 - QUENCH * smoothstep(0.0, 1.0, wet / (2.0 * SOAKS));
        burning = alight(slot, source.relights);
    }
    let lost = heat - cooled;
    own.y = select(cooled, 0.0, cooled < 0.004);
    // Последние следы не висят в кадре вечно.
    own.x = max(own.x * source.keeps + source.fumes * lost - 0.0006, 0.0);
    if source.soot + source.heat > 0.0 {
        let cover = covered(source, place) * burning;
        if cover > 0.0 {
            own = max(own, vec2f(source.soot, source.heat) * cover * breath(place, source));
        }
    }
    next_gas[slot] = own;
}

// ---- Лента ----

fn squeezed(number: f32, most: f32, steps_: f32) -> u32 { return u32(round(sqrt(clamp(number / most, 0.0, 1.0)) * steps_)); }

// Две клетки в числе, по половине на каждую. У дыма вся половина — копоть, у пламени — копоть и жар поровну.
@compute @workgroup_size(8, 8)
fn tell(@builtin(global_invocation_id) id: vec3u) {
    let size = order.shown.zw;
    let pairs = size.x / 2u;
    if id.x >= pairs || id.y >= size.y || id.z >= order.gases { return; }
    let source = own_gas(id.z);
    var word = 0u;
    for (var half_ = 0u; half_ < 2u; half_++) {
        let own = old_gas[fine_at(id.z, vec2i(order.shown.xy + vec2u(id.x * 2u + half_, id.y)))];
        var told = squeezed(own.x, THICKEST, 65535.0);
        if source.burns == 1u { told = squeezed(own.x, THICKEST, 255.0) | squeezed(own.y, 1.0, 255.0) << 8u; }
        word |= told << (16u * half_);
    }
    if source.is_gone == 1u { word = 0u; }
    tape[((order.told * order.gases + id.z) * size.y + id.y) * pairs + id.x] = word;
}
