// Много копий одной картинки. Место каждой считается прямо здесь по её номеру, поэтому работа процессора не
// растёт с их числом. Та же формула записана в `timeline/copies.rs`: менять можно только вместе.
//
// Описание копий стоит в `copies_shared.wgsl`, а функции `each_…` ставит `render/copies.rs`: в них либо одно
// число на всех, либо ответ формулы человека, посчитанный заранее.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var own_mask: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

const CIRCLE = 1.0;
const ALONG = 2.0;
const INSIDE = 3.0;
const RANDOM_LANES = 5.0;
const LARGEST_SIZE = 100.0;

struct Spot { place: vec2f, degrees: f32 }

// Строку с чужой фигурой отдаёт `guide_line`: её тоже ставит `render/copies.rs`. Фигура лежит либо среди общих чисел,
// либо там, куда её поставила физика.
fn guide_segment(place: u32) -> vec4f { return guide_line(u32(copies.guide.x) + place); }

fn guide_number(place: u32) -> f32 { return guide_line(place / 4u)[place % 4u]; }

// Место на доле длины чужой линии. Отрезок ищем делением пополам: длины идут по возрастанию.
fn along_guide(wanted_share: f32) -> Spot {
    let is_closed = copies.course.z > 0.5;
    // Деление у видеокарты не точное: последняя копия иначе перескочила бы в начало открытой линии.
    let is_at_the_end = abs(wanted_share - 1.0) < 1e-5;
    let is_on_line = wanted_share >= 0.0 && wanted_share <= 1.0;
    let share = select(fract(wanted_share), wanted_share, is_on_line);
    let lengths = u32(copies.guide.z);
    let last = u32(copies.guide.y) - 1u;
    let whole = guide_number(lengths + last);
    let wanted = select(share, select(1.0, 0.0, is_closed), is_at_the_end) * whole;
    var low = 0u;
    var high = last;
    for (var step = 0u; step < 32u && low < high; step++) {
        let middle = (low + high) / 2u;
        if guide_number(lengths + middle) < wanted { low = middle + 1u; } else { high = middle; }
    }
    var before = 0.0;
    if low > 0u { before = guide_number(lengths + low - 1u); }
    let part = clamp((wanted - before) / max(guide_number(lengths + low) - before, 1e-6), 0.0, 1.0);
    let segment = guide_segment(low);
    let way = segment.zw - segment.xy;
    return Spot(segment.xy + way * part, degrees(atan2(way.y, way.x)) * copies.course.w);
}

// Сколько раз край фигуры обходит точку кругом: ноль — точка снаружи.
fn is_inside_guide(point: vec2f) -> bool {
    var turns = 0;
    let count = u32(copies.guide.y);
    for (var place = 0u; place < count; place++) {
        let segment = guide_segment(place);
        if (segment.y <= point.y) == (segment.w <= point.y) { continue; }
        let share = (point.y - segment.y) / (segment.w - segment.y);
        if mix(segment.x, segment.z, share) > point.x { turns += select(-1, 1, segment.w > segment.y); }
    }
    return turns != 0;
}

fn arranged_spot(index: f32) -> Spot {
    if copies.arranged.x == ALONG {
        let gaps = select(copies.arranged.y - 1.0, copies.arranged.y, copies.course.z > 0.5);
        return along_guide(index / max(gaps, 1.0) + copies.course.x);
    }
    if copies.arranged.x == CIRCLE {
        let is_whole = abs(copies.course.z) >= 360.0;
        let gaps = select(copies.arranged.y - 1.0, copies.arranged.y, is_whole);
        let degrees = copies.course.y + copies.course.z * index / max(gaps, 1.0);
        let angle = radians(degrees);
        let place = copies.course.x * vec2f(sin(angle), -cos(angle));
        return Spot(place, degrees * copies.course.w);
    }
    let sides = copies.arranged.zw;
    // Целыми: дробное деление у видеокарты бывает чуть меньше точного, и начало ряда уехало бы за его конец.
    let columns = max(u32(sides.x), 1u);
    let cell = vec2f(f32(u32(index) % columns), f32(u32(index) / columns));
    return Spot((cell - (sides - 1.0) / 2.0) * copies.course.xy + copies.course.zw, 0.0);
}

// Куда физика увезла фигуру вместе с копией, которая на ней стоит.
fn led(spot: Spot) -> Spot {
    let line = u32(copies.guide.w);
    if line == 0u { return spot; }
    let x = guide_line(line);
    let y = guide_line(line + 1u);
    let at = vec3f(spot.place, 1.0);
    // Вдоль линии копия поворачивается, только если её об этом просили, а внутри фигуры едет как приклеенная.
    let turns = select(1.0, copies.course.w, copies.arranged.x == ALONG);
    return Spot(vec2f(dot(x.xyz, at), dot(y.xyz, at)), spot.degrees + degrees(atan2(y.x, x.x)) * turns);
}

// Множитель, применённый `steps` раз.
fn grown(factor: f32, steps: f32) -> f32 {
    if factor == 1.0 || steps == 0.0 { return 1.0; }
    return pow(max(factor, 0.0), steps);
}

// Место копии в очереди: ноль — первая, единица — последняя.
fn turn_in_queue(order: f32, index: f32, place: vec2f, seed: f32) -> f32 {
    let last = max(copies.arranged.y - 1.0, 1.0);
    let away = select(
        length(place - copies.stand.xy) / copies.stand.z,
        abs(index - last / 2.0) / (last / 2.0),
        copies.stand.w > 0.5,
    );
    let along = (place - copies.stand_box.xy) / copies.stand_box.zw;
    var turn = index / last;
    switch u32(order) {
        case 1u: { turn = 1.0 - index / last; }
        case 2u: { turn = away; }
        case 3u: { turn = 1.0 - away; }
        case 4u: { turn = formula_rand(index, seed); }
        case 5u: { turn = along.x; }
        case 6u: { turn = along.y; }
        default: {}
    }
    return clamp(turn, 0.0, 1.0);
}

struct Waved { offset: vec2f, degrees: f32, size: f32, opacity: f32 }

// Что все волны вместе делают с копией, которая без них стоит в `place`.
fn moved_by_waves(index: f32, place: vec2f) -> Waved {
    var waved = Waved(vec2f(0.0), 0.0, 1.0, 1.0);
    for (var number = 0u; number < u32(copies.waves.x); number++) {
        let wave = copies.numbers[u32(copies.waves.y) + number];
        let turn = turn_in_queue(wave.x, index, place, wave.w) * wave.z;
        let first = u32(wave.y) + u32(floor(turn)) * 2u;
        let second = u32(wave.y) + u32(ceil(turn)) * 2u;
        let pose = mix(copies.numbers[first], copies.numbers[second], fract(turn));
        waved.offset += pose.xy;
        waved.degrees += pose.z;
        waved.size *= pose.w;
        waved.opacity *= mix(copies.numbers[first + 1u].x, copies.numbers[second + 1u].x, fract(turn));
    }
    return waved;
}

// Краска умножена на свою силу.
struct Zoned { offset: vec2f, degrees: f32, size: f32, opacity: f32, paint: vec4f }

// Что все зоны вместе делают с копией, которая стоит в `place`.
fn changed_by_zones(place: vec2f) -> Zoned {
    var zoned = Zoned(vec2f(0.0), 0.0, 1.0, 1.0, vec4f(0.0));
    for (var number = 0u; number < u32(copies.zones.x); number++) {
        let line = u32(copies.zones.y) + number * 4u;
        let around = copies.numbers[line];
        let kind = copies.numbers[line + 1u];
        let look = copies.numbers[line + 2u];
        let paint = copies.numbers[line + 3u];
        let aside = abs((place - around.xy) / around.zw);
        let away = select(length(aside), max(aside.x, aside.y), kind.x > 0.5);
        var strength = select(0.0, 1.0, away <= 1.0);
        if kind.y > 0.0 { strength = smoothstep(0.0, 1.0, (1.0 - away) / kind.y); }
        if kind.z > 0.5 { strength = 1.0 - strength; }
        zoned.offset += look.xy * strength;
        zoned.degrees += kind.w * strength;
        zoned.size *= mix(1.0, look.z, strength);
        zoned.opacity *= mix(1.0, look.w, strength);
        let cover = paint.a * strength;
        zoned.paint = zoned.paint * (1.0 - cover) + vec4f(paint.rgb, 1.0) * cover;
    }
    return zoned;
}

struct Placed {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) opacity: f32,
    @location(2) @interpolate(flat) paint: vec4f,
}

// Копия, которой не видно, видеокарта отбрасывает до закраски.
const NOWHERE = Placed(vec4f(2.0, 2.0, 2.0, 1.0), vec2f(0.0), 0.0, vec4f(0.0));

@vertex
fn place_copy(@builtin(vertex_index) corner: u32, @builtin(instance_index) number: u32) -> Placed {
    let index = f32(number);
    let spot = arranged_spot(index);
    if copies.arranged.x == INSIDE && !is_inside_guide(spot.place) { return NOWHERE; }
    // От -1 до 1, своё у каждой копии и у каждой её ручки.
    var random: array<f32, 5>;
    for (var lane = 0u; lane < 5u; lane++) {
        random[lane] = formula_rand(index * RANDOM_LANES + f32(lane), copies.sides.w) * 2.0 - 1.0;
    }
    let waved = moved_by_waves(index, spot.place);
    // Очередь волн идёт по местам в самой фигуре: от того, как она упала, порядок не меняется.
    let stood = led(spot);
    let rest = stood.place + each_offset(index) + copies.offsets.zw * index
        + copies.scatter_offset.xy * vec2f(random[0], random[1]);
    let zoned = changed_by_zones(rest);
    let size = waved.size * zoned.size * each_size(index) * grown(copies.next.y, index) * (1.0 + copies.scatter.y * random[3]);
    let faded = 1.0 - copies.scatter.z * (random[4] + 1.0) / 2.0;
    let opacity = clamp(waved.opacity * zoned.opacity * each_opacity(index) * grown(copies.next.z, index) * faded, 0.0, 1.0);
    if size <= 0.0 || opacity <= 0.0 { return NOWHERE; }
    let degrees = stood.degrees + waved.degrees + zoned.degrees + each_turn(index) + copies.next.x * index
        + copies.scatter.x * random[2];
    let offset = rest + waved.offset + zoned.offset;

    let uv = mix(copies.visible.xy, copies.visible.zw, vec2f(f32(corner & 1u), f32(corner >> 1u)));
    let own = (uv - 0.5) * copies.sides.xy * min(size, LARGEST_SIZE);
    let angle = radians(degrees);
    let turned = vec2f(cos(angle) * own.x - sin(angle) * own.y, sin(angle) * own.x + cos(angle) * own.y);
    let point = vec3f(turned + offset, 1.0);
    let x = dot(copies.onto[0].xyz, point);
    let y = dot(copies.onto[1].xyz, point);
    let at = carried(vec3f(x, y, dot(copies.onto[2].xyz, point)));
    return Placed(vec4f(at.xy, 0.0, at.z), uv, opacity, zoned.paint);
}

fn picture_at(uv: vec2f) -> vec4f {
    var color = textureSampleLevel(picture, linear_sampler, uv, 0.0);
    if copies.sides.z > 0.5 { color *= textureSampleLevel(own_mask, linear_sampler, uv, 0.0).r; }
    return color;
}

// Картинка готова в размере самой крупной копии. Мелкая копия перескакивала бы через её точки и мерцала,
// поэтому берёт среднее из нескольких мест внутри своего пикселя.
const MOST_LOOKS = 4.0;

@fragment
fn paint_copy(input: Placed) -> @location(0) vec4f {
    let across = dpdx(input.uv);
    let down = dpdy(input.uv);
    let texels = vec2f(textureDimensions(picture));
    let stride = max(length(across * texels), length(down * texels));
    // Одно чтение само усредняет две соседние точки.
    let looks = clamp(ceil(stride / 2.0), 1.0, MOST_LOOKS);
    var color = vec4f(0.0);
    for (var row = 0.0; row < looks; row += 1.0) {
        for (var column = 0.0; column < looks; column += 1.0) {
            let aside = (vec2f(column, row) + 0.5) / looks - 0.5;
            let uv = input.uv + across * aside.x + down * aside.y;
            color += picture_at(clamp(uv, copies.visible.xy, copies.visible.zw));
        }
    }
    color /= looks * looks;
    // Краска ложится только туда, где у картинки что-то есть.
    let painted = color.rgb * (1.0 - input.paint.a) + input.paint.rgb * color.a;
    return vec4f(painted, color.a) * input.opacity;
}
