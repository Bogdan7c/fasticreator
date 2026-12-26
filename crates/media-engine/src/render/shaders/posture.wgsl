// Ставит клип туда, куда его увела физика. Два соседних шага лежат в видеопамяти рядом с расчётом, скелет говорит, чем
// держится каждое место, и готовую позу тут же читает рисование.
struct Bone {
    kind: u32,
    body: u32,
    // Раньше этого шага тело стоит в `rest`.
    released: i32,
    // Какая точка анимации стоит вместо него.
    lead: u32,
    // Место узелка в нетронутом предмете, а у точки тела — плечо от его середины.
    spot: vec2f,
    // Чьи порванные связи открывают разрыв за этим местом.
    first_tear: u32,
    tears: u32,
    rest: vec4f,
}

const STILL = 0u;
const KNOT = 1u;
const EMPTY = 2u;
const LED = 3u;
const HELD = 4u;
const TURN = 5u;
const PLACE = 6u;
// Прямоугольник картинки: едет только вместе с отсчётом.
const WINDOW = 7u;
// Предмет, который бьётся, и его осколок: место, поворот и что с ним стало. У осколка `lead` — его запись в `shards`,
// `first_tear` — тело целого; `spot.x` — во сколько раз предмет больше картинки.
const WHOLE = 8u;
const SHARD = 9u;

// Одна сетка с пустыми местами: первое место, сколько их, первое пустое и сколько пустых.
struct Patch {
    first: u32,
    places: u32,
    first_beyond: u32,
    beyond: u32,
}

struct Order {
    step: i32,
    part: f32,
    // Пикселей проекта в единице расчёта и сдвиг после перевода.
    pixels: f32,
    count: u32,
    shift: vec2f,
    // Откуда отсчитывает точки кадра тот, кто рисует: титр — от угла набора.
    origin: vec2f,
    // Первая запись каждого из двух шагов.
    before: u32,
    after: u32,
    // Куда в общем буфере лечь этой позе.
    first: u32,
}

@group(0) @binding(0) var<storage, read> bones: array<Bone>;
@group(0) @binding(1) var<storage, read> tears: array<vec2u>;
@group(0) @binding(2) var<storage, read> patches: array<Patch>;
@group(0) @binding(3) var<storage, read> beyond: array<vec4u>;
@group(0) @binding(4) var<storage, read> earlier: array<vec4f>;
@group(0) @binding(5) var<storage, read> later: array<vec4f>;
@group(0) @binding(6) var<storage, read> leads: array<vec2f>;
@group(0) @binding(7) var<storage, read_write> places: array<vec4f>;
@group(0) @binding(8) var<storage, read> shards: array<vec4f>;
var<immediate> order: Order;

const NOBODY = 0xffffffffu;

fn turned(angle: f32, v: vec2f) -> vec2f {
    let c = cos(angle);
    let s = sin(angle);
    return vec2f(c * v.x - s * v.y, s * v.x + c * v.y);
}

fn on_frame(place: vec2f) -> vec2f { return place * order.pixels + order.shift + order.origin; }

// Где тело в этот миг. До отпускания расчёт за него не отвечает.
fn pose_of(bone: Bone) -> vec3f {
    let before = select(earlier[order.before + bone.body].xyz, bone.rest.xyz, order.step - 1 < bone.released);
    let after = select(later[order.after + bone.body].xyz, bone.rest.xyz, order.step < bone.released);
    return mix(before, after, order.part);
}

// То же у тела, за которое держится чужая точка. На самом шаге отпускания своего места до него тело не помнит.
fn held_pose(bone: Bone) -> vec3f {
    let after = later[order.after + bone.body].xyz;
    let before = select(earlier[order.before + bone.body].xyz, after, order.step - 1 < bone.released);
    return mix(before, after, order.part);
}

fn is_torn(bone: Bone) -> bool {
    if order.step <= bone.released && bone.kind == KNOT { return false; }
    for (var number = 0u; number < bone.tears; number++) {
        let tear = tears[bone.first_tear + number];
        let bits = u32(earlier[order.before + tear.x].w);
        if ((bits >> tear.y) & 1u) == 1u { return true; }
    }
    return false;
}

// Где осколок и что с ним: 0 — его нет, 1 — держится за целое, 2 — летит сам. До удара он часть целого, и между шагом, где оно
// ещё было, и шагом, где его уже нет, едет от своего места в нём.
fn shard_place(bone: Bone) -> vec4f {
    let after = later[order.after + bone.body];
    if after.w == 0.0 || order.step < bone.released { return vec4f(0.0); }
    var before = earlier[order.before + bone.body];
    if before.w == 0.0 {
        let whole = select(earlier[order.before + bone.first_tear].xyz, bone.rest.xyz, order.step - 1 < bone.released);
        before = vec4f(whole.xy + turned(whole.z, shards[bone.lead].xy * bone.spot.x), whole.z, 0.0);
    }
    let pose = mix(before.xyz, after.xyz, order.part);
    return vec4f(on_frame(pose.xy), pose.z, after.w);
}

fn place_of(bone: Bone) -> vec4f {
    switch bone.kind {
        case WHOLE: {
            let pose = pose_of(bone);
            let fate = select(later[order.after + bone.body].w, 0.0, order.step < bone.released);
            return vec4f(on_frame(pose.xy), pose.z, fate);
        }
        case SHARD: { return shard_place(bone); }
        case KNOT: {
            let pose = pose_of(bone);
            return vec4f(on_frame(pose.xy), pose.z * order.pixels, 0.0);
        }
        case EMPTY: { return vec4f(on_frame(bone.spot), 0.0, 0.0); }
        case LED: { return vec4f(leads[bone.lead] + order.origin, 0.0, 0.0); }
        case HELD: {
            if order.step < bone.released || (order.step == bone.released && order.part <= 0.0) {
                return vec4f(leads[bone.lead] + order.origin, 0.0, 0.0);
            }
            let pose = held_pose(bone);
            // У узелка плеча нет, а третье число — глубина, а не поворот.
            if all(bone.spot == vec2f(0.0)) { return vec4f(on_frame(pose.xy), 0.0, 0.0); }
            return vec4f(on_frame(pose.xy + turned(pose.z, bone.spot)), 0.0, 0.0);
        }
        case TURN: {
            let angle = pose_of(bone).z - bone.rest.z;
            return vec4f(cos(angle), sin(angle), angle, 0.0);
        }
        case WINDOW: { return bone.rest + order.origin.xyxy; }
        case PLACE: { return vec4f(on_frame(bone.rest.xy), on_frame(pose_of(bone).xy)); }
        default: { return bone.rest; }
    }
}

@compute @workgroup_size(64)
fn stand(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= order.count { return; }
    let bone = bones[id.x];
    var place = place_of(bone);
    if bone.tears > 0u && is_torn(bone) { place.w = 1.0; }
    places[order.first + id.x] = place;
}

// На сколько предмет повёрнут целиком: поворот, при котором узелки ближе всего к своим местам.
fn turn_of(own: Patch) -> f32 {
    var rest = vec2f(0.0);
    var now = vec2f(0.0);
    var count = 0.0;
    for (var slot = own.first; slot < own.first + own.places; slot++) {
        if bones[slot].kind != KNOT { continue; }
        rest += bones[slot].spot;
        now += places[order.first + slot].xy;
        count += 1.0;
    }
    rest /= max(count, 1.0);
    now /= max(count, 1.0);
    var along = 0.0;
    var across = 0.0;
    for (var slot = own.first; slot < own.first + own.places; slot++) {
        if bones[slot].kind != KNOT { continue; }
        let was = bones[slot].spot - rest;
        let away = places[order.first + slot].xy - now;
        along += dot(was, away);
        across += was.x * away.y - was.y * away.x;
    }
    // У предмета, который сжался в точку, поворота нет.
    if along == 0.0 && across == 0.0 { return 0.0; }
    return atan2(across, along);
}

// Места без узелков продолжают соседей. Каждое стоит на уже известных, поэтому одну сетку проходят по порядку.
@compute @workgroup_size(1)
fn stand_beyond(@builtin(global_invocation_id) id: vec3u) {
    let own = patches[id.x];
    let turn = turn_of(own);
    let base = order.first + own.first;
    for (var number = 0u; number < own.beyond; number++) {
        let empty = beyond[own.first_beyond + number];
        var sum = vec2f(0.0);
        for (var at = empty.y; at < empty.y + empty.z; at++) {
            let support = beyond[at];
            let beside = places[base + support.x].xy;
            var step = beside;
            if support.y != NOBODY {
                step -= places[base + support.y].xy;
            } else {
                let away = bones[own.first + empty.x].spot - bones[own.first + support.x].spot;
                step = turned(turn, away * order.pixels);
            }
            sum += beside + step;
        }
        let torn = places[base + empty.x].w;
        places[base + empty.x] = vec4f(sum / f32(max(empty.z, 1u)), 0.0, torn);
    }
}
