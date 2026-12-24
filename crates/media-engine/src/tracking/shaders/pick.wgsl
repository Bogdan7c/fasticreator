// Приметные точки предмета. Область поделена на клетки, и каждая отдаёт одну лучшую точку, поэтому
// точки ложатся по всему предмету, а не толпой на самом ярком углу.
@group(0) @binding(0) var<storage, read> pyramid: array<f32>;
@group(0) @binding(1) var<storage, read_write> picked: array<vec4f>;

struct Params {
    base: vec2u,
    // Середина области и половины её сторон — стрелками, чтобы область могла быть повёрнута.
    center: vec2f,
    across: vec2f,
    down: vec2f,
    // Квадрат расстояния до самых дальних точек; половина стороны области — единица.
    reach: f32,
    // Слабее этого узор неотличим от зерна и следов сжатия.
    faintest: f32,
    // На картинке какого размера искать.
    number: u32,
}
var<immediate> params: Params;

const TRIES = 6u;
const RADIUS = 3;

// Насколько узор в окне меняется в самую невыгодную сторону: у угла много, у прямой линии ноль.
fn distinct(level: Level, at: vec2i) -> f32 {
    var spread = vec3f(0.0);
    for (var y = -RADIUS; y <= RADIUS; y++) {
        for (var x = -RADIUS; x <= RADIUS; x++) {
            let here = at + vec2i(x, y);
            let slope = 0.5 * vec2f(
                pyramid[place_in(level, here + vec2i(1, 0))] - pyramid[place_in(level, here - vec2i(1, 0))],
                pyramid[place_in(level, here + vec2i(0, 1))] - pyramid[place_in(level, here - vec2i(0, 1))],
            );
            spread += vec3f(slope.x * slope.x, slope.x * slope.y, slope.y * slope.y);
        }
    }
    let middle = 0.5 * (spread.x + spread.z);
    let apart = length(vec2f(0.5 * (spread.x - spread.z), spread.y));
    return middle - apart;
}

@compute @workgroup_size(4, 4)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(GRID)) { return; }
    let level = level_of(params.base, params.number);
    let scale = f32(1u << params.number);
    var best = vec4f(0.0, 0.0, params.faintest, 0.0);
    for (var row = 0u; row < TRIES; row++) {
        for (var column = 0u; column < TRIES; column++) {
            let share = (vec2f(id.xy) + (vec2f(vec2u(column, row)) + 0.5) / f32(TRIES)) / f32(GRID);
            let place = share * 2.0 - 1.0;
            if dot(place, place) > params.reach { continue; }
            let at = params.center + params.across * place.x + params.down * place.y;
            let pixel = vec2i(floor(at / scale));
            if any(pixel < vec2i(EDGE)) || any(pixel >= vec2i(level.size) - EDGE) { continue; }
            let score = distinct(level, pixel);
            if score > best.z { best = vec4f((vec2f(pixel) + 0.5) * scale, score, 0.0); }
        }
    }
    // Ноль на третьем месте — в клетке ничего приметного.
    picked[id.y * GRID + id.x] = select(vec4f(0.0), best, best.z > params.faintest);
}
