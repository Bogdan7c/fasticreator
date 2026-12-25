// Сетка с картинкой, узлы которой уже знают свои места. Поля `Bend` те же, что в `pins.wgsl`.
struct Pin { places: vec4f, turn: vec4f }
struct Bend {
    grid: vec4f,
    sides: vec4f,
    visible: vec4f,
    onto: array<vec4f, 3>,
    pins: array<Pin, 32>,
}

@group(0) @binding(0) var node_places: texture_2d<f32>;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var own_mask: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;
@group(0) @binding(4) var<storage, read> bend: Bend;

struct Placed {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    // Клетка лежит поперёк щели между двумя частями картинки.
    @location(1) @interpolate(flat) torn: f32,
}

@vertex
fn place_node(@builtin(vertex_index) vertex: u32) -> Placed {
    let across = u32(bend.grid.x) - 1u;
    let cell = vec2u(vertex / 6u % across, vertex / 6u / across);
    let node = cell + vec2u(quad_corner(vertex % 6u));
    let point = vec3f(textureLoad(node_places, node, 0).xy, 1.0);
    let uv = mix(bend.visible.xy, bend.visible.zw, vec2f(node) / (bend.grid.xy - 1.0));
    let x = dot(bend.onto[0].xyz, point);
    let y = dot(bend.onto[1].xyz, point);
    let torn = textureLoad(node_places, cell, 0).z;
    return Placed(vec4f(x, y, 0.0, dot(bend.onto[2].xyz, point)), uv, torn);
}

// Клетка поперёк щели растянута между двумя частями картинки, и край одной тянулся бы шипом к другой.
// Растянутое в ней пропадает, а целое остаётся.
fn unstretched(across: vec2f, down: vec2f) -> f32 {
    let whole = dot(across, across) + dot(down, down);
    let area = abs(across.x * down.y - across.y * down.x);
    let spread = sqrt(max(whole * whole - 4.0 * area * area, 0.0));
    let evenness = sqrt(max(whole - spread, 0.0) / max(whole + spread, 1e-20));
    return smoothstep(0.3, 0.6, evenness);
}

@fragment
fn paint_mesh(input: Placed) -> @location(0) vec4f {
    // Край самой картинки сглажен на один пиксель экрана.
    let texel = max(fwidth(input.uv), vec2f(1e-7));
    let inside = min(input.uv - bend.visible.xy, bend.visible.zw - input.uv) / texel;
    var color = textureSample(picture, linear_sampler, input.uv);
    if bend.sides.z > 0.5 { color *= look(own_mask, input.uv).r; }
    let even = unstretched(dpdx(input.uv) * bend.sides.xy, dpdy(input.uv) * bend.sides.xy);
    if input.torn > 0.5 { color *= even; }
    return color * clamp(min(inside.x, inside.y) + 0.5, 0.0, 1.0);
}
