// Разрушение. Работает между шагами расчёта: смотрит, как сильно тряхнуло предмет, строит трещины от места удара и меняет
// одно тело на осколки. Продолжение `shape.wgsl`: читается вместе с ним.
//
// Узор — это клетки вокруг зёрен: каждая точка предмета достаётся ближайшему зерну. Он зависит только от первого удара и от
// номера варианта, поэтому после перемотки его строят заново и получают тот же. Всё, что меняется от удара к удару, лежит в
// `cracks`, `fates` и `states`, и снимок состояния состоит из них.

// Предмет, который бьётся.
struct Brittle {
    whole: u32,
    // Его осколки, подряд.
    first: u32,
    count: u32,
    // 0 — стекло, 1 — камень, 2 — дерево.
    grain: u32,
    seed: u32,
    // Форма целого и форма того, что от него осталось.
    form: u32,
    rest: u32,
    unused: u32,
    // Насколько легко сдвинуть и повернуть целое.
    light: f32,
    nimble: f32,
    padding: vec2f,
    // Где лежит целая форма: верхний левый угол и нижний правый.
    bounds: vec4f,
}

struct Crack {
    // Куда ударили в первый раз и в последний, в точках целой формы.
    impact: vec2f,
    blow: vec2f,
    // Середина того, что осталось.
    middle: vec2f,
    // Во сколько раз удар сильнее порога.
    power: f32,
    is_broken: u32,
    // Что случилось сейчас: 1 — треснуло, 2 — ударили ещё раз, 3 — узор строят заново после перемотки.
    news: u32,
    unused_x: u32,
    unused_y: u32,
    unused_z: u32,
}

struct Order {
    step: u32,
    // Какая запись ленты только что сделана.
    told: u32,
    bodies: u32,
    moments: u32,
    brittles: u32,
    // 1 — расчёт только что перемотали: решать нечего, надо вернуть узор.
    is_rebuilt: u32,
}

@group(0) @binding(0) var<storage, read_write> forms: array<Form>;
@group(0) @binding(1) var<storage, read_write> points: array<vec2f>;
@group(0) @binding(2) var<storage, read_write> fields: array<f32>;
@group(0) @binding(3) var<storage, read_write> bodies: array<Body>;
@group(0) @binding(4) var<storage, read> moments: array<Now>;
@group(0) @binding(5) var<storage, read_write> states: array<State>;
// Те же состояния до этого шага: разбитый предмет никого не отбросил.
@group(0) @binding(6) var<storage, read> before: array<State>;
@group(0) @binding(7) var<storage, read_write> told: array<vec4f>;
@group(0) @binding(8) var<storage, read> brittles: array<Brittle>;
@group(0) @binding(9) var<storage, read_write> cracks: array<Crack>;
@group(0) @binding(10) var<storage, read_write> fates: array<u32>;
@group(0) @binding(11) var<storage, read_write> cells: array<vec4f>;
@group(0) @binding(12) var<storage, read_write> seeds: array<vec2f>;
// Кто за каждой стороной осколка.
@group(0) @binding(13) var<storage, read_write> beside: array<u32>;
var<immediate> order: Order;

const FRESH = 1u;
const AGAIN = 2u;
const REBUILT = 3u;

const HELD_ON = 1u;
const GONE = 2u;
const FREE = 2u;

const GLASS = 0u;
const WOOD = 2u;
const SHARD = 8u;

// Осколков у предмета не больше стольких. То же число — в `shatter.rs`.
const MOST_SHARDS = 256u;
// Точек края у осколка и у того, что осталось от целого: столько места под них и оставлено.
const SHARD_POINTS = 16u;
const REST_POINTS = 40u;
// Меньше этого — пылинка, а не осколок.
const LEAST_AREA = 1e-5;
// Щепка длиннее своей ширины во столько раз.
const SPLINTER = 7.0;
const TAU = 6.2831853;

// Число от нуля до единицы: одно и то же для тех же номеров.
fn chance(seed: u32, number: u32, salt: u32) -> f32 {
    var mixed = seed * 747796405u + number * 2891336453u + salt * 277803737u + 1u;
    mixed = ((mixed >> ((mixed >> 28u) + 4u)) ^ mixed) * 277803737u;
    mixed = ((mixed >> 22u) ^ mixed) * 2654435769u;
    return f32((mixed ^ (mixed >> 16u)) >> 8u) / 16777216.0;
}

fn header_of(body: u32) -> u32 { return forms[bodies[body].form].size.x - 1u; }
fn is_there(body: u32) -> bool { return cells[header_of(body)].w > 0.0; }
fn sides_of(body: u32) -> u32 { return u32(cells[header_of(body)].z) & SIDES; }
fn middle_of(body: u32) -> vec2f { return cells[header_of(body)].xy; }

fn now_of(step: u32, body: u32) -> Now { return moments[step * order.moments + bodies[body].moment]; }

fn whole_away(own: Brittle, at: vec2f) -> f32 { return away_base(forms[own.form], 1.0, at); }

// Насколько легко сдвинуть тело, если его ничто не держит.
fn heft(step: u32, body: u32) -> f32 {
    let own = now_of(step, body);
    return bodies[body].light / (own.held_to.w * own.held_to.w) / max(own.weight, 1e-3);
}

// ---- Сильно ли тряхнуло ----

@compute @workgroup_size(1)
fn judge(@builtin(global_invocation_id) id: vec3u) {
    let own = brittles[id.x];
    cracks[id.x].news = 0u;
    if order.is_rebuilt == 1u {
        rebuild(id.x);
        return;
    }
    let now = now_of(order.step, own.whole);
    let hit = states[own.whole].hit;
    if now.motion == 0u || fates[own.whole] == GONE || now.strength <= 0.0 || hit.x <= 0.0 { return; }
    let other = u32(hit.w);
    var share = 1.0;
    // Стена и то, что ведёт анимация, не поддаются: весь удар достаётся предмету.
    let is_loose = other < order.bodies && now_of(order.step, other).motion == 2u;
    if is_loose && now.motion == 1u {
        // Стекло в раме не отлетает, и бьют его в одно место: размер окна и мяча не важен, важно, что тяжелее на ощупь. Мяч не
        // легче стекла отдаёт ему весь удар, пёрышко — малую долю.
        share = min(now_of(order.step, other).weight / max(now.weight, 1e-3), 1.0);
    } else if is_loose {
        let mine = heft(order.step, own.whole);
        share = mine / (mine + heft(order.step, other));
    }
    let jolt = hit.x * share;
    if jolt < now.strength { return; }
    let pose = states[own.whole].pose;
    let local = turned(-pose.z, hit.yz - pose.xy) / now.held_to.w + cracks[id.x].middle;
    let is_first = cracks[id.x].is_broken == 0u;
    if is_first {
        cracks[id.x].impact = local;
        cracks[id.x].is_broken = 1u;
    }
    cracks[id.x].blow = local;
    cracks[id.x].power = jolt / now.strength;
    cracks[id.x].news = select(AGAIN, FRESH, is_first);
    // То, чем ударили, летит дальше как летело: теперь ему навстречу не стена, а осколки.
    if is_loose { states[other].speed = before[other].speed; }
}

fn rebuild(number: u32) {
    let own = brittles[number];
    if cracks[number].is_broken == 1u {
        cracks[number].news = REBUILT;
        return;
    }
    bodies[own.whole].form = own.form;
    bodies[own.whole].light = own.light;
    bodies[own.whole].nimble = own.nimble;
    for (var shard = own.first; shard < own.first + own.count; shard++) { cells[header_of(shard)] = vec4f(0.0); }
}

fn has_news(body: u32) -> bool {
    if body >= order.bodies || (bodies[body].kind & SHARD) == 0u { return false; }
    let news = cracks[bodies[body].piece].news;
    return news == FRESH || news == REBUILT;
}

// ---- Зёрна трещин ----

@compute @workgroup_size(64)
fn sow(@builtin(global_invocation_id) id: vec3u) {
    if !has_news(id.x) { return; }
    let own = brittles[bodies[id.x].piece];
    let impact = cracks[bodies[id.x].piece].impact;
    let number = id.x - own.first;
    const TRIES = 48u;
    seeds[id.x] = vec2f(NOWHERE);
    for (var turn = 0u; turn < TRIES; turn++) {
        var at: vec2f;
        if own.grain == GLASS {
            at = web(own, impact, number, turn);
        } else {
            let share = vec2f(chance(own.seed, number, turn * 3u + 7u), chance(own.seed, number, turn * 3u + 8u));
            at = mix(own.bounds.xy, own.bounds.zw, share);
            // У места удара крошится мельче.
            let far = distance(at, impact) / length(own.bounds.zw - own.bounds.xy);
            if turn + 8u < TRIES && chance(own.seed, number, turn * 3u + 9u) > exp(-2.5 * far) { continue; }
        }
        if whole_away(own, at) < 0.0 {
            seeds[id.x] = at;
            return;
        }
    }
}

// Паутина: лучи от удара и кольца, тем шире, чем дальше.
fn web(own: Brittle, impact: vec2f, number: u32, turn: u32) -> vec2f {
    let count = f32(own.count);
    let spokes = clamp(round(sqrt(count * 2.4)), 5.0, 28.0);
    let rings = max(ceil(count / spokes), 1.0);
    let corner = max(abs(own.bounds.xy - impact), abs(own.bounds.zw - impact));
    var place = f32(number);
    // Своё место паутины попало мимо предмета — берут случайное.
    if turn > 0u { place = floor(chance(own.seed, number, turn * 3u + 7u) * spokes * rings); }
    let ring = floor(place / spokes);
    let spoke = place - ring * spokes;
    let loose = min(f32(turn) * 0.15, 1.0);
    let shake = vec2f(chance(own.seed, number, turn * 3u + 8u), chance(own.seed, number, turn * 3u + 9u)) - 0.5;
    let far = length(corner) * pow((ring + 0.5 + shake.x * mix(0.5, 1.0, loose)) / rings, 1.7);
    let first = chance(own.seed, 0u, 1u) * TAU;
    let angle = first + (spoke + shake.y * mix(0.45, 1.0, loose)) / spokes * TAU;
    return impact + vec2f(cos(angle), sin(angle)) * far;
}

// ---- Клетки ----

const ROOM = 24u;
struct Cell { corners: array<vec2f, ROOM>, behind: array<u32, ROOM>, count: u32 }

// Отрезает всё, что ближе к чужому зерну.
fn clipped(cell: Cell, normal: vec2f, most: f32, other: u32) -> Cell {
    var kept: Cell;
    kept.count = 0u;
    for (var side = 0u; side < cell.count; side++) {
        let from_ = cell.corners[side];
        let to = cell.corners[(side + 1u) % cell.count];
        let was = dot(normal, from_) - most;
        let will = dot(normal, to) - most;
        if was <= 0.0 && kept.count < ROOM {
            kept.corners[kept.count] = from_;
            kept.behind[kept.count] = cell.behind[side];
            kept.count++;
        }
        if (was <= 0.0) != (will <= 0.0) && kept.count < ROOM {
            kept.corners[kept.count] = mix(from_, to, was / (was - will));
            kept.behind[kept.count] = select(cell.behind[side], other, was <= 0.0);
            kept.count++;
        }
    }
    return kept;
}

// Короткие стороны пропадают, пока сторон не станет столько, сколько есть записей.
fn thinned(source: Cell) -> Cell {
    var cell = source;
    while cell.count > MOST_SIDES {
        var shortest = 0u;
        var least = 1e12;
        for (var side = 0u; side < cell.count; side++) {
            let long = distance(cell.corners[side], cell.corners[(side + 1u) % cell.count]);
            if long < least {
                least = long;
                shortest = side;
            }
        }
        for (var side = shortest; side + 1u < cell.count; side++) {
            cell.corners[side] = cell.corners[side + 1u];
            cell.behind[side] = cell.behind[side + 1u];
        }
        cell.count--;
    }
    return cell;
}

// Вдоль чего тянутся трещины: у щепки длинная сторона идёт вдоль длинной стороны предмета.
fn stretch_of(own: Brittle) -> vec2f {
    if own.grain != WOOD { return vec2f(1.0); }
    let sides = own.bounds.zw - own.bounds.xy;
    return select(vec2f(1.0, 1.0 / (SPLINTER * SPLINTER)), vec2f(1.0 / (SPLINTER * SPLINTER), 1.0), sides.x >= sides.y);
}

struct Weight { area: f32, middle: vec2f, inertia: f32 }

fn weight_of(own: Brittle, cell: Cell, is_inner: bool) -> Weight {
    var area = 0.0;
    var first = vec2f(0.0);
    var second = 0.0;
    let base = cell.corners[0];
    if is_inner {
        for (var side = 1u; side + 1u < cell.count; side++) {
            let a = cell.corners[side] - base;
            let b = cell.corners[side + 1u] - base;
            let slice = abs(crossed(a, b)) / 2.0;
            area += slice;
            first += (a + b) / 3.0 * slice;
            second += slice * (dot(a, a) + dot(a, b) + dot(b, b)) / 6.0;
        }
    } else {
        // Клетку режет край предмета: её вес считают по точкам.
        const SAMPLES = 28;
        var low = base;
        var high = base;
        for (var side = 1u; side < cell.count; side++) {
            low = min(low, cell.corners[side]);
            high = max(high, cell.corners[side]);
        }
        let step = (high - low) / f32(SAMPLES);
        let piece = step.x * step.y;
        for (var row = 0; row < SAMPLES; row++) {
            for (var column = 0; column < SAMPLES; column++) {
                let at = low + (vec2f(f32(column), f32(row)) + 0.5) * step;
                if !is_in_cell(cell, at) || whole_away(own, at) >= 0.0 { continue; }
                area += piece;
                first += (at - base) * piece;
                second += (dot(at - base, at - base) + dot(step, step) / 12.0) * piece;
            }
        }
    }
    if area < LEAST_AREA { return Weight(0.0, vec2f(0.0), 1.0); }
    let middle = first / area;
    return Weight(area, base + middle, max(second - area * dot(middle, middle), area * 1e-6));
}

fn is_in_cell(cell: Cell, at: vec2f) -> bool {
    for (var side = 0u; side < cell.count; side++) {
        let from_ = cell.corners[side];
        if crossed(cell.corners[(side + 1u) % cell.count] - from_, at - from_) < 0.0 { return false; }
    }
    return true;
}

@compute @workgroup_size(16)
fn carve(@builtin(global_invocation_id) id: vec3u) {
    if !has_news(id.x) { return; }
    let own = brittles[bodies[id.x].piece];
    let header = header_of(id.x);
    let is_fresh = cracks[bodies[id.x].piece].news == FRESH;
    cells[header] = vec4f(0.0);
    // Сторон у клетки бывает меньше, чем мест: в пустых не должно остаться чужое, иначе повтор отличался бы.
    for (var side = 0u; side < MOST_SIDES; side++) { cells[header + 1u + side] = vec4f(0.0); }
    if is_fresh { fates[id.x] = 0u; }
    let seed = seeds[id.x];
    if seed.x >= NOWHERE { return; }
    var cell: Cell;
    let box = own.bounds;
    cell.corners[0] = box.xy;
    cell.corners[1] = box.zy;
    cell.corners[2] = box.zw;
    cell.corners[3] = box.xw;
    for (var side = 0u; side < 4u; side++) { cell.behind[side] = NOBODY; }
    cell.count = 4u;
    let stretch = stretch_of(own);
    for (var other = own.first; other < own.first + own.count; other++) {
        let its = seeds[other];
        if other == id.x || its.x >= NOWHERE { continue; }
        let normal = stretch * (its - seed);
        let most = dot(normal, (its + seed) / 2.0);
        var is_cut = false;
        for (var side = 0u; side < cell.count; side++) { is_cut = is_cut || dot(normal, cell.corners[side]) > most; }
        if is_cut { cell = clipped(cell, normal, most, other); }
        if cell.count < 3u { return; }
    }
    cell = thinned(cell);
    var center = vec2f(0.0);
    for (var side = 0u; side < cell.count; side++) { center += cell.corners[side] / f32(cell.count); }
    var far = 0.0;
    for (var side = 0u; side < cell.count; side++) { far = max(far, distance(center, cell.corners[side])); }
    // Рамка прямоугольника и есть его край: внешние стороны клетки лежат ровно на нём.
    let is_inner = forms[own.form].kind == 1u || whole_away(own, center) < -far;
    let weight = weight_of(own, cell, is_inner);
    if weight.area <= 0.0 { return; }

    let form = bodies[id.x].form;
    var radius = 0.0;
    var outer = 0u;
    for (var side = 0u; side < cell.count; side++) {
        if cell.behind[side] == NOBODY { outer |= 1u << side; }
        let from_ = cell.corners[side];
        let next = cell.corners[(side + 1u) % cell.count];
        let way = next - from_;
        let normal = vec2f(way.y, -way.x) / max(length(way), 1e-9);
        cells[header + 1u + side] = vec4f(normal, from_ - weight.middle);
        beside[id.x * MOST_SIDES + side] = select(cell.behind[side], NOBODY, is_apart(own, from_, next));
        radius = max(radius, distance(from_, weight.middle));
    }
    cells[header] = vec4f(weight.middle, f32(cell.count | outer << OUTER_SHIFT), select(1.0, 2.0, is_inner));
    forms[form].kind = 3u;
    forms[form].field = own.form;
    forms[form].half = vec2f(select(0.0, 1.0, is_inner), 0.0);
    forms[form].radius = radius;
    forms[form].cell = 1.0;
    forms[form].size.y = cell.count;
    forms[form].corner = weight.middle;
    forms[form].skin = 0.0;
    forms[form].count = rim(own, cell, weight.middle, is_inner, forms[form].points);
    bodies[id.x].light = 1.0 / weight.area;
    bodies[id.x].nimble = 1.0 / weight.inertia;
    if is_fresh { fates[id.x] = HELD_ON; }
}

// Проходит ли общая сторона двух клеток мимо предмета: тогда они друг друга не держат.
fn is_apart(own: Brittle, from_: vec2f, to: vec2f) -> bool {
    for (var part = 1; part < 6; part++) {
        if whole_away(own, mix(from_, to, f32(part) / 6.0)) < 0.0 { return false; }
    }
    return true;
}

// Точки края: сперва углы, потом сколько поместится между ними.
fn rim(own: Brittle, cell: Cell, middle: vec2f, is_inner: bool, first: u32) -> u32 {
    var count = 0u;
    for (var side = 0u; side < cell.count; side++) {
        let at = cell.corners[side];
        if is_inner || whole_away(own, at) < 1e-3 {
            points[first + count] = at - middle;
            count++;
        }
    }
    const LOOKS = 48u;
    var found: array<vec2f, 48>;
    var seen = 0u;
    for (var look = 0u; look < LOOKS; look++) {
        let along = (f32(look) + 0.5) / f32(LOOKS) * f32(cell.count);
        let side = min(u32(along), cell.count - 1u);
        var at = mix(cell.corners[side], cell.corners[(side + 1u) % cell.count], fract(along));
        if !is_inner {
            // Мимо предмета: точка съезжает на его край.
            for (var turn = 0; turn < 3; turn++) {
                let out = outside_base(forms[own.form], 1.0, at);
                if out.z <= 0.0 || out.z >= NOWHERE { break; }
                at -= out.xy * out.z;
            }
            if whole_away(own, at) > 0.02 || !is_in_cell(cell, at) { continue; }
        }
        found[seen] = at;
        seen++;
    }
    let places = SHARD_POINTS - count;
    let kept = min(places, seen);
    for (var number = 0u; number < kept; number++) {
        points[first + count] = found[number * seen / kept] - middle;
        count++;
    }
    return count;
}

// ---- Что отколется ----

@compute @workgroup_size(1)
fn part(@builtin(global_invocation_id) id: vec3u) {
    let own = brittles[id.x];
    let news = cracks[id.x].news;
    if news == 0u { return; }
    if news != REBUILT { let_go(id.x, own); }
    if fates[own.whole] == HELD_ON { gather_rest(id.x, own); }
}

// Как далеко от удара лежит эта доля предмета. Узор у удара мельче, и по числу осколков её не узнать.
fn reach_for(own: Brittle, blow: vec2f, far: f32, share: f32) -> f32 {
    const HALVINGS = 12;
    var low = 0.0;
    var high = far;
    for (var turn = 0; turn < HALVINGS; turn++) {
        let middle = (low + high) / 2.0;
        var area = 0.0;
        for (var shard = own.first; shard < own.first + own.count; shard++) {
            if fates[shard] != 0u && distance(middle_of(shard), blow) <= middle { area += 1.0 / bodies[shard].light; }
        }
        if area * own.light > share { high = middle; } else { low = middle; }
    }
    return low;
}

fn let_go(number: u32, own: Brittle) {
    let now = now_of(order.step, own.whole);
    let crack = cracks[number];
    var far = 0.0;
    var near = 1e12;
    var nearest = NOBODY;
    for (var shard = own.first; shard < own.first + own.count; shard++) {
        if fates[shard] == 0u { continue; }
        let away = distance(middle_of(shard), crack.blow);
        far = max(far, away);
        if fates[shard] == HELD_ON && away < near {
            near = away;
            nearest = shard;
        }
    }
    let is_all = now.breaks_off >= 1.0;
    // Удар вчетверо сильнее порога откалывает вдвое больше, но не ещё больше.
    let reach = reach_for(own, crack.blow, far, now.breaks_off * clamp(sqrt(crack.power), 1.0, 2.0));
    // Номер куска, к которому осколок ещё прикреплён. Ноль — уже ни к какому.
    var clump: array<u32, MOST_SHARDS>;
    for (var shard = own.first; shard < own.first + own.count; shard++) {
        let stays = !is_all && fates[shard] == HELD_ON && shard != nearest && distance(middle_of(shard), crack.blow) > reach;
        clump[shard - own.first] = select(0u, shard - own.first + 1u, stays);
    }
    // Соседи договариваются о меньшем номере, пока не договорятся все.
    for (var turn = 0u; turn < own.count; turn++) {
        var has_changed = false;
        for (var place = 0u; place < own.count; place++) {
            if clump[place] == 0u { continue; }
            let shard = own.first + place;
            for (var side = 0u; side < sides_of(shard); side++) {
                let other = beside[shard * MOST_SIDES + side];
                if other == NOBODY { continue; }
                let its = clump[other - own.first];
                if its != 0u && its < clump[place] {
                    clump[place] = its;
                    has_changed = true;
                }
            }
        }
        if !has_changed { break; }
    }
    // Целым остаётся самый большой кусок, остальным без него держаться не за что. А предмет, который держит анимация, —
    // это стекло в раме: рама держит всё, что не выбили.
    let is_framed = now.motion == 1u;
    var areas: array<f32, MOST_SHARDS>;
    var largest = 0u;
    for (var place = 0u; place < own.count; place++) {
        if clump[place] == 0u { continue; }
        areas[clump[place] - 1u] += 1.0 / bodies[own.first + place].light;
    }
    for (var place = 1u; place < own.count; place++) {
        if areas[place] > areas[largest] { largest = place; }
    }
    var left = 0u;
    for (var place = 0u; place < own.count; place++) {
        if clump[place] != 0u && (is_framed || clump[place] == largest + 1u) { left++; } else { clump[place] = 0u; }
    }
    fates[own.whole] = select(GONE, HELD_ON, left > 1u);

    let pose = states[own.whole].pose;
    let grown = now.held_to.w;
    var speed = before[own.whole].speed;
    if now.motion == 1u { speed = states[own.whole].speed; }
    let blow = pose.xy + turned(pose.z, (crack.blow - crack.middle) * grown);
    for (var shard = own.first; shard < own.first + own.count; shard++) {
        let stays = left > 1u && clump[shard - own.first] != 0u;
        if fates[shard] != HELD_ON || stays { continue; }
        fates[shard] = FREE;
        let arm = turned(pose.z, (middle_of(shard) - crack.middle) * grown);
        let place = pose.xy + arm;
        let gap = place - blow;
        let away = length(gap);
        // Дальние от удара разлетаются слабее.
        let kick = now.burst * (1.0 - 0.7 * away / max(far * grown, 1e-6)) * (0.6 + 0.8 * chance(own.seed, shard - own.first, 101u));
        let spin = clamp((chance(own.seed, shard - own.first, 102u) - 0.5) * kick / max(forms[bodies[shard].form].radius * grown, 0.05), -12.0, 12.0);
        let flies = at_arm(speed, arm) + gap / max(away, 1e-6) * kick;
        states[shard] = State(vec4f(place, pose.z, 0.0), vec3f(flies, speed.z + spin), 0.0, vec4f(0.0, 0.0, 0.0, -1.0));
    }
}

// Вес и середина того, что осталось.
fn gather_rest(number: u32, own: Brittle) {
    var area = 0.0;
    var first = vec2f(0.0);
    for (var shard = own.first; shard < own.first + own.count; shard++) {
        if fates[shard] != HELD_ON { continue; }
        area += 1.0 / bodies[shard].light;
        first += middle_of(shard) / bodies[shard].light;
    }
    let was = cracks[number].middle;
    // Пока предмет ведёт анимация, она знает только прежнюю середину.
    let is_led = order.is_rebuilt == 0u && now_of(order.step, own.whole).motion == 1u;
    let middle = select(first / area, was, is_led || order.is_rebuilt == 1u);
    var inertia = 0.0;
    var radius = 0.0;
    for (var shard = own.first; shard < own.first + own.count; shard++) {
        if fates[shard] != HELD_ON { continue; }
        let gap = middle_of(shard) - middle;
        inertia += 1.0 / bodies[shard].nimble + dot(gap, gap) / bodies[shard].light;
        radius = max(radius, length(gap) + forms[bodies[shard].form].radius);
    }
    bodies[own.whole].light = 1.0 / area;
    bodies[own.whole].nimble = 1.0 / inertia;
    bodies[own.whole].form = own.rest;
    forms[own.rest].corner += forms[own.rest].half - middle;
    // Пока форма лежит полем, её половины сторон не нужны никому: здесь помнят, куда сдвинута сетка.
    forms[own.rest].half = middle;
    forms[own.rest].radius = radius;
    if order.is_rebuilt == 0u {
        let grown = now_of(order.step, own.whole).held_to.w;
        let pose = states[own.whole].pose;
        states[own.whole].pose = vec4f(pose.xy + turned(pose.z, (middle - was) * grown), pose.z, 0.0);
        cracks[number].middle = middle;
    }
}

// ---- Форма того, что осталось ----

@compute @workgroup_size(8, 8)
fn hollow(@builtin(global_invocation_id) id: vec3u) {
    let own = brittles[id.z];
    let rest = forms[own.rest];
    if cracks[id.z].news == 0u || fates[own.whole] != HELD_ON || id.x >= rest.size.x || id.y >= rest.size.y { return; }
    let at = rest.corner + vec2f(id.xy) * rest.cell + rest.half;
    // Чья это клетка, решает ближайшее зерно, а до дыры или до остатка меряют по сторонам клеток.
    let stretch = stretch_of(own);
    var nearest = NOBODY;
    var least = 1e12;
    var to_hole = 1e12;
    var to_rest = 1e12;
    for (var shard = own.first; shard < own.first + own.count; shard++) {
        let its = seeds[shard];
        if its.x >= NOWHERE || !is_there(shard) { continue; }
        let gap = at - its;
        let far = dot(gap * stretch, gap);
        if far < least {
            least = far;
            nearest = shard;
        }
        let header = header_of(shard);
        let side = cell_side(header + 1u, sides_of(shard), at - cells[header].xy).z;
        if fates[shard] == HELD_ON { to_rest = min(to_rest, side); } else { to_hole = min(to_hole, side); }
    }
    let is_kept = nearest != NOBODY && fates[nearest] == HELD_ON;
    let edge = select(max(to_rest, 0.0), -max(to_hole, 0.0), is_kept);
    fields[rest.field + id.y * rest.size.x + id.x] = max(whole_away(own, at), edge);
}

@compute @workgroup_size(1)
fn edge(@builtin(global_invocation_id) id: vec3u) {
    let own = brittles[id.x];
    if cracks[id.x].news == 0u || fates[own.whole] != HELD_ON { return; }
    let rest = forms[own.rest];
    let middle = rest.half;
    var total = 0u;
    var kept = 0u;
    // Сначала считают точки осколков, которые вышли на край, потом берут из них поровну.
    for (var turn = 0u; turn < 2u; turn++) {
        var seen = 0u;
        for (var shard = own.first; shard < own.first + own.count; shard++) {
            if fates[shard] != HELD_ON { continue; }
            let form = forms[bodies[shard].form];
            for (var number = form.points; number < form.points + form.count; number++) {
                let at = points[number] + form.corner - middle;
                if away_base(rest, 1.0, at) < -rest.cell { continue; }
                if turn == 1u && kept < REST_POINTS && seen == kept * total / min(total, REST_POINTS) {
                    points[rest.points + kept] = at;
                    kept++;
                }
                seen++;
            }
        }
        total = seen;
    }
    forms[own.rest].count = kept;
}

// ---- Осколки, которые ещё держатся, едут вместе с целым ----

@compute @workgroup_size(64)
fn carry(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.bodies || (bodies[id.x].kind & 24u) == 0u { return; }
    let own = brittles[bodies[id.x].piece];
    let crack = cracks[bodies[id.x].piece];
    if crack.is_broken == 0u { return; }
    let slot = order.told * order.bodies + id.x;
    let fate = f32(fates[id.x]);
    if id.x != own.whole && fates[id.x] == HELD_ON {
        let pose = states[own.whole].pose;
        let grown = now_of(order.step, own.whole).held_to.w;
        let place = pose.xy + turned(pose.z, (middle_of(id.x) - crack.middle) * grown);
        states[id.x] = State(vec4f(place, pose.z, 0.0), vec3f(0.0), 0.0, vec4f(0.0, 0.0, 0.0, -1.0));
    }
    told[slot] = vec4f(states[id.x].pose.xyz, fate);
}
