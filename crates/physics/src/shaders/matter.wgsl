// Вещество: вода, мёд, желе, глина, снег и песок одним расчётом (MLS-MPM). Работает после того, как тела прошли шаг, и вместе с
// ними: тела толкают вещество, вещество толкает тела. Читается вместе с `shape.wgsl` и `bodies.wgsl`.
//
// Вещество — крупинки, а давят они друг на друга через сетку. За мелкий шаг крупинки отдают сетке массу и движение (`give`),
// сетка добавляет тяжесть и ветер (`stir`), крупинки забирают новую скорость и едут (`take`), а тела — собранные толчки
// (`heed`). Отдают целыми числами: от порядка работы видеокарты сумма не зависит, и та же запись даёт те же места.
//
// Внутри всё в клетках: место — в клетках сетки, скорость — в клетках за мелкий шаг, масса — в крупинках воды. Длины тел и
// записи шага — в единицах расчёта, их переводят на месте.
//
// Стенка для крупинки — это узлы сетки, которых она из-за тела не видит. Туда она ничего не отдаёт, а вместо их скорости берёт
// свою, но без движения в стенку. Всё, чего крупинка из-за этого недосчиталась, достаётся телу: поэтому вода держит лёгкое и
// не держит тяжёлое, а тонкое стекло её не пропускает.

struct Grain {
    at: vec2f,
    speed: vec2f,
    // Как скорость меняется вокруг крупинки: столбцы матрицы.
    spin: vec4f,
    // Насколько вещество растянуто: три числа симметричной матрицы, из которой вычли единичную. Растяжения бывают в тысячные
    // доли, и рядом с единицей они потеряли бы половину знаков. Четвёртое число у каждого вида своё — объём воды, усадка
    // снега, лишний объём песка.
    strain: vec4f,
    // Номер вещества плюс один; ноль — крупинки нет.
    kin: u32,
    // Каких из девяти узлов вокруг она не видит.
    unseen: u32,
    // Движение, которое ей не удалось отдать этим узлам.
    lost: vec2f,
}

// Вещество на одном шаге. Числа уже переведены в клетки и мелкие шаги.
struct Stuff {
    // 0 — жидкость, 1 — упругое, 2 — пластичное, 3 — снег, 4 — песок.
    build: u32,
    clip: u32,
    // Каких краёв кадра касается: по биту на край.
    edges: u32,
    // Откуда берётся: 0 — струя, 1 — прямоугольник, 2 — форма.
    origin: u32,
    // Какие крупинки появляются на этом шаге.
    first: u32,
    until: u32,
    form: u32,
    seed: u32,
    // Плотность, сопротивление сжатию и сдвигу, вязкость.
    weight: f32,
    bulk: f32,
    shear: f32,
    thick: f32,
    // Пределы снега: сжатие и растяжение, после которых он уже не вернётся, и как он крепнет от сжатия.
    crush: f32,
    split: f32,
    harden: f32,
    // Крутизна откоса у песка, предел сдвига у пластичного.
    hold: f32,
    // Трение о стенку, сколько закрутки остаётся за мелкий шаг, насколько вещество слушается ветра, как оно липнет к стенке.
    grip: f32,
    lively: f32,
    windage: f32,
    sticky: f32,
    // Где источник в начале и в конце шага: место, поворот и во сколько раз он больше.
    from_: vec4f,
    to: vec4f,
    // Ширина струи и её скорость, единиц в секунду; половины сторон прямоугольника.
    spout: vec2f,
    half: vec2f,
    // Прямоугольник, по которому раскладывают крупинки формы: угол и стороны.
    bounds: vec4f,
    // До какой высоты формы её заливают на этом шаге: доли снизу.
    level: f32,
    // Сколько крупинок в ряду раскладки. Ноль — раскладывают наугад.
    row: u32,
    // Тело, внутри которого вещество налито: стенка у него с другой стороны. `NOBODY` — такого нет.
    vessel: u32,
    // Клип вещества кончился: крупинок больше нет.
    is_gone: u32,
    // С какой крупинки считают ряды, когда сосуд заливают снизу вверх. `EMPTY` — раскладывают сверху и сразу всё.
    born: u32,
    unused0: u32,
    unused1: u32,
    unused2: u32,
}

struct Order {
    step: u32,
    moments: u32,
    words: u32,
    bodies: u32,
    grains: u32,
    matters: u32,
    shares: u32,
    share: u32,
    // Которой записью ленты станет шаг.
    told: u32,
    width: u32,
    height: u32,
    cell: f32,
    corner: vec2f,
}

@group(0) @binding(0) var<storage, read> forms: array<Form>;
@group(0) @binding(1) var<storage, read> fields: array<f32>;
@group(0) @binding(2) var<storage, read> cells: array<vec4f>;
@group(0) @binding(3) var<storage, read> bodies: array<Body>;
@group(0) @binding(4) var<storage, read> steps: array<Step>;
@group(0) @binding(5) var<storage, read> moments: array<Now>;
@group(0) @binding(6) var<storage, read> strangers: array<u32>;
@group(0) @binding(7) var<storage, read> fates: array<u32>;
@group(0) @binding(8) var<storage, read_write> states: array<State>;
// Те же состояния до шага: между ними тело за мелкие шаги и едет.
@group(0) @binding(9) var<storage, read> before: array<State>;
@group(0) @binding(10) var<storage, read> stuffs: array<Stuff>;
@group(0) @binding(11) var<storage, read_write> grains: array<Grain>;
// Что отдали узлу: масса и движение.
@group(0) @binding(12) var<storage, read_write> given: array<atomic<i32>>;
// Скорость узла и сколько в нём массы.
@group(0) @binding(13) var<storage, read_write> flow: array<vec4f>;
// Какие тела рядом с каждым квадратом сетки: сколько их и номера.
@group(0) @binding(14) var<storage, read_write> near: array<u32>;
// Толчок, вращение и масса того, что тело толкает.
@group(0) @binding(15) var<storage, read_write> nudges: array<atomic<i32>>;
// Насколько вещество уже изменило скорость тела за этот шаг и сколько его у тела было под боком.
@group(0) @binding(16) var<storage, read_write> swept: array<vec4f>;
// Лента: место каждой крупинки после шага, в долях сетки.
@group(0) @binding(17) var<storage, read_write> tape: array<u32>;
// Самая большая скорость шага и сколько раз число не поместилось.
@group(0) @binding(18) var<storage, read_write> heard: array<atomic<u32>>;
@group(0) @binding(19) var<storage, read_write> news: array<vec4f>;
var<immediate> order: Order;

const DT = 1.0 / 60.0;
// На сколько частей делят шаг, когда спрашивают, насколько вырос силуэт: см. `swelling`.
const SHARES = 20u;

const LIQUID = 0u;
const SPRINGY = 1u;
const PLASTIC = 2u;
const SNOW = 3u;
const SAND = 4u;

const SPOUT = 0u;
const BOX = 1u;

// Сторона квадрата, у которого свой список тел, и мест в списке. Те же числа — в `matter.rs`.
const TILE = 4u;
const NEAREST = 15u;
const RECORD = NEAREST + 1u;

// Целых единиц в единице движения и массы.
const WHOLE = 1048576.0;
// Больше этого узлу за раз не отдают: сумма не поместилась бы в целое число.
const MOST_GIVEN = 64.0;
// У толчков тела единица крупнее: их складывают тысячи крупинок.
const NUDGE = 16384.0;
// Быстрее крупинка не едет: иначе она перескакивала бы через клетки.
const FASTEST = 0.6;
// Ближе этого к стенке крупинка не подходит, в клетках.
const SKIN = 0.1;
// Узел ближе этого к стенке стоит уже за ней: иначе узел, который попал ровно на край, решал бы это последним знаком числа, и
// на каждой видеокарте по-своему.
const BEHIND = 0.01;
// Крупинок в клетке в покое: по ним сетка узнаёт плотность.
const FULL = 4.0;
// Какую долю разницы между своим объёмом и тем, что видно по сетке, вода поправляет за мелкий шаг.
const RECALL = 0.02;
// Крупинки лежат неровно, и сетка видит плотность чуть большей, чем она есть.
const EVEN = 0.97;
// Насколько вода помнит, что разошлась: сойдясь обратно, она не толкается, пока не займёт прежнее место.
const MOST_VOLUME = 1.03;
// Во столько раз просторнее обычного песок уже рассыпан. У поверхности кучи крупинка видит половину соседей: это ещё куча.
const LOOSE = 2.2;
// Во сколько раз круче песок теряет напор, чем набирал: отдача удара — корень из обратного.
const UNLOADS = 24.0;
// Насколько быстро, долей объёма за секунду, расходится песок, который лежит, и тот, который отскакивает.
const CALM_GROWTH = 0.1;
const HARD_GROWTH = 0.6;
// Медленнее этого, в единицах за секунду, вещество почти стоит, и такая доля скорости у него за секунду пропадает.
const SLOW = 0.8;
const SETTLES = 4.0;
// Во сколько раз слабее вода тянет, чем толкает.
const COHESION = 0.03;
// Сильнее этого вода не сжимается: дальше давление только росло бы.
const LEAST_VOLUME = 0.5;
const EMPTY = 0xffffffffu;

fn chance(seed: u32, number: u32, salt: u32) -> f32 {
    var mixed = seed * 747796405u + number * 2891336453u + salt * 277803737u + 1u;
    mixed = ((mixed >> ((mixed >> 28u) + 4u)) ^ mixed) * 277803737u;
    mixed = ((mixed >> 22u) ^ mixed) * 2654435769u;
    return f32((mixed ^ (mixed >> 16u)) >> 8u) / 16777216.0;
}

fn stuff_of(kin: u32) -> u32 { return order.step * order.matters + kin - 1u; }
fn on_world(at: vec2f) -> vec2f { return order.corner + at * order.cell; }
fn on_grid(at: vec2f) -> vec2f { return (at - order.corner) / order.cell; }
// Единицы в секунду — в клетки за мелкий шаг.
fn paced(speed: vec2f) -> vec2f { return speed * DT / (f32(order.shares) * order.cell); }

fn misses(clip: u32, body: u32) -> bool {
    let bit = clip * order.words * 32u + bodies[body].clip;
    return (strangers[bit / 32u] >> (bit % 32u) & 1u) == 1u;
}

// ---- Где тело сейчас ----

struct Ride { place: vec3f, speed: vec3f }

// Тело в доле шага `part` и его скорость вместе с тем, что вещество ему уже прибавило.
fn ride_of(body: u32, part: f32) -> Ride {
    let own = now(order.step, body);
    var start = before[body].pose.xyz;
    var end = states[body].pose.xyz;
    if own.motion == 1u {
        start = own.held_from.xyz;
        end = own.held_to.xyz;
    } else if own.released > 0u {
        start = own.held_from.xyz;
    }
    if is_knot(body) {
        start.z = 0.0;
        end.z = 0.0;
    }
    return Ride(mix(start, end, part), (end - start) / DT + swept[body].xyz);
}

// ---- Кто рядом ----

@compute @workgroup_size(64)
fn around(@builtin(global_invocation_id) id: vec3u) {
    let across = tiles_across();
    let down = (order.height + TILE - 1u) / TILE;
    if id.x >= across * down { return; }
    let tile = vec2u(id.x % across, id.x / across);
    let middle = on_world((vec2f(tile) + 0.5) * f32(TILE));
    // Крупинка из этого квадрата за шаг отъезжает и заглядывает на узел дальше себя.
    let margin = order.cell * (f32(TILE) * 0.7072 + 2.0 + FASTEST * f32(order.shares) * 0.5);
    var count = 0u;
    for (var body = 0u; body < order.bodies && count < NEAREST; body++) {
        if now(order.step, body).motion == 0u { continue; }
        let reach = reach_of(order.step, body) + margin;
        let start = ride_of(body, 0.0).place.xy;
        let way = ride_of(body, 1.0).place.xy - start;
        let along = clamp(dot(middle - start, way) / max(dot(way, way), 1e-9), 0.0, 1.0);
        let gap = middle - start - way * along;
        if dot(gap, gap) > reach * reach { continue; }
        // У длинного и пустого внутри предмета круг намного больше его самого.
        let ride = ride_of(body, 0.5);
        let local = turned(-ride.place.z, middle - ride.place.xy);
        let turning = abs(ride.speed.z) * DT * reach;
        if abs(away(form_of(order.step, body), local)) > margin + length(way) + turning && away(form_of(order.step, body), local) > 0.0 { continue; }
        near[id.x * RECORD + 1u + count] = body;
        count++;
    }
    near[id.x * RECORD] = count;
}

fn tiles_across() -> u32 { return (order.width + TILE - 1u) / TILE; }

fn tile_at(at: vec2f) -> u32 {
    let tile = vec2u(clamp(at, vec2f(0.0), vec2f(vec2u(order.width, order.height)) - 1.0)) / TILE;
    return (tile.y * tiles_across() + tile.x) * RECORD;
}

// ---- Появление ----

@compute @workgroup_size(64)
fn pour(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.grains { return; }
    for (var matter = 0u; matter < order.matters; matter++) {
        let stuff = stuffs[order.step * order.matters + matter];
        if stuff.is_gone == 1u && grains[id.x].kin == matter + 1u { grains[id.x].kin = 0u; }
        if id.x < stuff.first || id.x >= stuff.until { continue; }
        grains[id.x] = fresh(stuff, id.x - stuff.first, matter + 1u, id.x);
    }
}

// Где источник в конце шага и в начале. Отпущенный сосуд едет сам, и где он, знает только расчёт.
fn stands_of(stuff: Stuff) -> array<vec4f, 2> {
    if stuff.vessel != NOBODY && now(order.step, stuff.vessel).motion == 2u {
        let size = size_of(order.step, stuff.vessel);
        return array(vec4f(ride_of(stuff.vessel, 0.0).place, size), vec4f(ride_of(stuff.vessel, 1.0).place, size));
    }
    return array(stuff.from_, stuff.to);
}

fn fresh(stuff: Stuff, number: u32, kin: u32, slot: u32) -> Grain {
    var grain: Grain;
    grain.strain = vec4f(0.0, 0.0, 0.0, select(0.0, 1.0, stuff.build == LIQUID || stuff.build == SNOW));
    let luck = vec2f(chance(stuff.seed, slot, 1u), chance(stuff.seed, slot, 2u));
    var local: vec2f;
    if stuff.origin == SPOUT {
        // Те, кто вылетел в начале шага, уже успели отлететь.
        let count = f32(stuff.until - stuff.first);
        let along = (f32(number) + luck.x) / count;
        let place = mix(stuff.from_, stuff.to, 1.0 - along);
        let way = vec2f(cos(place.z), sin(place.z));
        // Соседи по времени встают в разные места поперёк струи: иначе она шла бы волнами.
        let across = fract(f32(slot) * 0.61803399 + luck.y * 0.1) - 0.5;
        local = way * stuff.spout.y * DT * along + vec2f(-way.y, way.x) * across * stuff.spout.x * place.w;
        let own = (stuff.to.xy - stuff.from_.xy) / DT;
        grain.speed = paced(way * stuff.spout.y + own);
        grain.at = on_grid(place.xy + local);
    } else {
        let stands = stands_of(stuff);
        let to = stands[1];
        var share: vec2f;
        if stuff.row > 0u {
            let is_rising = stuff.born != EMPTY;
            let own = select(number, slot - stuff.born, is_rising);
            let place = vec2u(own % stuff.row, own / stuff.row);
            share = (vec2f(place) + 0.5 + (luck - 0.5) * 0.6) * (order.cell * 0.5) / to.w / stuff.bounds.zw;
            if is_rising { share.y = 1.0 - share.y; }
        } else {
            share = vec2f(luck.x, 1.0 - luck.y * stuff.level);
        }
        local = stuff.bounds.xy + share * stuff.bounds.zw;
        let is_out = any(share > vec2f(1.0)) || any(share < vec2f(0.0)) || (stuff.origin != BOX && away_one(forms[stuff.form], 1.0, local) > 0.0);
        if is_out { return grain; }
        let arm = turned(to.z, local * to.w);
        grain.at = on_grid(to.xy + arm);
        let own = (to.xyz - stands[0].xyz) / DT;
        grain.speed = paced(at_arm(own, arm));
    }
    grain.kin = kin;
    return grain;
}

// ---- Стенки ----

struct Wall {
    // Тело или край кадра.
    who: u32,
    // Куда от стенки наружу и сколько до неё, в клетках.
    normal: vec2f,
    away: f32,
    // Скорость стенки в этом месте, в клетках за мелкий шаг.
    speed: vec2f,
    // Плечо точки касания, в единицах расчёта.
    arm: vec2f,
    grip: f32,
}

// С какой стороны края вещество: единица — снаружи, минус единица — налито внутрь.
fn side_of(stuff: Stuff, body: u32) -> f32 { return select(1.0, -1.0, body == stuff.vessel); }

fn wall_of(body: u32, part: f32, at: vec2f, facing: f32) -> Wall {
    let ride = ride_of(body, part);
    let arm = on_world(at) - ride.place.xy;
    let local = turned(-ride.place.z, arm);
    let side = outside(form_of(order.step, body), local) * facing;
    let normal = turned(ride.place.z, side.xy);
    let speed = at_arm(ride.speed, arm) + normal * facing * swelling(order.step, body, local) * f32(SHARES) / DT;
    return Wall(body, normal, side.z / order.cell, paced(speed), arm - normal * side.z, now(order.step, body).friction);
}

fn edge_of(edge: u32, at: vec2f) -> Wall {
    let side = beyond_edge(order.step, EDGE + edge, on_world(at));
    return Wall(EDGE + edge, side.xy, side.z / order.cell, vec2f(0.0), vec2f(0.0), 1.0);
}

// Стоит ли тело между двумя точками. Идёт от одной к другой шагами длиной до ближайшего края: тоньше шага стенок не бывает.
fn blocks(body: u32, part: f32, from_: vec2f, to: vec2f, facing: f32) -> bool {
    let ride = ride_of(body, part);
    let form = form_of(order.step, body);
    let start = turned(-ride.place.z, on_world(from_) - ride.place.xy);
    let end = turned(-ride.place.z, on_world(to) - ride.place.xy);
    let far = distance(start, end);
    let way = (end - start) / max(far, 1e-9);
    let least = order.cell * 0.02;
    var gone = 0.0;
    var gap = away(form, start) * facing;
    // Кто уже внутри, того вытолкнут, а пока сетка ему не помеха: иначе его бы заперло.
    if gap <= BEHIND * order.cell { return false; }
    if away(form, end) * facing <= BEHIND * order.cell { return true; }
    for (var look = 0u; look < 12u; look++) {
        gone += max(gap, least);
        if gone >= far { return false; }
        gap = away(form, start + way * gone) * facing;
        if gap <= 0.0 { return true; }
    }
    // Точка едет вдоль самого края и за него не зашла.
    return false;
}

// Скорость без движения в стенку. Трение съедает и ту, что вдоль неё.
fn held(stuff: Stuff, wall: Wall, speed: vec2f) -> vec2f {
    let own = speed - wall.speed;
    let toward = dot(own, wall.normal);
    if toward >= 0.0 { return speed; }
    let along = own - wall.normal * toward;
    let slides = length(along);
    let kept = max(slides + stuff.grip * wall.grip * toward, 0.0) * (1.0 - stuff.sticky);
    return wall.speed + along / max(slides, 1e-9) * kept;
}

// Какую скорость вдоль стенки съедает трение, когда вещество прижато к ней с такой силой.
fn rubbing(stuff: Stuff, wall: Wall, speed: vec2f, presses: f32) -> vec2f {
    let own = speed - wall.speed;
    let along = own - wall.normal * dot(own, wall.normal);
    let slides = length(along);
    return along / max(slides, 1e-9) * min(stuff.grip * wall.grip * presses / stuff.weight, slides);
}

fn whole_of(number: f32) -> i32 { return i32(round(number * WHOLE)); }

// ---- Крупинки отдают ----

struct Weights { base: vec2f, part: vec2f, across: vec3f, down: vec3f }

fn weights_at(at: vec2f) -> Weights {
    let base = floor(at - 0.5);
    let part = at - base;
    let one = 1.5 - part;
    let two = part - 1.0;
    let three = part - 0.5;
    return Weights(
        base,
        part,
        vec3f(0.5 * one.x * one.x, 0.75 - two.x * two.x, 0.5 * three.x * three.x),
        vec3f(0.5 * one.y * one.y, 0.75 - two.y * two.y, 0.5 * three.y * three.y),
    );
}

// Главные растяжения симметричной матрицы и направление первого.
struct Axes { long: vec2f, way: vec2f }

fn axes_of(strain: vec3f) -> Axes {
    let middle = (strain.x + strain.z) * 0.5;
    let half = (strain.x - strain.z) * 0.5;
    let far = sqrt(half * half + strain.y * strain.y);
    var way = vec2f(1.0, 0.0);
    if far > 1e-9 {
        // Из двух равных записей берут ту, где вычитания нет: у второй пропали бы знаки.
        way = select(vec2f(strain.y, far - half), vec2f(far + half, strain.y), half >= 0.0);
        way = normalize(way);
    }
    return Axes(vec2f(middle + far, middle - far), way);
}

fn matrix_of(long: vec2f, way: vec2f) -> vec3f {
    let one = way * way;
    let cross = way.x * way.y;
    return vec3f(long.x * one.x + long.y * one.y, (long.x - long.y) * cross, long.x * one.y + long.y * one.x);
}

// Логарифм единицы с прибавкой и обратное к нему. Обычные рядом с нулём неточны, и на каждой видеокарте по-своему.
fn log_grown(x: vec2f) -> vec2f {
    let t = x / (2.0 + x);
    let square = t * t;
    let near_ = 2.0 * t * (1.0 + square * (1.0 / 3.0 + square * (0.2 + square * (1.0 / 7.0 + square / 9.0))));
    return select(log(max(1.0 + x, vec2f(1e-4))), near_, abs(x) < vec2f(0.5));
}

fn exp_grown(x: vec2f) -> vec2f {
    let near_ = x * (1.0 + x * (0.5 + x * (1.0 / 6.0 + x * (1.0 / 24.0 + x * (1.0 / 120.0 + x / 720.0)))));
    return select(exp(x) - 1.0, near_, abs(x) < vec2f(0.4));
}

// Насколько крупинка упирается: симметричная матрица. Больше нуля — тянет к себе.
fn stress_of(stuff: Stuff, grain: Grain) -> vec3f {
    let spin = grain.spin;
    var pull = vec3f(2.0 * spin.x, spin.y + spin.z, 2.0 * spin.w) * stuff.thick;
    if stuff.build == LIQUID {
        // Разлетаясь, капли немного тянут друг друга: так держится струя.
        let over = 1.0 - grain.strain.w;
        let press = stuff.bulk * select(over * COHESION, over, over > 0.0);
        return pull - vec3f(press, 0.0, press);
    }
    let axes = axes_of(grain.strain.xyz);
    let long = 0.5 * log_grown(axes.long);
    var firm = 1.0;
    if stuff.build == SNOW { firm = clamp(exp(stuff.harden * (1.0 - grain.strain.w)), 0.1, 6.0); }
    let whole = stuff.bulk * (long.x + long.y);
    return pull + firm * matrix_of(2.0 * stuff.shear * long + whole, axes.way);
}

@compute @workgroup_size(64)
fn give(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.grains { return; }
    var grain = grains[id.x];
    if grain.kin == 0u { return; }
    let stuff = stuffs[stuff_of(grain.kin)];
    let weights = weights_at(grain.at);
    let pull = stress_of(stuff, grain);
    let turn = grain.spin * stuff.weight - vec4f(pull.x, pull.y, pull.y, pull.z);
    let whole = grain.speed * stuff.weight;
    let part = (f32(order.share) + 0.5) / f32(order.shares);
    let list = tile_at(grain.at);
    let count = near[list];
    var unseen = 0u;
    var lost = vec2f(0.0);
    for (var node = 0u; node < 9u; node++) {
        let step = vec2f(f32(node % 3u), f32(node / 3u));
        let at = weights.base + step;
        let gap = step - weights.part;
        let share = weights.across[node % 3u] * weights.down[node / 3u];
        let moves = share * (whole + turn.xy * gap.x + turn.zw * gap.y);
        if is_hidden(stuff, list, count, part, grain.at, at) {
            unseen |= 1u << node;
            lost += moves;
            continue;
        }
        let slot = (u32(at.y) * order.width + u32(at.x)) * 3u;
        let mass = share * stuff.weight;
        let is_over = any(abs(moves) > vec2f(MOST_GIVEN));
        if is_over { atomicAdd(&heard[1], 1u); }
        let sent = clamp(moves, vec2f(-MOST_GIVEN), vec2f(MOST_GIVEN));
        atomicAdd(&given[slot], whole_of(mass));
        atomicAdd(&given[slot + 1u], whole_of(sent.x));
        atomicAdd(&given[slot + 2u], whole_of(sent.y));
    }
    grains[id.x].unseen = unseen;
    grains[id.x].lost = lost;
}

fn is_hidden(stuff: Stuff, list: u32, count: u32, part: f32, from_: vec2f, node: vec2f) -> bool {
    if any(node < vec2f(0.0)) || any(node >= vec2f(vec2u(order.width, order.height))) { return true; }
    for (var edge = 0u; edge < 4u; edge++) {
        if (stuff.edges >> edge & 1u) == 0u { continue; }
        if edge_of(edge, node).away < BEHIND && edge_of(edge, from_).away >= BEHIND { return true; }
    }
    for (var number = 0u; number < count; number++) {
        let body = near[list + 1u + number];
        if misses(stuff.clip, body) { continue; }
        if blocks(body, part, from_, node, side_of(stuff, body)) { return true; }
    }
    return false;
}

// ---- Сетка ----

@compute @workgroup_size(64)
fn stir(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width * order.height { return; }
    let slot = id.x * 3u;
    let mass = f32(atomicExchange(&given[slot], 0)) / WHOLE;
    let moves = vec2f(f32(atomicExchange(&given[slot + 1u], 0)), f32(atomicExchange(&given[slot + 2u], 0))) / WHOLE;
    if mass <= 0.0 {
        flow[id.x] = vec4f(0.0);
        return;
    }
    let weather = steps[order.step];
    let at = on_world(vec2f(f32(id.x % order.width), f32(id.x / order.width)));
    // Сколько единиц в секунду в одной клетке за мелкий шаг.
    let brisk = order.cell * f32(order.shares) / DT;
    var speed = moves / mass;
    speed += paced(weather.gravity + pushed(order.step, at, speed * brisk)) * DT / f32(order.shares);
    flow[id.x] = vec4f(speed, mass, 0.0);
}

// ---- Крупинки забирают ----

@compute @workgroup_size(64)
fn take(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.grains { return; }
    var grain = grains[id.x];
    if grain.kin == 0u { return; }
    let stuff = stuffs[stuff_of(grain.kin)];
    let weights = weights_at(grain.at);
    let list = tile_at(grain.at);
    let count = near[list];
    let part = (f32(order.share) + 0.5) / f32(order.shares);

    // Скорость, которую крупинка находит за стенкой: своя, но без движения в неё.
    var ghost = grain.speed;
    var wall = Wall(NOBODY, vec2f(0.0), NOWHERE, vec2f(0.0), vec2f(0.0), 0.0);
    if grain.unseen != 0u {
        for (var number = 0u; number < count + 4u; number++) {
            let own = nth_wall(stuff, list, number, part, grain.at);
            if own.away > 2.2 { continue; }
            ghost = held(stuff, own, ghost);
            if own.away < wall.away { wall = own; }
        }
    }
    var speed = vec2f(0.0);
    var spin = vec4f(0.0);
    var mass = 0.0;
    var hidden = 0.0;
    for (var node = 0u; node < 9u; node++) {
        let step = vec2f(f32(node % 3u), f32(node / 3u));
        let share = weights.across[node % 3u] * weights.down[node / 3u];
        var its = ghost;
        if (grain.unseen >> node & 1u) == 0u {
            let at = weights.base + step;
            let own = flow[u32(at.y) * order.width + u32(at.x)];
            its = own.xy;
            mass += share * own.z;
        } else {
            hidden += share;
        }
        speed += share * its;
        let gap = step - weights.part;
        spin += 4.0 * share * vec4f(its * gap.x, its * gap.y);
    }
    // Движение, которое не досталось узлам за стенкой и не вернулось к крупинке, забирает стенка.
    var push = grain.lost - ghost * hidden * stuff.weight;
    if wall.who != NOBODY {
        // Стенку прижимает весь столб над крупинкой, а не только она сама: от этого давления и трение.
        let rubbed = rubbing(stuff, wall, speed, max(-dot(push, wall.normal), 0.0));
        speed -= rubbed;
        push += rubbed * stuff.weight;
    }
    if wall.who < EDGE { nudge(wall, push, hidden * stuff.weight); }

    speed = blown(stuff, speed, mass);
    let fast = length(speed);
    // Почти замершее вещество успокаивается само: крупинки в нём толкались бы без конца.
    let calm = order.cell * f32(order.shares) / DT * fast / SLOW;
    if calm < 1.0 { speed *= 1.0 - (1.0 - calm) * SETTLES * DT / f32(order.shares); }
    atomicMax(&heard[0], bitcast<u32>(fast));
    if fast > FASTEST { speed *= FASTEST / fast; }
    grain = settled(stuff, grain, spin, mass / max(1.0 - hidden, 0.25));
    grain.spin = spin * stuff.lively;
    let went = moved(stuff, list, count, grain.at, speed);
    grain.at = went.xy;
    grain.speed = went.zw;
    // За краем сетки вещества нет.
    let last = vec2f(vec2u(order.width, order.height)) - 3.0;
    if any(grain.at < vec2f(2.0)) || any(grain.at > last) { grain.kin = 0u; }
    grains[id.x] = grain;
}

// Стенки по порядку: сначала тела рядом, потом края кадра. Чужая или выключенная стоит бесконечно далеко.
fn nth_wall(stuff: Stuff, list: u32, number: u32, part: f32, at: vec2f) -> Wall {
    let count = near[list];
    if number < count {
        let body = near[list + 1u + number];
        if !misses(stuff.clip, body) { return wall_of(body, part, at, side_of(stuff, body)); }
    } else if (stuff.edges >> (number - count) & 1u) == 1u {
        return edge_of(number - count, at);
    }
    return Wall(NOBODY, vec2f(0.0), NOWHERE, vec2f(0.0), vec2f(0.0), 0.0);
}

fn nudge(wall: Wall, push: vec2f, mass: f32) {
    let slot = wall.who * 4u;
    atomicAdd(&nudges[slot], i32(round(push.x * NUDGE)));
    atomicAdd(&nudges[slot + 1u], i32(round(push.y * NUDGE)));
    atomicAdd(&nudges[slot + 2u], i32(round(crossed(wall.arm, push) * NUDGE)));
    atomicAdd(&nudges[slot + 3u], i32(round(mass * NUDGE)));
}

// Ветер трогает только поверхность: внутри вещества воздуха нет.
fn blown(stuff: Stuff, speed: vec2f, mass: f32) -> vec2f {
    let weather = steps[order.step];
    if all(weather.wind == vec2f(0.0)) && weather.drag == 0.0 { return speed; }
    let open = clamp(1.3 - mass / (FULL * stuff.weight), 0.0, 1.0);
    let rate = weather.drag * stuff.windage * open / stuff.weight;
    return mix(speed, paced(weather.wind), 1.0 - exp(-rate * DT / f32(order.shares)));
}

// Растяжение после мелкого шага и то, чего вещество уже не вернёт.
fn settled(stuff: Stuff, old: Grain, spin: vec4f, mass: f32) -> Grain {
    var grain = old;
    let grows = spin.x + spin.w;
    if stuff.build == LIQUID {
        var volume = grain.strain.w * (1.0 + clamp(grows, -0.3, 0.3));
        // Сложенная из мелких шагов ошибка копится, а сетка видит, сколько вещества здесь на самом деле.
        let seen = FULL * stuff.weight / max(mass, 1e-3);
        volume = mix(volume, min(seen * EVEN, MOST_VOLUME), RECALL);
        grain.strain.w = clamp(volume, LEAST_VOLUME, MOST_VOLUME);
        return grain;
    }
    let old_strain = mat2x2f(grain.strain.xy, grain.strain.yz);
    let change = mat2x2f(vec2f(1.0 + spin.x, spin.y), vec2f(spin.z, 1.0 + spin.w));
    let turn = mat2x2f(spin.xy, spin.zw);
    let fresh_strain = turn + transpose(turn) + turn * transpose(turn) + change * old_strain * transpose(change);
    let axes = axes_of(vec3f(fresh_strain[0].x, 0.5 * (fresh_strain[0].y + fresh_strain[1].x), fresh_strain[1].y));
    var long = 0.5 * log_grown(min(axes.long, vec2f(1e4)));
    let middle = (long.x + long.y) * 0.5;
    let twist = (long.x - long.y) * 0.5;
    switch stuff.build {
        case PLASTIC: {
            let most = stuff.hold;
            let kept = clamp(twist, -most, most);
            // Рваться глине незачем: растянутая, она просто остаётся большей.
            let least = min(middle, 0.02);
            long = vec2f(least + kept, least - kept);
        }
        case SNOW: {
            let kept = clamp(long, vec2f(-stuff.crush), vec2f(stuff.split));
            grain.strain.w = clamp(grain.strain.w * exp(long.x + long.y - kept.x - kept.y), 0.6, 1.4);
            long = kept;
        }
        case SAND: {
            long = poured(stuff, &grain, deadened(long, grows), FULL * stuff.weight / max(mass, 1e-3));
        }
        default: { long = clamp(long, vec2f(-1.2), vec2f(1.2)); }
    }
    grain.strain = vec4f(matrix_of(exp_grown(2.0 * long), axes.way), grain.strain.w);
    return grain;
}

// Песок не пружинит: ударившись, он распрямляется много быстрее, чем разлетается, и толкать его уже нечему. Лежащего это не
// касается: он расходится медленно, и без опоры куча бы оплыла.
fn deadened(long: vec2f, grows: f32) -> vec2f {
    let whole = long.x + long.y;
    let rate = grows * f32(order.shares) / DT;
    if whole >= 0.0 || rate <= 0.0 { return long; }
    let lost = grows * UNLOADS * smoothstep(CALM_GROWTH, HARD_GROWTH, rate);
    return long + min(lost, -whole) * 0.5;
}

// Песок держит сдвиг, только пока его прижимают. Объём, который он набрал, пока рассыпался, он потом отдаёт.
// `seen` — во сколько раз просторнее, чем в плотной куче, сейчас вокруг крупинки по сетке.
fn poured(stuff: Stuff, grain: ptr<function, Grain>, long: vec2f, seen: f32) -> vec2f {
    // Крупинки, между которыми пусто, друг на друга не опираются: иначе песок, разорванный на лету, повисал бы рядами.
    if seen > LOOSE {
        (*grain).strain.w = log(LOOSE);
        return vec2f(0.0);
    }
    let extra = (*grain).strain.w;
    let own = long + extra * 0.5;
    let whole = own.x + own.y;
    let twist = own - whole * 0.5;
    let far = length(twist);
    if whole >= 0.0 || far < 1e-9 {
        if whole >= 0.0 {
            (*grain).strain.w = clamp(extra + long.x + long.y, 0.0, log(LOOSE));
            return vec2f(0.0);
        }
        (*grain).strain.w = 0.0;
        return own;
    }
    let slips = far + (stuff.bulk + stuff.shear) / stuff.shear * whole * stuff.hold;
    if slips <= 0.0 {
        (*grain).strain.w = 0.0;
        return own;
    }
    (*grain).strain.w = 0.0;
    return own - twist / far * slips;
}

// Едет, но не сквозь стенки: место и скорость.
fn moved(stuff: Stuff, list: u32, count: u32, from_: vec2f, speed: vec2f) -> vec4f {
    let part = f32(order.share + 1u) / f32(order.shares);
    var at = from_ + speed;
    var own = speed;
    for (var number = 0u; number < count + 4u; number++) {
        var wall = nth_wall(stuff, list, number, part, at);
        if wall.away > 3.0 { continue; }
        var is_through = false;
        if wall.who < EDGE && wall.away > -1.0 {
            is_through = blocks(wall.who, part, from_, at, side_of(stuff, wall.who));
            // Тонкую стенку проскочить нельзя: крупинка останется с той стороны, откуда пришла.
            if is_through {
                wall = nth_wall(stuff, list, number, part, from_);
                at = from_;
            }
        }
        if wall.away >= SKIN && !is_through { continue; }
        let kept = held(stuff, wall, own);
        if wall.who < EDGE { nudge(wall, (own - kept) * stuff.weight, 0.0); }
        own = kept;
        // Кто оказался глубоко внутри, того выводят не рывком.
        at += wall.normal * clamp(SKIN - wall.away, 0.0, 0.5);
    }
    return vec4f(at, own);
}

// ---- Тела забирают толчки ----

// Мокро ли в этом месте и какой плотности там жидкость. Ноль — сухо.
fn wet_at(at: vec2f) -> f32 {
    let node = vec2i(round(on_grid(at)));
    if any(node < vec2i(0)) || any(node >= vec2i(vec2u(order.width, order.height))) { return 0.0; }
    let mass = flow[u32(node.y) * order.width + u32(node.x)].z / FULL;
    return select(0.0, mass, mass > 0.4);
}

// Упирается ли тело в этой точке своего края в другое тело или в край кадра.
fn is_propped(body: u32, at: vec2f) -> bool {
    let close = order.cell * 0.6;
    let own = now(order.step, body);
    for (var edge = 0u; edge < 4u; edge++) {
        if (own.edges >> edge & 1u) == 1u && beyond_edge(order.step, EDGE + edge, at).z < close { return true; }
    }
    let list = tile_at(on_grid(at));
    for (var number = 0u; number < near[list]; number++) {
        let other = near[list + 1u + number];
        if other == body || is_stranger(body, other) { continue; }
        let ride = ride_of(other, 1.0);
        if away(form_of(order.step, other), turned(-ride.place.z, at - ride.place.xy)) < close { return true; }
    }
    return false;
}

// Между предметом и тем, к чему он прижался, вода натекает, а на сетке для неё там места нет: без этого лёгкая плашка
// лежала бы на дне или висела на стенке вечно. Прижавшийся предмет выталкивает не слабее, чем велит закон Архимеда, а с боков
// вода его просто не прижимает. `change` — что вещество уже сделало со скоростью тела за шаг.
fn seeping(body: u32, change: vec2f) -> vec2f {
    let pull = steps[order.step].gravity;
    let heavy = length(pull);
    var is_liquid = false;
    for (var matter = 0u; matter < order.matters; matter++) {
        is_liquid |= stuffs[order.step * order.matters + matter].build == LIQUID;
    }
    if heavy == 0.0 || !is_liquid { return vec2f(0.0); }
    let down = pull / heavy;
    let side = vec2f(-down.y, down.x);
    let middle = ride_of(body, 1.0).place.xy;
    let far = reach_of(order.step, body) + order.cell;
    let gap = order.cell * 1.2;
    let low = far - gap_before(body, middle + down * far, -down, far);
    let high = far - gap_before(body, middle - down * far, down, far);
    // Какая доля высоты стоит в воде с каждой стороны и сколько мест там подпёрто.
    const LOOKS = 8u;
    var wet = vec2f(0.0);
    var propped = vec2f(0.0);
    for (var look = 0u; look < LOOKS; look++) {
        let level = middle + down * mix(low, -high, (f32(look) + 0.5) / f32(LOOKS));
        for (var end = 0u; end < 2u; end++) {
            let way = side * select(-1.0, 1.0, end == 1u);
            let edge = far - gap_before(body, level + way * far, -way, far);
            wet[end] += wet_at(level + way * (edge + gap)) / f32(LOOKS);
            propped[end] += f32(is_propped(body, level + way * edge)) / f32(LOOKS);
        }
    }
    var seeps = vec2f(0.0);
    for (var end = 0u; end < 2u; end++) {
        let way = side * select(-1.0, 1.0, end == 1u);
        if propped[end] > 0.0 && wet[1u - end] > wet[end] { seeps -= way * max(dot(change, way), 0.0); }
    }
    var is_held = any(propped > vec2f(0.0));
    for (var place = -1; place <= 1; place++) {
        is_held |= is_propped(body, middle + down * low + side * f32(place) * far * 0.5);
    }
    if is_held {
        // Уровень попадает между двумя пробами: берут нижнюю, чтобы плавающее у стенки не подбрасывало.
        let sunk = max(max(wet.x, wet.y) - 1.0 / f32(LOOKS), 0.0);
        let lift = sunk / max(now(order.step, body).weight, 1e-3) * heavy * DT;
        seeps -= down * max(lift + dot(change, down), 0.0) * f32(lift > 0.0);
    }
    return seeps;
}

// С какой скоростью, в единицах за секунду, вещество обтекает тело со всех сторон в среднем.
fn briskness(body: u32) -> f32 {
    const LOOKS = 12u;
    let middle = ride_of(body, 1.0).place.xy;
    let far = reach_of(order.step, body) + order.cell;
    var sum = vec2f(0.0);
    for (var look = 0u; look < LOOKS; look++) {
        let turn = 6.2831853 * f32(look) / f32(LOOKS);
        let way = vec2f(cos(turn), sin(turn));
        let edge = far - gap_before(body, middle + way * far, -way, far);
        let node = vec2i(round(on_grid(middle + way * (edge + order.cell * 1.5))));
        if any(node < vec2i(0)) || any(node >= vec2i(vec2u(order.width, order.height))) { continue; }
        let own = flow[u32(node.y) * order.width + u32(node.x)];
        sum += own.xy;
    }
    return length(sum) / f32(LOOKS) * order.cell * f32(order.shares) / DT;
}

// Сколько пройти от точки до края тела в эту сторону, но не дальше `most`.
fn gap_before(body: u32, from_: vec2f, way: vec2f, most: f32) -> f32 {
    let ride = ride_of(body, 1.0);
    let form = form_of(order.step, body);
    var gone = 0.0;
    for (var look = 0u; look < 12u && gone < most; look++) {
        let gap = away(form, turned(-ride.place.z, from_ + way * gone - ride.place.xy));
        if gap < order.cell * 0.05 { break; }
        gone += gap;
    }
    return min(gone, most);
}

@compute @workgroup_size(64)
fn heed(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.bodies { return; }
    let slot = id.x * 4u;
    let push = vec4f(
        f32(atomicExchange(&nudges[slot], 0)),
        f32(atomicExchange(&nudges[slot + 1u], 0)),
        f32(atomicExchange(&nudges[slot + 2u], 0)),
        f32(atomicExchange(&nudges[slot + 3u], 0)),
    ) / NUDGE;
    let own = now(order.step, id.x);
    if own.motion == 2u {
        // Крупинка занимает четверть клетки, а масса у тел считается по площади.
        let grain = order.cell * order.cell / FULL;
        let grown = own.held_to.w;
        let heavy = max(own.weight, 1e-3) * grown * grown / bodies[id.x].light;
        // Лёгкое тело и вода рядом с ним меняют скорость вместе: иначе его бросало бы из стороны в сторону.
        let shared_ = heavy / (heavy + push.w * grain);
        let brisk = order.cell * f32(order.shares) / DT * grain * shared_;
        var turns = 0.0;
        if own.is_upright == 0u && !is_knot(id.x) {
            turns = push.z * bodies[id.x].nimble / pow(grown, 4.0) / max(own.weight, 1e-3);
        }
        // Тяжесть шага телу уже дали целиком, а разгоняет она и воду вместе с ним: лишнее возвращают. Иначе лёгкое почти не
        // всплывало бы.
        let eased = steps[order.step].gravity * (shared_ - 1.0) * DT / f32(order.shares);
        swept[id.x] += vec4f(vec3f(push.xy / heavy, turns) * brisk + vec3f(eased, 0.0), push.w);
    }
    if order.share + 1u < order.shares { return; }
    if own.motion != 2u { return; }
    if swept[id.x].w > 0.0 && !is_knot(id.x) {
        swept[id.x] += vec4f(seeping(id.x, swept[id.x].xy), 0.0, 0.0);
    }
    var change = swept[id.x].xyz;
    // Спящему телу тяжести шага не давали: без неё ровное давление воды каждый раз подбрасывало бы его.
    let is_asleep = states[id.x].pose.w >= REST;
    if is_asleep { change += vec3f(steps[order.step].gravity * DT, 0.0); }
    // Лёжа на дне, тело под ровным давлением не просыпается.
    const WAKES = 0.12;
    if is_asleep && length(change.xy) + abs(change.z) * reach_of(order.step, id.x) > WAKES { states[id.x].pose.w = 0.0; }
    var speed = states[id.x].speed + change;
    if swept[id.x].w > 0.0 {
        // Плоское дно ложится на воду всей площадью разом, и сжатый слой крупинок отдал бы больше, чем получил. Вещество
        // не разгоняет тело быстрее, чем движется само, а выталкивает его не резче двух тяжестей.
        let most = max(length(states[id.x].speed.xy), briskness(id.x)) + 2.0 * length(steps[order.step].gravity) * DT;
        speed *= min(most / max(length(speed.xy), 1e-6), 1.0);
    }
    // Почти стоячее вещество держит тело, а не качает его.
    let fast = length(speed.xy) + abs(speed.z) * reach_of(order.step, id.x);
    if swept[id.x].w > 0.0 && fast < SLOW {
        // Чем легче тело рядом с водой под ним, тем заметнее его толкают отдельные крупинки.
        let grown = own.held_to.w;
        let heavy = max(own.weight, 1e-3) * grown * grown / bodies[id.x].light;
        let around_ = swept[id.x].w / f32(order.shares) * order.cell * order.cell / FULL;
        let light = clamp(around_ / heavy, 1.0, 4.0);
        speed *= 1.0 - min((1.0 - fast / SLOW) * SETTLES * 3.0 * light * DT, 0.9);
    }
    states[id.x].speed = speed;
}

// ---- Лента ----

@compute @workgroup_size(64)
fn tell(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.grains { return; }
    let grain = grains[id.x];
    let place = order.told * order.grains + id.x;
    if grain.kin == 0u {
        tape[place] = EMPTY;
        return;
    }
    let side = vec2f(vec2u(order.width, order.height));
    // Последнее число занято: им отмечают пустое место.
    let share = vec2u(round(clamp(grain.at / side, vec2f(0.0), vec2f(1.0)) * 65534.0));
    tape[place] = share.x | share.y << 16u;
}

@compute @workgroup_size(1)
fn report() {
    let fast = bitcast<f32>(atomicExchange(&heard[0], 0u));
    let brisk = order.cell * f32(order.shares) / DT;
    news[order.step] = vec4f(fast * brisk, f32(atomicExchange(&heard[1], 0u)), 0.0, 0.0);
}
