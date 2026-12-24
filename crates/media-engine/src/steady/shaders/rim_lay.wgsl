// Кладёт соседа на холст вокруг кадра. Сумма цветов лежит уже умноженной на веса.
@group(0) @binding(0) var donor: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> field: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> canvas: array<vec4f>;

fn field_at(point: vec2f) -> vec4f {
    let shape = vec2f(1.0, params.shape.x) * (1.0 + 2.0 * MARGIN);
    let at = clamp(point / shape + 0.5, vec2f(0.0), vec2f(1.0)) * vec2f(NODES - 1u);
    let first = min(vec2u(at), NODES - 2u);
    // Плавный переход между узлами: на прямых линиях не видно изломов.
    let part = at - vec2f(first);
    let share = part * part * (3.0 - 2.0 * part);
    let base = first.y * NODES.x + first.x;
    let top = mix(field[base], field[base + 1u], share.x);
    let low = mix(field[base + NODES.x], field[base + NODES.x + 1u], share.x);
    return mix(top, low, share.y);
}

fn color_at(at: vec2f) -> vec3f {
    let last = vec2i(textureDimensions(donor)) - 1;
    let near = vec2i(floor(at - 0.5));
    let share = at - 0.5 - floor(at - 0.5);
    var rows: array<vec3f, 2>;
    for (var y = 0; y < 2; y++) {
        let left = textureLoad(donor, clamp(near + vec2i(0, y), vec2i(0), last), 0).rgb;
        let right = textureLoad(donor, clamp(near + vec2i(1, y), vec2i(0), last), 0).rgb;
        rows[y] = mix(left, right, share.x);
    }
    return mix(rows[0], rows[1], share.y);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= CANVAS) { return; }
    let shape = vec2f(1.0, params.shape.x);
    let point = ((vec2f(id.xy) + 0.5) / vec2f(CANVAS) - 0.5) * (1.0 + 2.0 * MARGIN) * shape;
    // Глубоко в кадре сосед не нужен.
    if depth_in(point) > OVERLAP { return; }
    let bend = field_at(point);
    let there = donor_place(point) + bend.xy;
    let feather = clamp(depth_in(there) / FEATHER, 0.0, 1.0);
    if feather <= 0.0 { return; }
    let size = vec2f(textureDimensions(donor));
    let color = color_at((there / shape + 0.5) * size) * bend.z;
    let weight = feather * params.shape.y;
    canvas[id.y * CANVAS.x + id.x] += vec4f(color, 1.0) * weight;
}
