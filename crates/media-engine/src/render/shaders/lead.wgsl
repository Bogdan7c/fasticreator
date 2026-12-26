// Переводит то, что процессор сказал о фигурах и облаках без физики, туда, куда их увезли тела. Пишет прямо в числа,
// которые следом читают копии и частицы.
struct Job {
    // Строки перевода точки того, кто смотрит, в точку кадра.
    to_x: vec4f,
    to_y: vec4f,
    kind: u32,
    // Записи тел среди `rides`: которое везёт фигуру и которое — того, кто смотрит.
    source: u32,
    own: u32,
    // Куда писать: место среди `told` или начало записи шага среди `steps`.
    place: u32,
}

@group(0) @binding(0) var<storage, read> jobs: array<Job>;
@group(0) @binding(1) var<storage, read> rides: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> told: array<vec4f>;
// Записи шагов частиц, строками: порядок тот же, что в `Step` из `dust_step.wgsl`.
@group(0) @binding(3) var<storage, read_write> steps: array<vec4f>;
var<immediate> count: u32;

const GUIDE = 0u;
const SOURCE = 1u;
const CLOUD = 2u;

const NOBODY = 0xffffffffu;

const BIRTHS = 0u;
const ORIGIN = 1u;
const LAUNCH = 3u;
const LIFE = 4u;
const LAID = 8u;
const SHIFT = 9u;
const FORCES = 14u;
// Источники, место которых задаёт чужая фигура: её ведут отдельно.
const EDGE = 4.0;
const INSIDE = 5.0;

struct Flat { x: vec3f, y: vec3f }

const STILL = Flat(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0));

// Сначала `first`, потом `then`.
fn combined(then: Flat, first: Flat) -> Flat {
    return Flat(
        first.x * then.x.x + first.y * then.x.y + vec3f(0.0, 0.0, then.x.z),
        first.x * then.y.x + first.y * then.y.y + vec3f(0.0, 0.0, then.y.z),
    );
}

fn reversed(way: Flat) -> Flat {
    let area = way.x.x * way.y.y - way.x.y * way.y.x;
    // Клип сжат в точку: вести нечего.
    if abs(area) < 1e-12 { return STILL; }
    let x = vec2f(way.y.y, -way.x.y) / area;
    let y = vec2f(-way.y.x, way.x.x) / area;
    let shift = vec2f(way.x.z, way.y.z);
    return Flat(vec3f(x, -dot(x, shift)), vec3f(y, -dot(y, shift)));
}

fn ride_of(number: u32) -> Flat {
    if number == NOBODY { return STILL; }
    let turn = rides[number].xy;
    let way = rides[number + 1u];
    let x = vec2f(turn.x, -turn.y);
    let y = vec2f(turn.y, turn.x);
    return Flat(vec3f(x, way.z - dot(x, way.xy)), vec3f(y, way.w - dot(y, way.xy)));
}

fn moved(way: Flat, point: vec2f) -> vec2f {
    let at = vec3f(point, 1.0);
    return vec2f(dot(way.x, at), dot(way.y, at));
}

fn lead_source(first: u32, own: u32) {
    let ride = ride_of(own);
    let angle = rides[own].z;
    let origin = steps[first + ORIGIN];
    if origin.w != EDGE && origin.w != INSIDE {
        steps[first + ORIGIN] = vec4f(moved(ride, origin.xy), origin.z + angle, origin.w);
    }
    steps[first + LAUNCH].x += angle;
    // Силы кадра стоят после собственных: облако увезли, а ветер остался.
    let forces = min(bitcast<u32>(steps[first + BIRTHS].w), u32(steps[first + LIFE].w));
    for (var number = 0u; number < forces; number++) {
        let line = first + FORCES + number * 2u;
        steps[line] = vec4f(moved(ride, steps[line].xy), steps[line].zw);
        steps[line + 1u].y += angle;
    }
}

fn lead_cloud(first: u32, own: u32) {
    let laid = steps[first + LAID];
    let shift = steps[first + SHIFT];
    let whole = combined(ride_of(own), Flat(vec3f(laid.xy, shift.x), vec3f(laid.zw, shift.y)));
    steps[first + LAID] = vec4f(whole.x.xy, whole.y.xy);
    steps[first + SHIFT] = vec4f(whole.x.z, whole.y.z, shift.zw);
}

fn lead_guide(job: Job) {
    let to_frame = Flat(job.to_x.xyz, job.to_y.xyz);
    let there = combined(ride_of(job.source), to_frame);
    let back = combined(reversed(to_frame), reversed(ride_of(job.own)));
    let whole = combined(back, there);
    told[job.place] = vec4f(whole.x, 0.0);
    told[job.place + 1u] = vec4f(whole.y, 0.0);
}

@compute @workgroup_size(64)
fn lead(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= count { return; }
    let job = jobs[id.x];
    switch job.kind {
        case SOURCE: { lead_source(job.place, job.own); }
        case CLOUD: { lead_cloud(job.place, job.own); }
        default: { lead_guide(job); }
    }
}
