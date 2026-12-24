// Самая прозрачная точка каждой плитки кадра: если и она плотная, кадр закрыт целиком.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> thinnest: array<f32>;
struct Params { tiles: vec2u }
var<immediate> params: Params;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= params.tiles) { return; }
    let size = textureDimensions(picture);
    let start = id.xy * SIDE;
    let end = min(start + SIDE, size);
    var least = 1.0;
    for (var y = start.y; y < end.y; y++) {
        for (var x = start.x; x < end.x; x++) {
            least = min(least, textureLoad(picture, vec2i(vec2u(x, y)), 0).a);
        }
    }
    thinnest[id.y * params.tiles.x + id.x] = least;
}
