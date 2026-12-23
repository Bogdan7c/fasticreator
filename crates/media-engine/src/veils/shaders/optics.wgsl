// Насколько размыт кадр там, где лежит поверхность. У каждого резкого перехода яркости сравниваем
// крутизну после слабого и после сильного сглаживания: чистый край теряет вдвое, уже размытый —
// почти ничего. Из отношения сразу выходит собственное размытие края поперёк него.
@group(0) @binding(0) var picture: texture_2d<f32>;
// Сколько краёв каждого направления с каким размытием.
@group(0) @binding(1) var<storage, read_write> votes: array<atomic<u32>>;

struct Params {
    // Пиксель кадра → точка вида, от нуля до единицы.
    rows: array<vec4f, 3>,
    corner: vec2u,
    // Смотрим не каждый пиксель большой поверхности.
    step: u32,
    columns: u32,
}
var<immediate> params: Params;

const LUMA = vec3f(0.2126, 0.7152, 0.0722);
const RADIUS = 6;
// Слабое и сильное сглаживание, в квадрате.
const FINE = 1.0;
const COARSE = 4.0;
// Слабее этого перепада — шум и неровность света, а не край.
const LEAST_EDGE = 0.12;
// Дальше от середины края отношение уже ничего не значит.
const NEAR_MIDDLE = 0.6;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= params.columns { return; }
    let at = vec2i(params.corner + id.xy * params.step);
    let size = vec2i(textureDimensions(picture));
    if any(at < vec2i(RADIUS)) || any(at >= size - RADIUS) { return; }
    let point = vec3f(vec2f(at) + 0.5, 1.0);
    let depth = dot(params.rows[2].xyz, point);
    let view = vec2f(dot(params.rows[0].xyz, point), dot(params.rows[1].xyz, point)) / depth;
    if depth <= 0.0 || any(view < vec2f(0.0)) || any(view > vec2f(1.0)) { return; }
    var fine = vec2f();
    var coarse = vec2f();
    // Кривизна: xx, xy, yy.
    var bend = vec3f();
    for (var y = -RADIUS; y <= RADIUS; y++) {
        for (var x = -RADIUS; x <= RADIUS; x++) {
            let away = vec2f(f32(x), f32(y));
            let far = dot(away, away);
            let light = dot(textureLoad(picture, at + vec2i(x, y), 0).rgb, LUMA);
            let near_weight = exp(-0.5 * far / FINE) / (6.2831853 * FINE) * light;
            let wide_weight = exp(-0.5 * far / COARSE) / (6.2831853 * COARSE) * light;
            fine += away / FINE * near_weight;
            coarse += away / COARSE * wide_weight;
            bend += (vec3f(away.x * away.x, away.x * away.y, away.y * away.y) / FINE - vec3f(1.0, 0.0, 1.0)) / FINE
                * near_weight;
        }
    }
    let steep = length(fine);
    let steep_wide = length(coarse);
    if steep <= 1e-5 || steep_wide <= 1e-5 { return; }
    let ratio = pow(steep / steep_wide, 2.0);
    // Край без размытия даёт отношение, равное COARSE / FINE; у бесконечно мягкого оно — единица.
    if ratio < 1.01 || dot(fine, coarse) < 0.97 * steep * steep_wide { return; }
    let blur = max((COARSE - ratio * FINE) / (ratio - 1.0), 0.0);
    let whole = blur + FINE;
    if steep * sqrt(6.2831853 * whole) < LEAST_EDGE { return; }
    let across = fine / steep;
    let bent = bend.x * across.x * across.x + 2.0 * bend.y * across.x * across.y + bend.z * across.y * across.y;
    if abs(bent / steep * whole) > NEAR_MIDDLE { return; }
    // Край одинаково виден с обеих сторон, поэтому направлений — половина круга.
    let turn = fract(atan2(across.y, across.x) / 3.14159265 + 1.0 + 0.5 / f32(DIRECTIONS));
    let direction = min(u32(turn * f32(DIRECTIONS)), DIRECTIONS - 1u);
    let grade = min(u32(sqrt(blur) * GRADES_IN_PIXEL), GRADES - 1u);
    atomicAdd(&votes[direction * GRADES + grade], 1u);
}
