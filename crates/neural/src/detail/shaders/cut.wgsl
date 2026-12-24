// Плитка кадра на вход сети. За краем кадра тянется крайняя точка.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> points: array<vec4f>;

var<immediate> corner: vec2u;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= TILE) { return; }
    let at = min(corner + id.xy, textureDimensions(picture) - 1u);
    let color = (textureLoad(picture, at, 0).rgb - SHIFT) / GAIN;
    points[id.y * TILE.x + id.x] = vec4f(clamp(color, vec3f(0.0), vec3f(1.0)), 0.0);
}
