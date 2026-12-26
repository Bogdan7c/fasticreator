// Тела глазами любого расчёта: чем каждое занято на этом шаге, какой оно сейчас формы, где края кадра и какая погода.
// Читается вместе с `shape.wgsl`. Буферы `bodies`, `moments`, `steps`, `fates` и `strangers` объявляет тот, кто читает, и у него
// же есть `order` с числом записей на шаг и слов в строке таблицы.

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

// Номера краёв кадра среди тел.
const EDGE = 0xfffffff0u;

const REST = 30.0;

fn is_knot(body: u32) -> bool { return (bodies[body].kind & 1u) == 1u; }

fn size_of(step: u32, body: u32) -> f32 { return moments[step * order.moments + bodies[body].moment].held_to.w; }

// Какая доля шага уже прошла: край силуэта идёт вместе с мелкими шагами, а не прыгает раз в шаг.
var<private> going: f32 = 1.0;

// Номер формы тела на этом шаге: у силуэта она на каждом кадре своя.
fn shape_of(step: u32, body: u32) -> u32 {
    let living = now(step, body).living.x;
    return select(living, bodies[body].form, living == NOBODY);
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

// Только расстояние: направление поля стоит впятеро дороже, а нужно оно редко.
fn away(shape: Grown, at: vec2f) -> f32 {
    let one = away_one(shape.own, shape.grown, at);
    if shape.next == NOBODY { return one; }
    return mix(one, away_one(sized(shape.next, shape.grown), shape.grown, at), shape.part);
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
    let kind = bodies[body].kind;
    if (kind & 24u) != 0u {
        let fate = fates[body];
        if (kind & 8u) != 0u {
            // Запись у осколка — от целого предмета, но летит он сам, даже если целое держит анимация.
            own.motion = select(0u, 2u, fate == 2u && own.motion != 0u);
            own.released = 0u;
        } else if fate == 2u {
            own.motion = 0u;
        }
        return own;
    }
    if (kind & 1u) == 0u { return own; }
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

fn is_stranger(a: u32, b: u32) -> bool {
    let bit = bodies[a].clip * order.words * 32u + bodies[b].clip;
    return (strangers[bit / 32u] >> (bit % 32u) & 1u) == 1u;
}
