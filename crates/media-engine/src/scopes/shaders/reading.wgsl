// Вид поверх кадра: штриховка мест, о которых говорит прибор, или кадр, раскрашенный по яркости.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> result: array<u32>;

struct Params {
    size: vec2u,
    kind: u32,
    // Ширина полосы штриховки в точках.
    stripe: f32,
    range: ColorRange,
    light_ink: vec4f,
    dark_ink: vec4f,
}
var<immediate> params: Params;

const EXTREMES = 0u;
const RANGE = 1u;
const OUTSIDE = 2u;
// Насколько темнеет всё, что вне места. Сама картинка под темнотой ещё видна.
const VEIL = 0.72;

fn hatch(at: vec2u, ink: vec3f) -> vec4f {
    let line = u32(f32(at.x + at.y) / params.stripe) % 2u;
    return vec4f(ink, 1.0) * select(0.0, 1.0, line == 0u);
}

fn false_color(luma: f32) -> vec3f {
    var steps = FALSE_COLOR_STEPS;
    for (var index = 0u; index < 6u; index++) {
        if luma >= steps[index].first && luma < steps[index].below { return steps[index].color; }
    }
    return vec3f(luma);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= params.size) { return; }
    let source = textureDimensions(picture);
    let place = (vec2f(id.xy) + 0.5) / vec2f(params.size) * vec2f(source);
    let color = textureLoad(picture, min(vec2u(place), source - 1u), 0).rgb;
    let luma = dot(color, LUMA);
    var shown = vec4f(0.0);
    if params.kind == EXTREMES {
        if min(color.r, min(color.g, color.b)) >= 1.0 - LAST_STEP {
            shown = hatch(id.xy, params.light_ink.rgb);
        } else if max(color.r, max(color.g, color.b)) <= LAST_STEP {
            shown = hatch(id.xy, params.dark_ink.rgb);
        }
    } else if params.kind == RANGE {
        if share_in_range(color, params.range) > 0.5 { shown = hatch(id.xy, params.light_ink.rgb); }
    } else if params.kind == OUTSIDE {
        shown = vec4f(vec3f(0.0), VEIL * (1.0 - luma));
    } else {
        shown = vec4f(false_color(luma), 1.0);
    }
    result[id.y * params.size.x + id.x] = pack4x8unorm(shown);
}
