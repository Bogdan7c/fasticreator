// Частицы: несколько шагов расчёта подряд. Частицы не знают друг о друге, поэтому каждая проходит все шаги сама, и
// порядок, в котором видеокарта берётся за них, на результат не влияет.
//
// Записи шагов готовит `timeline/dust/history.rs`: поля менять только вместе.
struct Step {
    births: vec4u,
    origin: vec4f,
    sides: vec4f,
    launch: vec4f,
    life: vec4f,
    air: vec4f,
    swirl: vec4f,
    guide: vec4u,
    // Куда в кадре попадает точка облака: четыре числа поворота и роста, а в `shift` — сдвиг.
    laid: vec4f,
    // Сдвиг; где в толще облака стоит предмет; расстояние до глаза.
    shift: vec4f,
    // Что бывает при касании; отскок; цепкость; доля толчка.
    landing: vec4f,
    // Сколько секунд тают, сколько лежат, на сколько пикселей рассыпаны по краю, как далеко в глубину от предмета его
    // ещё касаются.
    staying: vec4f,
    // Поля силуэта до и после этого момента, доля пути между ними.
    sights: vec4u,
    // Поле картинки, с которой летят частицы.
    born_on: vec4u,
    forces: array<vec4f, 32>,
}

struct Order {
    // Сколько мест для частиц.
    crowd: u32,
    // Сколько шагов пройти.
    steps: u32,
    seed: u32,
    // Прежнее состояние ничего не значит: начинаем с пустого места.
    is_fresh: u32,
    // Стороны поля в ячейках, слов в одном поле.
    field: vec2u,
    words: u32,
    // Сторона ячейки в пикселях проекта.
    cell: f32,
}

@group(0) @binding(0) var<storage, read> steps: array<Step>;
@group(0) @binding(1) var<storage, read> numbers: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> grains: array<Grain>;
@group(0) @binding(3) var<storage, read> fields: array<u32>;
var<immediate> order: Order;

const STEP = 1.0 / 60.0;

const LINE = 1.0;
const ELLIPSE = 2.0;
const BOX = 3.0;
const EDGE = 4.0;
const INSIDE = 5.0;
const PICTURE_EDGE = 6.0;
const PICTURE_INSIDE = 7.0;

fn chance(number: u32, lane: u32) -> vec3f { return chance_of(number, lane, order.seed); }

fn number_at(place: u32) -> f32 { return numbers[place / 4u][place % 4u]; }

// Место на доле длины чужой линии. То же, что `along_guide` у копий.
fn on_edge(guide: vec4u, share: f32) -> vec2f {
    let last = guide.y - 1u;
    let wanted = share * number_at(guide.z + last);
    var low = 0u;
    var high = last;
    for (var turn = 0u; turn < 32u && low < high; turn++) {
        let middle = (low + high) / 2u;
        if number_at(guide.z + middle) < wanted { low = middle + 1u; } else { high = middle; }
    }
    var before = 0.0;
    if low > 0u { before = number_at(guide.z + low - 1u); }
    let part = clamp((wanted - before) / max(number_at(guide.z + low) - before, 1e-6), 0.0, 1.0);
    let segment = numbers[guide.x + low];
    return mix(segment.xy, segment.zw, part);
}

// Куда физика увезла точку чужой фигуры: перевод поставил `lead.wgsl`.
fn led(guide: vec4u, point: vec2f) -> vec2f {
    if guide.w == 0u { return point; }
    let at = vec3f(point, 1.0);
    return vec2f(dot(numbers[guide.w].xyz, at), dot(numbers[guide.w + 1u].xyz, at));
}

fn is_inside(guide: vec4u, point: vec2f) -> bool {
    var turns = 0;
    for (var place = 0u; place < guide.y; place++) {
        let segment = numbers[guide.x + place];
        if (segment.y <= point.y) == (segment.w <= point.y) { continue; }
        let share = (point.y - segment.y) / (segment.w - segment.y);
        if mix(segment.x, segment.z, share) > point.x { turns += select(-1, 1, segment.w > segment.y); }
    }
    return turns != 0;
}

// Столько раз ищут точку внутри фигуры. Не нашли — фигура почти пуста, и частица не родится.
const TRIES = 24u;

// Во сколько раз облако шире на такой глубине: дальнее закрывает на экране то же место, что и ближнее.
fn widened(now: Step, depth: f32) -> f32 {
    if now.sides.w <= 0.0 { return 1.0; }
    return (now.sides.w + depth) / now.sides.w;
}

struct Spot { place: vec2f, is_found: bool }

// Поле силуэта готовит `dust_field.wgsl`. То же число — там.
const HEADER = 8u;

fn header(field: u32, place: u32) -> f32 { return bitcast<f32>(fields[field * order.words + place]); }

fn cell_at(field: u32, at: vec2i) -> f32 {
    let inside = vec2u(clamp(at, vec2i(0), vec2i(order.field) - 1));
    let place = inside.y * order.field.x + inside.x;
    return unpack2x16float(fields[field * order.words + HEADER + place / 2u])[place % 2u];
}

// Точка кадра, отсчитанная от его середины, в ячейках поля. Целое число — середина ячейки.
fn into_cells(point: vec2f) -> vec2f { return point / order.cell + vec2f(order.field) / 2.0 - 0.5; }

fn from_cells(cells: vec2f) -> vec2f { return (cells + 0.5 - vec2f(order.field) / 2.0) * order.cell; }

fn distance_in(field: u32, cells: vec2f) -> f32 {
    let low = floor(cells);
    let share = cells - low;
    let at = vec2i(low);
    let top = mix(cell_at(field, at), cell_at(field, at + vec2i(1, 0)), share.x);
    let bottom = mix(cell_at(field, at + vec2i(0, 1)), cell_at(field, at + vec2i(1, 1)), share.x);
    return mix(top, bottom, share.y);
}

// Куда от предмета прочь. Глубоко внутри и далеко снаружи направления нет.
fn outward(field: u32, cells: vec2f) -> vec2f {
    let across = distance_in(field, cells + vec2f(1.0, 0.0)) - distance_in(field, cells - vec2f(1.0, 0.0));
    let down = distance_in(field, cells + vec2f(0.0, 1.0)) - distance_in(field, cells - vec2f(0.0, 1.0));
    let way = vec2f(across, down);
    let long = length(way);
    if long < order.cell * 0.05 { return vec2f(0.0); }
    return way / long;
}

fn to_frame(now: Step, point: vec2f) -> vec2f {
    return vec2f(dot(now.laid.xy, point), dot(now.laid.zw, point)) + now.shift.xy;
}

// Обратный поворот и рост, без сдвига.
fn way_from_frame(now: Step, way: vec2f) -> vec2f {
    let size = now.laid.x * now.laid.w - now.laid.y * now.laid.z;
    if abs(size) < 1e-6 { return vec2f(0.0); }
    return vec2f(now.laid.w * way.x - now.laid.y * way.y, now.laid.x * way.y - now.laid.z * way.x) / size;
}

// Столько раз ищут точку на картинке: буквы занимают малую долю своей рамки.
const PICTURE_TRIES = 48u;
// Край картинки — полоса такой ширины, в ячейках.
const RIM = 2.5;

fn on_picture(now: Step, number: u32) -> Spot {
    let field = now.born_on.x;
    if field == NO_FIELD || header(field, 2u) <= 0.0 { return Spot(vec2f(0.0), false); }
    let low = vec2f(header(field, 4u), header(field, 5u)) - RIM;
    let high = vec2f(header(field, 6u), header(field, 7u)) + RIM;
    for (var turn = 0u; turn < PICTURE_TRIES; turn++) {
        let cells = mix(low, high, chance(number, 64u + turn).xy);
        let away = distance_in(field, cells) / order.cell;
        var place = cells;
        if now.origin.w == PICTURE_EDGE {
            if abs(away) > RIM { continue; }
            place -= outward(field, cells) * away;
        } else if away > 0.0 {
            continue;
        }
        return Spot(way_from_frame(now, from_cells(place) - now.shift.xy), true);
    }
    return Spot(vec2f(0.0), false);
}

// Поля у этого момента нет: предмета не видно.
const NO_FIELD = 0xffffffffu;

fn birthplace(now: Step, number: u32) -> Spot {
    let kind = now.origin.w;
    let random = chance(number, 0u);
    var own = vec2f(0.0);
    if kind == LINE {
        own.x = (random.x * 2.0 - 1.0) * now.sides.x;
    } else if kind == ELLIPSE {
        own = sqrt(random.y) * vec2f(cos(random.x * TAU), sin(random.x * TAU)) * now.sides.xy;
    } else if kind == BOX {
        own = (random.xy * 2.0 - 1.0) * now.sides.xy;
    } else if kind == EDGE {
        return Spot(led(now.guide, on_edge(now.guide, random.x)), true);
    } else if kind == INSIDE {
        for (var turn = 0u; turn < TRIES; turn++) {
            let point = now.origin.xy + (chance(number, 16u + turn).xy * 2.0 - 1.0) * now.sides.xy;
            if is_inside(now.guide, point) { return Spot(led(now.guide, point), true); }
        }
        return Spot(own, false);
    } else if kind == PICTURE_EDGE || kind == PICTURE_INSIDE {
        return on_picture(now, number);
    }
    let angle = now.origin.z;
    let turned = vec2f(cos(angle) * own.x - sin(angle) * own.y, sin(angle) * own.x + cos(angle) * own.y);
    return Spot(now.origin.xy + turned, true);
}

fn newborn(now: Step, number: u32) -> Grain {
    let spot = birthplace(now, number);
    let random = chance(number, 1u);
    let more = chance(number, 2u);
    let depth = (random.x * 2.0 - 1.0) * now.sides.z;
    var place = spot.place;
    place *= widened(now, depth);
    let angle = now.launch.x + (random.y * 2.0 - 1.0) * now.launch.y;
    let speed = now.launch.z * max(1.0 + (random.z * 2.0 - 1.0) * now.launch.w, 0.0);
    let life = now.life.x * max(1.0 + (more.x * 2.0 - 1.0) * now.life.y, 0.0);
    // Рождённые за один шаг появились не разом: иначе из струи вышли бы сгустки.
    let share = (f32(number - now.births.x) + 0.5) / f32(max(now.births.y, 1u));
    let passed = (1.0 - share) * STEP;
    let way = vec3f(cos(angle), sin(angle), 0.0) * speed;
    let end = f32(now.births.z + 1u) * STEP;
    return Grain(vec3f(place, depth) + way * passed, end - passed, way, select(0.0, life, spot.is_found), vec4f(0.0));
}

// От -1 до 1 в узлах решётки.
fn knot(at: vec3i) -> f32 {
    return f32(mixed(bitcast<vec3u>(at)).x >> 8u) / 8388608.0 - 1.0;
}

// Уклон плавного случайного поля вдоль картинки. Поле одно на все частицы, поэтому соседние летят вместе.
fn slope(point: vec3f) -> vec2f {
    let cell = floor(point);
    let at = vec3i(cell);
    let f = point - cell;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let near = vec4f(knot(at), knot(at + vec3i(1, 0, 0)), knot(at + vec3i(0, 1, 0)), knot(at + vec3i(1, 1, 0)));
    let next = at + vec3i(0, 0, 1);
    let far = vec4f(knot(next), knot(next + vec3i(1, 0, 0)), knot(next + vec3i(0, 1, 0)), knot(next + vec3i(1, 1, 0)));
    let v = mix(near, far, u.z);
    let across = mix(v.y - v.x, v.w - v.z, u.y) * du.x;
    let down = mix(v.z - v.x, v.w - v.y, u.x) * du.y;
    return vec2f(across, down);
}

// Воздух, который кружится и нигде не сгущается: скорость идёт поперёк уклона.
fn swirl(now: Step, place: vec3f) -> vec2f {
    if now.swirl.x == 0.0 { return vec2f(0.0); }
    let point = vec3f(place.xy * now.swirl.y, now.swirl.z + place.z * now.swirl.y);
    let wide = slope(point);
    let fine = slope(point * vec3f(2.0, 2.0, 1.0) + vec3f(17.0, 31.0, 7.0));
    let way = wide + fine * 0.5;
    return vec2f(way.y, -way.x) * now.swirl.x;
}

// Как быстро ветер и вихрь подхватывают частицу, долей за секунду.
const GRIP = 4.0;

// Ускорение от сил с местом на картинке.
fn pushed(now: Step, place: vec2f, speed: vec2f) -> vec2f {
    var sum = vec2f(0.0);
    for (var number = 0u; number < now.births.w; number++) {
        let force = now.forces[number * 2u];
        let kind = now.forces[number * 2u + 1u];
        let away = place - force.xy;
        let far = length(away);
        let share = smoothstep(0.0, 1.0, 1.0 - far / force.z);
        if share <= 0.0 { continue; }
        let out = away / max(far, 1e-3);
        if kind.x == 0.0 {
            // У самой середины сила слабеет: иначе частицы выстреливали бы из неё.
            sum -= out * force.w * share * min(far / (force.z * 0.1), 1.0);
        } else if kind.x == 1.0 {
            let around = vec2f(-out.y, out.x) * force.w;
            // Держит частицу на круге: без этого вихрь только разбрасывал бы.
            let held = -out * force.w * force.w / max(far, force.z * 0.1);
            sum += ((around - speed) * GRIP + held) * share;
        } else {
            let wind = vec2f(cos(kind.y), sin(kind.y)) * force.w;
            sum += (wind - speed) * GRIP * share;
        }
    }
    return sum;
}

// Частица, улетевшая за один конец источника, оказывается у другого.
fn kept_over_source(now: Step, place: vec3f) -> vec2f {
    let kind = now.origin.w;
    if now.life.z == 0.0 || (kind != LINE && kind != BOX) { return place.xy; }
    let wide = widened(now, place.z);
    let along = vec2f(cos(now.origin.z), sin(now.origin.z));
    let across = vec2f(-along.y, along.x);
    let away = place.xy - now.origin.xy * wide;
    let sides = 2.0 * now.sides.xy * wide;
    var back = vec2f(0.0);
    if sides.x > 0.0 { back += along * sides.x * round(dot(away, along) / sides.x); }
    if kind == BOX && sides.y > 0.0 { back += across * sides.y * round(dot(away, across) / sides.y); }
    return place.xy - back;
}

fn flown(now: Step, before: Grain) -> Grain {
    var grain = before;
    let air = now.air.xy + swirl(now, grain.place);
    let kept = exp(-now.air.z * STEP);
    var speed = air + (grain.speed.xy - air) * kept;
    speed += (vec2f(now.swirl.w, now.air.w) + pushed(now, grain.place.xy, grain.speed.xy)) * STEP;
    grain.speed = vec3f(speed, grain.speed.z * kept);
    grain.place += grain.speed * STEP;
    grain.place = vec3f(kept_over_source(now, grain.place), grain.place.z);
    return grain;
}

const MELTS = 1.0;
const STAYS = 2.0;

// Предмет там, где его коснулась частица, в этот момент.
struct Touched {
    // Расстояние до края в пикселях кадра, внутри — с минусом.
    away: f32,
    outward: vec2f,
    // С какой скоростью движется сам край.
    speed: vec2f,
}

// Между двумя силуэтами столько секунд.
const APART = 2.0 * STEP;

fn away_at(now: Step, share: f32, cells: vec2f) -> f32 {
    return mix(distance_in(now.sights.x, cells), distance_in(now.sights.y, cells), share);
}

fn touched(now: Step, share: f32, point: vec2f) -> Touched {
    let cells = into_cells(point);
    let before = distance_in(now.sights.x, cells);
    let after = distance_in(now.sights.y, cells);
    let way = mix(outward(now.sights.x, cells), outward(now.sights.y, cells), share);
    let long = length(way);
    var out = Touched(mix(before, after, share), vec2f(0.0), vec2f(0.0));
    if long < 0.1 { return out; }
    out.outward = way / long;
    // Предмет едет целиком: это видно по его середине. Когда он входит в кадр, середина врёт.
    let areas = vec2f(header(now.sights.x, 2u), header(now.sights.y, 2u));
    if abs(areas.x - areas.y) < 0.04 * max(areas.x, areas.y) {
        let from_middle = vec2f(header(now.sights.x, 0u), header(now.sights.x, 1u));
        let to_middle = vec2f(header(now.sights.y, 0u), header(now.sights.y, 1u));
        out.speed = (to_middle - from_middle) * order.cell / APART;
    }
    // А поперёк края скорость известна точно: насколько изменилось расстояние.
    out.speed += out.outward * ((before - after) / APART - dot(out.speed, out.outward));
    return out;
}

// Кадр кончается: дальше предмета не видно, и держаться не за что.
fn is_seen(point: vec2f) -> bool {
    return all(abs(point) <= vec2f(order.field) * order.cell / 2.0);
}

// Насколько крупнее точка облака на такой глубине.
fn nearness(now: Step, depth: f32) -> f32 {
    let eye = max(now.shift.w, 1.0);
    return eye / max(eye + depth, eye * 0.05);
}

// Лежит ли частица на таком склоне. При полной цепкости держится и снизу, при нулевой — только на ровном верху.
fn holds(now: Step, outward: vec2f) -> bool { return -outward.y >= 0.98 - 1.98 * now.landing.z; }

// На столько клеток край может отпрыгнуть за один шаг, а севшая частица всё ещё на нём: с нулевой цепкостью и с
// полной. Рывок сильнее стряхивает её. Дальше `BAND` из `dust_field.wgsl` края уже не видно.
const SLIPS = 1.0;
const CLINGS = 10.0;

fn met(now: Step, before: Grain, flying: Grain, slot: u32) -> Grain {
    if now.landing.x == 0.0 || now.sights.x == NO_FIELD || now.sights.y == NO_FIELD { return flying; }
    var grain = flying;
    // Ближние частицы летят перед предметом, дальние — за ним, а касаются его те, что рядом.
    if abs(grain.place.z - now.shift.z) > now.staying.w { return grain; }
    let near = nearness(now, grain.place.z);
    let share = bitcast<f32>(now.sights.z);
    let end = f32(now.births.z + 1u) * STEP;
    // Севшие рассыпаны по краю неровно: одинаковая линия была бы видна как обводка.
    let rest = chance(slot, 5u).x * now.staying.z;
    if before.landed.x > 0.0 {
        let began_at = to_frame(now, before.place.xy * near);
        let first = touched(now, share, began_at);
        let carried = began_at + first.speed * STEP;
        let last = touched(now, share, carried);
        let is_lost = last.outward.x == 0.0 && last.outward.y == 0.0;
        if is_lost || !is_seen(carried) || abs(last.away - rest) > order.cell * mix(SLIPS, CLINGS, sqrt(now.landing.z)) || !holds(now, last.outward) {
            // Опоры больше нет: дальше летит сама, с той скоростью, какая была у края.
            grain = before;
            grain.landed.x = 0.0;
            grain.speed = vec3f(way_from_frame(now, first.speed) / near, 0.0);
            return grain;
        }
        let place = carried - last.outward * (last.away - rest);
        grain = before;
        grain.place = vec3f(way_from_frame(now, place - now.shift.xy) / near, before.place.z);
        grain.speed = vec3f(way_from_frame(now, first.speed) / near, 0.0);
        return grain;
    }
    let began_at = to_frame(now, before.place.xy * near);
    let to = to_frame(now, grain.place.xy * near);
    if !is_seen(to) { return grain; }
    let ended = away_at(now, share, into_cells(to));
    if ended >= 0.0 { return grain; }
    // Глубоко внутри предмета частица лететь начала не снаружи: она за ним, и трогать её незачем.
    let began = away_at(now, max(share - 0.5, 0.0), into_cells(began_at));
    if began < -order.cell * 2.0 { return grain; }
    // Быстрая капля за шаг пролетает далеко внутрь: возвращаем её к месту, где она пересекла край.
    let passed = clamp(began / max(began - ended, 1e-3), 0.0, 1.0);
    let hit = touched(now, share, mix(began_at, to, passed));
    if hit.outward.x == 0.0 && hit.outward.y == 0.0 { return grain; }
    let place = mix(began_at, to, passed) - hit.outward * hit.away;
    let linear = vec2f(dot(now.laid.xy, grain.speed.xy), dot(now.laid.zw, grain.speed.xy)) * near;
    let edge = hit.speed * now.landing.w;
    var speed = linear - edge;
    let into = dot(speed, hit.outward);
    if into < 0.0 {
        speed -= (1.0 + now.landing.y) * into * hit.outward;
        // Вдоль края частицу тормозит цепкость.
        speed -= (speed - dot(speed, hit.outward) * hit.outward) * now.landing.z;
    }
    speed += edge;
    grain.place = vec3f(way_from_frame(now, place - now.shift.xy) / near, grain.place.z);
    grain.speed = vec3f(way_from_frame(now, speed) / near, grain.speed.z);
    let age = end - grain.born;
    if now.landing.x == MELTS {
        grain.life = min(grain.life, age + now.staying.x);
        grain.landed.x = end;
    } else if now.landing.x == STAYS && holds(now, hit.outward) {
        grain.life = max(grain.life, age + now.staying.y);
        grain.landed.x = end;
    }
    return grain;
}

fn moved(now: Step, before: Grain, slot: u32) -> Grain { return met(now, before, flown(now, before), slot); }

@compute @workgroup_size(256)
fn advance(@builtin(global_invocation_id) id: vec3u) {
    let slot = id.x;
    if slot >= order.crowd { return; }
    var grain = grains[slot];
    if order.is_fresh > 0u { grain.life = 0.0; }
    for (var number = 0u; number < order.steps; number++) {
        // Частица с номером `n` живёт на месте `n % crowd`: новая занимает место самой старой.
        let first = steps[number].births.x;
        let ahead = (slot + order.crowd - first % order.crowd) % order.crowd;
        if ahead < steps[number].births.y {
            grain = newborn(steps[number], first + ahead);
            continue;
        }
        let now = f32(steps[number].births.z) * STEP;
        if grain.life <= 0.0 || now - grain.born >= grain.life { continue; }
        grain = moved(steps[number], grain, slot);
    }
    grains[slot] = grain;
}
