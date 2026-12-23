// Кадр, сжатый до размера, который ждёт сеть, и приведённый к яркости, на которой сеть училась. Каждая точка собирает
// все точки кадра, которые накрывает: иначе мелкий узор дал бы рябь.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> points: array<vec4f>;

// Средняя яркость и разброс каналов у набора ImageNet.
const MEAN = vec3f(0.485, 0.456, 0.406);
const SPREAD = vec3f(0.229, 0.224, 0.225);

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(WIDTH, HEIGHT)) { return; }
    let size = vec2f(textureDimensions(picture));
    let step = size / vec2f(f32(WIDTH), f32(HEIGHT));
    let reach = max(step, vec2f(1.0));
    let center = (vec2f(id.xy) + 0.5) * step;
    let first = vec2i(max(floor(center - reach), vec2f(0.0)));
    let last = vec2i(min(ceil(center + reach), size));
    var sum = vec3f();
    var whole = 0.0;
    for (var y = first.y; y < last.y; y++) {
        for (var x = first.x; x < last.x; x++) {
            let away = abs(vec2f(f32(x), f32(y)) + 0.5 - center) / reach;
            let near = max(1.0 - away, vec2f(0.0));
            let weight = near.x * near.y;
            sum += textureLoad(picture, vec2i(x, y), 0).rgb * weight;
            whole += weight;
        }
    }
    let color = clamp(sum / whole, vec3f(0.0), vec3f(1.0));
    points[id.y * WIDTH + id.x] = vec4f((color - MEAN) / SPREAD, 0.0);
}
