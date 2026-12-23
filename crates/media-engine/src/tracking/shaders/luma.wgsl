// Яркость полного кадра.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> pyramid: array<f32>;

struct Params {
    base: vec2u,
}
var<immediate> params: Params;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= params.base) { return; }
    let color = textureLoad(picture, vec2i(id.xy), 0).rgb;
    pyramid[place_in(level_of(params.base, 0u), vec2i(id.xy))] = dot(color, vec3f(0.2126, 0.7152, 0.0722));
}
