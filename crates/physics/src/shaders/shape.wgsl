// Записи тел и форм и край формы. Читается вместе с расчётом (`solids.wgsl`) и с резкой (`shatter.wgsl`): и столкновениям, и
// трещинам край нужен один и тот же. Буферы `forms`, `fields` и `cells` объявляет тот, кто читает.

struct Form {
    // 0 — поле расстояний, 1 — прямоугольник, 2 — круг, 3 — осколок. У осколка `field` — номер формы целого, `corner` — где
    // в ней его середина, `size` — где лежат его стороны и сколько их, а `half.x` больше нуля, когда края целого он не
    // достаёт.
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
    // 1 — узелок, 2 — приколот, 4 — уходит в глубину, 8 — осколок, 16 — предмет, который бьётся.
    kind: u32,
    // Какому куску из узелков или какому бьющемуся предмету принадлежит.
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
    // Как сильно надо тряхнуть, чтобы разбить, какая доля при этом отколется и с какой скоростью разлетится.
    strength: f32,
    breaks_off: f32,
    burst: f32,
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

const NOBODY = 0xffffffffu;
// Расстояние там, где направления наружу нет.
const NOWHERE = 1e6;

fn turned(angle: f32, v: vec2f) -> vec2f {
    let c = cos(angle);
    let s = sin(angle);
    return vec2f(c * v.x - s * v.y, s * v.x + c * v.y);
}

fn crossed(a: vec2f, b: vec2f) -> f32 { return a.x * b.y - a.y * b.x; }

// Скорость точки тела на плече `arm`.
fn at_arm(speed: vec3f, arm: vec2f) -> vec2f { return speed.xy + vec2f(-arm.y, arm.x) * speed.z; }

// Форма тела в его нынешний размер. Клетки поля хранят расстояния для обычного: их домножает `grown`.
struct Grown {
    own: Form,
    grown: f32,
    // Во что форма сейчас переходит и насколько уже перешла. `NOBODY` — она не меняется.
    next: u32,
    part: f32,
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

fn outside_base(form: Form, grown: f32, at: vec2f) -> vec3f {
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

fn away_base(form: Form, grown: f32, at: vec2f) -> f32 {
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

// Сторон у осколка не больше стольких. То же число — в `shatter.rs`.
const MOST_SIDES = 12u;
// Записей на осколок в `cells`: заголовок и стороны. В заголовке — середина, число сторон и что это: 0 — осколка нет, 1 —
// есть, 2 — края предмета не достаёт. Рядом с числом сторон, начиная с пятого бита, отмечены внешние: за ними соседей нет, и
// рисование там картинку не режет. У стороны — куда она смотрит наружу и откуда начинается, считая от середины.
const CELL = MOST_SIDES + 1u;
const SIDES = 15u;
const OUTER_SHIFT = 4u;

// До ближайшей стороны клетки: меньше нуля — внутри. `at` — от середины осколка, в точках целой формы.
fn cell_side(first: u32, sides: u32, at: vec2f) -> vec3f {
    var best = vec3f(0.0, -1.0, -NOWHERE);
    for (var side = first; side < first + sides; side++) {
        let own = cells[side];
        let far = dot(own.xy, at - own.zw);
        if far > best.z { best = vec3f(own.xy, far); }
    }
    return best;
}

fn outside_one(form: Form, grown: f32, at: vec2f) -> vec3f {
    if form.kind != 3u { return outside_base(form, grown, at); }
    var side = cell_side(form.size.x, form.size.y, at / grown);
    side.z *= grown;
    if form.half.x > 0.0 { return side; }
    let edge = outside_base(sized(form.field, grown), grown, at + form.corner);
    return select(side, edge, edge.z > side.z && edge.z < NOWHERE);
}

fn away_one(form: Form, grown: f32, at: vec2f) -> f32 {
    if form.kind != 3u { return away_base(form, grown, at); }
    let side = cell_side(form.size.x, form.size.y, at / grown).z * grown;
    if form.half.x > 0.0 { return side; }
    return max(side, away_base(sized(form.field, grown), grown, at + form.corner));
}
