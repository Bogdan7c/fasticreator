// Кадр, слегка размытый: по нему ищут движение, узнают яркость места и сверяют кадры во втором заходе.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> points: array<vec2u>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= SIZE) { return; }
    let last = vec2i(SIZE) - 1;
    var sum = vec3f();
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let weight = f32((3 - abs(x)) * (3 - abs(y))) / 81.0;
            sum += textureLoad(picture, clamp(vec2i(id.xy) + vec2i(x, y), vec2i(0), last), 0).rgb * weight;
        }
    }
    let ycc = to_ycc(unpacked(sum));
    points[id.y * SIZE.x + id.x] = vec2u(pack2x16float(ycc.xy), pack2x16float(vec2f(ycc.z, 0.0)));
}
