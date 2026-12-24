// Яркость кадра в маленьком размере: по ней ищут местный сдвиг.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> luma: array<f32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= SMALL) { return; }
    let size = vec2f(textureDimensions(picture));
    let start = vec2u(vec2f(id.xy) / vec2f(SMALL) * size);
    let end = max(vec2u(vec2f(id.xy + 1u) / vec2f(SMALL) * size), start + 1u);
    var sum = 0.0;
    for (var y = start.y; y < end.y; y++) {
        for (var x = start.x; x < end.x; x++) {
            let color = textureLoad(picture, vec2i(vec2u(x, y)), 0).rgb;
            sum += dot(clamp(color, vec3f(0.0), vec3f(1.0)), vec3f(0.2126, 0.7152, 0.0722));
        }
    }
    let count = end - start;
    luma[id.y * SMALL.x + id.x] = sum / f32(count.x * count.y);
}
