// Связи: верёвка, ткань, мягкое тело, пружина, шарнир и мотор. Продолжение `solids.wgsl`: читается вместе с ним.
//
// Все связи считаются одновременно и поровну делят между собой тело, за которое держатся: каждая думает, что ей
// досталась его часть, поэтому вместе они не перетягивают. Верёвка решается целиком: иначе груз на лёгких узелках
// растянул бы её.

struct Tie {
    body: u32,
    other: u32,
    arm: vec2f,
    other_arm: vec2f,
    length: f32,
    bond: u32,
    // 1 — вертит, 2 — звено верёвки, 4 — держится за точку картинки.
    kind: u32,
    // Какой бит в `torn` хозяина её.
    place: u32,
    // Через какие два звена верёвки она перекинута, считая с единицы. Ноль — ни через какие.
    over: vec2u,
}

struct Bond {
    is_on: u32,
    // Время, за которое связь отвечает на толчок. Ноль — жёсткая.
    give: f32,
    damping: f32,
    stretch: f32,
    strength: f32,
    speed: f32,
    torque: f32,
    puff: f32,
    // Короче и длиннее этих долей своей длины мягкая связь не бывает: дальше она жёсткая.
    shortest: f32,
    longest: f32,
}

// Узелки одного предмета, подряд.
struct Piece {
    first: u32,
    count: u32,
    first_tie: u32,
    ties: u32,
    bond: u32,
    // 0 — верёвка, 1 — ткань, 2 — мягкое.
    kind: u32,
}

struct Pull {
    // Толчок хозяину; другому концу — обратный. Больше нуля в `w` — порвалась сейчас.
    way: vec4f,
    // Поворот хозяину и две промежуточные суммы решения верёвки.
    turn: vec4f,
    // Сколько связь уже вытерпела за этот шаг, в долях своей прочности, и сколько вытерпела нитка полотна за весь шаг:
    // пока шаг не кончился — ноль.
    load: vec4f,
}

// Как мягкий предмет стоит и движется целиком.
struct Lead {
    middle: vec2f,
    turn: f32,
    spin: f32,
    speed: vec2f,
    // Середина исходной формы: надутая сдвигается.
    rest: vec2f,
}

@group(0) @binding(12) var<storage, read> ties: array<Tie>;
// Чьи связи: подряд у каждого тела. Младший бит — тело на другом конце.
@group(0) @binding(13) var<storage, read> fastened: array<u32>;
@group(0) @binding(14) var<storage, read> pieces: array<Piece>;
@group(0) @binding(15) var<storage, read> bonds: array<Bond>;
@group(0) @binding(16) var<storage, read> anchors: array<vec4f>;
@group(0) @binding(17) var<storage, read_write> pulls: array<Pull>;
@group(0) @binding(18) var<storage, read_write> leads: array<Lead>;

const TURNS = 1u;
const CHAINED = 2u;
const TO_ANCHOR = 4u;
// Во сколько раз надорвать целую ткань труднее, чем рвать дальше начатое. Потому разрыв и бежит швом, а не точками.
const WHOLE_CLOTH = 3.0;

fn bond_of(step: u32, bond: u32) -> Bond { return bonds[step * order.bonds + bond]; }

fn has_ties() -> bool { return order.pieces > 0u || order.bonds > 0u; }

fn is_torn(tie: Tie) -> bool { return (u32(states[tie.body].torn) >> tie.place & 1u) == 1u; }

fn holds(step: u32, tie: Tie) -> bool {
    if bond_of(step, tie.bond).is_on == 0u || is_torn(tie) { return false; }
    // Связь изгиба не держит то, что под ней порвалось: иначе на ней повис бы весь груз.
    if tie.over.x != 0u && (is_torn(ties[tie.over.x - 1u]) || is_torn(ties[tie.over.y - 1u])) { return false; }
    if now(step, tie.body).motion == 0u { return false; }
    return (tie.kind & TO_ANCHOR) != 0u || now(step, tie.other).motion != 0u;
}

// Держит ли тело хоть одна связь: такое не засыпает.
fn is_tied(step: u32, body: u32) -> bool {
    let own = bodies[body];
    for (var number = own.first_tie; number < own.first_tie + own.ties; number++) {
        if holds(step, ties[fastened[number] >> 1u]) { return true; }
    }
    return false;
}

// Точка тела, за которую держится связь: от середины и вместе с глубиной.
fn arm_of(step: u32, body: u32, turn: f32, arm: vec2f) -> vec2f {
    if is_knot(body) { return vec2f(0.0); }
    return turned(turn, arm * size_of(step, body));
}

fn depth_of(body: u32, pose: vec4f) -> f32 { return select(0.0, pose.z, is_knot(body)); }

fn anchor_at(step: u32, share: u32, number: u32) -> vec3f {
    let own = anchors[step * steps[step].anchors + number];
    return vec3f(mix(own.xy, own.zw, f32(share) / f32(SHARES)), 0.0);
}

// Насколько тело поддаётся связи: спящее и то, которое ведут, — никак.
fn give_in(step: u32, body: u32) -> vec2f {
    if is_asleep(body) { return vec2f(0.0); }
    return give(step, body);
}

// То же в одну сторону. Твёрдое тело из плоскости кадра не выходит.
fn along_way(body: u32, own: vec2f, arm: vec2f, way: vec3f) -> f32 {
    if is_knot(body) { return own.x; }
    let turn = crossed(arm, way.xy);
    return own.x * dot(way.xy, way.xy) + turn * turn * own.y;
}

struct Strain {
    way: vec3f,
    // Насколько концы дальше или ближе, чем надо, и как быстро это меняется за мелкий шаг.
    gap: f32,
    change: f32,
    arm: vec2f,
    other_arm: vec2f,
}

fn strained(step: u32, share: u32, tie: Tie, bond: Bond) -> Strain {
    let pose = states[tie.body].pose;
    let start = drafts[tie.body].start;
    let arm = arm_of(step, tie.body, pose.z, tie.arm);
    let at = vec3f(pose.xy + arm, depth_of(tie.body, pose));
    let was = vec3f(start.xy + arm_of(step, tie.body, start.z, tie.arm), depth_of(tie.body, start));
    var its_at: vec3f;
    var its_was: vec3f;
    var other_arm = vec2f(0.0);
    if (tie.kind & TO_ANCHOR) != 0u {
        its_at = anchor_at(step, share + 1u, tie.other);
        its_was = anchor_at(step, share, tie.other);
    } else {
        let its = states[tie.other].pose;
        let its_start = drafts[tie.other].start;
        other_arm = arm_of(step, tie.other, its.z, tie.other_arm);
        its_at = vec3f(its.xy + other_arm, depth_of(tie.other, its));
        its_was = vec3f(its_start.xy + arm_of(step, tie.other, its_start.z, tie.other_arm), depth_of(tie.other, its_start));
    }
    let apart = at - its_at;
    let far = length(apart);
    var way = vec3f(0.0, 1.0, 0.0);
    if far > 1e-7 { way = apart / far; }
    let gap = far - tie.length * bond.stretch;
    return Strain(way, gap, dot((at - was) - (its_at - its_was), way), arm, other_arm);
}

fn fan_of(body: u32, is_chain: bool) -> f32 {
    let fan = bodies[body].fan;
    return max(f32(select(fan & 0xffffu, fan >> 16u, is_chain)), 1.0);
}

// Во сколько раз связь перегружена. Растянутую толкает обратно, то есть с минусом; сжатием её не порвать.
fn overload_of(bond: Bond, push: f32) -> f32 { return -push / (H * H * bond.strength); }

// Во сколько раз связь перегружена в среднем за шаг. Рвут её тогда, когда шаг кончается: рывок в одну тысячную секунды, с
// которым узелок встаёт на пол, верёвку не рвёт. Счёт начинается с каждым шагом заново, поэтому снимку он не нужен.
fn endured(slot: u32, share: u32, bond: Bond, push: f32) -> f32 {
    let before = select(pulls[slot].load.x, 0.0, share == 0u);
    let load = before + overload_of(bond, push) / f32(SHARES);
    pulls[slot].load.x = load;
    return select(0.0, load, share + 1u == SHARES);
}

// Самая ли это перегруженная нитка вокруг. Удар перегружает сразу сотню, но порвись они все — на месте удара осталась бы
// дыра с лохмотьями. Рвётся одна, соседям становится легче, а груз ложится на край разрыва: так он и бежит дальше швом.
fn is_weakest_around(slot: u32, tie: Tie) -> bool {
    let load = pulls[slot].load.y;
    for (var side = 0u; side < 2u; side++) {
        let end = select(tie.body, tie.other, side == 1u);
        let near = bodies[end];
        for (var number = near.first_tie; number < near.first_tie + near.ties; number++) {
            let beside = fastened[number] >> 1u;
            let next = ties[beside];
            if (next.kind & TO_ANCHOR) != 0u { continue; }
            let far = bodies[select(next.body, next.other, next.body == end)];
            for (var one = far.first_tie; one < far.first_tie + far.ties; one++) {
                let rival = fastened[one] >> 1u;
                let its = pulls[rival].load.y;
                if its > load || (its == load && rival < slot) { return false; }
            }
        }
    }
    return true;
}

// Рядом ли уже порвано.
fn is_beside_tear(tie: Tie) -> bool {
    for (var side = 0u; side < 2u; side++) {
        let near = bodies[select(tie.body, tie.other, side == 1u)];
        for (var number = near.first_tie; number < near.first_tie + near.ties; number++) {
            if is_torn(ties[fastened[number] >> 1u]) { return true; }
        }
    }
    return false;
}

fn is_thread(tie: Tie) -> bool {
    return (tie.kind & (TO_ANCHOR | CHAINED)) == 0u && is_knot(tie.body) && is_knot(tie.other);
}

fn idle(slot: u32) { pulls[slot] = Pull(vec4f(0.0), vec4f(0.0), vec4f(0.0)); }

// Считает свои связи, кроме звеньев верёвки.
fn tie_press(step: u32, share: u32, body: u32) {
    let own = bodies[body];
    for (var number = own.first_tie; number < own.first_tie + own.ties; number++) {
        let link = fastened[number];
        if (link & 1u) == 1u { continue; }
        let tie = ties[link >> 1u];
        if (tie.kind & CHAINED) != 0u { continue; }
        let slot = link >> 1u;
        if !holds(step, tie) {
            idle(slot);
            continue;
        }
        pulls[slot].way = vec4f(0.0);
        pulls[slot].turn = vec4f(0.0);
        let bond = bond_of(step, tie.bond);
        let is_anchored = (tie.kind & TO_ANCHOR) != 0u;
        let mine = give_in(step, body) * fan_of(body, false);
        var its = vec2f(0.0);
        if !is_anchored { its = give_in(step, tie.other) * fan_of(tie.other, false); }
        if (tie.kind & TURNS) != 0u {
            var turned_by = states[body].pose.z - drafts[body].start.z;
            if !is_anchored { turned_by -= states[tie.other].pose.z - drafts[tie.other].start.z; }
            let weight = mine.y + its.y;
            if weight <= 0.0 { continue; }
            let most = bond.torque * H * H;
            pulls[link >> 1u].turn.x = clamp((bond.speed * H - turned_by) / weight, -most, most);
            continue;
        }
        let strain = strained(step, share, tie, bond);
        let weight = along_way(body, mine, strain.arm, strain.way) + select(along_way(tie.other, its, strain.other_arm, strain.way), 0.0, is_anchored);
        if weight <= 0.0 { continue; }
        // Мягкая связь отвечает не сразу: от веса это не зависит, поэтому пружину не настраивают под каждый груз.
        let slow = bond.give / H;
        let calm = 2.0 * bond.damping * slow;
        var push = -(strain.gap + calm * strain.change) / (weight * (1.0 + calm + slow * slow));
        let usual = tie.length * bond.stretch;
        let far = strain.gap + usual;
        if far < usual * bond.shortest { push = max(push, (usual * bond.shortest - far) / weight); }
        if far > usual * bond.longest { push = min(push, (usual * bond.longest - far) / weight); }
        let load = endured(slot, share, bond, push);
        let is_thread = is_thread(tie);
        pulls[slot].load.y = 0.0;
        if is_thread && load > 1.0 { pulls[slot].load.y = load / select(WHOLE_CLOTH, 1.0, is_beside_tear(tie)); }
        let is_broken = !is_thread && load > 1.0;
        pulls[slot].way = vec4f(select(strain.way * push, vec3f(0.0), is_broken), f32(is_broken));
    }
}

fn facing_way(before: u32, own: u32) -> f32 { return select(-1.0, 1.0, before == own); }

// Насколько податливо звено верёвки, которое растянули. На глаз не видно, но у прямой верёвки, прибитой с двух сторон,
// без этого не было бы решения: она отвечала бы бесконечной силой.
const YIELDS = 0.002;
// Настолько же оно поддаётся, если его длины уже не хватает: верёвку завели за предмет, который ей не обогнуть. Жёсткие
// звенья метались бы зигзагом в поисках места, которого нет.
const YIELDS_WHEN_SHORT = 0.1;
// При какой доле лишней длины звено поддаётся полностью. Груз столько не вытягивает.
const SHORT_BY = 0.05;

// Насколько поддаётся звено, растянутое или сжатое на `gap`.
fn yields_at(gap: f32, usual: f32) -> f32 {
    let short_by = min(abs(gap) / max(usual * SHORT_BY, 1e-6), 1.0);
    return mix(YIELDS, YIELDS_WHEN_SHORT, short_by * short_by);
}
// Какую часть разницы скоростей узелок верёвки перенимает у каждого соседа за мелкий шаг. Больше четверти нельзя.
const KINSHIP = 0.2;

// Внутреннее трение верёвки: узелок подравнивается под соседей. Почти прямое звено отвечает на ошибку в доли пикселя
// рывком вбок, и без трения смятая верёвка тряслась бы без конца. Качание целиком и вес груза трение не замечают:
// там соседи и так движутся вместе.
fn rubbed(step: u32, body: u32) -> vec3f {
    let own = bodies[body];
    var pull = vec3f(0.0);
    if !is_knot(body) { return pull; }
    for (var number = own.first_tie; number < own.first_tie + own.ties; number++) {
        let link = fastened[number];
        let tie = ties[link >> 1u];
        if (tie.kind & CHAINED) == 0u || (tie.kind & TO_ANCHOR) != 0u || !holds(step, tie) { continue; }
        let other = select(tie.other, tie.body, (link & 1u) == 1u);
        if is_knot(other) { pull += states[other].speed - states[body].speed; }
    }
    return pull * KINSHIP;
}

// Верёвка рвётся в одном месте: там, где тянет сильнее всего. Натянута она почти поровну, и по одному порогу разом
// рассыпались бы все звенья. Без порванного её решают заново: иначе соседи тянули бы так, будто оно ещё держит, лёгкий
// узелок отлетел бы, и порвалось бы следующее.
fn chain(step: u32, share: u32, number: u32) {
    let piece = pieces[number];
    if piece.kind != 0u || piece.ties == 0u { return; }
    let worst = solve_chain(step, share, piece, NOBODY);
    if worst == NOBODY { return; }
    solve_chain(step, share, piece, worst);
    idle(worst);
    pulls[worst].way.w = 1.0;
}

// Верёвка целиком: у каждого звена два соседа, и такая система решается одним проходом туда и одним обратно. Звено `gone`
// уже не держит. Отвечает, какое звено перегружено сильнее всех; если выдержали все — `NOBODY`.
fn solve_chain(step: u32, share: u32, piece: Piece, gone: u32) -> u32 {
    var before_way = vec3f(0.0);
    var before = NOBODY;
    // Что прошлое звено оставило следующему: доля и сумма.
    var carried = vec2f(0.0);
    var is_joined = false;
    for (var place = 0u; place < piece.ties; place++) {
        let slot = piece.first_tie + place;
        let tie = ties[slot];
        let bond = bond_of(step, tie.bond);
        if slot == gone || !holds(step, tie) {
            idle(slot);
            is_joined = false;
            carried = vec2f(0.0);
            continue;
        }
        let strain = strained(step, share, tie, bond);
        let is_anchored = (tie.kind & TO_ANCHOR) != 0u;
        let mine = give_in(step, tie.body) * fan_of(tie.body, true);
        var weight = along_way(tie.body, mine, strain.arm, strain.way);
        if !is_anchored {
            let its = give_in(step, tie.other) * fan_of(tie.other, true);
            weight += along_way(tie.other, its, strain.other_arm, strain.way);
        }
        let slow = bond.give / H;
        let calm = 2.0 * bond.damping * slow;
        var whole = weight * (1.0 + yields_at(strain.gap, tie.length * bond.stretch) + calm + slow * slow);
        var wanted = -(strain.gap + calm * strain.change);
        if whole <= 0.0 {
            whole = 1.0;
            wanted = 0.0;
        }
        // Звенья делят узелок, который стоит между ними: этому он хозяин, а прошлому — другой конец. Только звено,
        // которое держится за картинку, само принадлежит узелку: толкают они тогда в одну сторону.
        let split = select(0.0, facing_way(before, tie.body) * mine.x * dot(before_way, strain.way), is_joined);
        let left = whole - split * carried.x;
        let next = select(0.0, 1.0, place + 1u < piece.ties);
        // Долю следующего звена узнают, когда дойдут до него: здесь хранят только знаменатель.
        pulls[slot].way = vec4f(strain.way, 0.0);
        pulls[slot].turn = vec4f(0.0, split, left, (wanted - split * carried.y) / left);
        carried = vec2f(0.0, pulls[slot].turn.w);
        if next > 0.0 {
            let after = ties[slot + 1u];
            if slot + 1u != gone && holds(step, after) {
                let its_way = strained(step, share, after, bond_of(step, after.bond)).way;
                carried.x = facing_way(tie.body, after.body) * give_in(step, after.body).x * fan_of(after.body, true) * dot(strain.way, its_way) / left;
            }
        }
        pulls[slot].turn.y = carried.x;
        before_way = strain.way;
        before = tie.body;
        is_joined = true;
    }
    var push = 0.0;
    var worst = NOBODY;
    var overload = 1.0;
    for (var place = piece.ties; place > 0u; place--) {
        let slot = piece.first_tie + place - 1u;
        let tie = ties[slot];
        if slot == gone || !holds(step, tie) {
            push = 0.0;
            continue;
        }
        let own = pulls[slot];
        push = own.turn.w - own.turn.y * push;
        pulls[slot].way = vec4f(own.way.xyz * push, 0.0);
        pulls[slot].turn = vec4f(0.0);
        // Второй раз решают ту же долю шага: она уже сосчитана.
        if gone != NOBODY { continue; }
        let load = endured(slot, share, bond_of(step, tie.bond), push);
        if load > overload {
            overload = load;
            worst = slot;
        }
    }
    return worst;
}

// Собирает толчки связей: звеньев верёвки или всех остальных.
fn tie_shift(step: u32, body: u32, chained: u32) {
    let own = bodies[body];
    let yields = give_in(step, body);
    var push = vec3f(0.0);
    var torn = u32(states[body].torn);
    for (var number = own.first_tie; number < own.first_tie + own.ties; number++) {
        let link = fastened[number];
        let tie = ties[link >> 1u];
        if (tie.kind & CHAINED) != chained { continue; }
        let pull = pulls[link >> 1u];
        let is_other = (link & 1u) == 1u;
        let side = select(1.0, -1.0, is_other);
        let gives_way = pull.way.w > 0.0 || (pull.load.y > 1.0 && is_weakest_around(link >> 1u, tie));
        if !is_other && gives_way { torn |= 1u << tie.place; }
        push += vec3f(pull.way.xy * yields.x, 0.0) * side;
        if is_knot(body) {
            push.z += pull.way.z * yields.x * side;
        } else {
            let arm = arm_of(step, body, states[body].pose.z, select(tie.arm, tie.other_arm, is_other));
            push.z += (crossed(arm, pull.way.xy) + pull.turn.x) * yields.y * side;
        }
    }
    if chained == 0u { push += jelly_push(step, body, yields); }
    states[body].torn = f32(torn);
    states[body].pose += vec4f(push, 0.0);
}

// Как мягкий предмет стоит целиком: середина и поворот, при которых узелки ближе всего к исходной форме.
fn lead(step: u32, number: u32) {
    let piece = pieces[number];
    if piece.kind != 2u { return; }
    let puff = bond_of(step, piece.bond).puff;
    var middle = vec2f(0.0);
    var speed = vec2f(0.0);
    var rest = vec2f(0.0);
    for (var knot = piece.first; knot < piece.first + piece.count; knot++) {
        middle += states[knot].pose.xy;
        speed += states[knot].speed.xy;
        rest += bodies[knot].spot + bodies[knot].puff * puff;
    }
    let share = 1.0 / f32(piece.count);
    middle *= share;
    speed *= share;
    rest *= share;
    var along = 0.0;
    var across = 0.0;
    var spin = 0.0;
    var spread = 0.0;
    for (var knot = piece.first; knot < piece.first + piece.count; knot++) {
        let away = states[knot].pose.xy - middle;
        let own = bodies[knot].spot + bodies[knot].puff * puff - rest;
        along += dot(own, away);
        across += crossed(own, away);
        spin += crossed(away, states[knot].speed.xy - speed);
        spread += dot(away, away);
    }
    leads[number] = Lead(middle, atan2(across, along), spin / max(spread, 1e-9), speed, rest);
}

// Мягкий узелок тянется туда, где стоял бы в целом предмете, и гасит своё дрожание, но не общий полёт.
fn jelly_push(step: u32, body: u32, yields: vec2f) -> vec3f {
    let own = bodies[body];
    if !is_knot(body) || yields.x <= 0.0 { return vec3f(0.0); }
    let piece = pieces[own.piece];
    if piece.kind != 2u { return vec3f(0.0); }
    let bond = bond_of(step, piece.bond);
    if bond.is_on == 0u { return vec3f(0.0); }
    let whole = leads[own.piece];
    let at = states[body].pose.xy;
    let rest = own.spot + own.puff * bond.puff - whole.rest;
    let goal = whole.middle + turned(whole.turn, rest * size_of(step, body));
    let slow = bond.give / H;
    let calm = 2.0 * bond.damping * slow;
    let drift = states[body].speed.xy - whole.speed - vec2f(-(at - whole.middle).y, (at - whole.middle).x) * whole.spin;
    return vec3f(((goal - at) - drift * H * calm) / (1.0 + calm + slow * slow), 0.0);
}

// ---- Ткань на ветру ----

fn beside(body: u32, side: u32) -> vec3f {
    let next = bodies[body].around[side];
    return states[select(next, body, next == NOBODY)].pose.xyz;
}

// Куда ткань повёрнута в этом узелке. Ноль — она здесь сжалась в точку.
fn facing(body: u32) -> vec3f {
    let across = beside(body, 1u) - beside(body, 0u);
    let down = beside(body, 3u) - beside(body, 2u);
    let way = cross(across, down);
    let long = length(way);
    if long < 1e-9 { return vec3f(0.0); }
    return way / long;
}

fn look_around(body: u32) {
    if (bodies[body].kind & 4u) != 0u { drafts[body].facing = vec4f(facing(body), 0.0); }
}

// Воздух у ткани: ветер вместе с завихрениями, которые и начинают складки.
fn swirled(step: u32, at: vec3f) -> vec3f {
    let own = steps[step];
    let strength = length(own.wind);
    if strength < 1e-6 { return vec3f(0.0); }
    let ahead = own.wind / strength;
    let along = dot(at.xy, ahead);
    let aside = dot(at.xy, vec2f(-ahead.y, ahead.x));
    // Волны бегут по ветру, поэтому и складки у флага идут поперёк него.
    let wave = sin(along * 1.4 + aside * 0.35 - own.swirl.x) + 0.55 * sin(along * 2.5 - aside * 0.8 - own.swirl.y);
    let sway = sin(along * 0.9 + aside * 1.1 - own.swirl.z);
    return vec3f(own.wind + vec2f(-ahead.y, ahead.x) * sway * 0.2 * strength, wave * 0.6 * strength);
}

// Скорость узелка ткани после того, как на неё подул ветер: поперёк ткани давит сильно, вдоль почти скользит.
fn blown(step: u32, body: u32, speed: vec3f, rate: f32) -> vec3f {
    const SLIPS = 0.25;
    let air = swirled(step, states[body].pose.xyz) - speed;
    let way = drafts[body].facing.xyz;
    let straight = way * dot(air, way);
    let part = 1.0 - exp(-rate * H);
    return speed + (straight + (air - straight) * SLIPS) * part;
}
