// Яркость всё мельче и мельче: крупное движение видно на мелкой картинке. Все размеры лежат в одном буфере.
@group(0) @binding(0) var calm: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> levels: array<f32>;

struct Step {
    from_size: vec2u,
    size: vec2u,
    from_start: u32,
    start: u32,
    // Первый размер берётся с самого кадра.
    is_first: u32,
}
var<immediate> step: Step;

fn seen(at: vec2i) -> f32 {
    let place = vec2u(clamp(at, vec2i(0), vec2i(step.from_size) - 1));
    if step.is_first != 0u { return textureLoad(calm, place, 0).x; }
    return levels[step.from_start + place.y * step.from_size.x + place.x];
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= step.size) { return; }
    let corner = vec2i(id.xy) * 2;
    var sum = 0.0;
    if step.is_first != 0u {
        // Кадр уже размыт.
        sum = (seen(corner) + seen(corner + vec2i(1, 0)) + seen(corner + vec2i(0, 1)) + seen(corner + 1)) / 4.0;
    } else {
        var weights = array<f32, 6>(1.0, 3.0, 5.0, 5.0, 3.0, 1.0);
        for (var y = 0; y < 6; y++) {
            for (var x = 0; x < 6; x++) { sum += seen(corner + vec2i(x, y) - 2) * weights[x] * weights[y]; }
        }
        sum /= 324.0;
    }
    levels[step.start + id.y * step.size.x + id.x] = sum;
}
