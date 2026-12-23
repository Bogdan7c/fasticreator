// Насколько резко меняется яркость поперёк каждой стороны четырёхугольника: у самой стороны и
// рядом с ней. По этой таблице сторону прижимают к ближайшему ровному краю.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> table: array<f32>;

struct Params {
    // Углы в пикселях, по два в строке.
    corners: array<vec4f, 2>,
    // Как далеко от стороны смотреть и насколько размыть картинку, в пикселях.
    reach: f32,
    blur: f32,
    // С какого места таблицы писать.
    start: u32,
}
var<immediate> params: Params;

fn corner(index: u32) -> vec2f {
    let pair = params.corners[(index % 4u) / 2u];
    return select(pair.xy, pair.zw, index % 2u == 1u);
}

fn luma(at: vec2i) -> f32 {
    let last = vec2i(textureDimensions(picture)) - 1;
    let color = textureLoad(picture, clamp(at, vec2i(0), last), 0).rgb;
    return dot(color, vec3f(0.2126, 0.7152, 0.0722));
}

fn smooth_luma(at: vec2f) -> f32 {
    let place = at - 0.5;
    let near = vec2i(floor(place));
    let share = place - floor(place);
    let top = mix(luma(near), luma(near + vec2i(1, 0)), share.x);
    let bottom = mix(luma(near + vec2i(0, 1)), luma(near + vec2i(1, 1)), share.x);
    return mix(top, bottom, share.y);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= 4u * PLACES * STEPS { return; }
    let step = id.x % STEPS;
    let place = id.x / STEPS % PLACES;
    let side = id.x / STEPS / PLACES;
    let begin = corner(side);
    let along = corner(side + 1u) - begin;
    let across = normalize(vec2f(along.y, -along.x));
    // У самых углов чужие стороны мешают, поэтому туда не смотрим.
    let share = mix(MARGIN, 1.0 - MARGIN, f32(place) / f32(PLACES - 1u));
    let shift = (f32(step) / f32(STEPS - 1u) * 2.0 - 1.0) * params.reach;
    let at = begin + along * share + across * shift;
    var change = 0.0;
    for (var i = 1; i <= 3; i++) {
        let away = across * params.blur * f32(i);
        change += (smooth_luma(at + away) - smooth_luma(at - away)) * f32(i) * exp(-0.5 * f32(i * i));
    }
    let size = vec2f(textureDimensions(picture));
    // За краем кадра краёв нет.
    let is_seen = all(at >= vec2f(0.0)) && all(at <= size);
    table[params.start + id.x] = select(0.0, change, is_seen);
}
