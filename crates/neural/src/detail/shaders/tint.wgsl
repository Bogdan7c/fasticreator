// Насколько общий цвет ответа ушёл от исходника, по клеткам кадра. Детали сеть рисует хорошо, а цвет уводит.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> sums: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> shifts: array<vec4f>;

var<workgroup> given: array<vec4f, 64>;
var<workgroup> answered: array<vec4f, 64>;

// Какая часть отрезка клетки достаётся строке или столбцу группы: средний цвет складывается по всем точкам, по пробам
// он врал бы на мелком узоре.
fn part(cell: vec2u, id: vec2u, sides: vec2u) -> vec4u {
    let start = min(cell * CELL * sides / FRAME, sides);
    let end = min((cell + 1u) * CELL * sides / FRAME, sides);
    return vec4u(start + (end - start) * id / 8u, start + (end - start) * (id + 1u) / 8u);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(workgroup_id) cell: vec3u, @builtin(local_invocation_id) id: vec3u,
        @builtin(local_invocation_index) local: u32) {
    let own = part(cell.xy, id.xy, FRAME);
    var sum = vec4f();
    for (var y = own.y; y < own.w; y++) {
        for (var x = own.x; x < own.z; x++) {
            let level = (textureLoad(picture, vec2u(x, y), 0).rgb - SHIFT) / GAIN;
            sum += vec4f(clamp(level, vec3f(0.0), vec3f(1.0)), 1.0);
        }
    }
    given[local] = sum;
    let ready = part(cell.xy, id.xy, TARGET);
    sum = vec4f();
    for (var y = ready.y; y < ready.w; y++) {
        for (var x = ready.x; x < ready.z; x++) {
            let drawn = sums[y * TARGET.x + x];
            sum += vec4f(drawn.rgb / drawn.a, 1.0);
        }
    }
    answered[local] = sum;
    workgroupBarrier();
    if local != 0u { return; }
    var before = vec4f();
    var after = vec4f();
    for (var i = 0u; i < 64u; i++) {
        before += given[i];
        after += answered[i];
    }
    shifts[cell.y * CELLS.x + cell.x] = vec4f(before.rgb / max(before.a, 1.0) - after.rgb / max(after.a, 1.0), 0.0);
}
