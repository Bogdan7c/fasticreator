// Ход верёвки и пружины: узелки стоят в видеопамяти, и здесь же из них выходят куски линии со всем, что умеет обычная:
// пунктиром, сужением, концами и дорисовкой. Дальше их красит `rope_cover.wgsl`.
struct Rope {
    // Строки перевода точки кадра в точку клипа, а последним числом — во сколько раз клип растянут по этой оси.
    to_x: vec4f,
    to_y: vec4f,
    // Толщина, вид конца штриха, во сколько раз концы больше обычных, витков у пружины (меньше нуля — это верёвка).
    line: vec4f,
    taper: vec2f,
    drawn: vec2f,
    // Штрих, промежуток, сдвиг; нет промежутка — нет и пунктира. Последнее — ширина витка.
    dashes: vec4f,
    // Чем кончается линия в начале и в конце.
    tips: vec4f,
}

// Прядь: начало её сетки в позе, узелков, первая её точка и первый кусок; сколько тех и других ей отведено.
struct Strand {
    head: u32,
    knots: u32,
    first_point: u32,
    points: u32,
    first_piece: u32,
    pieces: u32,
    unused: vec2u,
}

// Кусок линии: прямой, с разной шириной на концах.
struct Piece {
    ends: vec4f,
    // Полуширина в начале и в конце; чем кончается начало и конец.
    width: vec4f,
    // Доля линии в начале и в конце. Последнее число — есть ли кусок.
    course: vec4f,
}

@group(0) @binding(0) var<storage, read> places: array<vec4f>;
@group(0) @binding(1) var<storage, read> rope: Rope;
@group(0) @binding(2) var<storage, read> strands: array<Strand>;
// Точка хода, пройденный до неё путь и 1 — за ней разрыв.
@group(0) @binding(3) var<storage, read_write> points: array<vec4f>;
@group(0) @binding(4) var<storage, read_write> pieces: array<Piece>;
// Числа с чужими фигурами: сюда ложится ход для копий и частиц.
@group(0) @binding(5) var<storage, read_write> told: array<vec4f>;

// Отрезков гладкой кривой между соседними узелками. То же число — в `render/rope.rs`.
const FINE = 6u;
// Точек на виток пружины, прямые хвостики в доле её длины и насколько виток заходит на соседний в доле ширины.
const COIL_POINTS = 8.0;
const TAILS = 0.08;
const OVERLAP = 0.22;
const TAU = 6.2831853;

// Короче этой доли линии ничего не рисуют.
const SHORTEST = 1e-6;
const MOST_DASHES = 4000.0;

// Чем кончается кусок. Внутри линии куски сходятся кругло, и на повороте нет щели.
const ROUND = 0.0;
const FLAT = 1.0;
const SQUARE = 2.0;

const ARROW = 1.0;
const TRIANGLE = 2.0;
const DOT = 3.0;
const BAR = 4.0;
// Длина и половина ширины треугольника и стрелки, в толщинах линии. Числа те же, что в `figures/tip.rs`.
const HEAD = vec2f(4.4, 2.4);
const DOT_RADIUS = 1.5;
const BAR_HALF = 1.8;
const TUCK = 0.35;

fn in_clip(point: vec2f) -> vec2f {
    let at = vec3f(point, 1.0);
    return vec2f(dot(rope.to_x.xyz, at) * rope.to_x.w, dot(rope.to_y.xyz, at) * rope.to_y.w);
}

fn is_spring() -> bool { return rope.line.w >= 0.0; }

fn knots_of(strand: Strand) -> u32 {
    if !is_spring() { return strand.knots; }
    if rope.line.w < 1.0 { return 2u; }
    // Два конца и витки между ними.
    return u32(rope.line.w * COIL_POINTS) + 3u;
}

// Узелок пряди, растянутый вместе с клипом: толщина линии от этого не меняется.
fn knot_of(strand: Strand, number: u32) -> vec2f {
    if !is_spring() { return in_clip(places[strand.head + 2u + number].xy); }
    let from_ = in_clip(places[strand.head + 2u].xy);
    let to = in_clip(places[strand.head + 3u].xy);
    if number == 0u { return from_; }
    if number + 1u == knots_of(strand) { return to; }
    let way = to - from_;
    let whole = length(way);
    if whole <= 0.0 { return from_; }
    let along = way / whole;
    let across = vec2f(-along.y, along.x);
    let part = f32(number - 1u) / (rope.line.w * COIL_POINTS);
    let turn = part * rope.line.w * TAU;
    let width = rope.dashes.w * rope.to_x.w;
    // Сжатая пружина не должна вылезать за свои концы.
    let overlap = min(width * OVERLAP, whole * TAILS) * (1.0 - cos(turn));
    return from_ + way * (TAILS + (1.0 - 2.0 * TAILS) * part) + across * sin(turn) * width / 2.0 + along * overlap;
}

fn is_cut_after(strand: Strand, number: u32) -> bool {
    return !is_spring() && places[strand.head + 2u + number].w > 0.5;
}

// Пишет гладкую кривую через узелки. Отдаёт, сколько вышло точек.
fn trace(strand: Strand) -> u32 {
    let knots = knots_of(strand);
    var count = 0u;
    var passed = 0.0;
    for (var number = 0u; number < knots; number++) {
        let own = knot_of(strand, number);
        let starts = number == 0u || is_cut_after(strand, number - 1u);
        let ends = number + 1u >= knots || is_cut_after(strand, number);
        if starts { passed = 0.0; }
        if count >= strand.points { break; }
        points[strand.first_point + count] = vec4f(own, passed, select(0.0, 1.0, ends));
        count++;
        if ends { continue; }
        let next = knot_of(strand, number + 1u);
        var before = own;
        if !starts { before = knot_of(strand, number - 1u); }
        var after = next;
        if number + 2u < knots && !is_cut_after(strand, number + 1u) { after = knot_of(strand, number + 2u); }
        // Направление в узелке — вдоль его соседей.
        let leaves = (next - before) / 2.0;
        let comes = (after - own) / 2.0;
        var last = own;
        for (var step = 1u; step <= FINE; step++) {
            let part = f32(step) / f32(FINE);
            let square = part * part;
            let cube = square * part;
            let at = own * (2.0 * cube - 3.0 * square + 1.0) + leaves * (cube - 2.0 * square + part)
                + next * (3.0 * square - 2.0 * cube) + comes * (cube - square);
            passed += distance(last, at);
            last = at;
            if step == FINE || count >= strand.points { break; }
            points[strand.first_point + count] = vec4f(at, passed, 0.0);
            count++;
        }
    }
    return count;
}

// Место на ходу между точками `first` и `last`, до которого пройдено `mark`.
fn at_mark(first: u32, last: u32, mark: f32) -> vec2f {
    var low = first;
    var high = last;
    while high - low > 1u {
        let middle = (low + high) / 2u;
        if points[middle].z <= mark { low = middle; } else { high = middle; }
    }
    let from_ = points[low];
    let to = points[high];
    let length_ = max(to.z - from_.z, 1e-9);
    return mix(from_.xy, to.xy, clamp((mark - from_.z) / length_, 0.0, 1.0));
}

var<private> written: u32;
var<private> room: vec2u;

fn put(ends: vec4f, width: vec2f, caps: vec2f, course: vec2f) {
    if written >= room.y { return; }
    pieces[room.x + written] = Piece(ends, vec4f(width, caps), vec4f(course, 0.0, 1.0));
    written++;
}

fn part_of(away: f32, over: f32) -> f32 { return select(1.0, away / over, over > 0.0); }

fn arrow_nose() -> f32 { return 0.5 / sin(atan(HEAD.y / (HEAD.x - 1.0))); }

fn tip_length(tip: f32) -> f32 {
    if tip == ARROW || tip == TRIANGLE { return HEAD.x; }
    if tip == DOT { return DOT_RADIUS * 2.0; }
    return select(0.0, 1.0, tip == BAR);
}

fn tip_inset(tip: f32) -> f32 {
    if tip == ARROW { return arrow_nose(); }
    if tip == TRIANGLE { return HEAD.x - TUCK; }
    if tip == DOT { return DOT_RADIUS; }
    return select(0.0, 0.5, tip == BAR);
}

fn put_tip(tip: f32, nose: vec2f, toward: vec2f, width: f32, share: f32) {
    let side = vec2f(-toward.y, toward.x);
    let course = vec2f(share);
    if tip == ARROW {
        let start = nose - toward * arrow_nose() * width;
        let back = toward * (HEAD.x - 1.0) * width;
        for (var hand = -1.0; hand < 2.0; hand += 2.0) {
            let end = start - back + side * hand * HEAD.y * width;
            put(vec4f(start, end), vec2f(width / 2.0), vec2f(SQUARE, FLAT), course);
        }
    } else if tip == TRIANGLE {
        put(vec4f(nose, nose - toward * HEAD.x * width), vec2f(0.0, HEAD.y * width), vec2f(FLAT), course);
    } else if tip == DOT {
        let middle = nose - toward * DOT_RADIUS * width;
        put(vec4f(middle, middle), vec2f(DOT_RADIUS * width), vec2f(ROUND), course);
    } else if tip == BAR {
        let middle = nose - toward * width / 2.0;
        let half = side * BAR_HALF * width;
        put(vec4f(middle - half, middle + half), vec2f(width / 2.0), vec2f(FLAT), course);
    }
}

// Одна линия без разрывов: точки с `first` по `last`.
fn put_line(first: u32, last: u32) {
    let whole = points[last].z;
    let span = clamp(rope.drawn, vec2f(0.0), vec2f(1.0)) * whole;
    let seen = span.y - span.x;
    if whole <= 0.0 || seen <= whole * SHORTEST { return; }
    let width = rope.line.x;
    let lengths = vec2f(tip_length(rope.tips.x), tip_length(rope.tips.y)) * width * rope.line.z;
    // Пока линия короче своих концов, они растут вместе с ней.
    let grown = min(seen / max(lengths.x + lengths.y, 1e-9), 1.0) * rope.line.z;
    let body = vec2f(span.x + tip_inset(rope.tips.x) * width * grown, span.y - tip_inset(rope.tips.y) * width * grown);
    let taper = clamp(rope.taper, vec2f(0.0), vec2f(1.0)) * seen;
    let is_dashed = rope.dashes.y > 0.0;
    let period = max(rope.dashes.x + rope.dashes.y, whole / MOST_DASHES);
    let dash = select(whole * 2.0, max(rope.dashes.x, period * SHORTEST), is_dashed);
    var start = body.x;
    if is_dashed { start = rope.dashes.z + floor((body.x - rope.dashes.z - dash) / period) * period; }
    var index = first;
    while start < body.y && written < room.y {
        let from_ = max(start, body.x);
        let to = min(start + dash, body.y);
        if to > from_ {
            while index > first && points[index].z > from_ { index--; }
            while index + 1u < last && points[index + 1u].z <= from_ { index++; }
            var mark = from_;
            var at = at_mark(first, last, mark);
            // Сужение начинается и кончается ровно в своём месте, даже на длинном отрезке.
            let bends = vec2f(span.x + taper.x, span.y - taper.y);
            for (var guard = 0u; guard < 4096u && mark < to; guard++) {
                var next = min(points[index + 1u].z, to);
                if bends.x > mark { next = min(next, bends.x); }
                if bends.y > mark { next = min(next, bends.y); }
                let end = at_mark(first, last, next);
                let narrow = vec2f(
                    min(part_of(mark - span.x, taper.x), part_of(span.y - mark, taper.y)),
                    min(part_of(next - span.x, taper.x), part_of(span.y - next, taper.y)),
                );
                let caps = vec2f(select(ROUND, rope.line.y, mark == from_), select(ROUND, rope.line.y, next >= to));
                put(vec4f(at, end), clamp(narrow, vec2f(0.0), vec2f(1.0)) * width / 2.0, caps, vec2f(mark, next) / whole);
                if next >= points[index + 1u].z && index + 1u < last { index++; }
                mark = next;
                at = end;
            }
        }
        if !is_dashed { break; }
        start += period;
    }
    for (var end = 0u; end < 2u; end++) {
        let tip = rope.tips[end];
        if tip == 0.0 { continue; }
        let nose = span[end];
        let own = tip_length(tip) * width * grown;
        let back = select(nose + own, nose - own, end == 1u);
        let way = at_mark(first, last, nose) - at_mark(first, last, clamp(back, 0.0, whole));
        let toward = select(vec2f(1.0, 0.0), way / max(length(way), 1e-9), length(way) > 0.0);
        put_tip(tip, at_mark(first, last, nose), toward, width * grown, nose / whole);
    }
}

@compute @workgroup_size(1)
fn lay(@builtin(global_invocation_id) id: vec3u) {
    let strand = strands[id.x];
    written = 0u;
    room = vec2u(strand.first_piece, strand.pieces);
    let count = trace(strand);
    var first = strand.first_point;
    for (var number = 0u; number < count; number++) {
        let own = strand.first_point + number;
        if points[own].w < 0.5 && number + 1u < count { continue; }
        // От порванной у самого конца верёвки остаётся одна точка: рисовать в ней нечего.
        if own > first { put_line(first, own); }
        first = own + 1u;
    }
    for (; written < room.y; written++) { pieces[room.x + written] = Piece(vec4f(0.0), vec4f(0.0), vec4f(0.0)); }
    // Кому нужен сам ход, тот узнаёт его длину по последней точке.
    for (var number = count; number < strand.points; number++) {
        points[strand.first_point + number] = vec4f(0.0, 0.0, -1.0, 1.0);
    }
}

// Один ход, без кусков: по нему встают копии и с него летят частицы. Здесь `first_piece` — строка первого отрезка, а
// `pieces` — сколько их отведено. За отрезками, по четыре в строке, лежит путь до конца каждого.
@compute @workgroup_size(1)
fn lay_way(@builtin(global_invocation_id) id: vec3u) {
    let strand = strands[id.x];
    let count = trace(strand);
    var at = points[strand.first_point].xy;
    var reached = 0.0;
    for (var number = 0u; number < strand.pieces; number++) {
        var segment = vec4f(at, at);
        if number + 1u < count {
            let before = points[strand.first_point + number];
            at = points[strand.first_point + number + 1u].xy;
            segment = vec4f(before.xy, at);
            // В разрыве линии нет: отрезок сжат в точку и пути не прибавляет.
            if before.w > 0.5 { segment = vec4f(at, at); }
            reached += distance(segment.xy, segment.zw);
        }
        told[strand.first_piece + number] = segment;
        told[strand.first_piece + strand.pieces + number / 4u][number % 4u] = reached;
    }
}
