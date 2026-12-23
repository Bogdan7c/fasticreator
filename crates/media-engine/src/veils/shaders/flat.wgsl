// Распрямляет поверхность: каждая точка вида берёт цвет там, где она стоит в кадре.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> views: array<u32>;

struct Params {
    // Точка вида (от нуля до единицы) → пиксель кадра.
    rows: array<vec4f, 3>,
    // С какого места писать.
    start: u32,
}
var<immediate> params: Params;

fn place(at: vec2f) -> vec2f {
    let point = vec3f(at / f32(SIDE), 1.0);
    let depth = dot(params.rows[2].xyz, point);
    return vec2f(dot(params.rows[0].xyz, point), dot(params.rows[1].xyz, point)) / depth;
}

fn color_at(at: vec2f) -> vec3f {
    let near = vec2i(floor(at - 0.5));
    let share = at - 0.5 - floor(at - 0.5);
    let last = vec2i(textureDimensions(picture)) - 1;
    var rows: array<vec3f, 2>;
    for (var y = 0; y < 2; y++) {
        let left = textureLoad(picture, clamp(near + vec2i(0, y), vec2i(0), last), 0).rgb;
        let right = textureLoad(picture, clamp(near + vec2i(1, y), vec2i(0), last), 0).rgb;
        rows[y] = mix(left, right, share.x);
    }
    return mix(rows[0], rows[1], share.y);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(SIDE)) { return; }
    // Крупная поверхность на виде мельче: точка собирает всё, что накрыла.
    var sum = vec3f();
    for (var part = 0u; part < 9u; part++) {
        let shift = (vec2f(f32(part % 3u), f32(part / 3u)) + 0.5) / 3.0;
        sum += color_at(place(vec2f(id.xy) + shift));
    }
    let middle = place(vec2f(id.xy) + 0.5);
    let size = vec2f(textureDimensions(picture));
    // За краем кадра поверхности никто не видел.
    let is_seen = all(middle >= vec2f(0.0)) && all(middle <= size);
    let color = clamp(sum / 9.0, vec3f(0.0), vec3f(1.0));
    views[params.start + id.y * SIDE + id.x] = pack4x8unorm(vec4f(color, select(0.0, 1.0, is_seen)));
}
