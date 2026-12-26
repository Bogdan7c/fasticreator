// Картинка, которую физика разбивает. До удара это один четырёхугольник, после — по одному на осколок: каждый показывает свой
// кусок той же картинки, вырезанный по сторонам своей клетки. Всё, что нужно, лежит в видеопамяти рядом с расчётом.
struct Broken {
    // Стороны картинки и кадра, в пикселях проекта.
    sides: vec4f,
    // Видимая часть картинки в её uv.
    visible: vec4f,
    // Есть ли своя маска; насколько видны грани; пикселей проекта в единице расчёта.
    look: vec4f,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var own_mask: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> broken: Broken;
// Поза: у каждой части две записи для тех, кто за ней едет, потом середина и масштаб картинки, во сколько раз предмет
// больше неё, его углы, место целого, места осколков.
@group(0) @binding(4) var<storage, read> places: array<vec4f>;
// Что рисовать: начало части, место осколка в позе, его запись среди клеток, 0 — целое, 1 — осколок.
@group(0) @binding(5) var<storage, read> items: array<vec4f>;
@group(0) @binding(6) var<storage, read> shards: array<vec4f>;

const ONTO = 2u;
const SIZE = 3u;
const WHOLE = 5u;

const SIDES = 15u;
const OUTER_SHIFT = 4u;
// Свет падает сверху слева. Ось Y смотрит вниз.
const LIGHT = vec2f(-0.63, -0.77);
// Ширина грани в пикселях проекта.
const BEVEL = 5.0;

struct Piece {
    @builtin(position) position: vec4f,
    // Точка картинки в её uv и она же от середины осколка, в единицах расчёта.
    @location(0) uv: vec2f,
    @location(1) own: vec2f,
    @location(2) @interpolate(flat) item: u32,
}

const GONE = Piece(vec4f(2.0, 2.0, 2.0, 1.0), vec2f(0.0), vec2f(0.0), 0u);

fn cos_sin(turn: f32) -> mat2x2f {
    let c = cos(turn);
    let s = sin(turn);
    return mat2x2f(vec2f(c, s), vec2f(-s, c));
}

@vertex
fn place_shard(@builtin(vertex_index) vertex: u32) -> Piece {
    let item = vertex / 6u;
    let own = items[item];
    let head = u32(own.x);
    let onto = places[head + ONTO];
    let whole = places[head + WHOLE];
    let is_shard = own.w > 0.5;
    var place = whole;
    var middle = vec2f(0.0);
    // Вся картинка в единицах расчёта, от середины целого.
    let half = broken.sides.xy / 2.0;
    var low = (-half - onto.xy) / onto.zw;
    var high = (half - onto.xy) / onto.zw;
    if is_shard {
        place = places[u32(own.y)];
        if whole.w == 0.0 || place.w == 0.0 { return GONE; }
        let header = shards[u32(own.z)];
        middle = header.xy;
        let count = u32(header.z) & SIDES;
        let outer = u32(header.z) >> OUTER_SHIFT;
        let edges = array(low, high);
        low = vec2f(1e9);
        high = vec2f(-1e9);
        for (var side = 0u; side < count; side++) {
            let record = shards[u32(own.z) + 1u + side];
            let corner = record.zw + middle;
            low = min(low, corner);
            high = max(high, corner);
            // За внешней стороной соседа нет: там осколку достаётся всё до края картинки — тень, обводка, свечение.
            if (outer >> side & 1u) == 0u { continue; }
            if record.x < -0.5 { low.x = min(low.x, edges[0].x); }
            if record.y < -0.5 { low.y = min(low.y, edges[0].y); }
            if record.x > 0.5 { high.x = max(high.x, edges[1].x); }
            if record.y > 0.5 { high.y = max(high.y, edges[1].y); }
        }
    } else if whole.w != 0.0 {
        return GONE;
    }
    let point = mix(low, high, quad_corner(vertex % 6u));
    let at = place.xy + cos_sin(place.z) * (point - middle) * broken.look.z * places[head + SIZE].x;
    let clip = at / broken.sides.zw * vec2f(2.0, -2.0);
    return Piece(vec4f(clip, 0.0, 1.0), (onto.xy + point * onto.zw) / broken.sides.xy + 0.5, point - middle, item);
}

@fragment
fn paint_shard(input: Piece) -> @location(0) vec4f {
    let texel = max(fwidth(input.uv), vec2f(1e-7));
    let inside = min(input.uv - broken.visible.xy, broken.visible.zw - input.uv) / texel;
    var color = textureSample(picture, linear_sampler, input.uv);
    if broken.look.x > 0.5 { color *= look(own_mask, input.uv).r; }
    let pixel = max(length(fwidth(input.own)) / 1.4142, 1e-7);
    color *= clamp(min(inside.x, inside.y) + 0.5, 0.0, 1.0);
    let own = items[input.item];
    if own.w < 0.5 { return color; }
    let header = shards[u32(own.z)];
    let outer = u32(header.z) >> OUTER_SHIFT;
    let turn = cos_sin(places[u32(own.y)].z);
    var past = -1e9;
    var shade = 0.0;
    for (var side = 0u; side < (u32(header.z) & SIDES); side++) {
        if (outer >> side & 1u) == 1u { continue; }
        let record = shards[u32(own.z) + 1u + side];
        let away = dot(record.xy, input.own - record.zw);
        past = max(past, away);
        // Грань у самого скола: к свету — светлее, от света — темнее.
        let depth = 1.0 + away * broken.look.z * places[u32(own.x) + SIZE].x / BEVEL;
        shade += clamp(depth, 0.0, 1.0) * dot(turn * record.xy, LIGHT);
    }
    // Соседи заходят друг на друга на полпикселя: пока осколки вместе, щели между ними не видно.
    color *= clamp(1.0 - past / pixel, 0.0, 1.0);
    let lit = clamp(shade, -1.0, 1.0) * broken.look.y;
    // Свет ложится поверх, тень гасит: так грань видна и на белом, и на чёрном.
    return vec4f(mix(color.rgb * (1.0 + min(lit, 0.0) * 0.7), color.aaa, max(lit, 0.0) * 0.55), color.a);
}
