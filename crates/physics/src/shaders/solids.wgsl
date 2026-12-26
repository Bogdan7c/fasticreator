// Твёрдые тела: XPBD мелкими шагами. Касания ищут по точкам края: точка одного тела против поля расстояний другого.
//
// Каждое тело собирает свои толчки само и пишет только в своё место, поэтому порядок работы видеокарты на ответ не
// влияет: та же запись даёт те же числа. Длина — в единицах расчёта, время — в секундах.
//
// Узелок верёвки, ткани и мягкого тела — такое же тело, только из одной толстой точки. Он не вертится, и вместо поворота
// у него глубина. Связи между телами живут в `ties.wgsl`.

struct Form {
    // 0 — поле расстояний, 1 — прямоугольник, 2 — круг.
    kind: u32,
    points: u32,
    count: u32,
    field: u32,
    half: vec2f,
    radius: f32,
    cell: f32,
    size: vec2u,
    // Середина первой клетки поля.
    corner: vec2f,
    // Толщина точек края.
    skin: f32,
    unused: f32,
}

struct Body {
    light: f32,
    // Насколько легко повернуть.
    nimble: f32,
    form: u32,
    clip: u32,
    // Какая запись шага им правит.
    moment: u32,
    // 1 — узелок, 2 — приколот, 4 — уходит в глубину.
    kind: u32,
    piece: u32,
    // Сколько связей делят тело: обычных и верёвок — в старшей половине.
    fan: u32,
    // Место узелка в самом предмете и сдвиг, когда предмет надут.
    spot: vec2f,
    puff: vec2f,
    // Соседи по ткани: слева, справа, сверху, снизу.
    around: vec4u,
    first_tie: u32,
    ties: u32,
    unused: vec2u,
}

struct Force {
    // 0 — тянет, 1 — кружит, 2 — дует.
    push: u32,
    radius: f32,
    strength: f32,
    turn: f32,
    place: vec2f,
    unused: vec2f,
}

struct Step {
    gravity: vec2f,
    // Скорость воздуха и насколько он тормозит.
    wind: vec2f,
    // Низ, верх, левый и правый край кадра.
    edges: vec4f,
    drag: f32,
    forces: u32,
    // Мир изменился: спящие просыпаются.
    is_stirred: u32,
    anchors: u32,
    // Сдвиги трёх волн завихрений.
    swirl: vec4f,
    fields: array<Force, 32>,
}

struct Now {
    // Где тело ведут в начале и в конце шага и во сколько раз оно больше своей формы.
    held_from: vec4f,
    held_to: vec4f,
    // Начальный толчок отпущенного.
    launch: vec4f,
    // Куда анимация ведёт приколотые узелки, когда остальные уже летят.
    frame_from: vec4f,
    frame_to: vec4f,
    // 0 — тела нет, 1 — его ведут, 2 — оно свободно.
    motion: u32,
    // Каких краёв кадра касается: по биту на край.
    edges: u32,
    // Отпустили только что: 1 — без разгона, 2 — с той скоростью, с какой вели, 3 — ждёт, пока его не тронут.
    released: u32,
    // Тело не поворачивается.
    is_upright: u32,
    friction: f32,
    bounce: f32,
    weight: f32,
    windage: f32,
    // Формы силуэта, между которыми он сейчас: `NOBODY` — форма у тела всегда одна.
    living: vec2u,
    // Какая доля пути между ними пройдена в начале и в конце шага.
    parts: vec2f,
    // Насколько тело вязнет в воздухе, даже когда ветра нет.
    thickness: f32,
    padding_x: f32,
    padding_y: f32,
    padding_z: f32,
}

struct State {
    // Место, поворот и сколько шагов тело уже спокойно.
    pose: vec4f,
    speed: vec3f,
    // Какие из своих связей уже порвал: число, а в нём биты.
    torn: f32,
    // Самый сильный новый удар шага: скорость сближения, место и об кого.
    hit: vec4f,
}

struct Draft {
    // Место до мелкого шага и со сколькими телами оно сейчас соприкасается.
    start: vec4f,
    before: vec4f,
    // Собранный толчок и как быстро тело двигалось в начале шага.
    push: vec4f,
    // Куда ткань повёрнута в этом узелке. Пока узелки едут, соседей спрашивать поздно.
    facing: vec4f,
}

struct Contact {
    arm: vec2f,
    other: u32,
    // Скорость сближения до этого мелкого шага; больше нуля — не касались.
    closing: f32,
    other_arm: vec2f,
    normal: vec2f,
    // Толчок поперёк края и вдоль него.
    apart: f32,
    along: f32,
    // Доля этой точки среди всех, которыми два тела сейчас касаются.
    share: f32,
    // Каким по счёту в списке соседей стоит другое тело.
    place: u32,
    // С какой скоростью края сами идут навстречу друг другу, пока силуэт меняет форму.
    swell: f32,
    unused: f32,
}

struct Order {
    first: u32,
    steps: u32,
    bodies: u32,
    words: u32,
    // Каким по счёту в записи станет первый шаг.
    told: u32,
    pass_step: u32,
    pass_share: u32,
    // Записей на шаг и сколько всего кусков из узелков.
    moments: u32,
    bonds: u32,
    pieces: u32,
}

@group(0) @binding(0) var<storage, read> forms: array<Form>;
@group(0) @binding(1) var<storage, read> points: array<vec2f>;
@group(0) @binding(2) var<storage, read> fields: array<f32>;
@group(0) @binding(3) var<storage, read> bodies: array<Body>;
@group(0) @binding(4) var<storage, read> steps: array<Step>;
@group(0) @binding(5) var<storage, read> moments: array<Now>;
// Кто с кем не сталкивается: бит на пару клипов.
@group(0) @binding(6) var<storage, read> strangers: array<u32>;
@group(0) @binding(7) var<storage, read_write> states: array<State>;
@group(0) @binding(8) var<storage, read_write> drafts: array<Draft>;
@group(0) @binding(9) var<storage, read_write> links: array<u32>;
@group(0) @binding(10) var<storage, read_write> contacts: array<Contact>;
// Лента: место тела после шага, а последним числом — какие связи порваны.
@group(0) @binding(11) var<storage, read_write> told: array<vec4f>;
// Что услышит процессор. На шаг — заголовок с самой большой скоростью и `EARS` ударов.
@group(0) @binding(19) var<storage, read_write> news: array<vec4f>;
// Самый сильный удар каждого уха, а за ними — самая большая скорость шага и самое быстрое вращение.
@group(0) @binding(20) var<storage, read_write> ears: array<atomic<u32>>;
var<immediate> order: Order;

// Ударов за шаг рассказывают не больше стольких, сколько бы тел ни было. Каждое ухо слушает свою долю тел и запоминает
// самый сильный. То же число — в `solver.rs`.
const EARS = 64u;
// Удар тише этого ни искрами, ни звуком не отметить: так лежащие буквы устраиваются поудобнее.
const LEAST_HIT = 1.5;
// В слове уха старшие биты — сила, младшие — номер тела.
const HEARD_SHIFT = 20u;
const HEARD_BODIES = (1u << HEARD_SHIFT) - 1u;
const LOUDEST = 4095.0;
const HEARD_SCALE = 16.0;

const DT = 1.0 / 60.0;
// Мелких шагов в шаге. То же число — в `solver.rs`.
const SHARES = 20u;
const H = DT / f32(SHARES);
// Касания ищут заново через столько мелких шагов.
const SEARCH_EVERY = 10u;

const NEAR = 32u;
const OWN = 14u;
const INCOMING = 128u;
// Счётчик соседей, соседи, счётчик чужих касаний, сами касания, счётчик своих и биты соседей, внутри которых тело
// уже стоит, и сколько узелков на тело опёрлось.
const LINKS = NEAR + INCOMING + 5u;
// В списке соседей твёрдого тела все узелки одного предмета стоят одной записью.
const PIECE = 0x80000000u;

// Точка глубже этой доли меньшего из двух тел — тела не столкнулись, а с самого начала стоят одно в другом: титр на
// своей плашке. Такие пропускают друг друга, пока не разойдутся: расталкивать их некуда.
const INSIDE = 0.3;
const INSIDE_MOST = 0.15;

// В ссылке на чужое касание старшие биты — место соседа в списке.
const PLACE_SHIFT = 26u;
const SLOTS = (1u << PLACE_SHIFT) - 1u;

const NOBODY = 0xffffffffu;
// Расстояние там, где направления наружу нет.
const NOWHERE = 1e6;
// Номера краёв кадра среди тел.
const EDGE = 0xfffffff0u;

// Ближе этого точку уже считают касанием.
const MARGIN = 0.02;
// Быстрее этого тела не расталкивают, если они начали одно в другом: иначе их выстрелило бы.
const PUSH_APART = 2.0;
// Медленнее этого удар не отскакивает: иначе лежащие тела дрожали бы.
const LIVELY = 0.7;
// Толчки от разных касаний складывают со средним, чуть усиленным.
const EAGER = 1.5;
// Быстрее не вертится: за мелкий шаг точка края иначе обгоняла бы сама себя.
const FASTEST_SPIN = 60.0;

// Медленнее этого тело считается спокойным, а через столько шагов засыпает.
const CALM = 0.06;
const REST = 30.0;
// Столько стоит у тела, которое ждёт первого касания: ни ветер, ни движение рядом его не будят.
const WAITING = 1e6;
const WAKE = 0.12;
// В тесной куче поправки не дают затихнуть совсем: тело топчется на месте, хотя никуда не едет. Такое засыпает тоже,
// только позже.
const FIDGET = 0.4;
const FIDGET_COUNTS = 0.5;
// Почти улёгшееся тело, которое чего-то касается, тормозит само: иначе куча букв шевелилась бы вечно от мелких
// поправок. Тело, которое разгоняется, не трогаем: оно съезжает со склона.
const SETTLING = 0.5;
const SETTLED = 0.85;

fn turned(angle: f32, v: vec2f) -> vec2f {
    let c = cos(angle);
    let s = sin(angle);
    return vec2f(c * v.x - s * v.y, s * v.x + c * v.y);
}

fn crossed(a: vec2f, b: vec2f) -> f32 { return a.x * b.y - a.y * b.x; }

// Скорость точки тела на плече `arm`.
fn at_arm(speed: vec3f, arm: vec2f) -> vec2f { return speed.xy + vec2f(-arm.y, arm.x) * speed.z; }

fn is_edge(body: u32) -> bool { return body >= EDGE; }

fn is_knot(body: u32) -> bool { return (bodies[body].kind & 1u) == 1u; }

fn size_of(step: u32, body: u32) -> f32 { return moments[step * order.moments + bodies[body].moment].held_to.w; }

// Форма тела в его нынешний размер. Клетки поля хранят расстояния для обычного: их домножает `grown`.
struct Grown {
    own: Form,
    grown: f32,
    // Во что форма сейчас переходит и насколько уже перешла. `NOBODY` — она не меняется.
    next: u32,
    part: f32,
}

// Какая доля шага уже прошла: край силуэта идёт вместе с мелкими шагами, а не прыгает раз в шаг.
var<private> going: f32 = 1.0;

// Номер формы тела на этом шаге: у силуэта она на каждом кадре своя.
fn shape_of(step: u32, body: u32) -> u32 {
    let living = now(step, body).living.x;
    return select(living, bodies[body].form, living == NOBODY);
}

fn sized(number: u32, grown: f32) -> Form {
    var own = forms[number];
    own.half *= grown;
    own.radius *= grown;
    own.cell *= grown;
    own.corner *= grown;
    own.skin *= grown;
    return own;
}

fn form_of(step: u32, body: u32) -> Grown {
    let grown = size_of(step, body);
    let own = now(step, body);
    let is_living = own.living.x != NOBODY && own.living.y != own.living.x;
    return Grown(sized(shape_of(step, body), grown), grown, select(NOBODY, own.living.y, is_living), mix(own.parts.x, own.parts.y, going));
}

fn reach_of(step: u32, body: u32) -> f32 {
    var radius = forms[shape_of(step, body)].radius;
    let own = now(step, body);
    if own.living.x != NOBODY { radius = max(radius, forms[own.living.y].radius); }
    return radius * size_of(step, body);
}

// Насколько край силуэта за мелкий шаг сам вышел наружу у точки `at`: за шаг он переходит из одной формы в другую.
fn swelling(step: u32, body: u32, at: vec2f) -> f32 {
    let shape = form_of(step, body);
    if shape.next == NOBODY { return 0.0; }
    let parts = now(step, body).parts;
    let was = away_one(shape.own, shape.grown, at);
    let will = away_one(sized(shape.next, shape.grown), shape.grown, at);
    return (was - will) * (parts.y - parts.x) / f32(SHARES);
}

// Поле в этой точке: наклон и само расстояние. Все три числа выходят из одних и тех же четырёх клеток.
fn sampled(form: Form, at: vec2f) -> vec3f {
    let last = vec2f(form.size - 1u);
    let cells = clamp((at - form.corner) / form.cell, vec2f(0.0), last - 1e-3);
    let low = vec2u(cells);
    let part = cells - vec2f(low);
    let first = form.field + low.y * form.size.x + low.x;
    let next = first + form.size.x;
    let top = vec2f(fields[first], fields[first + 1u]);
    let bottom = vec2f(fields[next], fields[next + 1u]);
    let across = mix(top.y - top.x, bottom.y - bottom.x, part.y);
    let down = mix(bottom.x - top.x, bottom.y - top.y, part.x);
    return vec3f(across, down, mix(mix(top.x, top.y, part.x), mix(bottom.x, bottom.y, part.x), part.y));
}

// Направление наружу и расстояние до края в точках самого тела; внутри расстояние с минусом.
fn outside(shape: Grown, at: vec2f) -> vec3f {
    let one = outside_one(shape.own, shape.grown, at);
    if shape.next == NOBODY { return one; }
    let two = outside_one(sized(shape.next, shape.grown), shape.grown, at);
    if one.z >= NOWHERE { return two; }
    if two.z >= NOWHERE { return one; }
    let way = mix(one.xy, two.xy, shape.part);
    let long = length(way);
    if long < 1e-6 { return one; }
    return vec3f(way / long, mix(one.z, two.z, shape.part));
}

fn outside_one(form: Form, grown: f32, at: vec2f) -> vec3f {
    switch form.kind {
        case 1u: {
            let away = abs(at) - form.half;
            let way = select(vec2f(-1.0), vec2f(1.0), at >= vec2f(0.0));
            if all(away <= vec2f(0.0)) {
                if away.x > away.y { return vec3f(way.x, 0.0, away.x); }
                return vec3f(0.0, way.y, away.y);
            }
            let out = max(away, vec2f(0.0));
            let far = length(out);
            return vec3f(way * out / far, far);
        }
        case 2u: {
            let far = length(at);
            if far < 1e-6 { return vec3f(0.0, -1.0, -form.radius); }
            return vec3f(at / far, far - form.radius);
        }
        default: {
            let last = form.corner + vec2f(form.size - 1u) * form.cell;
            let near = clamp(at, form.corner, last);
            let found = sampled(form, near);
            let long = length(found.xy);
            // На гребне, равно далёком от краёв, наружу — в любую сторону: пусть решают соседние точки.
            if long < 1e-6 { return vec3f(0.0, 0.0, NOWHERE); }
            return vec3f(found.xy / long, found.z * grown + length(at - near));
        }
    }
}

// Только расстояние: направление поля стоит впятеро дороже, а нужно оно редко.
fn away(shape: Grown, at: vec2f) -> f32 {
    let one = away_one(shape.own, shape.grown, at);
    if shape.next == NOBODY { return one; }
    return mix(one, away_one(sized(shape.next, shape.grown), shape.grown, at), shape.part);
}

fn away_one(form: Form, grown: f32, at: vec2f) -> f32 {
    switch form.kind {
        case 1u: {
            let gap = abs(at) - form.half;
            return length(max(gap, vec2f(0.0))) + min(max(gap.x, gap.y), 0.0);
        }
        case 2u: { return length(at) - form.radius; }
        default: {
            let near = clamp(at, form.corner, form.corner + vec2f(form.size - 1u) * form.cell);
            return sampled(form, near).z * grown + length(at - near);
        }
    }
}

// Край кадра — бесконечная стенка.
fn beyond_edge(step: u32, edge: u32, at: vec2f) -> vec3f {
    let edges = steps[step].edges;
    switch edge - EDGE {
        case 0u: { return vec3f(0.0, -1.0, edges.x - at.y); }
        case 1u: { return vec3f(0.0, 1.0, at.y - edges.y); }
        case 2u: { return vec3f(1.0, 0.0, at.x - edges.z); }
        default: { return vec3f(-1.0, 0.0, edges.w - at.x); }
    }
}

fn now(step: u32, body: u32) -> Now {
    var own = moments[step * order.moments + bodies[body].moment];
    if !is_knot(body) { return own; }
    // Запись у всех узелков предмета одна: каждый сам считает, где ему стоять.
    if own.motion == 2u && (bodies[body].kind & 2u) == 2u {
        own.motion = 1u;
        own.released = 0u;
        own.held_from = own.frame_from;
        own.held_to = own.frame_to;
    }
    let spot = bodies[body].spot;
    own.held_from = vec4f(own.held_from.xy + turned(own.held_from.z, spot * own.held_from.w), 0.0, own.held_from.w);
    own.held_to = vec4f(own.held_to.xy + turned(own.held_to.z, spot * own.held_to.w), 0.0, own.held_to.w);
    return own;
}

fn is_asleep(body: u32) -> bool { return states[body].pose.w >= REST; }

// Насколько тело поддаётся толчку и повороту. Спящее поддаётся как все: иначе удар разбился бы о него, как о стену.
fn give(step: u32, body: u32) -> vec2f {
    let own = now(step, body);
    if own.motion != 2u { return vec2f(0.0); }
    let nimble = select(bodies[body].nimble / pow(own.held_to.w, 4.0), 0.0, own.is_upright == 1u);
    return vec2f(light_of(step, body), nimble) / max(own.weight, 1e-3);
}

fn light_of(step: u32, body: u32) -> f32 {
    let grown = size_of(step, body);
    return bodies[body].light / (grown * grown);
}

fn is_stranger(a: u32, b: u32) -> bool {
    let bit = bodies[a].clip * order.words * 32u + bodies[b].clip;
    return (strangers[bit / 32u] >> (bit % 32u) & 1u) == 1u;
}

fn near_place(body: u32) -> u32 { return body * LINKS; }
fn incoming_place(body: u32) -> u32 { return body * LINKS + NEAR + 1u; }
fn own_place(body: u32) -> u32 { return body * LINKS + NEAR + INCOMING + 2u; }
fn inside_place(body: u32) -> u32 { return body * LINKS + NEAR + INCOMING + 3u; }
fn crowd_place(body: u32) -> u32 { return body * LINKS + NEAR + INCOMING + 4u; }

// Делят ли узелки, которые опёрлись на твёрдое тело, его между собой: их бывает много сразу.
fn crowd_on(body: u32) -> f32 { return max(f32(links[crowd_place(body)]), 1.0); }

// Узелок опёрся на твёрдое тело.
fn leans(owner: u32, other: u32) -> bool { return is_knot(owner) && !is_edge(other) && !is_knot(other); }

// Начало шага: отпустить, разбудить, найти соседей.
fn begin(step: u32, body: u32) {
    let own = now(step, body);
    var state = states[body];
    state.hit = vec4f(0.0, 0.0, 0.0, -1.0);
    if own.motion == 1u {
        state.pose = vec4f(own.held_from.xyz, 0.0);
        state.speed = (own.held_to.xyz - own.held_from.xyz) / DT;
    }
    if own.motion == 0u { state.speed = vec3f(0.0); }
    if own.released > 0u {
        state.pose = vec4f(own.held_from.xyz, 0.0);
        if own.released != 2u { state.speed = vec3f(0.0); }
        state.torn = 0.0;
        if is_knot(body) {
            let raw = moments[step * order.moments + bodies[body].moment].held_from;
            let arm = turned(raw.z, bodies[body].spot * raw.w);
            state.speed += vec3f(own.launch.xy + vec2f(-arm.y, arm.x) * own.launch.z, 0.0);
            // Идеально ровная ткань под своей тяжестью не знала бы, в какую сторону сложиться.
            if (bodies[body].kind & 4u) != 0u { state.pose.z = 0.01 * sin(arm.x * 7.3 + arm.y * 5.1); }
        } else {
            state.speed += own.launch.xyz;
            if own.is_upright == 1u { state.speed.z = 0.0; }
        }
        if own.released == 3u { state.pose.w = WAITING; }
    }
    let waits = state.pose.w >= WAITING;
    if !waits && (steps[step].is_stirred > 0u || is_knot(body) || is_tied(step, body)) { state.pose.w = 0.0; }
    var count = 0u;
    if own.motion > 0u {
        for (var other = 0u; other < order.bodies; other++) {
            let its = now(step, other);
            if other == body || its.motion == 0u || (its.motion == 1u && own.motion == 1u) { continue; }
            if is_stranger(body, other) { continue; }
            // Чужие места и скорости здесь ещё прошлого шага: этого запаса хватает.
            let speed = length(state.speed.xy) + length(states[other].speed.xy);
            let reach = reach_of(step, body) + reach_of(step, other) + speed * DT * 2.0 + 0.1;
            let stands = select(states[other].pose.xy, its.held_from.xy, its.motion == 1u);
            if distance(state.pose.xy, stands) > reach { continue; }
            let its_speed = select(length(states[other].speed.xy), distance(its.held_from.xy, its.held_to.xy) / DT, its.motion == 1u);
            // Рядом с силуэтом, который меняется, никто не спит.
            let is_changing = its.living.x != its.living.y;
            if !waits && f32(is_changing) + its_speed + abs(states[other].speed.z) * reach_of(step, other) > WAKE { state.pose.w = 0.0; }
            var known = other;
            if is_knot(other) && !is_knot(body) {
                known = PIECE | bodies[other].piece;
                if count > 0u && count <= NEAR && links[near_place(body) + count] == known { continue; }
            }
            if count < NEAR { links[near_place(body) + 1u + count] = known; }
            count++;
        }
    }
    links[near_place(body)] = min(count, NEAR);
    drafts[body] = Draft(state.pose, vec4f(state.speed, state.torn), state.hit, vec4f(0.0));
}

// Все прочли прошлое — теперь его можно заменить.
fn enter(step: u32, body: u32) {
    let draft = drafts[body];
    states[body] = State(draft.start, draft.before.xyz, draft.before.w, draft.push);
    drafts[body].push = vec4f(0.0, 0.0, 0.0, pace(step, body));
    links[own_place(body)] = 0u;
    links[incoming_place(body)] = 0u;
}

struct Closest { other: u32, away: f32, normal: vec2f, arm: vec2f, place: u32 }

// Кто ближе всех к этой точке края.
fn closest(step: u32, body: u32, at: vec2f, speed: vec2f) -> Closest {
    var best = Closest(NOBODY, 1e6, vec2f(0.0), vec2f(0.0), 0u);
    let skin = forms[bodies[body].form].skin * size_of(step, body);
    let count = links[near_place(body)];
    let inside = links[inside_place(body)];
    for (var place = 0u; place < count; place++) {
        if (inside >> place & 1u) == 1u { continue; }
        let other = links[near_place(body) + 1u + place];
        // Узелки сами проверяют, не вошли ли они в тело.
        if other >= PIECE { continue; }
        let pose = states[other].pose;
        let gap = at - pose.xy;
        if dot(gap, gap) > pow(reach_of(step, other) + skin + MARGIN + length(speed - states[other].speed.xy) * DT, 2.0) { continue; }
        let form = form_of(step, other);
        let local = turned(-pose.z, gap);
        let toward = speed - at_arm(states[other].speed, gap);
        if away(form, local) - skin >= min(MARGIN + length(toward) * DT, best.away) { continue; }
        var side = outside(form, local);
        side.z -= skin;
        let normal = turned(pose.z, side.xy);
        let closing = max(-dot(toward, normal), 0.0) * DT;
        if side.z < MARGIN + closing && side.z < best.away { best = Closest(other, side.z, normal, local, place); }
    }
    let own = moments[step * order.moments + bodies[body].moment];
    for (var edge = 0u; edge < 4u; edge++) {
        if own.motion != 2u || (own.edges >> edge & 1u) == 0u { continue; }
        var side = beyond_edge(step, EDGE + edge, at);
        side.z -= skin;
        let closing = max(-dot(speed, side.xy), 0.0) * DT;
        if side.z < MARGIN + closing && side.z < best.away { best = Closest(EDGE + edge, side.z, side.xy, at, NEAR + edge); }
    }
    return best;
}

// Внутри каких соседей тело стоит.
fn sink(step: u32, body: u32) {
    var inside = 0u;
    let form = forms[shape_of(step, body)];
    let grown = size_of(step, body);
    let pose = states[body].pose;
    let count = links[near_place(body)];
    for (var place = 0u; place < count; place++) {
        let other = links[near_place(body) + 1u + place];
        if other >= PIECE || is_knot(other) { continue; }
        let its = states[other].pose;
        let its_form = form_of(step, other);
        var least = -min(min(form.radius * grown, its_form.own.radius) * INSIDE, INSIDE_MOST);
        // Узелок меньше любого тела, и мерить надо не им.
        if is_knot(body) { least = -its_form.own.radius * INSIDE; }
        for (var number = 0u; number < form.count; number++) {
            let at = pose.xy + turned(pose.z, points[form.points + number] * grown) - its.xy;
            if away(its_form, turned(-its.z, at)) < least {
                inside |= 1u << place;
                break;
            }
        }
    }
    links[inside_place(body)] = inside;
    look_around(body);
}

// Стоит ли само тело внутри этого соседа.
fn stands_inside(body: u32, other: u32) -> bool {
    let inside = links[inside_place(body)];
    if inside == 0u { return false; }
    let count = links[near_place(body)];
    for (var place = 0u; place < count; place++) {
        if links[near_place(body) + 1u + place] == other { return (inside >> place & 1u) == 1u; }
    }
    return false;
}

// Свои касания: точки своего края против чужих тел. Лишние точки длинного края пропускают через одну, но крайние
// остаются: на них тело и стоит.
fn touch(step: u32, body: u32) {
    let form = forms[shape_of(step, body)];
    if now(step, body).motion == 0u { return; }
    let grown = size_of(step, body);
    let state = states[body];
    var kept = 0u;
    var total = 0u;
    for (var turn = 0u; turn < 2u; turn++) {
        var seen = 0u;
        for (var number = 0u; number < form.count; number++) {
            let local = points[form.points + number] * grown;
            let arm = turned(state.pose.z, local);
            let found = closest(step, body, state.pose.xy + arm, at_arm(state.speed, arm));
            if found.other == NOBODY { continue; }
            // Он во мне — значит, и мои точки его не толкают.
            if !is_edge(found.other) && stands_inside(found.other, body) { continue; }
            // С первого раза берут всё подряд, и почти всегда этого хватает.
            let wanted = select(seen, kept * (total - 1u) / (OWN - 1u), turn == 1u);
            if kept < OWN && seen == wanted {
                contacts[body * OWN + kept] = Contact(local, found.other, 1.0, found.arm, found.normal, 0.0, 0.0, 0.0, found.place, 0.0, 0.0);
                kept++;
            }
            seen++;
        }
        total = seen;
        if total <= OWN { break; }
        if turn == 0u { kept = 0u; }
    }
    links[own_place(body)] = kept;
}

// Чужие касания: кто опёрся на это тело своими точками.
fn gather(body: u32) {
    var count = 0u;
    var crowd = 0u;
    let near = links[near_place(body)];
    for (var place = 0u; place < near; place++) {
        let other = links[near_place(body) + 1u + place];
        var first = other;
        var last = other + 1u;
        if other >= PIECE {
            first = pieces[other & ~PIECE].first;
            last = first + pieces[other & ~PIECE].count;
        }
        for (var its = first; its < last; its++) {
            let own = links[own_place(its)];
            for (var slot = its * OWN; slot < its * OWN + own; slot++) {
                if contacts[slot].other == body && count < INCOMING {
                    links[incoming_place(body) + 1u + count] = slot | place << PLACE_SHIFT;
                    count++;
                    if other >= PIECE { crowd++; }
                }
            }
        }
    }
    links[incoming_place(body)] = count;
    links[crowd_place(body)] = crowd;
}

fn pushed(step: u32, at: vec2f, speed: vec2f) -> vec2f {
    var pull = vec2f(0.0);
    for (var number = 0u; number < steps[step].forces; number++) {
        let force = steps[step].fields[number];
        let gap = force.place - at;
        let far = length(gap);
        if far >= force.radius { continue; }
        let share = pow(1.0 - far * far / (force.radius * force.radius), 2.0);
        let way = gap / max(far, 1e-3);
        switch force.push {
            case 0u: { pull += way * force.strength * share; }
            case 1u: { pull += (vec2f(way.y, -way.x) * force.strength - speed) * share * 4.0; }
            default: { pull += vec2f(cos(force.turn), sin(force.turn)) * force.strength * share; }
        }
    }
    return pull;
}

fn move_on(step: u32, share: u32, body: u32) {
    var state = states[body];
    drafts[body].start = state.pose;
    drafts[body].before = vec4f(state.speed, 0.0);
    let own = now(step, body);
    if own.motion == 1u {
        let part = f32(share + 1u) / f32(SHARES);
        states[body].pose = vec4f(mix(own.held_from.xyz, own.held_to.xyz, part), 0.0);
        return;
    }
    if own.motion == 0u || is_asleep(body) {
        states[body].speed = vec3f(0.0);
        return;
    }
    let weather = steps[step];
    var speed = state.speed;
    speed += vec3f(weather.gravity + pushed(step, state.pose.xy, speed.xy), 0.0) * H;
    let rate = (weather.drag * own.windage + own.thickness) * light_of(step, body);
    if (bodies[body].kind & 4u) != 0u {
        speed = blown(step, body, speed, rate);
    } else {
        let kept = exp(-rate * H);
        speed = vec3f(weather.wind + (speed.xy - weather.wind) * kept, speed.z * kept);
    }
    speed.z = clamp(speed.z, -FASTEST_SPIN, FASTEST_SPIN);
    states[body].speed = speed;
    states[body].pose += vec4f(speed * H, 0.0);
}

// Касание одной точки, посчитанное для обоих тел сразу.
struct Press {
    is_on: bool,
    normal: vec2f,
    arm: vec2f,
    other_arm: vec2f,
    // Насколько развести вдоль края и поперёк, и чья это доля.
    apart: f32,
    along: f32,
    swell: f32,
}

fn pressed(step: u32, owner: u32, contact: Contact) -> Press {
    let pose = states[owner].pose;
    let arm = turned(pose.z, contact.arm);
    let at = pose.xy + arm;
    let start = drafts[owner].start;
    let was_at = start.xy + turned(start.z, contact.arm);
    var side: vec3f;
    var other_arm = vec2f(0.0);
    var other_give = vec2f(0.0);
    var other_grip = now(step, owner).friction;
    var slid = at - was_at;
    var swell = swelling(step, owner, contact.arm);
    if is_edge(contact.other) {
        side = beyond_edge(step, contact.other, at);
    } else {
        let form = form_of(step, contact.other);
        let its = states[contact.other].pose;
        other_arm = at - its.xy;
        let local = turned(-its.z, other_arm);
        side = outside(form, local);
        // Путь точки за мелкий шаг глазами другого тела.
        let its_start = drafts[contact.other].start;
        let local_start = turned(-its_start.z, was_at - its_start.xy);
        if crosses(form, local_start, local, side) {
            let entry = outside(form, local_start);
            side = vec3f(entry.xy, entry.z + dot(local - local_start, entry.xy));
        }
        side = vec3f(turned(its.z, side.xy), side.z);
        // Растущее тело толкает и само по себе: эта же точка его края мелкий шаг назад была ближе к середине.
        let sizes = now(step, contact.other);
        let grew = 1.0 - (1.0 - sizes.held_from.w / sizes.held_to.w) / f32(SHARES);
        slid -= at - its_start.xy - turned(its_start.z, local * grew);
        swell += swelling(step, contact.other, local);
        other_give = give(step, contact.other);
        if leans(owner, contact.other) { other_give *= crowd_on(contact.other); }
        other_grip = now(step, contact.other).friction;
    }
    side.z -= forms[bodies[owner].form].skin * size_of(step, owner);
    // Наступающий край — то же, что точка, которая идёт к нему навстречу.
    slid -= side.xy * swell;
    var press = Press(side.z < 0.0, side.xy, arm, other_arm, 0.0, 0.0, swell / H);
    if !press.is_on { return press; }
    let own_give = give(step, owner);
    let deep = min(-side.z, max(-dot(slid, side.xy), 0.0) + PUSH_APART * H);
    let along = vec2f(side.y, -side.x);
    press.apart = deep / resisted(own_give, other_give, arm, other_arm, side.xy);
    // Трение не сильнее своей доли от того, чем тела прижаты.
    let grip = sqrt(now(step, owner).friction * other_grip) * press.apart;
    press.along = clamp(-dot(slid, along) / resisted(own_give, other_give, arm, other_arm, along), -grip, grip);
    return press;
}

// Быстрая точка за мелкий шаг проскакивает тонкое тело насквозь или ту его половину, откуда ближе назад.
fn crosses(form: Grown, before: vec2f, after: vec2f, side: vec3f) -> bool {
    const LOOKS = 4;
    let way = after - before;
    if dot(way, way) < MARGIN * MARGIN || away(form, before) < 0.0 { return false; }
    if side.z < 0.0 { return dot(way, side.xy) > 0.0; }
    for (var look = 1; look <= LOOKS; look++) {
        if away(form, before + way * f32(look) / f32(LOOKS + 1)) < 0.0 { return true; }
    }
    return false;
}

// Сколько весят оба тела для толчка в эту сторону.
fn resisted(own: vec2f, its: vec2f, arm: vec2f, other_arm: vec2f, way: vec2f) -> f32 {
    let turn = crossed(arm, way);
    let its_turn = crossed(other_arm, way);
    return max(own.x + its.x + turn * turn * own.y + its_turn * its_turn * its.y, 1e-9);
}

fn shoved(own: vec2f, arm: vec2f, way: vec2f, push: f32) -> vec3f {
    return vec3f(way * push * own.x, crossed(arm, way) * push * own.y);
}

// Считает толчки своих касаний: каждое — один раз, а возьмут его оба тела.
fn press_own(step: u32, share: u32, body: u32) {
    going = f32(share + 1u) / f32(SHARES);
    let mine = links[own_place(body)];
    for (var slot = body * OWN; slot < body * OWN + mine; slot++) {
        let press = pressed(step, body, contacts[slot]);
        contacts[slot].closing = 1.0;
        if !press.is_on { continue; }
        let other = contacts[slot].other;
        var its_speed = vec2f(0.0);
        if !is_edge(other) {
            its_speed = at_arm(drafts[other].before.xyz, press.other_arm);
            contacts[slot].other_arm = turned(-states[other].pose.z, press.other_arm);
        }
        contacts[slot].closing = min(dot(at_arm(drafts[body].before.xyz, press.arm) - its_speed, press.normal) - press.swell, 0.0);
        contacts[slot].normal = press.normal;
        contacts[slot].apart = press.apart;
        contacts[slot].along = press.along;
        contacts[slot].swell = press.swell;
    }
}

fn is_pressed(slot: u32) -> bool { return contacts[slot].closing <= 0.0; }

fn incoming(body: u32, place: u32) -> u32 { return links[incoming_place(body) + 1u + place] & SLOTS; }

// Все толчки считаются одновременно, и целиком их брать нельзя: тело улетело бы на их сумму. Доля у каждого касания
// одна на оба тела, поэтому один получает ровно столько, сколько отдаёт другой.
fn weigh(body: u32) {
    // Сколькими точками касаются это тело и каждый из соседей, если считать с обеих сторон.
    var touching = array<f32, 36>();
    let mine = links[own_place(body)];
    for (var slot = body * OWN; slot < body * OWN + mine; slot++) {
        if is_pressed(slot) { touching[contacts[slot].place] += 1.0; }
    }
    let theirs = links[incoming_place(body)];
    for (var number = 0u; number < theirs; number++) {
        let link = links[incoming_place(body) + 1u + number];
        if is_pressed(link & SLOTS) { touching[link >> PLACE_SHIFT] += 1.0; }
    }
    var pairs = 0.0;
    for (var place = 0u; place < 36u; place++) { pairs += min(touching[place], 1.0); }
    for (var slot = body * OWN; slot < body * OWN + mine; slot++) {
        contacts[slot].share = 1.0 / max(touching[contacts[slot].place], 1.0);
    }
    drafts[body].start.w = pairs;
}

fn share_of(owner: u32, slot: u32) -> f32 {
    var pairs = drafts[owner].start.w;
    let other = contacts[slot].other;
    // Узелки, которые опёрлись на тело, уже поделили его, когда считали толчок.
    if leans(owner, other) { return 1.0 / max(pairs, 1.0); }
    if !is_edge(other) { pairs = max(pairs, drafts[other].start.w); }
    return contacts[slot].share / max(pairs, 1.0);
}

// Насколько усилить толчок касания.
fn eager(owner: u32, slot: u32) -> f32 { return select(EAGER, 1.0, leans(owner, contacts[slot].other)); }

fn shift(step: u32, body: u32) {
    if now(step, body).motion != 2u { return; }
    var push = vec3f(0.0);
    let own = give(step, body);
    let mine = links[own_place(body)];
    for (var slot = body * OWN; slot < body * OWN + mine; slot++) {
        if !is_pressed(slot) { continue; }
        let contact = contacts[slot];
        let along = vec2f(contact.normal.y, -contact.normal.x);
        let arm = turned(states[body].pose.z, contact.arm);
        let whole = shoved(own, arm, contact.normal, contact.apart) + shoved(own, arm, along, contact.along);
        push += whole * share_of(body, slot) * eager(body, slot);
    }
    let theirs = links[incoming_place(body)];
    for (var place = 0u; place < theirs; place++) {
        let slot = incoming(body, place);
        if !is_pressed(slot) { continue; }
        let contact = contacts[slot];
        let along = vec2f(contact.normal.y, -contact.normal.x);
        let arm = turned(states[body].pose.z, contact.other_arm);
        let whole = shoved(own, arm, contact.normal, contact.apart) + shoved(own, arm, along, contact.along);
        push -= whole * share_of(slot / OWN, slot) * eager(slot / OWN, slot);
    }
    if is_asleep(body) {
        // Лёгкое касание спящего не будит.
        if length(push.xy) + abs(push.z) * reach_of(step, body) < WAKE * H { return; }
        states[body].pose.w = 0.0;
    }
    states[body].pose += vec4f(push, 0.0);
    states[body].speed = (states[body].pose.xyz - drafts[body].start.xyz) / H;
}

// Отскок: доля скорости сближения возвращается. `side` — с какой стороны касания стоит тело.
fn rebound(step: u32, owner: u32, contact: Contact, side: f32) -> vec3f {
    let arm = turned(states[owner].pose.z, contact.arm);
    var other_arm = vec2f(0.0);
    var speed = at_arm(states[owner].speed, arm);
    var its = vec2f(0.0);
    var bounce = now(step, owner).bounce;
    if !is_edge(contact.other) {
        other_arm = turned(states[contact.other].pose.z, contact.other_arm);
        speed -= at_arm(states[contact.other].speed, other_arm);
        its = give(step, contact.other);
        bounce = max(bounce, now(step, contact.other).bounce);
    }
    let back = select(0.0, -bounce * contact.closing, contact.closing < -LIVELY);
    let own = give(step, owner);
    let split = select(its, its * crowd_on(contact.other), leans(owner, contact.other));
    let push = (back + contact.swell - dot(speed, contact.normal)) / resisted(own, split, arm, other_arm, contact.normal);
    if side > 0.0 { return shoved(own, arm, contact.normal, push); }
    return -shoved(its, other_arm, contact.normal, push);
}

fn bounce_back(step: u32, body: u32) {
    var push = vec3f(0.0);
    var hit = states[body].hit;
    let mine = links[own_place(body)];
    for (var slot = body * OWN; slot < body * OWN + mine; slot++) {
        if !is_pressed(slot) { continue; }
        let contact = contacts[slot];
        push += rebound(step, body, contact, 1.0) * share_of(body, slot);
        if -contact.closing > hit.x {
            hit = vec4f(-contact.closing, states[body].pose.xy + turned(states[body].pose.z, contact.arm), f32(min(contact.other, 0x00ffffffu)));
        }
    }
    let theirs = links[incoming_place(body)];
    for (var place = 0u; place < theirs; place++) {
        let slot = incoming(body, place);
        if !is_pressed(slot) { continue; }
        let contact = contacts[slot];
        push += rebound(step, slot / OWN, contact, -1.0) * share_of(slot / OWN, slot);
        if -contact.closing > hit.x {
            hit = vec4f(-contact.closing, states[body].pose.xy + turned(states[body].pose.z, contact.other_arm), f32(slot / OWN));
        }
    }
    push += rubbed(step, body);
    drafts[body].push = vec4f(push, drafts[body].push.w);
    drafts[body].before = hit;
}

fn settle(step: u32, body: u32) {
    states[body].hit = drafts[body].before;
    if now(step, body).motion == 2u && !is_asleep(body) { states[body].speed += drafts[body].push.xyz; }
    look_around(body);
}

// Как быстро движется самая дальняя точка тела.
fn pace(step: u32, body: u32) -> f32 {
    let speed = states[body].speed;
    return length(speed.xy) + abs(speed.z) * reach_of(step, body);
}

fn finish(step: u32, body: u32) {
    if now(step, body).motion == 2u {
        let fast = pace(step, body);
        if is_asleep(body) {
            states[body].speed = vec3f(0.0);
        } else if !is_knot(body) {
            let gathers_way = fast > drafts[body].push.w;
            if fast < SETTLING && !gathers_way && drafts[body].start.w > 0.0 { states[body].speed *= SETTLED; }
            var calm = 0.0;
            if fast < CALM {
                calm = states[body].pose.w + 1.0;
            } else if fast < FIDGET && drafts[body].start.w > 0.0 {
                calm = states[body].pose.w + select(FIDGET_COUNTS, 0.0, gathers_way);
            }
            states[body].pose.w = calm;
        }
    }
    let own = states[body];
    told[(order.told + step - order.first) * order.bodies + body] = vec4f(own.pose.xyz, own.torn);
    // Положительные числа сравниваются так же, как их биты.
    atomicMax(&ears[EARS], bitcast<u32>(length(own.speed.xy)));
    atomicMax(&ears[EARS + 1u], bitcast<u32>(abs(own.speed.z)));
    if own.hit.x > LEAST_HIT {
        let loud = u32(clamp(own.hit.x * HEARD_SCALE, 1.0, LOUDEST));
        atomicMax(&ears[body % EARS], (loud << HEARD_SHIFT) | (body & HEARD_BODIES));
    }
}

// Записывает то, что ухо услышало за шаг, и освобождает его для следующего.
fn tell(step: u32, ear: u32) {
    let first = step * (EARS + 1u);
    let heard = atomicExchange(&ears[ear], 0u);
    var record = vec4f(0.0);
    if heard != 0u {
        let body = heard & HEARD_BODIES;
        record = vec4f(states[body].hit.xyz, f32(body));
    }
    news[first + 1u + ear] = record;
    if ear == 0u {
        let fastest = bitcast<f32>(atomicExchange(&ears[EARS], 0u));
        let spin = bitcast<f32>(atomicExchange(&ears[EARS + 1u], 0u));
        news[first] = vec4f(fastest, spin, 0.0, 0.0);
    }
}

// ---- Все тела в одной группе: целые шаги одним запуском ----

const TOGETHER = 256u;

@compute @workgroup_size(256)
fn together(@builtin(local_invocation_id) id: vec3u) {
    let body = id.x;
    let is_on = body < order.bodies;
    for (var step = order.first; step < order.first + order.steps; step++) {
        going = 1.0;
        if is_on { begin(step, body); }
        storageBarrier();
        if is_on { enter(step, body); }
        storageBarrier();
        if is_on { sink(step, body); }
        storageBarrier();
        for (var share = 0u; share < SHARES; share++) {
            if share % SEARCH_EVERY == 0u {
                going = 1.0;
                if is_on { touch(step, body); }
                storageBarrier();
                if is_on { gather(body); }
                storageBarrier();
            }
            if is_on { move_on(step, share, body); }
            storageBarrier();
            if has_ties() {
                if body < order.pieces { lead(step, body); }
                storageBarrier();
                if is_on { tie_press(step, share, body); }
                storageBarrier();
                if is_on { tie_shift(step, body, 0u); }
                storageBarrier();
                if body < order.pieces { chain(step, share, body); }
                storageBarrier();
                if is_on { tie_shift(step, body, CHAINED); }
                storageBarrier();
            }
            if is_on { press_own(step, share, body); }
            storageBarrier();
            if is_on { weigh(body); }
            storageBarrier();
            if is_on { shift(step, body); }
            storageBarrier();
            if is_on { bounce_back(step, body); }
            storageBarrier();
            if is_on { settle(step, body); }
            storageBarrier();
        }
        if is_on { finish(step, body); }
        storageBarrier();
        if body < EARS { tell(step, body); }
        storageBarrier();
    }
}

// ---- Тел больше, чем входит в группу: каждый проход отдельно ----

@compute @workgroup_size(64)
fn pass_begin(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { begin(order.pass_step, id.x); } }
@compute @workgroup_size(64)
fn pass_enter(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { enter(order.pass_step, id.x); } }
@compute @workgroup_size(64)
fn pass_sink(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { sink(order.pass_step, id.x); } }
@compute @workgroup_size(64)
fn pass_touch(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { touch(order.pass_step, id.x); } }
@compute @workgroup_size(64)
fn pass_gather(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { gather(id.x); } }
@compute @workgroup_size(64)
fn pass_move(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { move_on(order.pass_step, order.pass_share, id.x); } }
@compute @workgroup_size(64)
fn pass_press(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { press_own(order.pass_step, order.pass_share, id.x); } }
@compute @workgroup_size(64)
fn pass_weigh(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { weigh(id.x); } }
@compute @workgroup_size(64)
fn pass_shift(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { shift(order.pass_step, id.x); } }
@compute @workgroup_size(64)
fn pass_bounce(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { bounce_back(order.pass_step, id.x); } }
@compute @workgroup_size(64)
fn pass_settle(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { settle(order.pass_step, id.x); } }
@compute @workgroup_size(64)
fn pass_finish(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { finish(order.pass_step, id.x); } }
@compute @workgroup_size(64)
fn pass_lead(@builtin(global_invocation_id) id: vec3u) { if id.x < order.pieces { lead(order.pass_step, id.x); } }
@compute @workgroup_size(64)
fn pass_tie(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { tie_press(order.pass_step, order.pass_share, id.x); } }
@compute @workgroup_size(64)
fn pass_tied(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { tie_shift(order.pass_step, id.x, 0u); } }
@compute @workgroup_size(64)
fn pass_chain(@builtin(global_invocation_id) id: vec3u) { if id.x < order.pieces { chain(order.pass_step, order.pass_share, id.x); } }
@compute @workgroup_size(64)
fn pass_chained(@builtin(global_invocation_id) id: vec3u) { if id.x < order.bodies { tie_shift(order.pass_step, id.x, CHAINED); } }
@compute @workgroup_size(64)
fn pass_tell(@builtin(global_invocation_id) id: vec3u) { if id.x < EARS { tell(order.pass_step, id.x); } }
