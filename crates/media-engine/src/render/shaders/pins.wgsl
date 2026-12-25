// Картинка на булавках. Узлы сетки стоят на картинке ровно, а на экране едут за булавками: каждый
// поворачивается и сдвигается так, как это сделал бы твёрдый кусочек, приколотый ближайшими из них
// (Schaefer и др., «Image Deformation Using Moving Least Squares»). Расстояние до булавки считается по
// непрозрачному, поэтому рука не тянет за собой бок, рядом с которым висит.
struct Pin {
    // Место на картинке и на экране, в пикселях проекта от середины клипа.
    places: vec4f,
    // Поворот и логарифм размера.
    turn: vec4f,
}

struct Bend {
    // Узлов поперёк и вниз, число булавок, резкость влияния.
    grid: vec4f,
    // Стороны картинки; есть ли своя маска.
    sides: vec4f,
    visible: vec4f,
    onto: array<vec4f, 3>,
    pins: array<Pin, 32>,
}

// Сколько шагов по непрозрачному стоит один шаг через пустоту. Бесконечность оторвала бы от булавок
// отдельные куски картинки, а так они едут за ближайшей.
const GAP = 20.0;
// Булавок в одной точке карты расстояний: карты четвёрок стоят рядом.
const PER_TILE = 4;

@group(0) @binding(0) var first_map: texture_2d<f32>;
@group(0) @binding(1) var second_map: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> bend: Bend;

// Карты непрозрачного и расстояний вдвое подробнее сетки: узел сетки — это каждая вторая их точка.
const FINER = 2;

fn nodes() -> vec2i { return (vec2i(bend.grid.xy) - 1) * FINER + 1; }
fn last_node() -> vec2f { return vec2f(nodes() - 1); }

// Точка картинки в точке карты: карта натянута на видимую её часть.
fn node_uv(node: vec2f) -> vec2f {
    return mix(bend.visible.xy, bend.visible.zw, node / last_node());
}

// Место точки клипа на сетке.
fn node_of(place: vec2f) -> vec2f {
    let uv = place / bend.sides.xy + 0.5;
    let shown = max(bend.visible.zw - bend.visible.xy, vec2f(1e-6));
    return (uv - bend.visible.xy) / shown * last_node();
}

// Есть ли что-нибудь вокруг узла: средняя непрозрачность его клетки.
@fragment
fn ground(input: Fragment) -> @location(0) vec4f {
    let node = floor(input.position.xy);
    var sum = 0.0;
    for (var row = 0; row < 4; row += 1) {
        for (var column = 0; column < 4; column += 1) {
            let aside = (vec2f(f32(column), f32(row)) + 0.5) / 4.0 - 0.5;
            let uv = clamp(node_uv(node + aside), bend.visible.xy, bend.visible.zw);
            var seen = look(first_map, uv).a;
            if bend.sides.z > 0.5 { seen *= look(second_map, uv).r; }
            sum += seen;
        }
    }
    return vec4f(sum / 16.0, 0.0, 0.0, 1.0);
}

// Цена одного шага по карте. Почти пустая точка — уже щель, а край картинки ещё не она.
fn cost_at(node: vec2f) -> f32 {
    let place = clamp(node, vec2f(0.0), last_node());
    let low = vec2i(place);
    let high = min(low + 1, nodes() - 1);
    let share = fract(place);
    let top = mix(textureLoad(first_map, low, 0).r,
                  textureLoad(first_map, vec2i(high.x, low.y), 0).r, share.x);
    let bottom = mix(textureLoad(first_map, vec2i(low.x, high.y), 0).r,
                     textureLoad(first_map, high, 0).r, share.x);
    return mix(GAP, 1.0, smoothstep(0.35, 0.75, mix(top, bottom, share.y)));
}

const MOST_STRIDES = 128;

// Путь по прямой.
fn straight_way(from_node: vec2f, to_node: vec2f) -> f32 {
    let whole = distance(from_node, to_node);
    let strides = clamp(i32(ceil(whole)), 1, MOST_STRIDES);
    var sum = 0.0;
    for (var stride = 0; stride < strides; stride += 1) {
        sum += cost_at(mix(from_node, to_node, (f32(stride) + 0.5) / f32(strides)));
    }
    return sum / f32(strides) * whole;
}

// Первая прикидка: от каждой булавки напрямик.
@fragment
fn ahead(input: Fragment) -> @location(0) vec4f {
    let pixel = vec2i(input.position.xy);
    let tile = pixel.x / nodes().x;
    let node = vec2f(f32(pixel.x % nodes().x), f32(pixel.y));
    var ways = vec4f(1e4);
    for (var part = 0; part < PER_TILE; part += 1) {
        let index = tile * PER_TILE + part;
        if index < i32(bend.grid.z) {
            ways[part] = straight_way(node_of(bend.pins[index].places.xy), node);
        }
    }
    return ways;
}

const REACH = 8;

// Уточнение: может быть, короче сначала прийти к соседу, а от него напрямик.
@fragment
fn around(input: Fragment) -> @location(0) vec4f {
    let pixel = vec2i(input.position.xy);
    let tile = pixel.x / nodes().x;
    let corner = vec2i(tile * nodes().x, 0);
    let node = pixel - corner;
    var best = textureLoad(second_map, pixel, 0);
    for (var side = 0; side < 8; side += 1) {
        let angle = f32(side) * 0.7853981634;
        let step = vec2i(round(vec2f(cos(angle), sin(angle))));
        var passed = 0.0;
        for (var stride = 1; stride <= REACH; stride += 1) {
            let next = node + step * stride;
            if any(next < vec2i(0)) || any(next >= nodes()) { break; }
            passed += cost_at(vec2f(next) - vec2f(step) * 0.5) * length(vec2f(step));
            best = min(best, textureLoad(second_map, corner + next, 0) + passed);
        }
    }
    return best;
}

// Расстояния измерены по клеткам и потому чуть дрожат, а от дрожи зазубрились бы края согнутой картинки.
// Соседи по одному куску усредняются, через щель — нет.
@fragment
fn evened(input: Fragment) -> @location(0) vec4f {
    let pixel = vec2i(input.position.xy);
    let corner = vec2i(pixel.x / nodes().x * nodes().x, 0);
    let node = pixel - corner;
    let own = textureLoad(second_map, pixel, 0);
    if textureLoad(first_map, node, 0).r <= 0.5 { return own; }
    var sum = own;
    var count = 1.0;
    for (var row = -1; row <= 1; row += 1) {
        for (var column = -1; column <= 1; column += 1) {
            // Напротив стоящего соседа за краем нет — нет и этого: иначе среднее съехало бы внутрь.
            let one = node + vec2i(column, row);
            let other = node - vec2i(column, row);
            let is_known = all(min(one, other) >= vec2i(0)) && all(max(one, other) < nodes());
            if (row == 0 && column == 0) || !is_known { continue; }
            let solid = min(textureLoad(first_map, one, 0).r, textureLoad(first_map, other, 0).r);
            if solid <= 0.5 { continue; }
            sum += textureLoad(second_map, corner + one, 0);
            count += 1.0;
        }
    }
    return sum / count;
}

// На сколько точек карты вокруг пустого места ищется картинка, к которой оно относится.
const BESIDE = 4;

// Пустой узел у края картинки едет вместе с этим краем: со своими расстояниями через пустоту он тянул бы
// край в сторону.
@fragment
fn spread(input: Fragment) -> @location(0) vec4f {
    let pixel = vec2i(input.position.xy);
    let corner = vec2i(pixel.x / nodes().x * nodes().x, 0);
    let node = pixel - corner;
    let own = textureLoad(second_map, pixel, 0);
    if textureLoad(first_map, node, 0).r > 0.5 { return own; }
    var sum = vec4f(0.0);
    var whole = 0.0;
    for (var row = -BESIDE; row <= BESIDE; row += 1) {
        for (var column = -BESIDE; column <= BESIDE; column += 1) {
            let other = node + vec2i(column, row);
            if any(other < vec2i(0)) || any(other >= nodes()) { continue; }
            if textureLoad(first_map, other, 0).r <= 0.5 { continue; }
            let away = length(vec2f(f32(column), f32(row)));
            // Ближние решают почти всё: у другой стороны щели свой край.
            let weight = pow(away, -6.0);
            sum += (textureLoad(second_map, corner + other, 0) + away) * weight;
            whole += weight;
        }
    }
    if whole <= 0.0 { return own; }
    return sum / whole;
}

fn turned(point: vec2f, angle: f32) -> vec2f {
    let way = vec2f(cos(angle), sin(angle));
    return vec2f(point.x * way.x - point.y * way.y, point.x * way.y + point.y * way.x);
}

// Соседние узлы одного куска почти одинаково далеки от любой булавки. Если разница больше, между ними щель,
// а дорога по непрозрачному — в обход.
const DETOUR = 14.0;

fn way_to(node: vec2i, index: i32) -> f32 {
    let at = node + vec2i(index / PER_TILE * nodes().x, 0);
    // Под самой булавкой расстояние не ноль: влияние остаётся числом.
    return textureLoad(second_map, at, 0)[index % PER_TILE] + 1e-2;
}

// Что остаётся от влияния булавки, полностью заслонённой другой. Не ноль: за последней булавкой руки
// заслонены все, а поворачиваться её кисть должна вместе с рукой.
const BEHIND = 0.02;
// Насколько в сторону от прямой дороги стоит булавка: ноль — точно на пути, половина — под прямым углом,
// единица — позади узла. До первого числа она заслоняет полностью, после второго — нисколько.
const ASIDE = vec2f(0.12, 0.6);

// Влияния всех булавок на узел. Булавка, путь к которой лежит через другую, почти не действует: грудь не
// тянет кисть сквозь плечо. Поэтому булавка между двумя частями работает как сустав.
fn weights_of(node: vec2i) -> array<f32, 32> {
    let count = i32(bend.grid.z);
    var ways: array<f32, 32>;
    var weights: array<f32, 32>;
    var nearest = 1e9;
    for (var index = 0; index < count; index += 1) {
        ways[index] = way_to(node, index);
        nearest = min(nearest, ways[index]);
    }
    for (var index = 0; index < count; index += 1) {
        // Влияния делятся на самое сильное: у самой булавки они уходят в бесконечность.
        weights[index] = pow(nearest / ways[index], 2.0 * bend.grid.w);
    }
    for (var screen = 0; screen < count; screen += 1) {
        let spot = vec2i(clamp(round(node_of(bend.pins[screen].places.xy)), vec2f(0.0), last_node()));
        for (var index = 0; index < count; index += 1) {
            if index == screen { continue; }
            let between = way_to(spot, index);
            let detour = ways[screen] + between - ways[index];
            let aside = detour / (2.0 * min(ways[screen], between));
            weights[index] *= mix(BEHIND, 1.0, smoothstep(ASIDE.x, ASIDE.y, aside));
        }
    }
    return weights;
}

// Приходится ли клетка справа внизу от узла поперёк щели.
fn is_torn(node: vec2i) -> bool {
    let count = i32(bend.grid.z);
    // Внутри картинки щелей нет, как бы сильно её ни согнули.
    var least = 1.0;
    for (var row = 0; row <= FINER; row += 1) {
        for (var column = 0; column <= FINER; column += 1) {
            let spot = min(node + vec2i(column, row), nodes() - 1);
            least = min(least, textureLoad(first_map, spot, 0).r);
        }
    }
    if least > 0.5 { return false; }
    var nearest = 1e9;
    for (var index = 0; index < count; index += 1) { nearest = min(nearest, way_to(node, index)); }
    for (var corner = 1; corner < 4; corner += 1) {
        let other = min(node + vec2i(corner & 1, corner >> 1u) * FINER, nodes() - 1);
        for (var index = 0; index < count; index += 1) {
            let ways = vec2f(way_to(node, index), way_to(other, index));
            // Далёкие булавки ничего не решают, а путь до них измерен грубо.
            let is_near = min(ways.x, ways.y) < 2.0 * nearest + DETOUR;
            if is_near && abs(ways.x - ways.y) > DETOUR { return true; }
        }
    }
    return false;
}

// Где узел окажется: xy. В z — порвана ли клетка справа внизу от него.
@fragment
fn places(input: Fragment) -> @location(0) vec4f {
    let node = vec2i(input.position.xy) * FINER;
    let place = (node_uv(vec2f(node)) - 0.5) * bend.sides.xy;
    let count = i32(bend.grid.z);
    var weights = weights_of(node);
    var whole = 0.0;
    var from_middle = vec2f(0.0);
    var to_middle = vec2f(0.0);
    var turn = 0.0;
    var growth = 0.0;
    for (var index = 0; index < count; index += 1) {
        let pin = bend.pins[index];
        let weight = weights[index];
        whole += weight;
        from_middle += pin.places.xy * weight;
        to_middle += pin.places.zw * weight;
        turn += pin.turn.x * weight;
        growth += pin.turn.y * weight;
    }
    from_middle /= whole;
    to_middle /= whole;
    // Какой поворот лучше всего переводит одни места булавок в другие.
    var agreement = vec2f(0.0);
    for (var index = 0; index < count; index += 1) {
        let pin = bend.pins[index];
        let weight = weights[index];
        let before = pin.places.xy - from_middle;
        let now = pin.places.zw - to_middle;
        agreement += weight * vec2f(dot(before, now), before.x * now.y - before.y * now.x);
    }
    var angle = turn / whole;
    // Одна булавка картинку только двигает: повернуть её не относительно чего.
    if length(agreement) > 1e-6 { angle += atan2(agreement.y, agreement.x); }
    let moved = to_middle + turned(place - from_middle, angle) * exp(growth / whole);
    return vec4f(moved, f32(is_torn(node)), 1.0);
}
