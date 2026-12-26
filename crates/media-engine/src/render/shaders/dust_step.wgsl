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
    forces: array<vec4f, 16>,
}

struct Order {
    // Сколько мест для частиц.
    crowd: u32,
    // Сколько шагов пройти.
    steps: u32,
    seed: u32,
    // Прежнее состояние ничего не значит: начинаем с пустого места.
    is_fresh: u32,
}

@group(0) @binding(0) var<storage, read> steps: array<Step>;
@group(0) @binding(1) var<storage, read> numbers: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> grains: array<Grain>;
var<immediate> order: Order;

const STEP = 1.0 / 60.0;

const LINE = 1.0;
const ELLIPSE = 2.0;
const BOX = 3.0;
const EDGE = 4.0;
const INSIDE = 5.0;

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
        return Spot(on_edge(now.guide, random.x), true);
    } else if kind == INSIDE {
        for (var turn = 0u; turn < TRIES; turn++) {
            let point = now.origin.xy + (chance(number, 16u + turn).xy * 2.0 - 1.0) * now.sides.xy;
            if is_inside(now.guide, point) { return Spot(point, true); }
        }
        return Spot(own, false);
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
    return Grain(vec3f(place, depth) + way * passed, end - passed, way, select(0.0, life, spot.is_found));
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

fn moved(now: Step, before: Grain) -> Grain {
    var grain = before;
    let air = now.air.xy + swirl(now, grain.place);
    let kept = exp(-now.air.z * STEP);
    var speed = air + (grain.speed.xy - air) * kept;
    speed += (vec2f(0.0, now.air.w) + pushed(now, grain.place.xy, grain.speed.xy)) * STEP;
    grain.speed = vec3f(speed, grain.speed.z * kept);
    grain.place += grain.speed * STEP;
    grain.place = vec3f(kept_over_source(now, grain.place), grain.place.z);
    return grain;
}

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
        grain = moved(steps[number], grain);
    }
    grains[slot] = grain;
}
