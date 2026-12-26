// Круги на воде: поверхность, на которую смотрят сверху. Работает после того, как тела прошли шаг: они гонят волну и
// останавливают её, а вода их — нет. Читается вместе с `shape.wgsl`, `bodies.wgsl` и `near.wgsl`.
//
// Для каждой клетки хранят высоту воды и скорость, с которой та меняется. Шаг: найти берега и насколько каждый из них подвинулся
// (`bank`); несколько раз качнуть воду (`sway`), в первый раз — вместе с упавшими каплями; записать высоту на ленту (`tell`).
//
// У каждого клипа свой слой воды: у одного дождь, у другого — ничего.

struct Ripples {
    clip: u32,
    // От каких краёв кадра волна отражается: по биту на край.
    edges: u32,
    // Останавливают ли волну тела.
    is_banked: u32,
    is_gone: u32,
    // Куда падают капли: середина и половины сторон.
    place: vec2f,
    half: vec2f,
    turn: f32,
    // Радиус капли и её сила.
    radius: f32,
    depth: f32,
    // Насколько неровно они падают: ноль — как метроном, единица — как дождь.
    uneven: f32,
    // Сколько капель упало к началу и к концу шага.
    fallen: vec2f,
    // Скорость волны, единиц в секунду, и какая доля её силы остаётся после шага.
    speed: f32,
    keeps: f32,
    // Насколько сильно гонят волну тела.
    pushes: f32,
    seed: u32,
    // Сколько капель падает в секунду и сколько кругов расходится от каждой.
    pace: f32,
    rings: f32,
}

struct Order {
    step: u32,
    moments: u32,
    words: u32,
    bodies: u32,
    layers: u32,
    // Которой записью ленты станет шаг.
    told: u32,
    width: u32,
    height: u32,
    corner: vec2f,
    cell: f32,
    // Которое это качание за шаг.
    sway: u32,
    // Какие клетки попадают на ленту: первая и сколько их.
    shown: vec4u,
    sways: u32,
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
@group(0) @binding(10) var<storage, read> ripples: array<Ripples>;
// Какие тела рядом с каждым квадратом сетки: сколько их и номера.
@group(0) @binding(11) var<storage, read_write> near: array<u32>;
// Открыта ли клетка и насколько её воду за шаг вытеснили. У открытой первое число — единица, под берегом оно меньше: половина у
// самого края и ноль в глубине.
@group(0) @binding(12) var<storage, read_write> banks: array<vec2f>;
// Высота воды и скорость, с которой она меняется.
@group(0) @binding(13) var<storage, read_write> old_water: array<vec2f>;
@group(0) @binding(14) var<storage, read_write> water: array<vec2f>;
@group(0) @binding(15) var<storage, read_write> tape: array<u32>;
var<immediate> order: Order;

const DT = 1.0 / 60.0;
// Своих мелких шагов у воды для силуэта нет: число нужно только общему `swelling`.
const SHARES = 1u;
// Выше и ниже этого вода на ленте не бывает.
const HIGHEST = 2.0;
// Насколько широкую полосу воды гонит перед собой край тела, в клетках. У быстрого тела она шире, до `WIDEST`: соседние шаги
// должны перекрываться.
const PUSHED = 3.5;
const WIDEST = 6.0;
// Рябь в одну клетку гаснет сама: глазу она видна как шум.
const CALMED = 0.08;
// Столько капель за один шаг падает самое большее. То же число — в `pond.rs`.
const MOST_DROPS = 64;
// Круги от одной капли идут друг за другом на таком расстоянии, в её радиусах, и каждый следующий слабее.
const APART = 3.0;
const FADES = 0.65;
// На столько клеток под берег волна ещё заходит на картинке.
const SEEPS = 3.0;
// Какая доля следа остаётся под берегом после шага.
const SEEPED = 0.85;

// ---- Что `near.wgsl` спрашивает у воды ----

fn roams() -> f32 { return WIDEST * 1.4; }
fn gained(body: u32) -> vec3f { return vec3f(0.0); }
fn is_ghost(body: u32) -> bool {
    for (var layer = 0u; layer < order.layers; layer++) {
        let own = own_ripples(layer);
        if own.is_gone == 0u && !misses(own.clip, body) { return false; }
    }
    return true;
}

fn own_ripples(layer: u32) -> Ripples { return ripples[order.step * order.layers + layer]; }

fn is_open(slot: u32) -> bool { return banks[slot].x > 0.75; }

fn slot_of(layer: u32, at: vec2i) -> u32 {
    return (layer * order.height + u32(at.y)) * order.width + u32(at.x);
}

// На сколько клеток точка дальше края кадра. Меньше нуля — она в кадре.
fn beyond_frame(at: vec2i) -> vec4f {
    let first = vec2f(order.shown.xy);
    let last = first + vec2f(order.shown.zw);
    let place = vec2f(at) + 0.5;
    return vec4f(place.y - last.y, first.y - place.y, first.x - place.x, place.x - last.x);
}

// ---- Берега ----

// Расстояние до края тела в начале шага: ведомое могло и подвинуться, и вырасти.
fn away_before(body: u32, place: vec2f) -> f32 {
    let own = now(order.step, body);
    let ride = ride_of(body, 0.0);
    let grown = select(size_of(order.step, body), own.held_from.w, own.motion == 1u);
    let local = turned(-ride.place.z, place - ride.place.xy);
    let one = away_one(sized(shape_of(order.step, body), grown), grown, local);
    if own.living.x == NOBODY || own.living.y == own.living.x { return one; }
    return mix(one, away_one(sized(own.living.y, grown), grown, local), own.parts.x);
}

@compute @workgroup_size(8, 8)
fn bank(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height || id.z >= order.layers { return; }
    let own = own_ripples(id.z);
    let slot = slot_of(id.z, vec2i(id.xy));
    if own.is_gone == 1u {
        banks[slot] = vec2f(1.0, 0.0);
        return;
    }
    let beyond = beyond_frame(vec2i(id.xy));
    var open_ = 1.0;
    for (var edge = 0u; edge < 4u; edge++) {
        if (own.edges >> edge & 1u) == 1u && beyond[edge] > 0.0 { open_ = 0.5; }
    }
    let at = vec2f(id.xy) + 0.5;
    let place = on_world(at);
    let list = tile_at(at);
    var pushed_ = 0.0;
    for (var number = 0u; number < near[list]; number++) {
        let body = near[list + 1u + number];
        if misses(own.clip, body) { continue; }
        let ride = ride_of(body, 1.0);
        let gap = away(form_of(order.step, body), turned(-ride.place.z, place - ride.place.xy)) / order.cell;
        if own.is_banked == 1u && gap <= 0.0 { open_ = min(open_, 0.5 * max(1.0 + gap / SEEPS, 0.0)); }
        // Край подвинулся на столько же, на сколько ближе он стал: спереди вода поднимается, сзади проседает.
        let moved = away_before(body, place) / order.cell - gap;
        let wide = clamp(abs(moved) * 0.8, PUSHED, WIDEST);
        let way = gap / wide;
        pushed_ += moved / wide * exp(-way * way);
    }
    banks[slot] = vec2f(open_, clamp(pushed_ * own.pushes * order.cell, -1.0, 1.0));
}

// ---- Капли ----

fn luck(seed: u32, number: u32) -> vec4f {
    var state = vec4u(seed, number, seed ^ 0x9e3779b9u, number * 0x85ebca6bu + 1u);
    state = state * 1664525u + 1013904223u;
    state += state.yzxy * state.wxyz;
    state ^= state >> vec4u(16u);
    state += state.yzxy * state.wxyz;
    return vec4f(state >> vec4u(8u)) / 16777216.0;
}

// Какую скорость капли этого шага дают воде в точке. Середину они вдавливают, а вокруг поднимают ровно столько же: лишней
// воды от капли не остаётся.
fn dripped(own: Ripples, place: vec2f) -> f32 {
    if own.depth <= 0.0 || own.fallen.y <= own.fallen.x { return 0.0; }
    var speed = 0.0;
    // Сколько капель упадёт, пока от одной расходятся все её круги.
    let turns = APART * own.radius * 1.4 / max(own.speed, 1e-3) * own.pace;
    let last = i32(floor(own.fallen.y));
    let first = max(i32(floor(own.fallen.x - turns * (own.rings - 1.0))) - 1, last - MOST_DROPS);
    for (var number = max(first, 0); number <= last; number++) {
        let chance = luck(own.seed, u32(number));
        let falls = f32(number) + chance.x * own.uneven;
        // Дождинки разные, а мерная капель одинаковая.
        let radius = own.radius * mix(1.0, 0.6 + 0.8 * chance.y, own.uneven);
        // Который из кругов этой капли начинается на этом шаге: ямка качнётся ещё несколько раз.
        let turn = max(APART * radius / max(own.speed, 1e-3) * own.pace, 1e-6);
        let ring = ceil((own.fallen.x - falls) / turn);
        if ring < 0.0 && falls >= own.fallen.y { continue; }
        let begun = max(ring, 0.0);
        if begun >= own.rings || falls + begun * turn >= own.fallen.y { continue; }
        let spot = own.place + turned(own.turn, (chance.zw * 2.0 - 1.0) * own.half);
        let away_ = place - spot;
        let far = dot(away_, away_) / (radius * radius);
        if far > 12.0 { continue; }
        speed -= own.depth * pow(FADES, begun) * own.speed / radius * (1.0 - far) * exp(-far);
    }
    return speed;
}

// ---- Волна ----

// Вода под берегом стоит, но след тела копит и она: иначе за быстрым телом осталась бы гребёнка из полос, по одной на шаг.
fn covered_water(slot: u32) -> vec2f {
    let sways = f32(order.sways);
    return vec2f(old_water[slot].x * pow(SEEPED, 1.0 / sways) + banks[slot].y / sways, 0.0);
}

@compute @workgroup_size(8, 8)
fn sway(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.width || id.y >= order.height || id.z >= order.layers { return; }
    let at = vec2i(id.xy);
    let slot = slot_of(id.z, at);
    let own = own_ripples(id.z);
    if own.is_gone == 1u {
        water[slot] = vec2f(0.0);
        return;
    }
    if !is_open(slot) {
        water[slot] = covered_water(slot);
        return;
    }
    var here = old_water[slot];
    if order.sway == 0u {
        here.y += dripped(own, on_world(vec2f(at) + 0.5));
    }
    here.x += banks[slot].y / f32(order.sways);
    // Соседи по диагонали нужны, чтобы круг вышел круглым, а не ромбом. От берега и от края сетки волна отражается: там та же высота.
    var bend = vec2f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            if x == 0 && y == 0 { continue; }
            let to = at + vec2i(x, y);
            if any(to < vec2i(0)) || any(to >= vec2i(vec2u(order.width, order.height))) { continue; }
            let next = slot_of(id.z, to);
            if !is_open(next) { continue; }
            bend += (old_water[next] - old_water[slot]) * select(1.0, 4.0, x == 0 || y == 0) / 6.0;
        }
    }
    let part = DT / f32(order.sways);
    let pace = own.speed / order.cell;
    var speed = here.y + pace * pace * bend.x * part + CALMED * bend.y;
    // За кадром волна гаснет понемногу: на резкой границе она бы отразилась.
    let beyond = beyond_frame(at);
    let margin = f32(max(order.shown.x, 1u));
    let past = clamp(max(max(beyond.x, beyond.y), max(beyond.z, beyond.w)) / margin, 0.0, 1.0);
    let calm = pow(own.keeps, 1.0 / f32(order.sways)) * (1.0 - 0.25 * past * past);
    speed *= calm;
    // Уровень возвращается к нулю и там, куда воду вытеснили насовсем.
    let level = (here.x + speed * part) * (1.0 - 0.3 * part) * (1.0 - 0.1 * past * past);
    water[slot] = clamp(vec2f(level, speed), vec2f(-HIGHEST, -1e4), vec2f(HIGHEST, 1e4));
}

// ---- Лента ----

// Половина числа: пятнадцать бит — высота со знаком, старший — берег ли это. Под берегом волна сходит на нет, а не обрывается.
fn told_cell(slot: u32) -> u32 {
    let height = old_water[slot].x * min(banks[slot].x * 2.0, 1.0);
    let steps_ = i32(round(clamp(height / HIGHEST, -1.0, 1.0) * 16383.0));
    return (bitcast<u32>(steps_) & 0x7fffu) | select(0x8000u, 0u, is_open(slot));
}

@compute @workgroup_size(8, 8)
fn tell(@builtin(global_invocation_id) id: vec3u) {
    let size = order.shown.zw;
    let pairs = size.x / 2u;
    if id.x >= pairs || id.y >= size.y || id.z >= order.layers { return; }
    let first = order.shown.xy + vec2u(id.x * 2u, id.y);
    let one = told_cell(slot_of(id.z, vec2i(first)));
    let two = told_cell(slot_of(id.z, vec2i(first) + vec2i(1, 0)));
    tape[((order.told * order.layers + id.z) * size.y + id.y) * pairs + id.x] = one | two << 16u;
}
