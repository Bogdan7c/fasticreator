// Отличия кадра от чистой поверхности: сначала поправка света, потом сама карта.
@group(0) @binding(0) var<storage, read> views: array<u32>;
@group(0) @binding(1) var<storage, read> plate: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> light: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> bins: array<atomic<u32>>;
@group(0) @binding(4) var<storage, read_write> answer: array<u32>;

struct Params {
    // Откуда читать распрямлённый кадр.
    start: u32,
    // Настолько точка может отличаться от чистой, чтобы судить по ней о свете.
    near: f32,
    // Половина буфера света, которую читают; пишут в другую.
    half: u32,
}
var<immediate> params: Params;

const CELLS_ALL = CELLS * CELLS;

fn is_known(point: u32) -> bool {
    return plate[point].w >= 0.0 && unpack4x8unorm(views[params.start + point]).a > 0.5;
}

fn difference(point: u32) -> vec3f {
    return unpack4x8unorm(views[params.start + point]).rgb - plate[point].rgb;
}

// Свет меняется плавно, поэтому между клетками он посередине.
fn light_at(point: vec2f) -> vec3f {
    let at = clamp(point / f32(SIDE) * f32(CELLS) - 0.5, vec2f(0.0), vec2f(f32(CELLS - 1u)));
    let first = vec2u(floor(at));
    let next = min(first + 1u, vec2u(CELLS - 1u));
    let share = at - floor(at);
    let base = params.half * CELLS_ALL;
    let top = mix(light[base + first.y * CELLS + first.x], light[base + first.y * CELLS + next.x], share.x);
    let low = mix(light[base + next.y * CELLS + first.x], light[base + next.y * CELLS + next.x], share.x);
    return mix(top, low, share.y).rgb;
}
