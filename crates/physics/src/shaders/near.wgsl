// Сетка среди тел: где какое тело сейчас, какие из них рядом с каждым квадратом сетки и не стоит ли тело между двумя точками.
// Читают вещество и газ, вместе с `shape.wgsl` и `bodies.wgsl`. У читателя есть `order` с сеткой, состояния тел до и после шага
// (`before`, `states`), список `near` и три функции: `gained` — какую скорость тело уже получило от него за этот шаг, `roams` —
// на сколько клеток от своего квадрата он за шаг заглядывает, `is_ghost` — тело не помеха никому из тех, кого он считает.

// Сторона квадрата сетки, у которого свой список тел, и сколько их в списке помещается. Те же числа — в `near.rs`.
const TILE = 4u;
const NEAREST = 15u;
const RECORD = NEAREST + 1u;
// Точка ближе этого к стенке, в клетках, стоит уже за ней: иначе узел, который попал ровно на край, решал бы это последним
// знаком числа, и на каждой видеокарте по-своему.
const BEHIND = 0.01;

fn on_world(at: vec2f) -> vec2f { return order.corner + at * order.cell; }
fn on_grid(at: vec2f) -> vec2f { return (at - order.corner) / order.cell; }

// Пролетает ли клип `clip` сквозь тело.
fn misses(clip: u32, body: u32) -> bool {
    let bit = clip * order.words * 32u + bodies[body].clip;
    return (strangers[bit / 32u] >> (bit % 32u) & 1u) == 1u;
}

// ---- Где тело сейчас ----

struct Ride { place: vec3f, speed: vec3f }

// Тело в доле шага `part` и его скорость вместе с тем, что ему уже прибавили.
fn ride_of(body: u32, part: f32) -> Ride {
    let own = now(order.step, body);
    var start = before[body].pose.xyz;
    var end = states[body].pose.xyz;
    if own.motion == 1u {
        start = own.held_from.xyz;
        end = own.held_to.xyz;
    } else if own.released > 0u {
        start = own.held_from.xyz;
    }
    if is_knot(body) {
        start.z = 0.0;
        end.z = 0.0;
    }
    return Ride(mix(start, end, part), (end - start) / DT + gained(body));
}

// ---- Кто рядом ----

@compute @workgroup_size(64)
fn around(@builtin(global_invocation_id) id: vec3u) {
    let across = tiles_across();
    let down = (order.height + TILE - 1u) / TILE;
    if id.x >= across * down { return; }
    let tile = vec2u(id.x % across, id.x / across);
    let middle = on_world((vec2f(tile) + 0.5) * f32(TILE));
    let margin = order.cell * (f32(TILE) * 0.7072 + roams());
    var count = 0u;
    for (var body = 0u; body < order.bodies && count < NEAREST; body++) {
        if now(order.step, body).motion == 0u || is_ghost(body) { continue; }
        let reach = reach_of(order.step, body) + margin;
        let start = ride_of(body, 0.0).place.xy;
        let way = ride_of(body, 1.0).place.xy - start;
        let along = clamp(dot(middle - start, way) / max(dot(way, way), 1e-9), 0.0, 1.0);
        let gap = middle - start - way * along;
        if dot(gap, gap) > reach * reach { continue; }
        // У длинного и пустого внутри предмета круг намного больше его самого.
        let ride = ride_of(body, 0.5);
        let local = turned(-ride.place.z, middle - ride.place.xy);
        let turning = abs(ride.speed.z) * DT * reach;
        if abs(away(form_of(order.step, body), local)) > margin + length(way) + turning && away(form_of(order.step, body), local) > 0.0 { continue; }
        near[id.x * RECORD + 1u + count] = body;
        count++;
    }
    near[id.x * RECORD] = count;
}

fn tiles_across() -> u32 { return (order.width + TILE - 1u) / TILE; }

fn tile_at(at: vec2f) -> u32 {
    let tile = vec2u(clamp(at, vec2f(0.0), vec2f(vec2u(order.width, order.height)) - 1.0)) / TILE;
    return (tile.y * tiles_across() + tile.x) * RECORD;
}

// Стоит ли тело между двумя точками. Идёт от одной к другой шагами длиной до ближайшего края: тоньше шага стенок не бывает.
fn blocks(body: u32, part: f32, from_: vec2f, to: vec2f, facing: f32) -> bool {
    let ride = ride_of(body, part);
    let form = form_of(order.step, body);
    let start = turned(-ride.place.z, on_world(from_) - ride.place.xy);
    let end = turned(-ride.place.z, on_world(to) - ride.place.xy);
    let far = distance(start, end);
    let way = (end - start) / max(far, 1e-9);
    let least = order.cell * 0.02;
    var gone = 0.0;
    var gap = away(form, start) * facing;
    // Кто уже внутри, того вытолкнут, а пока сетка ему не помеха: иначе его бы заперло.
    if gap <= BEHIND * order.cell { return false; }
    if away(form, end) * facing <= BEHIND * order.cell { return true; }
    for (var look = 0u; look < 12u; look++) {
        gone += max(gap, least);
        if gone >= far { return false; }
        gap = away(form, start + way * gone) * facing;
        if gap <= 0.0 { return true; }
    }
    // Точка едет вдоль самого края и за него не зашла.
    return false;
}

