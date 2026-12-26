// Куда тела увезли своих предметов: сразу много тел в много моментов. Нужно частицам, у которых своё место на каждом шаге.
// Ответ тот же, что две записи `TURN` и `PLACE` из `posture.wgsl`: считать их надо одинаково.
struct Rider {
    rest: vec4f,
    // Номера записей тела до и после момента.
    before: u32,
    after: u32,
    step: i32,
    released: i32,
    part: f32,
    pixels: f32,
    shift: vec2f,
    // Куда лечь ответу.
    place: u32,
    unused: array<u32, 3>,
}

@group(0) @binding(0) var<storage, read> riders: array<Rider>;
@group(0) @binding(1) var<storage, read> earlier: array<vec4f>;
@group(0) @binding(2) var<storage, read> later: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> rides: array<vec4f>;
// Чьи тела лежат в этих двух лентах: первый и сколько их.
var<immediate> own: vec2u;

@compute @workgroup_size(64)
fn carry(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= own.y { return; }
    let rider = riders[own.x + id.x];
    let before = select(earlier[rider.before].xyz, rider.rest.xyz, rider.step - 1 < rider.released);
    let after = select(later[rider.after].xyz, rider.rest.xyz, rider.step < rider.released);
    let pose = mix(before, after, rider.part);
    let angle = pose.z - rider.rest.z;
    rides[rider.place] = vec4f(cos(angle), sin(angle), angle, 0.0);
    rides[rider.place + 1u] = vec4f(rider.rest.xy, pose.xy) * rider.pixels + rider.shift.xyxy;
}
