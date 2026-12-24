// Ищет каждую приметную точку в новом кадре: от мелкой картинки, где виден большой сдвиг, к
// полной, где виден сдвиг в доли пикселя. Окно вокруг точки сразу повёрнуто и растянуто так же,
// как предмет, поэтому сравнивать можно с давно запомненным видом.
@group(0) @binding(0) var<storage, read> remembered: array<f32>;
@group(0) @binding(1) var<storage, read> current: array<f32>;
@group(0) @binding(2) var<storage, read> picked: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> found: array<vec4f>;

struct Params {
    base: vec2u,
    // С какого размера начинать.
    coarsest: u32,
    // И каким кончить: мельче узор уже тонет в зерне.
    finest: u32,
    // Ожидаемое движение предмета вместе с наклоном к камере: место, умноженное на глубину, и
    // сама глубина. Четвёртое число строки пустое.
    across: vec4f,
    down: vec4f,
    depth: vec4f,
}
var<immediate> params: Params;

const RADIUS = 7;
const SIDE = 15;
const POINTS = 225;
const STEPS = 10;
// Мельче этого сдвиг уже не виден.
const SETTLED = 0.005;
// Окно без узора ни с чем не сравнить.
const FLAT = 1e-7;

fn remembered_at(level: Level, at: vec2f) -> f32 {
    let spot = at - 0.5;
    let corner = vec2i(floor(spot));
    let share = fract(spot);
    let top = mix(remembered[place_in(level, corner)], remembered[place_in(level, corner + vec2i(1, 0))], share.x);
    let bottom = mix(remembered[place_in(level, corner + vec2i(0, 1))], remembered[place_in(level, corner + vec2i(1, 1))], share.x);
    return mix(top, bottom, share.y);
}

fn current_at(level: Level, at: vec2f) -> f32 {
    let spot = at - 0.5;
    let corner = vec2i(floor(spot));
    let share = fract(spot);
    let top = mix(current[place_in(level, corner)], current[place_in(level, corner + vec2i(1, 0))], share.x);
    let bottom = mix(current[place_in(level, corner + vec2i(0, 1))], current[place_in(level, corner + vec2i(1, 1))], share.x);
    return mix(top, bottom, share.y);
}

@compute @workgroup_size(16)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= GRID * GRID { return; }
    let origin = picked[id.x];
    found[id.x] = vec4f(0.0);
    if origin.z <= 0.0 { return; }
    let spot = vec3f(origin.xy, 1.0);
    let depth = dot(params.depth.xyz, spot);
    // Точка за горизонтом плоскости: на экране её нет.
    if depth <= 0.0 { return; }
    let start = vec2f(dot(params.across.xyz, spot), dot(params.down.xyz, spot)) / depth;
    // Как маленькое окно вокруг точки повёрнуто и растянуто: у наклонённого предмета в каждом
    // месте по-своему.
    let turn = mat2x2f(
        vec2f(params.across.x, params.down.x) - start * params.depth.x,
        vec2f(params.across.y, params.down.y) - start * params.depth.y,
    ) * (1.0 / depth);
    // Наклон яркости при переводе в новый кадр преобразуется обратной транспонированной матрицей.
    let area = determinant(turn);
    if area <= 0.0 { return; }
    let slope_turn = mat2x2f(vec2f(turn[1].y, -turn[1].x), vec2f(-turn[0].y, turn[0].x)) * (1.0 / area);
    let count = f32(POINTS);
    var at = start;
    var likeness = 0.0;
    // Узор окна: наклон яркости и сама яркость.
    var pattern: array<vec3f, POINTS>;
    for (var passed = 0u; passed <= params.coarsest - params.finest; passed++) {
        let number = params.coarsest - passed;
        let level = level_of(params.base, number);
        let scale = 1.0 / f32(1u << number);
        let home = origin.xy * scale;
        var place = at * scale;
        var slopes = vec2f(0.0);
        var square = vec3f(0.0);
        var light = 0.0;
        var light_square = 0.0;
        var slope_light = vec2f(0.0);
        for (var index = 0; index < POINTS; index++) {
            let offset = vec2f(f32(index % SIDE - RADIUS), f32(index / SIDE - RADIUS));
            let here = home + offset;
            let value = remembered_at(level, here);
            let slope = slope_turn * (0.5 * vec2f(
                remembered_at(level, here + vec2f(1.0, 0.0)) - remembered_at(level, here - vec2f(1.0, 0.0)),
                remembered_at(level, here + vec2f(0.0, 1.0)) - remembered_at(level, here - vec2f(0.0, 1.0)),
            ));
            pattern[index] = vec3f(slope, value);
            slopes += slope;
            square += vec3f(slope.x * slope.x, slope.x * slope.y, slope.y * slope.y);
            light += value;
            light_square += value * value;
            slope_light += slope * value;
        }
        light /= count;
        let contrast = sqrt(max(light_square / count - light * light, 0.0));
        let strength = square.x * square.z - square.y * square.y;
        likeness = 0.0;
        if strength <= FLAT || contrast <= 0.0 { continue; }
        for (var step = 0; step < STEPS; step++) {
            var seen = 0.0;
            var seen_square = 0.0;
            var slope_seen = vec2f(0.0);
            var together = 0.0;
            for (var index = 0; index < POINTS; index++) {
                let offset = vec2f(f32(index % SIDE - RADIUS), f32(index / SIDE - RADIUS));
                let value = current_at(level, place + turn * offset);
                let known = pattern[index];
                seen += value;
                seen_square += value * value;
                slope_seen += known.xy * value;
                together += known.z * value;
            }
            seen /= count;
            let seen_contrast = sqrt(max(seen_square / count - seen * seen, 0.0));
            // Свет на предмете мог измениться: сравниваем узор, а не яркость.
            likeness = (together / count - light * seen) / max(contrast * seen_contrast, 1e-6);
            let gain = clamp(contrast / max(seen_contrast, 1e-4), 0.5, 2.0);
            let miss = gain * (slope_seen - seen * slopes) - (slope_light - light * slopes);
            let move_by = -vec2f(
                square.z * miss.x - square.y * miss.y,
                square.x * miss.y - square.y * miss.x,
            ) / strength;
            place += clamp(move_by, vec2f(-2.0), vec2f(2.0));
            if length(move_by) < SETTLED { break; }
        }
        at = place / scale;
    }
    let edge = f32(u32(EDGE) << params.finest);
    let inside = all(at >= vec2f(edge)) && all(at <= vec2f(params.base) - edge);
    found[id.x] = vec4f(at, likeness, select(0.0, 1.0, inside));
}
